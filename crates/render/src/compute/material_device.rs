use super::blur_device::{BlurDevice, WORKGROUP_SIDE};
use craft_gpu_device::DeviceHealth;
use craft_texture::{Image, ImageBacking, Kind, Limits};
use materialcraft_nodes::atomic::{BlurExecution, MaterialInput, MaterialPass, MaterialPlane};
use std::{sync::{Arc, mpsc}, time::{Duration, Instant}};
use wgpu::{BufferUsages as Usage, util::DeviceExt};

const GRAY_FLOAT: u32 = 1;
const RGBA_FLOAT: u32 = 2;
const RGBA_WORDS: u32 = 3;

pub(super) struct MaterialDevice {
    pipeline: wgpu::ComputePipeline,
    empty: wgpu::Buffer,
    uploads: Vec<(ImageBacking, wgpu::Buffer)>,
}

struct BufferPlane {
    device: wgpu::Device,
    queue: wgpu::Queue,
    health: DeviceHealth,
    buffer: wgpu::Buffer,
    size: [u32; 2],
    kind: Kind,
}

impl MaterialPlane for BufferPlane {
    fn as_any(&self) -> &dyn std::any::Any { self }

    fn bytes(&self) -> u64 { self.buffer.size() }

    fn download(&self) -> Option<Image> {
        if self.health.fault().is_some() {
            return None;
        }
        let readback = buffer(&self.device, "Material readback", self.buffer.size(), Usage::COPY_DST | Usage::MAP_READ);
        let mut encoder = self.device.create_command_encoder(&Default::default());
        encoder.copy_buffer_to_buffer(&self.buffer, 0, &readback, 0, self.buffer.size());
        let submission = self.queue.submit([encoder.finish()]);
        let (tx, rx) = mpsc::channel();
        let slice = readback.slice(..);
        slice.map_async(wgpu::MapMode::Read, move |result| { let _ = tx.send(result); });
        if !self.health.wait_timeout(&self.device, submission, Duration::from_secs(10)) || self.health.fault().is_some() {
            return None;
        }
        rx.try_recv().ok()?.ok()?;
        let mapped = slice.get_mapped_range().ok()?;
        let [w, h] = self.size;
        let image = match self.kind {
            Kind::Gray => Image::from_data(w, h, self.kind, bytemuck::try_cast_slice::<_, f32>(&mapped).ok()?.to_vec(), &Limits::default()),
            Kind::Color => Image::from_unorm16(w, h, self.kind, bytemuck::try_cast_slice::<_, u16>(&mapped).ok()?.to_vec(), &Limits::default()),
        };
        drop(mapped);
        readback.unmap();
        image.ok().map(|image| image.with_integer_sampling(true))
    }
}

impl MaterialDevice {
    fn new(device: &wgpu::Device) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Material blend, gradient and normal"),
            source: wgpu::ShaderSource::Wgsl(concat!(include_str!("material.wgsl"), include_str!("normalized_address.wgsl"), include_str!("normalized.wgsl")).into()),
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("Material blend, gradient and normal"), layout: None, module: &module, entry_point: Some("material"),
            compilation_options: Default::default(), cache: None,
        });
        Self { pipeline, empty: buffer(device, "Unused material input", 16, Usage::STORAGE), uploads: Vec::new() }
    }

    fn input(&mut self, device: &wgpu::Device, input: MaterialInput<'_>, previous: Option<wgpu::Buffer>, uploaded: &mut u64, reused: &mut u64) -> Option<(u32, wgpu::Buffer)> {
        let host = match input {
            MaterialInput::Device(image) => {
                if let Some(resident) = image.plane.as_any().downcast_ref::<BufferPlane>().filter(|plane| &plane.device == device) {
                    *reused += resident.buffer.size();
                    let encoding = if resident.kind == Kind::Gray { GRAY_FLOAT } else { RGBA_WORDS };
                    return Some((encoding, resident.buffer.clone()));
                }
                image.host()?
            }
            MaterialInput::Host(host) => host,
        };
        let encoding = if host.is_gray() { GRAY_FLOAT } else { RGBA_FLOAT };
        let live = previous.or_else(|| self.uploads.iter().rev().find(|(backing, _)| backing.matches(host)).map(|(_, buffer)| buffer.clone()));
        if let Some(live) = live {
            *reused += live.size();
            return Some((encoding, live));
        }

        let limit = device.limits().max_buffer_size.min(u64::from(device.limits().max_storage_buffer_binding_size));
        let bytes = super::plane_bytes(host) as u64;
        if bytes > limit || !host.integer_sampling() || !host.is_portable_unorm() {
            return None;
        }
        let buffer = super::upload_plane(device, "Material input", host)?;
        *uploaded += bytes;
        // Reuse recent host boundaries without growing the device working set with the document.
        const CACHE_BYTES: u64 = 4 * super::MAX_PLANE_BYTES as u64;
        if bytes <= CACHE_BYTES {
            while self.uploads.iter().map(|(_, buffer)| buffer.size()).sum::<u64>() + bytes > CACHE_BYTES {
                self.uploads.remove(0);
            }
            self.uploads.push((host.backing(), buffer.clone()));
        }
        Some((encoding, buffer))
    }
}

fn buffer(device: &wgpu::Device, label: &'static str, size: u64, usage: Usage) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size, usage, mapped_at_creation: false })
}

impl BlurDevice {
    pub(super) fn material(&mut self, pass: &MaterialPass, inputs: &[Option<MaterialInput<'_>>], size: [u32; 2], kind: Kind, maximum: u32, cancelled: &dyn Fn() -> bool) -> Option<(Arc<dyn MaterialPlane>, BlurExecution)> {
        let start = Instant::now();
        let device = &self.opened.device;
        let limits = device.limits();
        let bytes = u64::from(size[0]) * u64::from(size[1]) * if kind == Kind::Gray { 4 } else { 8 };
        if limits.max_storage_buffers_per_shader_stage < 5 || bytes > limits.max_buffer_size.min(u64::from(limits.max_storage_buffer_binding_size))
            || size.into_iter().any(|side| side.div_ceil(WORKGROUP_SIDE) > limits.max_compute_workgroups_per_dimension) || cancelled()
        {
            return None;
        }
        let input = |index: usize| inputs.get(index).copied().flatten();
        let previous = |input| match input { MaterialInput::Host(image) => self.resident(image).cloned(), _ => None };
        let previous = [input(0).and_then(previous), input(1).and_then(previous), input(2).and_then(previous)];
        let material = self.material_device.get_or_insert_with(|| MaterialDevice::new(device));
        material.uploads.retain(|(backing, _)| backing.is_live());
        let mut uploaded = 0;
        let mut reused = 0;
        let mut load = |i: usize, input| material.input(device, input, previous[i].clone(), &mut uploaded, &mut reused);
        let (a_mode, a) = load(0, input(0)?)?;
        let (operation, parameters, (b_mode, b), (mask_mode, mask)) = match pass {
            MaterialPass::Blend { mode, opacity, alpha, color_blending } => {
                let bg = load(1, input(1)?)?;
                let mask = if let Some(input) = input(2) { load(2, input)? } else { (0, material.empty.clone()) };
                ([0, *mode as u32, u32::from(*alpha), *color_blending as u32], [opacity.to_bits(), 0, 0, 0], bg, mask)
            }
            MaterialPass::Gradient { table, .. } => {
                let b = super::upload_plane(device, "Material gradient table", table)?;
                uploaded += b.size();
                ([1, 0, 0, 0], [table.width(), 0, 0, 0], (RGBA_FLOAT, b), (0, material.empty.clone()))
            }
            MaterialPass::Normal { intensity, directx, tile, height_alpha } => (
                [2, u32::from(*directx), u32::from(*tile), u32::from(*height_alpha)], [intensity.to_bits(), 0, 0, 0],
                (0, material.empty.clone()), (0, material.empty.clone()),
            ),
        };
        let settings = [[size[0], size[1], maximum, kind.channels() as u32], [a_mode, b_mode, mask_mode, 0], operation, parameters];
        let uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("Material filter settings"), contents: bytemuck::cast_slice(&settings), usage: Usage::UNIFORM });
        let output = buffer(device, "Material intermediate", bytes, Usage::STORAGE | Usage::COPY_SRC);
        let bound = [&uniform, &a, &b, &mask, &output, &self.normalized];
        let binding = device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("Material filter inputs"), layout: &material.pipeline.get_bind_group_layout(0), entries: &std::array::from_fn::<_, 6, _>(|slot| wgpu::BindGroupEntry { binding: slot as u32, resource: bound[slot].as_entire_binding() }) });
        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let mut compute = encoder.begin_compute_pass(&Default::default());
            compute.set_pipeline(&material.pipeline);
            compute.set_bind_group(0, &binding, &[]);
            compute.dispatch_workgroups(size[0].div_ceil(WORKGROUP_SIDE), size[1].div_ceil(WORKGROUP_SIDE), 1);
        }
        if cancelled() || self.opened.health.fault().is_some() {
            return None;
        }
        self.opened.queue.submit([encoder.finish()]);
        let plane = BufferPlane { device: device.clone(), queue: self.opened.queue.clone(), health: self.opened.health.clone(), buffer: output, size, kind };
        let execution = BlurExecution { adapter: self.name.clone(), dispatches: 1, input_upload_bytes: uploaded, reused_input_bytes: reused, readback_bytes: 0, window_uploads: 0, setup_ms: 0.0, encode_ms: start.elapsed().as_secs_f64()*1000.0, submit_to_host_ms: 0.0, device_pass_ms: None };
        Some((Arc::new(plane), execution))
    }
}
