use super::{blur_submission::BlurSubmission, blur_windows::BlurWindows};
use craft_gpu_device::{DeviceHealth, Opened, Preference, Request};
use craft_texture::{Image, ImageBacking, Kind};
use materialcraft_nodes::atomic::{BlurAxis, BlurExecution};
use std::time::Instant;

pub(super) const WORKGROUP_SIDE: u32 = 8;

// Level zero of a blur pass, read in place from the source plane or from a copy in the pyramid
const BOUND_BASE: &str =
    "@group(0) @binding(5) var<storage, read> base_plane: array<f32>;\nfn base_value(element: u32) -> f32 { return base_plane[element]; }\n";
const COPIED_BASE: &str = "fn base_value(element: u32) -> f32 { return pyramid[element]; }\n";

pub(super) fn filter_instance() -> Option<wgpu::Instance> {
    // An explicit Windows backend selection must reach the cook worker as well as presentation.
    // Keep the suite's ordinary shared instance and adapter ranking for automatic selection.
    #[cfg(windows)]
    if let Some(selected) = wgpu::Backends::from_env() {
        static VULKAN: std::sync::OnceLock<wgpu::Instance> = std::sync::OnceLock::new();
        static DX12: std::sync::OnceLock<wgpu::Instance> = std::sync::OnceLock::new();
        let supported = (wgpu::Backends::VULKAN | wgpu::Backends::DX12) & wgpu::Instance::enabled_backend_features();
        let admitted = selected & supported;
        if admitted.is_empty() {
            return None;
        }
        if admitted == supported {
            return craft_gpu_device::native_instance().ok();
        }
        let instance = if admitted == wgpu::Backends::DX12 { &DX12 } else { &VULKAN };
        return Some(
            instance
                .get_or_init(|| {
                    let mut descriptor = craft_gpu_device::native_descriptor();
                    descriptor.backends = admitted;
                    wgpu::Instance::new(descriptor)
                })
                .clone(),
        );
    }
    craft_gpu_device::native_instance().ok()
}

#[derive(Clone)]
pub(super) struct FilterGpu {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub health: DeviceHealth,
    pub info: wgpu::AdapterInfo,
}

pub(super) struct BlurDevice {
    pub opened: FilterGpu,
    windows: BlurWindows,
    layout: wgpu::BindGroupLayout,
    pub(super) name: String,
    pipeline: wgpu::ComputePipeline,
    /// The pipeline reads level zero from a separate read-only binding instead of a pyramid copy.
    bound_base: bool,
    pub(super) normalized: wgpu::Buffer,
    shear_pipeline: Option<wgpu::ComputePipeline>,
    pub(super) warp_pipeline: Option<wgpu::ComputePipeline>,
    pub(super) switch_pipeline: Option<wgpu::ComputePipeline>,
    pub(super) fx_map_pipeline: Option<wgpu::ComputePipeline>,
    pub(super) pixel_pipeline: Option<(String, wgpu::ComputePipeline)>,
    pub(super) material_device: Option<super::material_device::MaterialDevice>,
    pub(super) material_thumbnail: std::sync::Arc<std::sync::OnceLock<wgpu::ComputePipeline>>,
    pub(super) material_histogram: std::sync::Arc<std::sync::OnceLock<wgpu::ComputePipeline>>,
    last: Option<(ImageBacking, wgpu::Buffer)>,
    warp_inputs: Vec<(ImageBacking, wgpu::Buffer)>,
}

impl BlurDevice {
    pub fn open(force: bool) -> Option<Self> {
        let instance = filter_instance()?;
        let timestamps = std::env::var_os("MATERIALCRAFT_COMPUTE_TIMESTAMPS").is_some_and(|value| value == "1");
        let optional_features = if timestamps { wgpu::Features::TIMESTAMP_QUERY } else { wgpu::Features::empty() };
        let opened =
            craft_gpu_device::open(&instance, None, &Preference::Auto, &Request { label: Some("MaterialCraft blur"), optional_features, ..Default::default() })
                .ok()?;
        Self::from_opened(opened, force)
    }

    pub(super) fn from_opened(opened: Opened, force: bool) -> Option<Self> {
        Self::from_gpu(FilterGpu { info: opened.adapter.get_info(), device: opened.device, queue: opened.queue, health: opened.health }, force)
    }

    pub(super) fn from_gpu(opened: FilterGpu, force: bool) -> Option<Self> {
        let backend = opened.info.backend;
        if !(backend == wgpu::Backend::Vulkan
            || cfg!(windows) && backend == wgpu::Backend::Dx12
            || cfg!(target_os = "macos") && backend == wgpu::Backend::Metal)
            || (!force && opened.info.device_type == wgpu::DeviceType::Cpu)
        {
            return None;
        }

        let device = &opened.device;
        let limits = device.limits();
        if limits.max_storage_buffers_per_shader_stage < 4
            || limits.max_compute_invocations_per_workgroup < WORKGROUP_SIDE.pow(2)
            || limits.max_compute_workgroup_size_x.min(limits.max_compute_workgroup_size_y) < WORKGROUP_SIDE
            || limits.max_storage_buffer_binding_size < (1 << 16) * size_of::<f32>() as u64
        {
            return None;
        }

        // Every storage binding of the entry point counts against the stage limit
        // A device with four storage slots compiles the variant that copies level zero into the pyramid
        let bound_base = limits.max_storage_buffers_per_shader_stage >= 5;
        let base = if bound_base { BOUND_BASE } else { COPIED_BASE };
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("MaterialCraft blur"),
            source: wgpu::ShaderSource::Wgsl(
                [include_str!("blur.wgsl"), base, include_str!("normalized_address.wgsl"), include_str!("normalized.wgsl")].concat().into(),
            ),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Blur passes"),
            entries: &(0..if bound_base { 6 } else { 5 })
                .map(|i| wgpu::BindGroupLayoutEntry {
                    binding: i,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: if i == 0 { wgpu::BufferBindingType::Uniform } else { wgpu::BufferBindingType::Storage { read_only: i >= 3 } },
                        has_dynamic_offset: i == 0,
                        min_binding_size: None,
                    },
                    count: None,
                })
                .collect::<Vec<_>>(),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Blur passes"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("MaterialCraft blur"),
            layout: Some(&pipeline_layout),
            module: &module,
            entry_point: Some("blur"),
            compilation_options: Default::default(),
            cache: None,
        });
        if opened.health.fault().is_some() {
            return None;
        }

        // The float returned by division on the CPU is part of the stored-channel contract
        let levels: Vec<f32> = (0..=u16::MAX).map(|level| f32::from(level) / f32::from(u16::MAX)).collect();
        let normalized = super::initialized_buffer(device, "Normalized channel values", wgpu::BufferUsages::STORAGE, bytemuck::cast_slice(&levels))?;
        let name = format!("{:?} / {}", opened.info.backend, opened.info.name);
        Some(Self {
            opened,
            name,
            pipeline,
            bound_base,
            layout,
            windows: BlurWindows::default(),
            normalized,
            shear_pipeline: None,
            warp_pipeline: None,
            switch_pipeline: None,
            fx_map_pipeline: None,
            pixel_pipeline: None,
            material_device: None,
            material_thumbnail: Default::default(),
            material_histogram: Default::default(),
            last: None,
            warp_inputs: Vec::new(),
        })
    }

    pub fn filter(&mut self, image: &Image, passes: &[BlurAxis], maximum: u32, cancelled: impl Fn() -> bool) -> Option<(Image, BlurExecution)> {
        let start = Instant::now();
        let job = self.submit(image, passes, maximum, &cancelled)?;
        self.finish(job, start, [image.width(), image.height()], image.kind(), cancelled)
    }

    pub(super) fn resident(&self, image: &Image) -> Option<&wgpu::Buffer> {
        self.last.iter().chain(&self.warp_inputs).find(|(owner, _)| owner.matches(image)).map(|(_, buffer)| buffer)
    }

    pub(super) fn remember_warp_inputs(&mut self, source: (&Image, wgpu::Buffer), map: (&Image, wgpu::Buffer)) {
        // The executor already bounds each input plane. Keep the last distinct pair for the next warp at any eligible size
        self.warp_inputs.clear();
        for (image, buffer) in [source, map] {
            if self.warp_inputs.iter().all(|(owner, _)| !owner.matches(image)) {
                self.warp_inputs.push((image.backing(), buffer));
            }
        }
    }

    pub(super) fn release_expired_inputs(&mut self) {
        self.warp_inputs.retain(|(owner, _)| owner.is_live());
        if self.last.as_ref().is_some_and(|(owner, _)| !owner.is_live()) {
            self.last = None;
        }
    }

    pub(super) fn finish(
        &mut self,
        job: BlurSubmission,
        start: Instant,
        [width, height]: [u32; 2],
        kind: Kind,
        cancelled: impl Fn() -> bool,
    ) -> Option<(Image, BlurExecution)> {
        let mut stats = BlurExecution {
            adapter: self.name.clone(),
            dispatches: job.dispatches,
            input_upload_bytes: job.input_upload_bytes,
            reused_input_bytes: job.reused_input_bytes,
            device_copy_bytes: job.device_copy_bytes,
            readback_bytes: job.plane_bytes,
            window_uploads: job.window_uploads,
            setup_ms: 0.0,
            encode_ms: (job.submitted - start).as_secs_f64() * 1000.0,
            submit_to_host_ms: 0.0,
            device_pass_ms: None,
        };
        let submitted = job.submitted;
        let (stored, buffer, device_pass_ms) = job.finish(&self.opened, width, height, kind, cancelled)?;
        self.last = Some((stored.backing(), buffer));
        stats.device_pass_ms = device_pass_ms;
        stats.submit_to_host_ms = submitted.elapsed().as_secs_f64() * 1000.0;
        Some((stored, stats))
    }

    pub(super) fn submit(&mut self, image: &Image, passes: &[BlurAxis], maximum: u32, cancelled: impl Fn() -> bool) -> Option<BlurSubmission> {
        self.release_expired_inputs();
        let resident = self.resident(image).cloned();
        // Caller-supplied planes can carry the integer sampler flag with non-normalized data.
        if resident.is_none() && !image.data().iter().all(|value| (0.0..=1.0).contains(value)) {
            return None;
        }
        let source = if let Some(buffer) = &resident { BlurSource::Device(buffer) } else { BlurSource::Host(image) };
        self.submit_source([image.width(), image.height()], image.kind(), source, passes, maximum, &cancelled)
    }

    pub(super) fn submit_resident(
        &mut self,
        size: [u32; 2],
        source: &wgpu::Buffer,
        passes: &[BlurAxis],
        maximum: u32,
        cancelled: &dyn Fn() -> bool,
    ) -> Option<BlurSubmission> {
        self.submit_source(size, Kind::Gray, BlurSource::Resident(source), passes, maximum, cancelled)
    }

    pub(super) fn submit_sheared(
        &mut self,
        size: [u32; 2],
        source: &wgpu::Buffer,
        axis: BlurAxis,
        uv_slope: f32,
        maximum: u32,
        cancelled: &dyn Fn() -> bool,
    ) -> Option<BlurSubmission> {
        self.submit_source(size, Kind::Gray, BlurSource::Sheared { buffer: source, uv_slope }, &[axis], maximum, cancelled)
    }

    pub(super) fn blur_sizes(&self, [width, height]: [u32; 2], kind: Kind, passes: &[BlurAxis]) -> Option<(u64, u64)> {
        let bytes = u64::from(width) * u64::from(height) * kind.channels() as u64 * size_of::<f32>() as u64;
        let deepest = passes.iter().map(|axis| reduction_levels(*axis, [width, height])).max()?;
        let pyramid_bytes = bytes * 2 - (bytes >> deepest);
        let limits = self.opened.device.limits();
        // A bound base keeps every buffer and binding at one plane, since the reduced levels are smaller than level zero
        // The copying variant binds the whole pyramid
        let largest = if self.bound_base { bytes } else { pyramid_bytes };
        (largest <= limits.max_storage_buffer_binding_size.min(limits.max_buffer_size)
            && width.max(height).div_ceil(WORKGROUP_SIDE) <= limits.max_compute_workgroups_per_dimension)
            .then_some((bytes, pyramid_bytes))
    }

    fn submit_source(
        &mut self,
        [width, height]: [u32; 2],
        kind: Kind,
        source: BlurSource<'_>,
        passes: &[BlurAxis],
        maximum: u32,
        cancelled: &dyn Fn() -> bool,
    ) -> Option<BlurSubmission> {
        if self.opened.health.fault().is_some() {
            return None;
        }

        let (bytes, pyramid_bytes) = self.blur_sizes([width, height], kind, passes)?;
        let limits = self.opened.device.limits();
        let device = &self.opened.device;
        let buffer = |label, size, usage| device.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size, usage, mapped_at_creation: false });
        use wgpu::BufferUsages as Usage;
        // A bound base leaves level zero where it is and allocates only the reduced levels
        // Bindings start at offset zero, and the scratch binding is never empty
        let bound = self.bound_base;
        let level_zero = if bound { bytes } else { 0 };
        let pyramid = buffer("Blur pyramid", (pyramid_bytes - level_zero).max(4).next_multiple_of(4), Usage::STORAGE | Usage::COPY_DST);
        let plane = |label| buffer(label, bytes, Usage::STORAGE | Usage::COPY_SRC | Usage::COPY_DST);
        let mut output = plane("Blur output");
        let timestamps_fit = bytes + 2 * wgpu::QUERY_SIZE as u64 <= limits.max_buffer_size;
        let uv_slope = match source {
            BlurSource::Sheared { uv_slope, .. } => Some(uv_slope),
            _ => None,
        };
        let download = !matches!(source, BlurSource::Resident(_) | BlurSource::Sheared { .. });
        let queries = (download && timestamps_fit && device.features().contains(wgpu::Features::TIMESTAMP_QUERY))
            .then(|| device.create_query_set(&wgpu::QuerySetDescriptor { label: Some("Blur pass timestamps"), ty: wgpu::QueryType::Timestamp, count: 2 }));
        let timestamp_bytes = if queries.is_some() { 2 * wgpu::QUERY_SIZE as u64 } else { 0 };
        let readback = download.then(|| buffer("Blur readback", bytes + timestamp_bytes, Usage::COPY_DST | Usage::MAP_READ));
        let mut encoder = device.create_command_encoder(&Default::default());
        let mut input_upload_bytes = 0;
        let mut device_copy_bytes = 0;
        let mut window_uploads = 0;
        let mut dispatches = 0;
        // A device source is only read, since other consumers may share it
        // A level zero plane this job fills itself is free for the next axis to write
        let (mut base, mut base_owned) = match source {
            BlurSource::Device(previous) | BlurSource::Resident(previous) => {
                if previous.size() < bytes {
                    return None;
                }
                if bound {
                    (previous.clone(), false)
                } else {
                    encoder.copy_buffer_to_buffer(previous, 0, &pyramid, 0, bytes);
                    device_copy_bytes += bytes;
                    (pyramid.clone(), false)
                }
            }
            BlurSource::Sheared { buffer, uv_slope } => {
                let base = if bound { plane("Directional blur sheared base") } else { pyramid.clone() };
                Self::encode_shear(
                    &mut self.shear_pipeline,
                    device,
                    &self.normalized,
                    &mut encoder,
                    [width, height],
                    passes.first()?.horizontal,
                    uv_slope,
                    maximum,
                    buffer,
                    &base,
                    true,
                )?;
                dispatches += 1;
                (base, bound)
            }
            BlurSource::Host(image) => {
                let base = if bound { plane("Blur input") } else { pyramid.clone() };
                let mut staging = self.opened.queue.write_buffer_with(&base, 0, wgpu::BufferSize::new(bytes)?)?;
                let mut offset = 0;
                image.visit_float_samples(|samples| {
                    let bytes = bytemuck::cast_slice(samples);
                    let end = offset + bytes.len();
                    staging.slice(offset..end).copy_from_slice(bytes);
                    offset = end;
                });
                drop(staging);
                input_upload_bytes = bytes;
                (base, bound)
            }
        };

        // Every pass reads its settings from one buffer at a dynamic offset
        const SETTINGS_BYTES: usize = 12 * size_of::<u32>();
        let stride = SETTINGS_BYTES.next_multiple_of(limits.min_uniform_buffer_offset_alignment as usize);
        let levels = |axis: &BlurAxis| (1..=reduction_levels(*axis, [width, height])).chain(std::iter::once(0));
        let count: usize = passes.iter().map(|axis| levels(axis).count()).sum();
        let size = stride.checked_mul(count)?;
        if size as u64 > limits.max_buffer_size.min(u64::from(u32::MAX)) {
            return None;
        }
        let base_elements = u32::try_from(level_zero / size_of::<f32>() as u64).ok()?;
        let mut settings = vec![0u8; size];
        for (slot, (axis, level)) in settings.chunks_exact_mut(stride).zip(passes.iter().flat_map(|axis| levels(axis).map(move |level| (axis, level)))) {
            let words = [
                width,
                height,
                kind.channels() as u32,
                u32::from(axis.horizontal),
                level,
                u32::from(level != 0),
                maximum,
                (0.5 / (0.5 + axis.reach)).to_bits(),
                u32::from(uv_slope.is_some()),
                base_elements,
                0,
                0,
            ];
            slot[..SETTINGS_BYTES].copy_from_slice(bytemuck::cast_slice(&words));
        }
        let uniform = super::initialized_buffer(device, "Blur settings", Usage::UNIFORM, &settings)?;
        let mut pass_index = 0u32;
        // A bound base alternates two planes, since one pass cannot read and write the same buffer
        for (index, axis) in passes.iter().enumerate() {
            if cancelled() {
                return None;
            }
            if index != 0 {
                if bound {
                    let next = if base_owned { base } else { plane("Blur output") };
                    base = std::mem::replace(&mut output, next);
                    base_owned = true;
                } else {
                    encoder.copy_buffer_to_buffer(&output, 0, &pyramid, 0, bytes);
                    device_copy_bytes += bytes;
                }
            }
            let length = if axis.horizontal { width } else { height };
            let (windows, uploaded) = self.windows.get(device, *axis, length, uv_slope)?;
            window_uploads += u32::from(uploaded);

            let settings_binding = wgpu::BufferBinding { buffer: &uniform, offset: 0, size: wgpu::BufferSize::new(SETTINGS_BYTES as u64) };
            let mut entries = vec![wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::Buffer(settings_binding) }];
            entries.extend(
                [&pyramid, &output, &windows, &self.normalized]
                    .into_iter()
                    .zip(1..)
                    .map(|(buffer, binding)| wgpu::BindGroupEntry { binding, resource: buffer.as_entire_binding() }),
            );
            if bound {
                // A shared source can be larger than this plane, so bind only the plane
                let level_zero_plane = wgpu::BufferBinding { buffer: &base, offset: 0, size: wgpu::BufferSize::new(bytes) };
                entries.push(wgpu::BindGroupEntry { binding: 5, resource: wgpu::BindingResource::Buffer(level_zero_plane) });
            }
            let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("Blur axis"), layout: &self.layout, entries: &entries });

            // Separate dispatches publish each mip before the next reads it
            for level in levels(axis) {
                let beginning = (index == 0 && level == 1).then_some(0);
                let end = (index + 1 == passes.len() && level == 0).then_some(1);
                let timestamp_writes = queries.as_ref().filter(|_| beginning.is_some() || end.is_some()).map(|query_set| wgpu::ComputePassTimestampWrites {
                    query_set,
                    beginning_of_pass_write_index: beginning,
                    end_of_pass_write_index: end,
                });
                let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("Blur"), timestamp_writes });
                pass.set_pipeline(&self.pipeline);
                pass.set_bind_group(0, &bindings, &[pass_index * stride as u32]);
                pass_index += 1;
                let (w, h) = if axis.horizontal { (width >> level, height) } else { (width, height >> level) };
                dispatches += 1;
                pass.dispatch_workgroups(w.div_ceil(WORKGROUP_SIDE), h.div_ceil(WORKGROUP_SIDE), 1);
            }
        }

        let output = if let Some(slope) = uv_slope {
            // A level zero plane this job filled itself is no longer read, so the final shear writes into it
            let final_plane = if base_owned { base } else { buffer("Directional blur output", bytes, Usage::STORAGE | Usage::COPY_SRC) };
            Self::encode_shear(
                &mut self.shear_pipeline,
                device,
                &self.normalized,
                &mut encoder,
                [width, height],
                passes.first()?.horizontal,
                slope,
                maximum,
                &output,
                &final_plane,
                false,
            )?;
            dispatches += 1;
            final_plane
        } else {
            output
        };
        if let Some(readback) = &readback {
            encoder.copy_buffer_to_buffer(&output, 0, readback, 0, bytes);
            if let Some(queries) = &queries {
                let resolved = buffer("Blur query resolve", timestamp_bytes, Usage::QUERY_RESOLVE | Usage::COPY_SRC);
                encoder.resolve_query_set(queries, 0..2, &resolved, 0);
                encoder.copy_buffer_to_buffer(&resolved, 0, readback, bytes, timestamp_bytes);
            }
        }
        if cancelled() || self.opened.health.fault().is_some() {
            return None;
        }
        let submitted = Instant::now();
        let index = self.opened.queue.submit([encoder.finish()]);
        Some(BlurSubmission {
            index,
            readback,
            output,
            plane_bytes: bytes,
            submitted,
            dispatches,
            input_upload_bytes,
            reused_input_bytes: bytes - input_upload_bytes,
            device_copy_bytes,
            window_uploads,
        })
    }
    fn encode_shear(
        pipeline: &mut Option<wgpu::ComputePipeline>,
        device: &wgpu::Device,
        normalized: &wgpu::Buffer,
        encoder: &mut wgpu::CommandEncoder,
        size: [u32; 2],
        horizontal: bool,
        uv_slope: f32,
        maximum: u32,
        source: &wgpu::Buffer,
        output: &wgpu::Buffer,
        forward: bool,
    ) -> Option<()> {
        let pipeline = pipeline.get_or_insert_with(|| {
            let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("Directional blur shear"),
                source: wgpu::ShaderSource::Wgsl(
                    concat!(include_str!("blur_shear.wgsl"), include_str!("normalized_address.wgsl"), include_str!("normalized.wgsl")).into(),
                ),
            });
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("Directional blur shear"),
                layout: None,
                module: &module,
                entry_point: Some("shear"),
                compilation_options: Default::default(),
                cache: None,
            })
        });
        let slope = if forward { uv_slope } else { -uv_slope };
        let settings = [size[0], size[1], u32::from(horizontal), u32::from(forward), slope.to_bits(), maximum, 0, 0];
        let uniform = super::initialized_buffer(device, "Directional blur shear settings", wgpu::BufferUsages::UNIFORM, bytemuck::bytes_of(&settings))?;
        let buffers = [&uniform, source, output, normalized];
        let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Directional blur shear"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &std::array::from_fn::<_, 4, _>(|index| wgpu::BindGroupEntry { binding: index as u32, resource: buffers[index].as_entire_binding() }),
        });
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some("Directional blur shear"), timestamp_writes: None });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &bindings, &[]);
        pass.dispatch_workgroups(size[0].div_ceil(WORKGROUP_SIDE), size[1].div_ceil(WORKGROUP_SIDE), 1);
        Some(())
    }
}

fn reduction_levels(axis: BlurAxis, size: [u32; 2]) -> u32 {
    let length = size[usize::from(!axis.horizontal)];
    (((axis.reach + 0.5) * 2.0).ceil() as u32).min(length).ilog2()
}

enum BlurSource<'a> {
    Host(&'a Image),
    Device(&'a wgpu::Buffer),
    Resident(&'a wgpu::Buffer),
    Sheared { buffer: &'a wgpu::Buffer, uv_slope: f32 },
}
