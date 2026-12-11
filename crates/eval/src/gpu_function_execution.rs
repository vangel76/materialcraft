use crate::{DeviceValue, NodeOutput, Options, ResolvedBaseParameters, node_execution::BoundVariables, value_execution::evaluate_value};
use craft_texture::Kind;
use materialcraft_core::{OutputFormat, Value};
use materialcraft_nodes::{
    CookContext, GraphVariables,
    atomic::{BlurExecution, MaterialImage, MaterialInput},
    function::{EvaluationContext, FunctionScope, GpuFunctionBinding, GpuFunctionOutput, compile_gpu_function},
};
use std::{collections::BTreeMap, sync::Arc};

pub(crate) fn cook_gpu_function(
    value_processor: bool,
    parameters: &BTreeMap<String, Value>,
    variables: &dyn GraphVariables,
    resident: &BTreeMap<&str, &Arc<DeviceValue>>,
    inputs: &[Option<MaterialInput<'_>>],
    image_outputs: &[Option<&NodeOutput>],
    formats: &[OutputFormat],
    size: [u32; 2],
    base: ResolvedBaseParameters,
    options: &Options<'_>,
) -> Option<(NodeOutput, BlurExecution)> {
    let executor = options.blur_executor?;
    // Only spend time lowering a function that already has a device dependency.
    if resident.is_empty() && (!value_processor || !inputs.iter().flatten().any(|input| matches!(input, MaterialInput::Device(_)))) {
        return None;
    }
    let Value::Function(graph) = parameters.get("function")? else { return None };
    let tile = base.tiling == [true; 2];
    let frame = EvaluationContext {
        scope: if value_processor { FunctionScope::ValueProcessor } else { FunctionScope::PixelProcessor },
        position: [0.0; 2],
        size: size.map(|side| side as f32),
        images: &[],
        image_formats: formats,
        tile,
        variables: variables.graph_values(),
    };
    let color = parameters.get("color_mode").and_then(Value::as_bool).unwrap_or(false);
    let kind = if color { Kind::Color } else { Kind::Gray };
    let image_metadata = inputs
        .iter()
        .map(|input| match input {
            Some(MaterialInput::Device(image)) => Some((image.size, image.kind)),
            _ => None,
        })
        .collect::<Vec<_>>();
    let resident_metadata = resident.iter().map(|(&name, value)| (name, (value.kind, value.magnitude))).collect();
    let shader =
        compile_gpu_function(graph, base.seed, variables.literal_inputs(), &frame, &image_metadata, &resident_metadata, (!value_processor).then_some(color))?;
    let bindings = shader
        .bindings
        .iter()
        .map(|input| match input {
            GpuFunctionBinding::Image(index) => match inputs.get(*index)? {
                Some(MaterialInput::Device(image)) => Some(image.plane.as_ref()),
                _ => None,
            },
            GpuFunctionBinding::Value(name) => Some(resident.get(name.as_str())?.plane.as_ref()),
        })
        .collect::<Option<Vec<_>>>()?;
    let output = if value_processor { GpuFunctionOutput::Value } else { GpuFunctionOutput::Image { size, kind, format: base.format } };
    let (plane, execution) = executor.gpu_function(&shader, &bindings, output, options.cancel)?;

    let sources = image_outputs
        .iter()
        .enumerate()
        .map(|(index, output)| shader.bindings.contains(&GpuFunctionBinding::Image(index)).then(|| output.cloned()).flatten())
        .collect::<Vec<_>>();
    let parameters = parameters.clone();
    let mut host_variables = variables.graph_values().clone();
    let fixed = variables.literal_inputs().to_vec();
    let host_resident = shader
        .bindings
        .iter()
        .filter_map(|input| match input {
            GpuFunctionBinding::Value(name) => Some((name.clone(), Arc::clone(resident.get(name.as_str())?))),
            _ => None,
        })
        .collect::<Vec<_>>();
    let formats = formats.to_vec();
    let resolve_variables = move || {
        for (name, value) in host_resident {
            host_variables.insert(name, value.host()?.clone());
        }
        Some(host_variables)
    };
    if value_processor {
        let value = DeviceValue::new(shader.kind, shader.magnitude, plane, move || {
            let variables = resolve_variables()?;
            let variables = BoundVariables { values: &variables, fixed: &fixed, assigned_integers: &[] };
            evaluate_value(
                &parameters,
                &variables,
                base.seed,
                size,
                |_, index, uv, bilinear, repeat| {
                    let Some(source) = sources.get(index).and_then(Option::as_ref) else { return Ok(None) };
                    let (image, format) = source.texture(formats[index]).ok_or("material input could not be read")?;
                    let pixel = materialcraft_nodes::sample_uniform(image, uv, format, bilinear, repeat);
                    Ok(Some((pixel, image.kind())))
                },
                tile,
            )
            .ok()
        });
        Some((NodeOutput::DeviceValue(Arc::new(value)), execution))
    } else {
        let image = MaterialImage::new(size, kind, base.format, plane, move || {
            let variables = resolve_variables()?;
            let variables = BoundVariables { values: &variables, fixed: &fixed, assigned_integers: &[] };
            // The pixel compiler only accepts resident value wires, not image sampling.
            let context = CookContext {
                input_formats: &[],
                format: base.format,
                w: size[0],
                h: size[1],
                seed: base.seed,
                tile,
                inputs: &[],
                params: &parameters,
                resource: &|_| None,
                vars: &variables,
            };
            materialcraft_nodes::function::pixel_processor_with_dependencies(&context)
                .ok()
                .map(|(image, _)| materialcraft_nodes::output_precision::apply(image, base.format))
        });
        Some((NodeOutput::Device(Arc::new(image)), execution))
    }
}
