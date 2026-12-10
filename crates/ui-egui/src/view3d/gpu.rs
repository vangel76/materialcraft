use std::sync::mpsc::{self, Receiver, TryRecvError};

use eframe::egui_wgpu::{RenderState, wgpu};
use materialcraft_engine::{eval::NodeOutput, nodes::atomic::MaterialInput};
use materialcraft_render::gpu_viewport::{GpuViewport, ViewportFrame};
use materialcraft_render::{Lighting, Settings};

use super::frame_scene::FrameScene;
use crate::MaterialCraftApp;

pub(super) struct GpuView {
    display: RenderState,
    viewport: Option<GpuViewport>,
    pending: Option<Pending>,
    shown: Option<ViewportFrame>,
    texture: Option<egui::TextureId>,
    declined: Option<u64>,
}

struct Pending {
    key: u64,
    full: bool,
    area: (u32, u32),
    document: u64,
    result: Receiver<Finished>,
}

struct Finished {
    viewport: GpuViewport,
    frame: Option<ViewportFrame>,
    scene: FrameScene,
    milliseconds: f32,
}

impl GpuView {
    pub fn new(display: &RenderState) -> Option<Self> {
        GpuViewport::available(&display.device, &display.adapter).then(|| Self {
            display: display.clone(),
            viewport: None,
            pending: None,
            shown: None,
            texture: None,
            declined: None,
        })
    }

    pub fn available(&self) -> bool {
        !self.display.is_device_lost()
    }
    pub fn busy(&self) -> bool {
        self.pending.is_some()
    }

    pub fn texture(&self) -> Option<egui::TextureId> {
        self.shown.as_ref().and(self.texture)
    }
    pub fn shown_size(&self) -> Option<(u32, u32)> {
        self.shown.as_ref().map(|frame| (frame.size[0], frame.size[1]))
    }

    pub fn read_frame(&self) -> Option<(u32, u32, std::sync::Arc<Vec<u8>>)> {
        let frame = self.shown.as_ref()?;
        Some((frame.size[0], frame.size[1], std::sync::Arc::new(frame.read_rgba8()?)))
    }

    pub fn hide(&mut self) {
        self.shown = None;
        if let Some(texture) = self.texture.take() {
            self.display.renderer.write().free_texture(&texture);
        }
    }

    pub fn can_draw(&self, key: u64) -> bool {
        self.available() && self.declined != Some(key)
    }

    pub fn collect(app: &mut MaterialCraftApp, wanted: u64, moving: bool) {
        let Some(gpu) = &mut app.view3d.gpu else { return };
        let Some(pending) = gpu.pending.take() else { return };
        match pending.result.try_recv() {
            Ok(finished) => {
                gpu.viewport = Some(finished.viewport);
                let allowed = pending.key == wanted || moving && !pending.full && pending.document == app.session.document_id;
                if allowed && gpu.available() && app.session.cook_resources.gpu_filters {
                    let Some(frame) = finished.frame else {
                        gpu.declined = Some(pending.key);
                        return;
                    };
                    let mut renderer = gpu.display.renderer.write();
                    if let Some(texture) = gpu.texture {
                        renderer.update_egui_texture_from_wgpu_texture(&gpu.display.device, &frame.view, wgpu::FilterMode::Linear, texture);
                    } else {
                        gpu.texture = Some(renderer.register_native_texture(&gpu.display.device, &frame.view, wgpu::FilterMode::Linear));
                    }
                    gpu.shown = Some(frame);
                    app.view3d.tex = None;
                    app.view3d.shown = None;
                    app.view3d.render_ms = finished.milliseconds;
                    app.view3d.renders += 1;
                    app.view3d.gpu_renders += 1;
                    app.view3d.shown_scene = Some(finished.scene);
                    app.view3d.key = Some((pending.key, pending.full));
                    if !pending.full {
                        app.view3d.move_level = super::frame::next_move_level(app.view3d.move_level, finished.milliseconds);
                    }
                    app.view3d.tex_size = Some(pending.area);
                }
            }
            Err(TryRecvError::Empty) => gpu.pending = Some(pending),
            Err(TryRecvError::Disconnected) => gpu.declined = Some(pending.key),
        }
    }

    pub fn start(&mut self, ctx: &egui::Context, job: ViewportJob) -> bool {
        if self.pending.is_some() {
            return true;
        }
        let (sender, result) = mpsc::channel();
        let device = self.display.device.clone();
        let queue = self.display.queue.clone();
        let viewport = self.viewport.take();
        let (repaint, viewport_id) = (ctx.clone(), ctx.viewport_id());
        let (key, area, full, document) = (job.key, job.area, job.full, job.document);
        let worker = std::thread::Builder::new().name("materialcraft-view3d-gpu".into()).spawn(move || {
            let start = std::time::Instant::now();
            let mut viewport = viewport.unwrap_or_else(|| GpuViewport::new(&device, &queue));
            let maps = job.maps.each_ref().map(|m| match m {
                Some(NodeOutput::Device(image)) => Some(MaterialInput::Device(image)),
                Some(output) => output.ready_image().map(MaterialInput::Host),
                None => None,
            });
            let frame = viewport.render(&job.scene.scene, maps, &job.light, &job.settings, job.pixels);
            let milliseconds = start.elapsed().as_secs_f32() * 1000.0;
            let _ = sender.send(Finished { viewport, frame, scene: job.scene, milliseconds });
            repaint.request_repaint_of(viewport_id);
        });
        if worker.is_err() {
            return false;
        }
        self.pending = Some(Pending { key, full, area, document, result });
        true
    }
}

impl Drop for GpuView {
    fn drop(&mut self) {
        if let Some(texture) = self.texture.take() {
            self.display.renderer.write().free_texture(&texture);
        }
    }
}

pub(super) struct ViewportJob {
    pub key: u64,
    pub full: bool,
    pub area: (u32, u32),
    pub document: u64,
    pub pixels: [u32; 2],
    pub scene: FrameScene,
    pub light: std::sync::Arc<Lighting>,
    pub settings: Settings,
    pub maps: [Option<NodeOutput>; 8],
}
