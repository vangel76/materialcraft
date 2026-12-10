use std::sync::{Arc, Weak};

use craft_texture::{Image, ImageBacking, Kind};
use materialcraft_nodes::atomic::{MaterialInput, MaterialPlane};
use wgpu::util::DeviceExt;

use crate::compute::material_device::resident_plane;

pub(super) const MAP_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

pub(super) struct MapTexture {
    source: Source,
    size: [u32; 2],
    kind: Kind,
    pub view: wgpu::TextureView,
}

enum Source {
    Host(ImageBacking),
    Device(Weak<dyn MaterialPlane>),
}

impl MapTexture {
    pub fn matches(&self, input: MaterialInput<'_>) -> bool {
        self.size == input.size()
            && self.kind == input.kind()
            && match (&self.source, input) {
                (Source::Host(owner), MaterialInput::Host(image)) => owner.matches(image),
                (Source::Device(owner), MaterialInput::Device(image)) => owner.ptr_eq(&Arc::downgrade(&image.plane)),
                _ => false,
            }
    }

    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        pipeline: &wgpu::ComputePipeline,
        input: MaterialInput<'_>,
    ) -> Option<Self> {
        let size = input.size();
        let kind = input.kind();
        let limit = device.limits().max_texture_dimension_2d;
        if size.into_iter().any(|side| side == 0 || side > limit) {
            return None;
        }

        let texture = texture(device, size, 1);
        let view = texture.create_view(&Default::default());
        let source = match input {
            MaterialInput::Device(image) => {
                let pixels = resident_plane(image, device)?;
                let params = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("Viewport material map layout"),
                    contents: bytemuck::cast_slice(&[size[0], size[1], u32::from(kind == Kind::Color), 0]),
                    usage: wgpu::BufferUsages::UNIFORM,
                });
                let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("Viewport material map"),
                    layout: &pipeline.get_bind_group_layout(0),
                    entries: &[
                        wgpu::BindGroupEntry { binding: 0, resource: params.as_entire_binding() },
                        wgpu::BindGroupEntry { binding: 1, resource: pixels.as_entire_binding() },
                        wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&view) },
                    ],
                });
                let mut compute = encoder.begin_compute_pass(&Default::default());
                compute.set_pipeline(pipeline);
                compute.set_bind_group(0, &bindings, &[]);
                compute.dispatch_workgroups(size[0].div_ceil(8), size[1].div_ceil(8), 1);
                Source::Device(Arc::downgrade(&image.plane))
            }
            MaterialInput::Host(image) => {
                upload_host(queue, &texture, image);
                Source::Host(image.backing())
            }
        };
        Some(Self { source, size, kind, view })
    }
}

pub(super) fn texture(device: &wgpu::Device, size: [u32; 2], mips: u32) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Viewport source texture"),
        size: extent(size),
        mip_level_count: mips,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: MAP_FORMAT,
        usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::STORAGE_BINDING,
        view_formats: &[],
    })
}

pub(super) fn extent([width, height]: [u32; 2]) -> wgpu::Extent3d {
    wgpu::Extent3d { width, height, depth_or_array_layers: 1 }
}

pub(super) fn half(sample: f32) -> u16 {
    half::f16::from_f32(sample.clamp(-65504.0, 65504.0)).to_bits()
}

fn upload_host(queue: &wgpu::Queue, texture: &wgpu::Texture, image: &Image) {
    // Stream small row groups without expanding the whole packed source on the host
    let width = image.width();
    let rows = 32;
    let channels = image.kind().channels();
    let mut row = 0;
    let group_samples = (width * rows * 4) as usize;
    let mut pixels = Vec::with_capacity(group_samples);
    image.visit_float_samples(|samples| {
        for p in samples.chunks_exact(channels) {
            if channels == 1 {
                let gray = half(p[0]);
                pixels.extend_from_slice(&[gray, gray, gray, half(1.0)]);
            } else {
                pixels.extend(p.iter().copied().map(half));
            }
            if pixels.len() == group_samples {
                upload(queue, texture, 0, row, [width, rows], &pixels);
                row += rows;
                pixels.clear();
            }
        }
    });
    if row < image.height() {
        upload(queue, texture, 0, row, [width, image.height() - row], &pixels);
    }
}

pub(super) fn upload(queue: &wgpu::Queue, texture: &wgpu::Texture, mip_level: u32, y: u32, size: [u32; 2], pixels: &[u16]) {
    queue.write_texture(
        wgpu::TexelCopyTextureInfo { texture, mip_level, origin: wgpu::Origin3d { x: 0, y, z: 0 }, aspect: wgpu::TextureAspect::All },
        bytemuck::cast_slice(pixels),
        wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(size[0] * 8), rows_per_image: None },
        extent(size),
    );
}
