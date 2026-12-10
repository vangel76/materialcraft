use super::{EvaluationContext, FunctionScope, Program, operation, value_type};
use craft_texture::Kind;
use materialcraft_core::{FunctionGraph, OutputFormat, Value, ValueType};
use std::{collections::BTreeMap, fmt::Write};

#[derive(PartialEq, Eq)]
pub enum GpuFunctionBinding {
    Image(usize),
    Value(String),
}

#[derive(Clone, Copy)]
pub enum GpuFunctionOutput {
    Value,
    Image { size: [u32; 2], kind: Kind, format: OutputFormat },
}

pub struct GpuFunction {
    pub source: String,
    pub uniforms: Vec<[f32; 4]>,
    pub bindings: Vec<GpuFunctionBinding>,
    pub kind: ValueType,
    pub magnitude: f32,
}

#[derive(Clone, Copy)]
struct Register {
    kind: ValueType,
    magnitude: f32,
}

fn lanes(kind: ValueType) -> Option<usize> {
    Some(match kind {
        ValueType::Float => 1,
        ValueType::Float2 => 2,
        ValueType::Float3 => 3,
        ValueType::Float4 => 4,
        _ => return None,
    })
}

fn suffix(kind: ValueType) -> Option<&'static str> {
    Some(match kind {
        ValueType::Boolean | ValueType::Float => ".x",
        ValueType::Float2 => ".xy",
        ValueType::Float3 => ".xyz",
        ValueType::Float4 => "",
        _ => return None,
    })
}

impl GpuFunction {
    fn uniform(&mut self, data: [f32; 4]) -> usize {
        self.uniforms.push(data);
        self.uniforms.len()
    }

    fn binding(&mut self, binding: GpuFunctionBinding) -> Option<(usize, bool)> {
        if let Some(slot) = self.bindings.iter().position(|existing| existing == &binding) {
            return Some((slot, false));
        }
        let slot = self.bindings.len();
        self.bindings.push(binding);
        writeln!(self.source, "@group(0) @binding({}) var<storage, read> input_{slot}: array<u32>;", slot + 3).ok()?;
        Some((slot, true))
    }

    fn image(&mut self, index: usize, size: [u32; 2], kind: Kind) -> Option<usize> {
        let (slot, new) = self.binding(GpuFunctionBinding::Image(index))?;
        if new {
            let param = self.uniform([size[0] as f32, size[1] as f32, f32::from(kind == Kind::Color), 0.0]);
            writeln!(
                self.source,
                "fn load_{slot}(p: vec2i) -> vec4f {{
    let settings = parameters[{param}];
    let i = u32(p.y * i32(settings.x) + p.x);
    if settings.z == 0.0 {{
        return vec4f(vec3f(bitcast<f32>(input_{slot}[i])), 1.0);
    }}
    let rg = input_{slot}[2u * i];
    let ba = input_{slot}[2u * i + 1u];
    return vec4f(unorm16[rg & 65535u], unorm16[rg >> 16u], unorm16[ba & 65535u], unorm16[ba >> 16u]);
}}
fn sample_{slot}(uv: vec2f, mode: u32, scale: vec2f) -> vec4f {{
    let size = parameters[{param}].xy;
    let x = value_axis(uv.x, size.x, mode);
    let y = value_axis(uv.y, size.y, mode);
    let a = value_levels(load_{slot}(vec2i(vec2f(x.x, y.x))), scale.x);
    if (mode & 1u) == 0u {{ return value_from_levels(a, scale); }}
    let b = value_levels(load_{slot}(vec2i(vec2f(x.y, y.x))), scale.x);
    let c = value_levels(load_{slot}(vec2i(vec2f(x.x, y.y))), scale.x);
    let d = value_levels(load_{slot}(vec2i(vec2f(x.y, y.y))), scale.x);
    let top = value_lerp(a, b, x.z);
    let bottom = value_lerp(c, d, x.z);
    return value_from_levels(value_lerp(top, bottom, y.z), scale);
}}"
            )
            .ok()?;
        }
        Some(slot)
    }
}

/// Compile the pure floating-point portion of a value function or a pixel function consuming
/// device values. Image sampling here follows the value sampler's full-precision fractions.
pub fn compile_gpu_function(
    graph: &FunctionGraph,
    seed: u32,
    literal_inputs: &[String],
    frame: &EvaluationContext<'_>,
    images: &[Option<([u32; 2], Kind)>],
    resident: &BTreeMap<&str, (ValueType, f32)>,
    pixel_color: Option<bool>,
) -> Option<GpuFunction> {
    let value_scope = frame.scope == FunctionScope::ValueProcessor;
    let program: Program = super::compile::compile_program(graph, seed, literal_inputs, (!value_scope).then_some(frame)).ok()?;
    let kind = ValueType::from_code(program.output_type())?;
    lanes(kind)?;
    let mut shader = GpuFunction { source: String::new(), uniforms: Vec::new(), bindings: Vec::new(), kind, magnitude: 0.0 };
    let mut registers: Vec<Register> = Vec::with_capacity(program.instructions.len());
    let mut body = String::new();
    for (index, op) in program.instructions.iter().enumerate() {
        if op.call.is_some()
            || !op.control_registers.is_empty()
            || !value_scope && (op.pixel_product_sum.is_some() || op.pixel_interval.is_some() || op.reciprocal_factor.is_some())
        {
            return None;
        }
        let kind = ValueType::from_code(op.type_code)?;
        let name = match &op.value {
            Some(Value::Text(name)) => name.as_str(),
            _ => "",
        };
        let id = op.definition.id;
        let inputs = op.inputs.iter().map(|&i| registers.get(i).copied()).collect::<Option<Vec<_>>>()?;
        let read = |slot: usize| Some(format!("r{}", op.inputs.get(slot)?));
        let (expression, magnitude) = if id.starts_with("get_")
            && let Some(&(input_kind, magnitude)) = resident.get(name)
        {
            if kind != input_kind {
                return None;
            }
            let (slot, _) = shader.binding(GpuFunctionBinding::Value(name.into()))?;
            (format!("bitcast<vec4f>(vec4u(input_{slot}[0], input_{slot}[1], input_{slot}[2], input_{slot}[3])){}", suffix(kind)?), magnitude)
        } else if id == "get_float2" && name == "$pos" && !value_scope {
            ("pos".into(), 1.0)
        } else if id.starts_with("const_") || id.starts_with("get_") {
            let value = operation::evaluate(op, &[], &mut BTreeMap::new(), &mut crate::random::FunctionRandom::default(), frame, None, None).ok()?;
            let (components, magnitude) = match value {
                Value::Bool(value) => ([f32::from(value), 0.0, 0.0, 0.0], 1.0),
                value => {
                    let components = value_type::floats(&value).ok()?;
                    if components.iter().any(|v| !v.is_finite() || v.is_subnormal()) {
                        return None;
                    }
                    (components, components.into_iter().map(f32::abs).fold(0.0, f32::max))
                }
            };
            let slot = shader.uniform(components);
            let expression = format!("parameters[{slot}]{}", suffix(kind)?);
            (if kind == ValueType::Boolean { format!("{expression} != 0.0") } else { expression }, magnitude)
        } else if matches!(id, "samplelum" | "samplecol") && value_scope && matches!(inputs.as_slice(), [Register { kind: ValueType::Float2, .. }]) {
            if inputs[0].magnitude > f32::MAX / craft_texture::MAX_SIDE as f32 {
                return None;
            }
            let settings = op.value.as_ref().map(value_type::integers).transpose().ok()?.unwrap_or([0; 4]);
            let image = usize::try_from(settings[0]).ok()?;
            let (size, image_kind) = images.get(image).copied().flatten()?;
            if !size.into_iter().all(u32::is_power_of_two) {
                return None;
            }
            let slot = shader.image(image, size, image_kind)?;
            let mode = match settings[1] {
                0 => 2,
                2 => 0,
                3 => 1,
                _ => 3,
            };
            let maximum = match frame.image_formats.get(image) {
                Some(OutputFormat::U8) => 255.0_f32,
                Some(OutputFormat::U16) => 65535.0,
                _ => 0.0,
            };
            let param = shader.uniform([maximum, if maximum == 0.0 { 0.0 } else { maximum.recip() }, 0.0, 0.0]);
            let sample = format!("sample_{slot}({}, {mode}u, parameters[{param}].xy)", read(0)?);
            if id == "samplecol" {
                (sample, 1.000_001)
            } else if image_kind == Kind::Gray {
                (format!("{sample}.x"), 1.000_001)
            } else {
                (format!("value_gray({sample})"), 1.000_001)
            }
        } else {
            let (expression, bound) = expression(id, op.value.as_ref(), kind, &inputs, read, op.literal)?;
            (expression, bound)
        };
        registers.push(Register { kind, magnitude });
        writeln!(body, "    let r{index} = {expression};").ok()?;
    }
    // A CPU-only expression has no GPU dependency and can stay on the ordinary evaluator.
    if shader.bindings.is_empty() {
        return None;
    }
    shader.magnitude = registers.get(program.output)?.magnitude;
    let result = format!("r{}", program.output);
    let packed = match (pixel_color, lanes(kind)?) {
        (None, 1) => format!("vec4f({result}, 0.0, 0.0, 0.0)"),
        (None, 2) => format!("vec4f({result}, 0.0, 0.0)"),
        (None, 3) => format!("vec4f({result}, 0.0)"),
        (Some(true), 1) => format!("vec4f(vec3f({result}), 1.0)"),
        (Some(true), 2) => format!("vec4f({result}, 0.0, 1.0)"),
        (Some(true), 3) => format!("vec4f({result}, 1.0)"),
        (Some(false), 1) => format!("vec4f({result}, 0.0, 0.0, 0.0)"),
        (Some(false), 2 | 3) => format!("vec4f({result}.x, 0.0, 0.0, 0.0)"),
        (Some(false), 4) => format!("vec4f(fma({result}.z, 0.33333334, fma({result}.x, 0.33333334, {result}.y * 0.33333334)), 0.0, 0.0, 0.0)"),
        (_, 4) => result,
        _ => return None,
    };
    shader.source.push_str(include_str!("value_sampler.wgsl"));
    writeln!(shader.source, "fn evaluate_function(pos: vec2f) -> vec4f {{\n{body}    return {packed};\n}}").ok()?;
    Some(shader)
}

fn expression(
    id: &str,
    setting: Option<&Value>,
    kind: ValueType,
    inputs: &[Register],
    read: impl Fn(usize) -> Option<String>,
    literal: bool,
) -> Option<(String, f32)> {
    use ValueType::{Boolean, Float};
    let [a, rest @ ..] = inputs else { return None };
    let x = read(0)?;
    let result = match (id, rest) {
        ("passthrough", []) if a.kind == kind => (x, a.magnitude),
        ("abs" | "neg", []) if a.kind == kind && lanes(kind).is_some() => (if id == "abs" { format!("abs({x})") } else { format!("-{x}") }, a.magnitude),
        ("add" | "sub" | "mul" | "mulscalar", [b]) if a.kind == kind && (b.kind == kind || id == "mulscalar" && b.kind == Float) => {
            let count = lanes(kind)?;
            let y = read(1)?;
            let operator = match id {
                "add" => "+",
                "sub" => "-",
                _ => "*",
            };
            let magnitude = if operator == "*" { a.magnitude * b.magnitude } else { a.magnitude + b.magnitude };
            if !magnitude.is_finite() || !magnitude.next_up().is_finite() {
                return None;
            }
            let convert = |name: &str, count| if literal { name.to_owned() } else { format!("value_flush{count}({name})") };
            let rhs_lanes = lanes(b.kind)?;
            let arithmetic = format!("{} {operator} {}", convert(&x, count), convert(&y, rhs_lanes));
            (convert(&format!("({arithmetic})"), count), magnitude.next_up())
        }
        ("min" | "max", [b]) if kind == a.kind && kind == b.kind && lanes(kind).is_some() => (format!("{id}({x}, {})", read(1)?), a.magnitude.max(b.magnitude)),
        ("swizzle1" | "swizzle2" | "swizzle3" | "swizzle4", []) => {
            let setting = value_type::integers(setting?).ok()?;
            let width = lanes(kind)?;
            let source_width = lanes(a.kind)?;
            let components = setting
                .into_iter()
                .take(width)
                .map(|component| {
                    let component = usize::try_from(component).ok()?;
                    if component >= 4 {
                        return None;
                    }
                    Some(if component >= source_width {
                        "0.0".into()
                    } else if source_width == 1 {
                        x.clone()
                    } else {
                        format!("{x}.{}", "xyzw".chars().nth(component)?)
                    })
                })
                .collect::<Option<Vec<_>>>()?;
            let swizzle = if width == 1 { components.first()?.clone() } else { format!("vec{width}f({})", components.join(", ")) };
            (swizzle, a.magnitude)
        }
        ("vector2" | "vector3" | "vector4", [b]) if lanes(a.kind)? + lanes(b.kind)? == lanes(kind)? => {
            (format!("vec{}f({x}, {})", lanes(kind)?, read(1)?), a.magnitude.max(b.magnitude))
        }
        ("ifelse", [b, c]) if a.kind == Boolean && b.kind == kind && c.kind == kind => {
            (format!("select({}, {}, {x})", read(2)?, read(1)?), b.magnitude.max(c.magnitude))
        }
        ("gt" | "gteq" | "lr" | "lreq" | "eq" | "noteq", [b]) if a.kind == Float && b.kind == Float && kind == Boolean => {
            let operator = match id {
                "gt" => ">",
                "gteq" => ">=",
                "lr" => "<",
                "lreq" => "<=",
                "eq" => "==",
                _ => "!=",
            };
            (format!("{x} {operator} {}", read(1)?), 1.0)
        }
        ("and" | "or", [b]) if a.kind == Boolean && b.kind == Boolean && kind == Boolean => {
            (format!("{x} {} {}", if id == "and" { "&&" } else { "||" }, read(1)?), 1.0)
        }
        ("not", []) if a.kind == Boolean && kind == Boolean => (format!("!{x}"), 1.0),
        _ => return None,
    };
    Some(result)
}
