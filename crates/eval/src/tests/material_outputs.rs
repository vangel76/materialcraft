use crate::{Cache, NodeOutput, Options, cook};
use craft_texture::{Image, Kind};
use materialcraft_core::{FunctionGraph, Graph, OutputFormat, Package, Value};
use materialcraft_nodes::atomic::{BlurAxis, BlurExecution, BlurExecutor, MaterialInput, MaterialPass, MaterialPlane};
use std::any::Any;
use std::sync::{Arc, Mutex, atomic::AtomicBool};

struct TestExecutor {
    functions: bool,
}

impl BlurExecutor for TestExecutor {
    fn execute(&self, _: &Image, _: &[BlurAxis], _: OutputFormat, _: Option<&AtomicBool>) -> Option<(Image, BlurExecution)> {
        None
    }

    fn gpu_function(
        &self,
        _: &materialcraft_nodes::function::GpuFunction,
        inputs: &[&dyn MaterialPlane],
        output: materialcraft_nodes::function::GpuFunctionOutput,
        _: Option<&AtomicBool>,
    ) -> Option<(Arc<dyn MaterialPlane>, BlurExecution)> {
        use materialcraft_nodes::function::GpuFunctionOutput;
        if !self.functions {
            return None;
        }
        assert_eq!(inputs.len(), 1);
        let plane: Arc<dyn MaterialPlane> = match output {
            GpuFunctionOutput::Value => Arc::new(TestValue),
            GpuFunctionOutput::Image { size, kind, .. } => {
                assert!(inputs[0].as_any().is::<TestValue>());
                Arc::new(TestPlane(Image::filled(size[0], size[1], kind, [0.0; 4])))
            }
        };
        Some((plane, device_stats()))
    }

    fn material_pass(
        &self,
        pass: &MaterialPass,
        _: &[Option<MaterialInput<'_>>],
        [width, height]: [u32; 2],
        kind: Kind,
        format: OutputFormat,
        _: Option<&AtomicBool>,
    ) -> Option<(Arc<dyn MaterialPlane>, BlurExecution)> {
        let MaterialPass::Uniform { color } = pass else { return None };
        let image = materialcraft_nodes::output_precision::apply(Image::filled(width, height, kind, *color), format);
        Some((Arc::new(TestPlane(image)), device_stats()))
    }
}

fn device_stats() -> BlurExecution {
    BlurExecution {
        adapter: "test".into(),
        dispatches: 1,
        input_upload_bytes: 0,
        reused_input_bytes: 0,
        device_copy_bytes: 0,
        readback_bytes: 0,
        window_uploads: 0,
        setup_ms: 0.0,
        encode_ms: 0.0,
        submit_to_host_ms: 0.0,
        device_pass_ms: None,
    }
}

struct TestValue;

impl MaterialPlane for TestValue {
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn bytes(&self) -> u64 {
        16
    }
    fn download(&self) -> Option<Image> {
        panic!("a device value is not an image")
    }
    fn read_value(&self) -> Option<[f32; 4]> {
        panic!("the pixel consumer must not read the value to the CPU")
    }
}

struct TestPlane(Image);

impl MaterialPlane for TestPlane {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn download(&self) -> Option<Image> {
        Some(self.0.clone())
    }

    fn read_texels(&self, texels: &[[u32; 2]], pixels: &mut [[f32; 4]], _: Option<&AtomicBool>) -> Option<u64> {
        for (&[x, y], pixel) in texels.iter().zip(pixels) {
            *pixel = self.0.get(i64::from(x), i64::from(y), false);
        }
        Some((texels.len() * self.0.channels() * size_of::<f32>()) as u64)
    }

    fn bytes(&self) -> u64 {
        std::mem::size_of_val(self.0.data()) as u64
    }
}

#[test]
fn desktop_material_output_keeps_the_device_plane_when_headless_uses_the_same_cache() {
    let mut graph = Graph::new("Material");
    graph.size = [4; 2];
    let source = graph.add_node("uniform", [0.0; 2]);
    let output = graph.add_node("output", [0.0; 2]);
    graph.connect(source, "output", output, "input").unwrap();
    let mut package = Package::new("Material");
    package.graphs.push(graph);
    let mut options = Options::new(&|_| None);
    options.blur_executor = Some(&TestExecutor { functions: false });
    let cache = Mutex::new(Cache::default());

    options.keep_device_outputs = true;
    let preview = cook(&package, 0, &options, &cache);
    let NodeOutput::Device(plane) = &preview.nodes[&output].outputs[0] else { panic!("viewport output was read back") };
    assert!(plane.ready_host().is_none());
    assert_eq!(preview.gpu_work.readback_bytes, 0);

    options.keep_device_outputs = false;
    let headless = cook(&package, 0, &options, &cache);
    assert!(headless.nodes[&source].cached);
    assert!(matches!(headless.nodes[&output].outputs[0], NodeOutput::Image(_)));
    assert_eq!(headless.image(output, 0), plane.ready_host());

    options.keep_device_outputs = true;
    let preview = cook(&package, 0, &options, &cache);
    assert!(matches!(&preview.nodes[&output].outputs[0], NodeOutput::Device(reused) if Arc::ptr_eq(plane, reused)));
}

#[test]
fn graph_instances_preserve_a_matching_device_input_and_its_cache_key() {
    let (mut parent, instance) = super::instancing("Material", "Nested");
    let source = parent.add_node("uniform", [0.0; 2]);
    parent.node_mut(source).unwrap().params.insert("color_mode".into(), Value::Bool(false));
    parent.connect(source, "output", instance, "field").unwrap();
    let mut child = Graph::new("Nested");
    child.size = parent.size;
    let input = child.add_node("input_grayscale", [0.0; 2]);
    child.node_mut(input).unwrap().params.insert("identifier".into(), Value::Text("field".into()));
    let output = child.add_node("output", [0.0; 2]);
    // The instance also runs the scalar Switch probe before its image traversal
    let switch = child.add_node("blend", [0.0; 2]);
    child.node_mut(switch).unwrap().params.insert("mode".into(), Value::Enum(materialcraft_nodes::ops::SWITCH_BLEND_MODE as u32));
    child.connect(input, "output", output, "input").unwrap();
    let mut package = Package::new("Material");
    package.graphs.extend([parent, child]);

    let mut options = Options::new(&|_| None);
    options.blur_executor = Some(&TestExecutor { functions: false });
    options.keep_device_outputs = true;
    let cache = Mutex::new(Cache::default());
    let mut previous = None;

    for value in [0.23, 0.75] {
        package.graphs[0].node_mut(source).unwrap().params.insert("color".into(), Value::Color([value; 4]));
        let result = cook(&package, 0, &options, &cache);
        assert!(result.nodes[&instance].error.is_none(), "{:?}", result.nodes[&instance].error);
        let NodeOutput::Device(producer) = &result.nodes[&source].outputs[0] else { panic!("source was not on the device") };
        let NodeOutput::Device(consumer) = &result.nodes[&instance].outputs[0] else { panic!("instance materialized a compatible device image") };
        assert!(Arc::ptr_eq(producer, consumer));
        assert!(producer.ready_host().is_none());
        assert_eq!(result.gpu_work.readback_bytes, 0);
        if let Some(previous) = previous {
            assert_ne!(previous, result.nodes[&instance].key);
        }
        previous = Some(result.nodes[&instance].key);
    }
}

#[test]
fn value_processor_reads_only_texels_reached_by_its_function() {
    let mut graph = Graph::new("Material");
    graph.size = [7; 2];
    let source = graph.add_node("uniform", [0.0; 2]);
    let processor = graph.add_node("value_processor", [0.0; 2]);
    graph.connect(source, "output", processor, "input0").unwrap();
    let mut package = Package::new("Material");
    package.graphs.push(graph);
    let mut options = Options::new(&|_| None);
    options.blur_executor = Some(&TestExecutor { functions: false });
    let cache = Mutex::new(Cache::default());

    let position = Value::Float2([-0.25, 0.6]);
    let mut sample = FunctionGraph::constant(position);
    sample.output = Some(sample.add("samplecol", &[sample.output.unwrap()], Some(Value::Int2([0, 1]))));

    for (function, bytes) in [(FunctionGraph::constant(Value::Float(0.5)), 0), (sample, 64)] {
        package.graphs[0].node_mut(processor).unwrap().params.insert("function".into(), Value::Function(Box::new(function)));
        let result = cook(&package, 0, &options, &cache);
        let reference = cook(&package, 0, &Options::new(&|_| None), &Mutex::new(Cache::default()));
        let NodeOutput::Device(plane) = &result.nodes[&source].outputs[0] else { panic!("source was not on the device") };
        assert!(reference.value(processor, 0).is_some());
        assert_eq!(result.value(processor, 0), reference.value(processor, 0));
        assert!(plane.ready_host().is_none());
        assert_eq!(result.gpu_work.readback_bytes, bytes);
    }
}

#[test]
fn value_processor_passes_a_device_value_to_a_pixel_processor_without_mapping_it() {
    let mut graph = Graph::new("Material");
    graph.size = [7; 2];
    let source = graph.add_node("uniform", [0.0; 2]);
    let value = graph.add_node("value_processor", [0.0; 2]);
    let pixel = graph.add_node("pixel_processor", [0.0; 2]);
    graph.connect(source, "output", value, "input0").unwrap();
    graph.node_mut(pixel).unwrap().input_values.insert("level".into(), materialcraft_core::ValueType::Float);
    graph.connect(value, "output", pixel, "level").unwrap();
    let mut function = FunctionGraph::constant(Value::Float2([0.23, -0.7]));
    let a = function.add("samplelum", &[function.output.unwrap()], Some(Value::Int2([0, 1])));
    let uv = function.add_constant(Value::Float2([0.63, 0.28]));
    let b = function.add("samplelum", &[uv], Some(Value::Int2([0, 3])));
    function.output = Some(function.add("add", &[a, b], None));
    graph.node_mut(value).unwrap().params.insert("function".into(), Value::Function(Box::new(function)));
    let pixel_function = FunctionGraph::input("level", materialcraft_core::ValueType::Float);
    graph.node_mut(pixel).unwrap().params.insert("function".into(), Value::Function(Box::new(pixel_function)));
    let mut package = Package::new("Material");
    package.graphs.push(graph);
    let mut options = Options::new(&|_| None);
    options.blur_executor = Some(&TestExecutor { functions: true });
    let result = cook(&package, 0, &options, &Mutex::new(Cache::default()));

    let NodeOutput::DeviceValue(device_value) = &result.nodes[&value].outputs[0] else { panic!("value was not on the device") };
    let NodeOutput::Device(source_image) = &result.nodes[&source].outputs[0] else { panic!("source was not on the device") };
    assert!(matches!(result.nodes[&pixel].outputs[0], NodeOutput::Device(_)));
    assert!(source_image.ready_host().is_none());
    assert!(device_value.ready_host().is_none());
    assert_eq!(result.gpu_work.readback_bytes, 0);
}
