use super::{
    blur_device::{BlurDevice, WORKGROUP_SIDE},
    blur_submission::BlurSubmission,
};
use craft_texture::{
    Image, ImageBacking,
    filters::{FilterPlan, GrayFilter as SharedFilter, Precision},
};
use materialcraft_nodes::atomic::{BlurExecution, GrayFilter};
use std::time::Instant;
use wgpu::{BufferUsages as Usage, util::DeviceExt};

fn shared_filter(filter: GrayFilter) -> Option<SharedFilter> {
    let precision = match super::maximum_level(filter.destination())? {
        255 => Precision::U8,
        _ => Precision::U16,
    };
    Some(match filter {
        GrayFilter::DirectionalWarp { source, map, sampling } => SharedFilter::Warp { source, map, uv_step: sampling.step, repeat: sampling.tiling, precision },
        GrayFilter::Switch { foreground, background, opacity, .. } => SharedFilter::Blend { foreground, background, opacity, precision },
    })
}

impl BlurDevice {
    pub(super) fn filters(&mut self, inputs: &[&Image], filters: &[GrayFilter], grid: &Image, cancelled: &dyn Fn() -> bool) -> Option<(Image, BlurExecution)> {
        let start = Instant::now();
        self.release_expired_inputs();
        let device = &self.opened.device;
        let limits = device.limits();
        let plane_bytes = super::plane_bytes(grid) as u64;
        let largest = inputs.iter().fold(plane_bytes, |largest, image| largest.max(super::plane_bytes(image) as u64));
        if filters.is_empty()
            || largest > limits.max_buffer_size.min(limits.max_storage_buffer_binding_size)
            || grid.width().max(grid.height()).div_ceil(WORKGROUP_SIDE) > limits.max_compute_workgroups_per_dimension
            || self.opened.health.fault().is_some()
        {
            return None;
        }

        let operations: Vec<_> = filters.iter().copied().map(shared_filter).collect::<Option<_>>()?;
        let plan = FilterPlan::new(inputs.len(), &operations, inputs.len().checked_add(operations.len())?.checked_sub(1)?)?;
        // Bound native scratch as before. The shared plan assigns a plane again only after its last read
        const SCRATCH_BYTES: u64 = 4 * super::MAX_PLANE_BYTES as u64;
        if plane_bytes.checked_mul(plan.working_planes() as u64)? > SCRATCH_BYTES {
            return None;
        }

        let mut input_upload_bytes = 0;
        let mut reused_input_bytes = 0;
        let mut buffers: Vec<wgpu::Buffer> = Vec::with_capacity(inputs.len() + plan.working_planes());
        let mut distinct: Vec<(ImageBacking, usize)> = Vec::new();
        for (index, image) in inputs.iter().enumerate() {
            if let Some((_, prior)) = distinct.iter().find(|(backing, _)| backing.matches(image)) {
                buffers.push(buffers.get(*prior)?.clone());
                continue;
            }

            // Admit as much distinct source storage as the two largest supported warp planes
            let bytes = super::plane_bytes(image) as u64;
            if input_upload_bytes + reused_input_bytes + bytes > 2 * super::MAX_PLANE_BYTES as u64 {
                return None;
            }
            distinct.push((image.backing(), index));
            let input = if let Some(existing) = self.resident(image) {
                reused_input_bytes += existing.size();
                existing.clone()
            } else {
                if cancelled() || !image.is_portable_unorm() {
                    return None;
                }
                input_upload_bytes += bytes;
                super::upload_plane(device, "Grayscale filter input", image)?
            };
            buffers.push(input);
        }

        let buffer = |label, size, usage| device.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size, usage, mapped_at_creation: false });
        let timestamps_fit = plane_bytes + 2 * wgpu::QUERY_SIZE as u64 <= limits.max_buffer_size;
        let queries = (timestamps_fit && device.features().contains(wgpu::Features::TIMESTAMP_QUERY))
            .then(|| device.create_query_set(&wgpu::QuerySetDescriptor { label: Some("Filter timestamps"), ty: wgpu::QueryType::Timestamp, count: 2 }));
        let mut encoder = device.create_command_encoder(&Default::default());
        for _ in 0..plan.working_planes() {
            if cancelled() {
                return None;
            }
            buffers.push(buffer("Grayscale filter plane", plane_bytes, Usage::STORAGE | Usage::COPY_SRC));
        }
        for (index, pass) in plan.passes().iter().enumerate() {
            if cancelled() {
                return None;
            }
            let [a, b] = pass.sources;
            let source = inputs.get(pass.filter.inputs()[0]).copied().unwrap_or(grid);
            let (entry, pipeline, step, tile) = match pass.filter {
                SharedFilter::Warp { uv_step, repeat, .. } => ("warp", &mut self.warp_pipeline, uv_step, repeat),
                SharedFilter::Blend { opacity, .. } => ("blend_switch", &mut self.switch_pipeline, [opacity, 0.0], [false; 2]),
            };
            let pipeline = pipeline.get_or_insert_with(|| {
                let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                    label: Some("Grayscale filters"),
                    source: wgpu::ShaderSource::Wgsl(
                        concat!(include_str!("warp.wgsl"), include_str!("normalized_address.wgsl"), include_str!("normalized.wgsl")).into(),
                    ),
                });
                device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                    label: Some(entry),
                    layout: None,
                    module: &module,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    cache: None,
                })
            });
            let settings = [
                source.width(),
                source.height(),
                grid.width(),
                grid.height(),
                step[0].to_bits(),
                step[1].to_bits(),
                u32::from(tile[0]) | (u32::from(tile[1]) << 1),
                pass.filter.precision().maximum(),
            ];
            let uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("Grayscale filter settings"),
                usage: Usage::UNIFORM,
                contents: bytemuck::cast_slice(&settings),
            });
            let bound = [&uniform, buffers.get(a)?, buffers.get(b)?, buffers.get(pass.destination)?, &self.normalized];
            let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(entry),
                layout: &pipeline.get_bind_group_layout(0),
                entries: &std::array::from_fn::<_, 5, _>(|slot| wgpu::BindGroupEntry { binding: slot as u32, resource: bound[slot].as_entire_binding() }),
            });
            let first = (index == 0).then_some(0);
            let last = (index + 1 == plan.passes().len()).then_some(1);
            let timestamp_writes = queries.as_ref().filter(|_| first.is_some() || last.is_some()).map(|query_set| wgpu::ComputePassTimestampWrites {
                query_set,
                beginning_of_pass_write_index: first,
                end_of_pass_write_index: last,
            });
            {
                let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some(entry), timestamp_writes });
                pass.set_pipeline(pipeline);
                pass.set_bind_group(0, &bindings, &[]);
                pass.dispatch_workgroups(grid.width().div_ceil(WORKGROUP_SIDE), grid.height().div_ceil(WORKGROUP_SIDE), 1);
            }
        }
        let output = buffers.get(plan.output())?.clone();
        let timestamp_bytes = if queries.is_some() { 2 * wgpu::QUERY_SIZE as u64 } else { 0 };
        let readback = buffer("Grayscale filter readback", plane_bytes + timestamp_bytes, Usage::MAP_READ | Usage::COPY_DST);
        encoder.copy_buffer_to_buffer(&output, 0, &readback, 0, plane_bytes);
        if let Some(queries) = queries {
            let resolved = buffer("Filter query resolve", timestamp_bytes, Usage::QUERY_RESOLVE | Usage::COPY_SRC);
            encoder.resolve_query_set(&queries, 0..2, &resolved, 0);
            encoder.copy_buffer_to_buffer(&resolved, 0, &readback, plane_bytes, timestamp_bytes);
        }
        if cancelled() || self.opened.health.fault().is_some() {
            return None;
        }
        let dispatches = u32::try_from(plan.passes().len()).ok()?;
        let submitted = Instant::now();
        let index = self.opened.queue.submit([encoder.finish()]);
        let job = BlurSubmission {
            plane_bytes,
            submitted,
            dispatches,
            input_upload_bytes,
            reused_input_bytes,
            window_uploads: 0,
            index,
            readback: Some(readback),
            output,
        };
        let result = self.finish(job, start, [grid.width(), grid.height()], grid.kind(), cancelled)?;
        if let [first, second] = inputs {
            self.remember_warp_inputs((first, buffers[0].clone()), (second, buffers[1].clone()));
        }
        Some(result)
    }
}
