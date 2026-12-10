use super::{
    blur_device::{BlurDevice, WORKGROUP_SIDE},
    blur_submission::BlurSubmission,
};
use craft_texture::{Image, Kind};
use materialcraft_nodes::{atomic::BlurExecution, function::PixelShader};
use std::time::Instant;
use wgpu::{BufferUsages as Usage, util::DeviceExt};

impl BlurDevice {
    pub(super) fn pixel_processor(
        &mut self,
        shader: &PixelShader,
        [width, height]: [u32; 2],
        maximum: u32,
        cancelled: &dyn Fn() -> bool,
    ) -> Option<(Image, BlurExecution)> {
        let start = Instant::now();
        let device = &self.opened.device;
        let limits = device.limits();
        let plane_bytes = u64::from(width) * u64::from(height) * size_of::<f32>() as u64;
        let groups = [width.div_ceil(WORKGROUP_SIDE), height.div_ceil(WORKGROUP_SIDE)];
        let binding_limit = limits.max_buffer_size.min(limits.max_storage_buffer_binding_size);
        let parameter_bytes = (shader.uniforms.len() + 1) as u64 * size_of::<[f32; 4]>() as u64;
        if plane_bytes.max(parameter_bytes) > binding_limit || groups.into_iter().any(|count| count > limits.max_compute_workgroups_per_dimension) {
            return None;
        }

        if self.pixel_pipeline.as_ref().is_none_or(|(source, _)| *source != shader.source) {
            let code = [include_str!("pixel_processor.wgsl"), include_str!("normalized.wgsl"), &shader.source].join("\n");
            let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("MaterialCraft Pixel Processor"),
                source: wgpu::ShaderSource::Wgsl(code.into()),
            });
            let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("MaterialCraft Pixel Processor"),
                layout: None,
                module: &module,
                entry_point: Some("cook_pixels"),
                compilation_options: Default::default(),
                cache: None,
            });
            if self.opened.health.fault().is_some() {
                return None;
            }

            self.pixel_pipeline = Some((shader.source.clone(), pipeline));
        }

        let (_, pipeline) = self.pixel_pipeline.as_ref()?;
        let mut parameters = Vec::with_capacity(shader.uniforms.len() + 1);
        parameters.push([width as f32, height as f32, maximum as f32, 0.0]);
        parameters.extend_from_slice(&shader.uniforms);
        let settings = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Pixel Processor parameters"),
            usage: Usage::STORAGE,
            contents: bytemuck::cast_slice(&parameters),
        });
        let buffer = |label, usage| device.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size: plane_bytes, usage, mapped_at_creation: false });
        let output = buffer("Pixel Processor output", Usage::STORAGE | Usage::COPY_SRC);
        let readback = buffer("Pixel Processor readback", Usage::MAP_READ | Usage::COPY_DST);
        let bound = [&settings, &output, &self.normalized];
        let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Pixel Processor buffers"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &std::array::from_fn::<_, 3, _>(|slot| wgpu::BindGroupEntry { binding: slot as u32, resource: bound[slot].as_entire_binding() }),
        });

        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("Cook Pixel Processor"), timestamp_writes: None });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &bindings, &[]);
            pass.dispatch_workgroups(groups[0], groups[1], 1);
        }
        encoder.copy_buffer_to_buffer(&output, 0, &readback, 0, plane_bytes);

        if cancelled() || self.opened.health.fault().is_some() {
            return None;
        }

        let submitted = Instant::now();
        let index = self.opened.queue.submit([encoder.finish()]);
        let job = BlurSubmission {
            plane_bytes,
            submitted,
            dispatches: 1,
            input_upload_bytes: 0,
            reused_input_bytes: 0,
            window_uploads: 0,
            index,
            readback: Some(readback),
            output,
        };
        self.finish(job, start, [width, height], Kind::Gray, cancelled)
    }
}
