use std::time::Instant;

use craft_texture::{Image, Kind};
use materialcraft_nodes::{
    atomic::BlurExecution,
    pattern::{GpuRaster, TILE_SIDE},
};
use wgpu::{BufferUsages as Usage, util::DeviceExt};

use super::{blur_device::BlurDevice, blur_submission::BlurSubmission};

impl BlurDevice {
    pub(super) fn fx_map(&mut self, batch: &GpuRaster<'_>, maximum: u32, cancelled: &dyn Fn() -> bool) -> Option<(Image, BlurExecution)> {
        let start = Instant::now();
        let device = &self.opened.device;
        let [width, height] = batch.size;
        let groups = batch.size.map(|side| side.div_ceil(TILE_SIDE));
        let plane_bytes = u64::from(width) * u64::from(height) * size_of::<f32>() as u64;
        let limits = device.limits();
        let binding_limit = limits.max_buffer_size.min(limits.max_storage_buffer_binding_size);
        let source_bytes = batch.source.map_or(0, |source| size_of_val(source.data()) as u64);
        let stamps = bytemuck::cast_slice(&batch.stamps);
        let bins = bytemuck::cast_slice(&batch.tiles);
        if [plane_bytes, stamps.len() as u64, bins.len() as u64, source_bytes].into_iter().any(|bytes| bytes > binding_limit)
            || groups.into_iter().any(|count| count > limits.max_compute_workgroups_per_dimension)
            || limits.max_storage_buffers_per_shader_stage < 5
            || cancelled()
        {
            return None;
        }
        let resident = batch.source.and_then(|source| self.resident(source)).cloned();
        let pipeline = self.fx_map_pipeline.get_or_insert_with(|| {
            let code = concat!(
                include_str!("fx_map.wgsl"),
                include_str!("fx_map_shape.wgsl"),
                include_str!("normalized_address.wgsl"),
                include_str!("normalized.wgsl")
            );
            let module = device
                .create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("FX-Map stamp rasterizer"), source: wgpu::ShaderSource::Wgsl(code.into()) });
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("FX-Map stamp rasterizer"),
                layout: None,
                module: &module,
                entry_point: Some("cook_fx_map"),
                compilation_options: Default::default(),
                cache: None,
            })
        });
        if self.opened.health.fault().is_some() {
            return None;
        }
        let populate = |label, contents, usage| device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some(label), contents, usage });
        let (src_width, src_height) = batch.source.map_or((0, 0), |source| (source.width(), source.height()));
        let tiling = u32::from(batch.tiling[0]) | (u32::from(batch.tiling[1]) << 1);
        let resize_maximum = super::maximum_level(batch.resize_format)?;
        let settings = [width, height, maximum, batch.background.to_bits(), src_width, src_height, tiling, resize_maximum];
        let settings = populate("FX-Map settings", bytemuck::bytes_of(&settings), Usage::UNIFORM);
        let stamp_buffer = populate("FX-Map stamps", stamps, Usage::STORAGE);
        let tile_buffer = populate("FX-Map tiles", bins, Usage::STORAGE);
        let output = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("FX-Map output"),
            size: plane_bytes,
            usage: Usage::STORAGE | Usage::COPY_SRC,
            mapped_at_creation: false,
        });
        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("FX-Map readback"),
            size: plane_bytes,
            usage: Usage::MAP_READ | Usage::COPY_DST,
            mapped_at_creation: false,
        });
        let upload =
            batch.source.filter(|_| resident.is_none()).map(|source| populate("FX-Map background", bytemuck::cast_slice(source.data()), Usage::STORAGE));
        let source = resident.as_ref().or(upload.as_ref()).unwrap_or(&self.normalized);
        let buffers = [&settings, &stamp_buffer, &tile_buffer, &output, &self.normalized, source];
        let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("FX-Map bindings"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &std::array::from_fn::<_, 6, _>(|slot| wgpu::BindGroupEntry { binding: slot as u32, resource: buffers[slot].as_entire_binding() }),
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor::default());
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
            input_upload_bytes: (stamps.len() + bins.len() + 32) as u64 + if upload.is_some() { source_bytes } else { 0 },
            reused_input_bytes: if resident.is_some() { source_bytes } else { 0 },
            window_uploads: 0,
            index,
            readback: Some(readback),
            output,
        };
        self.finish(job, start, batch.size, Kind::Gray, cancelled)
    }
}
