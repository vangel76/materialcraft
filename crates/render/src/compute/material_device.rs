use super::blur_device::{BlurDevice, WORKGROUP_SIDE};
use craft_gpu_device::{DeviceHealth, WaitOutcome};
use craft_texture::{Image, ImageBacking, Kind, Limits};
use materialcraft_nodes::{
    atomic::{BlurExecution, MaterialInput, MaterialPass, MaterialPlane},
    function::GpuFunctionBinding,
};
use std::{
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};
use wgpu::{BufferUsages as Usage, util::DeviceExt};

const GRAY_FLOAT: u32 = 1;
const RGBA_FLOAT: u32 = 2;
const RGBA_WORDS: u32 = 3;

pub(super) struct MaterialDevice {
    pipeline: wgpu::ComputePipeline,
    empty: wgpu::Buffer,
    uploads: Vec<(ImageBacking, wgpu::Buffer)>,
    reciprocal: Option<wgpu::Buffer>,
}

pub(super) struct BufferPlane {
    pub(super) device: wgpu::Device,
    pub(super) queue: wgpu::Queue,
    pub(super) health: DeviceHealth,
    pub(super) normalized: wgpu::Buffer,
    pub(super) buffer: wgpu::Buffer,
    size: [u32; 2],
    kind: Kind,
    thumbnail: Arc<OnceLock<wgpu::ComputePipeline>>,
    histogram: Arc<OnceLock<wgpu::ComputePipeline>>,
}

/// The storage plane for a viewport using the very same wgpu device.
pub(crate) fn resident_plane<'a>(image: &'a materialcraft_nodes::atomic::MaterialImage, device: &wgpu::Device) -> Option<&'a wgpu::Buffer> {
    let plane = image.plane.as_any().downcast_ref::<BufferPlane>()?;
    (&plane.device == device && plane.health.fault().is_none()).then_some(&plane.buffer)
}

/// A gray plane holding exactly `values` on `device`, for tests that need stored floats no pass would write (NaN)
#[cfg(test)]
pub(crate) fn gray_plane(device: &wgpu::Device, queue: &wgpu::Queue, health: DeviceHealth, size: [u32; 2], values: &[f32]) -> Arc<dyn MaterialPlane> {
    let stored = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("Test gray plane"),
        contents: bytemuck::cast_slice(values),
        usage: Usage::STORAGE | Usage::COPY_SRC,
    });
    Arc::new(BufferPlane {
        buffer: stored,
        normalized: buffer(device, "Test normalized", 4, Usage::STORAGE),
        size,
        kind: Kind::Gray,
        device: device.clone(),
        queue: queue.clone(),
        health,
        thumbnail: Arc::default(),
        histogram: Arc::default(),
    })
}

struct ValueBuffer(BufferPlane);

impl MaterialPlane for ValueBuffer {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn bytes(&self) -> u64 {
        self.0.bytes()
    }

    fn download(&self) -> Option<Image> {
        None
    }

    fn read_value(&self) -> Option<[f32; 4]> {
        self.0.read(self.0.device.create_command_encoder(&Default::default()), &self.0.buffer, |mapped| {
            bytemuck::try_from_bytes::<[f32; 4]>(mapped).ok().copied()
        })
    }
}

/// Buffer storage and encoding must match the generated function's binding.
pub(super) fn function_plane<'a>(plane: &'a dyn MaterialPlane, binding: &GpuFunctionBinding) -> Option<&'a BufferPlane> {
    match binding {
        GpuFunctionBinding::Image(_) => plane.as_any().downcast_ref::<BufferPlane>(),
        GpuFunctionBinding::Value(_) => plane.as_any().downcast_ref::<ValueBuffer>().map(|value| &value.0),
    }
}

impl MaterialPlane for BufferPlane {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn bytes(&self) -> u64 {
        self.buffer.size()
    }

    fn download(&self) -> Option<Image> {
        let encoder = self.device.create_command_encoder(&Default::default());
        let [w, h] = self.size;
        self.read(encoder, &self.buffer, |mapped| {
            let image = match self.kind {
                Kind::Gray => Image::from_data(w, h, self.kind, bytemuck::try_cast_slice::<_, f32>(mapped).ok()?.to_vec(), &Limits::default()),
                Kind::Color => Image::from_unorm16(w, h, self.kind, bytemuck::try_cast_slice::<_, u16>(mapped).ok()?.to_vec(), &Limits::default()),
            };
            image.ok().map(|image| image.with_integer_sampling(true))
        })
    }

    fn read_texels(&self, texels: &[[u32; 2]], pixels: &mut [[f32; 4]], cancel: Option<&AtomicBool>) -> Option<u64> {
        if self.health.fault().is_some()
            || texels.is_empty()
            || texels.len() != pixels.len()
            || texels.iter().any(|&[x, y]| x >= self.size[0] || y >= self.size[1])
        {
            return None;
        }
        let stride = if self.kind == Kind::Gray { 4 } else { 8 };
        let bytes = texels.len() as u64 * stride;
        let mut encoder = self.device.create_command_encoder(&Default::default());
        let readback = buffer(&self.device, "Material texel readback", bytes, Usage::COPY_DST | Usage::MAP_READ);
        for (index, &[x, y]) in texels.iter().enumerate() {
            let offset = (u64::from(y) * u64::from(self.size[0]) + u64::from(x)) * stride;
            encoder.copy_buffer_to_buffer(&self.buffer, offset, &readback, index as u64 * stride, stride);
        }
        self.map_readback(encoder, &readback, cancel, |mapped| {
            match self.kind {
                Kind::Gray => {
                    let samples = bytemuck::try_cast_slice::<_, f32>(mapped).ok()?;
                    for (pixel, &gray) in pixels.iter_mut().zip(samples) {
                        *pixel = [gray, gray, gray, 1.0];
                    }
                }
                Kind::Color => {
                    let samples = bytemuck::try_cast_slice::<_, [u16; 4]>(mapped).ok()?;
                    for (pixel, &codes) in pixels.iter_mut().zip(samples) {
                        *pixel = codes.map(|code| f32::from(code) / f32::from(u16::MAX));
                    }
                }
            }
            Some(bytes)
        })
    }

    fn histogram(&self) -> Option<Vec<[u32; 256]>> {
        if self.health.fault().is_some() {
            return None;
        }
        let device = &self.device;
        let pipeline = self.histogram.get_or_init(|| {
            let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("Levels histogram"),
                source: wgpu::ShaderSource::Wgsl(include_str!("material_histogram.wgsl").into()),
            });
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("Levels histogram"),
                layout: None,
                module: &module,
                entry_point: Some("histogram"),
                compilation_options: Default::default(),
                cache: None,
            })
        });
        let size = self.size.map(|side| side.min(256));
        let channels = if self.kind == Kind::Gray { 1_u32 } else { 3 };
        let settings = [[self.size[0], self.size[1], size[0], size[1]], [channels, 0, 0, 0]];
        let params = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Levels histogram settings"),
            contents: bytemuck::bytes_of(&settings),
            usage: Usage::UNIFORM,
        });
        let output = buffer(device, "Levels histogram bins", u64::from(channels) * 1024, Usage::STORAGE | Usage::COPY_SRC);
        let buffers = [&params, &self.buffer, &output];
        let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Levels histogram buffers"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &std::array::from_fn::<_, 3, _>(|index| wgpu::BindGroupEntry { binding: index as u32, resource: buffers[index].as_entire_binding() }),
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let mut compute = encoder.begin_compute_pass(&Default::default());
            compute.set_pipeline(pipeline);
            compute.set_bind_group(0, &bindings, &[]);
            compute.dispatch_workgroups(size[0].div_ceil(WORKGROUP_SIDE), size[1].div_ceil(WORKGROUP_SIDE), 1);
        }
        self.read(encoder, &output, |bytes| Some(bytemuck::try_cast_slice::<_, [u32; 256]>(bytes).ok()?.to_vec()))
    }

    fn thumbnail(&self, side: u32) -> Option<Vec<u8>> {
        let dimension = side.div_ceil(WORKGROUP_SIDE);
        let bytes = u64::from(side) * u64::from(side) * 4;
        let device = &self.device;
        let limits = device.limits();
        if side == 0
            || bytes > limits.max_buffer_size.min(limits.max_storage_buffer_binding_size)
            || dimension > limits.max_compute_workgroups_per_dimension
            || self.health.fault().is_some()
        {
            return None;
        }
        let pipeline = self.thumbnail.get_or_init(|| {
            let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("Material thumbnail"),
                source: wgpu::ShaderSource::Wgsl(include_str!("material_thumbnail.wgsl").into()),
            });
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("Material thumbnail"),
                layout: None,
                module: &module,
                entry_point: Some("thumbnail"),
                compilation_options: Default::default(),
                cache: None,
            })
        });
        let settings = [self.size[0], self.size[1], side, u32::from(self.kind == Kind::Color)];
        let params = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Material thumbnail settings"),
            contents: bytemuck::cast_slice(&settings),
            usage: Usage::UNIFORM,
        });
        let output = buffer(device, "Material thumbnail pixels", bytes, Usage::STORAGE | Usage::COPY_SRC);
        let buffers = [&params, &self.buffer, &output];
        let binding = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Material thumbnail inputs"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &std::array::from_fn::<_, 3, _>(|slot| wgpu::BindGroupEntry { binding: slot as u32, resource: buffers[slot].as_entire_binding() }),
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let mut compute = encoder.begin_compute_pass(&Default::default());
            compute.set_pipeline(pipeline);
            compute.set_bind_group(0, &binding, &[]);
            compute.dispatch_workgroups(dimension, dimension, 1);
        }
        self.read(encoder, &output, |bytes| Some(bytes.to_vec()))
    }
}

impl BufferPlane {
    pub(super) fn function_output(&self, buffer: wgpu::Buffer, size: [u32; 2], kind: Option<Kind>) -> Arc<dyn MaterialPlane> {
        let plane = BufferPlane {
            buffer,
            normalized: self.normalized.clone(),
            size,
            kind: kind.unwrap_or(Kind::Color),
            device: self.device.clone(),
            queue: self.queue.clone(),
            health: self.health.clone(),
            thumbnail: Arc::clone(&self.thumbnail),
            histogram: Arc::clone(&self.histogram),
        };
        match kind {
            Some(_) => Arc::new(plane),
            None => Arc::new(ValueBuffer(plane)),
        }
    }

    fn read<T>(&self, mut encoder: wgpu::CommandEncoder, source: &wgpu::Buffer, decode: impl FnOnce(&[u8]) -> Option<T>) -> Option<T> {
        if self.health.fault().is_some() {
            return None;
        }
        let readback = buffer(&self.device, "Material readback", source.size(), Usage::COPY_DST | Usage::MAP_READ);
        encoder.copy_buffer_to_buffer(source, 0, &readback, 0, source.size());
        self.map_readback(encoder, &readback, None, decode)
    }

    fn map_readback<T>(
        &self,
        encoder: wgpu::CommandEncoder,
        readback: &wgpu::Buffer,
        cancel: Option<&AtomicBool>,
        decode: impl FnOnce(&[u8]) -> Option<T>,
    ) -> Option<T> {
        let cancelled = || cancel.is_some_and(|flag| flag.load(Ordering::Relaxed));
        if cancelled() || self.health.fault().is_some() {
            return None;
        }
        let submission = self.queue.submit([encoder.finish()]);
        let (tx, rx) = mpsc::channel();
        let slice = readback.slice(..);
        slice.map_async(wgpu::MapMode::Read, move |result| {
            let _ = tx.send(result);
        });
        if self.health.wait_timeout_cancelable(&self.device, submission, Duration::from_secs(10), &cancelled) != WaitOutcome::Finished
            || self.health.fault().is_some()
        {
            return None;
        }
        rx.try_recv().ok()?.ok()?;
        let mapped = slice.get_mapped_range().ok()?;
        let result = decode(&mapped);
        drop(mapped);
        readback.unmap();
        result
    }
}

impl MaterialDevice {
    fn new(device: &wgpu::Device) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Material blend, gradient and normal"),
            source: wgpu::ShaderSource::Wgsl(
                concat!(
                    include_str!("material.wgsl"),
                    include_str!("material_adjust.wgsl"),
                    include_str!("normalized_address.wgsl"),
                    include_str!("normalized.wgsl")
                )
                .into(),
            ),
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("Material blend, gradient and normal"),
            layout: None,
            module: &module,
            entry_point: Some("material"),
            compilation_options: Default::default(),
            cache: None,
        });
        Self { pipeline, empty: buffer(device, "Unused material input", 16, Usage::STORAGE), uploads: Vec::new(), reciprocal: None }
    }

    fn input(
        &mut self,
        device: &wgpu::Device,
        input: MaterialInput<'_>,
        previous: Option<wgpu::Buffer>,
        uploaded: &mut u64,
        reused: &mut u64,
    ) -> Option<(u32, wgpu::Buffer)> {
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

        let limit = device.limits().max_buffer_size.min(device.limits().max_storage_buffer_binding_size);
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
    pub(super) fn device_plane(&self, buffer: wgpu::Buffer, size: [u32; 2], kind: Kind) -> Arc<dyn MaterialPlane> {
        Arc::new(BufferPlane {
            buffer,
            normalized: self.normalized.clone(),
            size,
            kind,
            device: self.opened.device.clone(),
            queue: self.opened.queue.clone(),
            health: self.opened.health.clone(),
            thumbnail: Arc::clone(&self.material_thumbnail),
            histogram: Arc::clone(&self.material_histogram),
        })
    }

    pub(super) fn material(
        &mut self,
        pass: &MaterialPass,
        inputs: &[Option<MaterialInput<'_>>],
        size: [u32; 2],
        kind: Kind,
        maximum: u32,
        cancelled: &dyn Fn() -> bool,
    ) -> Option<(Arc<dyn MaterialPlane>, BlurExecution)> {
        let start = Instant::now();
        let blur = match pass {
            MaterialPass::Blur { passes } => Some((passes.as_slice(), None)),
            MaterialPass::ShearedBlur { axis, uv_slope } => Some((std::slice::from_ref(axis), Some(*uv_slope))),
            _ => None,
        };
        if let Some((passes, uv_slope)) = blur {
            let input = inputs.first().copied().flatten()?;
            let (buffer, uploaded, reused) = match input {
                MaterialInput::Device(input) => {
                    let plane = input.plane.as_any().downcast_ref::<BufferPlane>()?;
                    if plane.device != self.opened.device || input.kind != Kind::Gray {
                        return None;
                    }
                    (plane.buffer.clone(), 0, plane.buffer.size())
                }
                MaterialInput::Host(image) if uv_slope.is_some() && image.is_gray() && image.integer_sampling() && image.is_portable_unorm() => {
                    if let Some(resident) = self.resident(image) {
                        (resident.clone(), 0, resident.size())
                    } else {
                        let (bytes, _) = self.blur_sizes(size, kind, passes)?;
                        (super::upload_plane(&self.opened.device, "Directional blur input", image)?, bytes, 0)
                    }
                }
                MaterialInput::Host(_) => return None,
            };
            let job = if let Some(slope) = uv_slope {
                self.submit_sheared(size, &buffer, *passes.first()?, slope, maximum, cancelled)?
            } else {
                self.submit_resident(size, &buffer, passes, maximum, cancelled)?
            };
            let stats = BlurExecution {
                adapter: self.name.clone(),
                dispatches: job.dispatches,
                input_upload_bytes: uploaded,
                reused_input_bytes: reused,
                device_copy_bytes: job.device_copy_bytes,
                readback_bytes: 0,
                window_uploads: job.window_uploads,
                setup_ms: 0.0,
                encode_ms: (job.submitted - start).as_secs_f64() * 1000.0,
                submit_to_host_ms: 0.0,
                device_pass_ms: None,
            };
            return Some((self.device_plane(job.output, size, kind), stats));
        }
        let device = &self.opened.device;
        let limits = device.limits();
        let bytes = u64::from(size[0]) * u64::from(size[1]) * if kind == Kind::Gray { 4 } else { 8 };
        if limits.max_storage_buffers_per_shader_stage < 5
            || bytes > limits.max_buffer_size.min(limits.max_storage_buffer_binding_size)
            || size.into_iter().any(|side| side.div_ceil(WORKGROUP_SIDE) > limits.max_compute_workgroups_per_dimension)
            || cancelled()
        {
            return None;
        }
        let input = |index: usize| inputs.get(index).copied().flatten();
        if let MaterialPass::Levels { curve } = pass {
            if curve.table_bytes() > limits.max_buffer_size.min(limits.max_storage_buffer_binding_size) {
                return None;
            }
            if let Some(MaterialInput::Host(image)) = input(0) {
                if !image.integer_sampling() || !image.is_portable_unorm() {
                    return None;
                }
                // Integer sampling also tags intermediate images with fractional values
                let mut canonical = true;
                image.visit_float_samples(|samples| {
                    canonical &= samples.iter().all(|&value| ((value * 65535.0).round() / 65535.0).to_bits() == value.to_bits());
                });
                if !canonical {
                    return None;
                }
            }
        }
        let previous = |input| match input {
            MaterialInput::Host(image) => self.resident(image).cloned(),
            _ => None,
        };
        let previous = [input(0).and_then(previous), input(1).and_then(previous), input(2).and_then(previous)];
        let material = self.material_device.get_or_insert_with(|| MaterialDevice::new(device));
        material.uploads.retain(|(backing, _)| backing.is_live());
        let mut uploaded = 0;
        let mut reused = 0;
        let empty = material.empty.clone();
        let mut load = |i: usize, input| material.input(device, input, previous[i].clone(), &mut uploaded, &mut reused);
        let (a_mode, a) = if let Some(source) = input(0) { load(0, source)? } else { (0, empty.clone()) };
        let (operation, parameters, (b_mode, b), (mask_mode, mask)) = match pass {
            MaterialPass::Blur { .. } | MaterialPass::ShearedBlur { .. } => return None,
            MaterialPass::Blend { mode, opacity, alpha, color_blending } => {
                let bg = load(1, input(1)?)?;
                let mask = if let Some(input) = input(2) { load(2, input)? } else { (0, empty.clone()) };
                ([0, *mode as u32, u32::from(*alpha), *color_blending as u32], [opacity.to_bits(), 0, 0, 0], bg, mask)
            }
            MaterialPass::Gradient { table, .. } => {
                let b = super::upload_plane(device, "Material gradient table", table)?;
                uploaded += b.size();
                ([1, 0, 0, 0], [table.width(), 0, 0, 0], (RGBA_FLOAT, b), (0, empty.clone()))
            }
            MaterialPass::Levels { curve } => {
                let table = curve.table();
                let b = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("Material levels table"),
                    contents: bytemuck::cast_slice(&table),
                    usage: Usage::STORAGE,
                });
                uploaded += b.size();
                ([3, 0, 0, 0], [0; 4], (GRAY_FLOAT, b), (0, empty.clone()))
            }
            MaterialPass::Grayscale { weights, flatten, matte } => {
                ([5, u32::from(*flatten), matte.to_bits(), 0], weights.map(f32::to_bits), (0, empty.clone()), (0, empty.clone()))
            }
            MaterialPass::Shuffle { selectors } => {
                let second = if let Some(input) = input(1) { load(1, input)? } else { (0, empty.clone()) };
                ([6, 0, 0, 0], *selectors, second, (0, empty.clone()))
            }
            MaterialPass::Sharpen { weights: [horizontal, vertical, center], tile } => (
                [7, u32::from(tile[0]), u32::from(tile[1]), 0],
                [horizontal.to_bits(), vertical.to_bits(), center.to_bits(), 0],
                (0, empty.clone()),
                (0, empty.clone()),
            ),
            MaterialPass::Hsl { shifts: [hue, saturation, lightness] } => {
                let reciprocal = material
                    .reciprocal
                    .get_or_insert_with(|| {
                        let coefficients = materialcraft_nodes::function::gpu_reciprocal_coefficients();
                        device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                            label: Some("HSL reciprocal coefficients"),
                            contents: bytemuck::bytes_of(&coefficients),
                            usage: Usage::STORAGE,
                        })
                    })
                    .clone();
                ([8, 0, 0, 0], [hue.to_bits(), saturation.to_bits(), lightness.to_bits(), 0], (0, reciprocal), (0, empty.clone()))
            }
            MaterialPass::Warp { scale, tile, directional, nearest } => {
                let gradient = load(1, input(1)?)?;
                let repeat = u32::from(tile[0]) | (u32::from(tile[1]) << 1);
                ([9, repeat, u32::from(*directional), u32::from(*nearest)], [scale[0].to_bits(), scale[1].to_bits(), 0, 0], gradient, (0, empty.clone()))
            }
            MaterialPass::Uniform { color } => ([4, 0, 0, 0], color.map(f32::to_bits), (0, empty.clone()), (0, empty.clone())),
            MaterialPass::Normal { intensity, directx, tile, height_alpha } => {
                ([2, u32::from(*directx), u32::from(*tile), u32::from(*height_alpha)], [intensity.to_bits(), 0, 0, 0], (0, empty.clone()), (0, empty.clone()))
            }
        };
        let settings = [[size[0], size[1], maximum, kind.channels() as u32], [a_mode, b_mode, mask_mode, 0], operation, parameters];
        let uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Material filter settings"),
            contents: bytemuck::cast_slice(&settings),
            usage: Usage::UNIFORM,
        });
        let output = buffer(device, "Material intermediate", bytes, Usage::STORAGE | Usage::COPY_SRC);
        let bound = [&uniform, &a, &b, &mask, &output, &self.normalized];
        let binding = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Material filter inputs"),
            layout: &material.pipeline.get_bind_group_layout(0),
            entries: &std::array::from_fn::<_, 6, _>(|slot| wgpu::BindGroupEntry { binding: slot as u32, resource: bound[slot].as_entire_binding() }),
        });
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
        let execution = BlurExecution {
            adapter: self.name.clone(),
            dispatches: 1,
            input_upload_bytes: uploaded,
            reused_input_bytes: reused,
            device_copy_bytes: 0,
            readback_bytes: 0,
            window_uploads: 0,
            setup_ms: 0.0,
            encode_ms: start.elapsed().as_secs_f64() * 1000.0,
            submit_to_host_ms: 0.0,
            device_pass_ms: None,
        };
        Some((self.device_plane(output, size, kind), execution))
    }
}
