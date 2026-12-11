use super::{blur_device::WORKGROUP_SIDE, material_device::function_plane, maximum_level};
use craft_texture::Kind;
use materialcraft_nodes::{
    atomic::{BlurExecution, MaterialPlane},
    function::{GpuFunction, GpuFunctionOutput},
};
use std::{
    collections::VecDeque,
    future::Future,
    sync::Arc,
    task::{Context, Poll, Waker},
    time::Instant,
};
use wgpu::{BufferUsages as Usage, ErrorFilter};

#[derive(Default)]
pub(super) struct FunctionDevice {
    device: Option<wgpu::Device>,
    pipelines: VecDeque<(String, usize, wgpu::ComputePipeline)>,
}

impl FunctionDevice {
    fn pipeline(&mut self, device: &wgpu::Device, shader: &GpuFunction, binding_count: usize) -> Option<wgpu::ComputePipeline> {
        if self.device.as_ref() != Some(device) {
            self.pipelines.clear();
            self.device = Some(device.clone());
        }
        if let Some(position) = self.pipelines.iter().position(|(source, count, _)| *count == binding_count && source == &shader.source) {
            let pipeline = self.pipelines.remove(position)?;
            let handle = pipeline.2.clone();
            self.pipelines.push_back(pipeline);
            return Some(handle);
        }

        let pipeline = scoped(device, || {
            let code = [include_str!("function.wgsl"), include_str!("normalized.wgsl"), &shader.source].join("\n");
            let module =
                device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("Material function"), source: wgpu::ShaderSource::Wgsl(code.into()) });
            let bindings: Vec<_> = (0..binding_count)
                .map(|binding| wgpu::BindGroupLayoutEntry {
                    binding: binding as u32,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: binding != 1 },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                })
                .collect();
            // Constant functions may leave settings or inputs unused in the compiled entry point.
            let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("Material function buffers"), entries: &bindings });
            let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("Material function layout"),
                bind_group_layouts: &[Some(&layout)],
                immediate_size: 0,
            });
            Some(device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("Material function"),
                layout: Some(&pipeline_layout),
                module: &module,
                entry_point: Some("cook_function"),
                compilation_options: Default::default(),
                cache: None,
            }))
        })?;

        // Cache compiled pipelines only. Bound textures and value buffers are owned by the graph.
        const CACHED_FUNCTIONS: usize = 32;
        if self.pipelines.len() == CACHED_FUNCTIONS {
            self.pipelines.pop_front();
        }
        self.pipelines.push_back((shader.source.clone(), binding_count, pipeline.clone()));
        Some(pipeline)
    }

    pub(super) fn gpu_function(
        &mut self,
        shader: &GpuFunction,
        inputs: &[&dyn MaterialPlane],
        output: GpuFunctionOutput,
        cancelled: &dyn Fn() -> bool,
    ) -> Option<(Arc<dyn MaterialPlane>, BlurExecution)> {
        let start = Instant::now();
        let plane = function_plane(*inputs.first()?, shader.bindings.first()?)?;
        let device = &plane.device;
        let limits = device.limits();
        let binding_count = 3 + inputs.len();
        if cancelled()
            || plane.health.fault().is_some()
            || binding_count > limits.max_storage_buffers_per_shader_stage.min(limits.max_bindings_per_bind_group) as usize
            || inputs.len() != shader.bindings.len()
        {
            return None;
        }

        let (size, kind, maximum) = match output {
            GpuFunctionOutput::Value => ([1; 2], None, 0),
            GpuFunctionOutput::Image { size, kind, format } => (size, Some(kind), maximum_level(format)?),
        };
        let [width, height] = size;
        let groups = size.map(|side| side.div_ceil(WORKGROUP_SIDE));
        let stride = match kind {
            None => size_of::<[f32; 4]>() as u64,
            Some(Kind::Gray) => size_of::<f32>() as u64,
            Some(Kind::Color) => size_of::<[u16; 4]>() as u64,
        };
        let bytes = u64::from(width).checked_mul(u64::from(height))?.checked_mul(stride)?;
        let parameter_bytes = ((shader.uniforms.len() + 1) * size_of::<[f32; 4]>()) as u64;
        let limit = limits.max_buffer_size.min(limits.max_storage_buffer_binding_size);
        if !size.into_iter().all(u32::is_power_of_two)
            || bytes.max(parameter_bytes) > limit
            || groups.into_iter().any(|count| count > limits.max_compute_workgroups_per_dimension)
        {
            return None;
        }

        let input_buffers = inputs
            .iter()
            .zip(&shader.bindings)
            .map(|(&input, binding)| {
                let input = function_plane(input, binding)?;
                (&input.device == device && input.health.fault().is_none() && input.buffer.size() <= limit).then_some(&input.buffer)
            })
            .collect::<Option<Vec<_>>>()?;
        let pipeline = self.pipeline(device, shader, binding_count)?;
        let output = scoped(device, || {
            let mut parameters = Vec::with_capacity(shader.uniforms.len() + 1);
            parameters.push([width as f32, height as f32, maximum as f32, kind.map_or(0, Kind::channels) as f32]);
            parameters.extend_from_slice(&shader.uniforms);
            let settings = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Material function parameters"),
                size: parameter_bytes,
                usage: Usage::STORAGE,
                mapped_at_creation: true,
            });
            settings.slice(..).get_mapped_range_mut().ok()?.copy_from_slice(bytemuck::cast_slice(&parameters));
            settings.unmap();

            let output = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Material function result"),
                size: bytes,
                usage: Usage::STORAGE | Usage::COPY_SRC,
                mapped_at_creation: false,
            });
            let entries: Vec<_> = [&settings, &output, &plane.normalized]
                .into_iter()
                .chain(input_buffers.iter().copied())
                .enumerate()
                .map(|(binding, buffer)| wgpu::BindGroupEntry { binding: binding as u32, resource: buffer.as_entire_binding() })
                .collect();
            let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Material function buffers"),
                layout: &pipeline.get_bind_group_layout(0),
                entries: &entries,
            });
            let mut encoder = device.create_command_encoder(&Default::default());
            {
                let mut pass = encoder.begin_compute_pass(&Default::default());
                pass.set_pipeline(&pipeline);
                pass.set_bind_group(0, &bindings, &[]);
                pass.dispatch_workgroups(groups[0], groups[1], 1);
            }
            if cancelled() || plane.health.fault().is_some() {
                return None;
            }

            plane.queue.submit([encoder.finish()]);
            Some(output)
        })?;

        let adapter = device.adapter_info();
        let stats = BlurExecution {
            adapter: format!("{:?} / {}", adapter.backend, adapter.name),
            dispatches: 1,
            input_upload_bytes: parameter_bytes,
            reused_input_bytes: input_buffers.iter().map(|buffer| buffer.size()).sum(),
            device_copy_bytes: 0,
            readback_bytes: 0,
            window_uploads: 0,
            setup_ms: 0.0,
            encode_ms: start.elapsed().as_secs_f64() * 1000.0,
            submit_to_host_ms: 0.0,
            device_pass_ms: None,
        };
        Some((plane.function_output(output, size, kind), stats))
    }
}

/// Native wgpu resolves validation error scopes immediately, independently of queue completion.
fn scoped<T>(device: &wgpu::Device, run: impl FnOnce() -> Option<T>) -> Option<T> {
    let allocation = device.push_error_scope(ErrorFilter::OutOfMemory);
    let internal = device.push_error_scope(ErrorFilter::Internal);
    let validation = device.push_error_scope(ErrorFilter::Validation);
    let result = run();
    let errors = [validation, internal, allocation].map(|scope| {
        let mut future = std::pin::pin!(scope.pop());
        future.as_mut().poll(&mut Context::from_waker(Waker::noop()))
    });
    if errors.into_iter().all(|error| matches!(error, Poll::Ready(None))) { result } else { None }
}
