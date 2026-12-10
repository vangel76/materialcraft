use crate::{Cache, NodeOutput, Options, cook};
use craft_texture::{Image, Kind};
use materialcraft_core::{FunctionGraph, Graph, OutputFormat, Package, Value};
use materialcraft_nodes::atomic::{BlurAxis, BlurExecution, BlurExecutor, MaterialInput, MaterialPass, MaterialPlane};
use std::any::Any;
use std::sync::{Arc, Mutex, atomic::AtomicBool};

struct TestExecutor;

impl BlurExecutor for TestExecutor {
    fn execute(&self, _: &Image, _: &[BlurAxis], _: OutputFormat, _: Option<&AtomicBool>) -> Option<(Image, BlurExecution)> {
        None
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
        let stats = BlurExecution {
            adapter: "test".into(),
            dispatches: 1,
            input_upload_bytes: 0,
            reused_input_bytes: 0,
            readback_bytes: 0,
            window_uploads: 0,
            setup_ms: 0.0,
            encode_ms: 0.0,
            submit_to_host_ms: 0.0,
            device_pass_ms: None,
        };
        Some((Arc::new(TestPlane(image)), stats))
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
    options.blur_executor = Some(&TestExecutor);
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
fn value_processor_reads_only_texels_reached_by_its_function() {
    let mut graph = Graph::new("Material");
    graph.size = [7; 2];
    let source = graph.add_node("uniform", [0.0; 2]);
    let processor = graph.add_node("value_processor", [0.0; 2]);
    graph.connect(source, "output", processor, "input0").unwrap();
    let mut package = Package::new("Material");
    package.graphs.push(graph);
    let mut options = Options::new(&|_| None);
    options.blur_executor = Some(&TestExecutor);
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
