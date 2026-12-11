use std::sync::Arc;

use craft_ui::canvas::{HandTool, NavigationOptions};
use craft_ui::primitives::Revision;
use egui::Pos2;
use materialcraft_engine::View2d;
use materialcraft_engine::image::Image;
use materialcraft_engine::nodes::atomic::MaterialImage;

use super::histogram::Histogram;
use super::pixel_readout::PixelReadout;
use super::texel_probe::TexelProbe;

/// What the 2D view keeps between frames
pub struct View2dState {
    /// Longest side of the last painted 2D viewport, in physical screen pixels
    pub(crate) viewport_side: Option<u32>,
    /// RGBA8 backing pixels at the native size of the last displayed source; none while the device draws it
    pub shown: Option<(u32, u32, Arc<Vec<u8>>)>,
    /// The device image the window draws instead, with the settings it was drawn with, for an explicit readback
    pub(super) device_shown: Option<(Arc<MaterialImage>, View2d)>,
    /// Draws resident images on the window's own device; none without a native GPU window
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) gpu: Option<super::device_display::DeviceDisplay>,
    /// Single texels of the shown device image for the Information panel
    pub(super) probe: TexelProbe,
    /// The last pixel each Information panel readout showed, keyed by the shown image
    pub(super) readouts: [Option<(u64, PixelReadout)>; 2],
    /// Alpha handling used when the retained pixels were last displayed
    pub shown_premultiplied: bool,
    /// Cooked image and display settings used to populate the displayed pixels
    pub(super) shown_revision: Option<Revision>,
    /// Logical dimensions of a resized preview, independent of its backing pixels
    pub(super) provisional_size: Option<[u32; 2]>,
    /// The histogram of the shown image, keyed by the image and the counted channel
    pub(super) histogram: Option<(u64, Histogram)>,
    /// The background image file and the image decoded from it; none when the file could not be shown
    pub(super) background: Option<(String, Option<Arc<Image>>)>,
    /// Width and height of the image shown last frame
    pub(super) image_size: Option<[u32; 2]>,
    /// Document, graph and Parent Size on the last painted pass
    pub(super) parent_size: Option<(u64, usize, [u32; 2])>,
    /// The pixel the pointer was last over, from the top-left corner
    pub(super) hover: Option<[u32; 2]>,
    /// The UV edges of the 3D view's mesh, keyed by the mesh
    pub(super) uv_edges: Option<(String, Arc<Vec<[Pos2; 2]>>)>,
    /// The canvas tool a primary drag pans with while the Information panel is closed; it keeps its drag and glide
    /// between passes, as the tool host asks of the tool's owner.
    pub(super) hand: HandTool,
}

impl View2dState {
    /// Materialize the displayed grid only when a caller requests a screenshot.
    pub fn screenshot_pixels(&self) -> Option<(u32, u32, Arc<Vec<u8>>)> {
        let shown = self.native_pixels()?;
        let Some(size) = self.provisional_size else { return Some(shown) };
        let (width, height, source) = shown;
        let pixels = super::display::resize_preview(&source, [width, height], size);
        Some((size[0], size[1], Arc::new(pixels)))
    }

    /// The display pixels at the shown image's native size. A picture the device draws is read back only now, on this
    /// explicit request
    pub(crate) fn native_pixels(&self) -> Option<(u32, u32, Arc<Vec<u8>>)> {
        if let Some(shown) = &self.shown {
            return Some(shown.clone());
        }

        let (image, view) = self.device_shown.as_ref()?;
        let host = image.host()?;
        Some((host.width(), host.height(), Arc::new(super::display::display_pixels(host, view))))
    }

    /// The window draws `image` on its own device, so the view needs no host copy to show it
    pub(crate) fn device_shows(&self, image: &MaterialImage) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        return self.gpu.as_ref().is_some_and(|gpu| gpu.shows(image));
        #[cfg(target_arch = "wasm32")]
        {
            let _ = image;
            false
        }
    }

    /// Draws resident images of the window's device in the 2D view from now on
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn attach_gpu(&mut self, display: &eframe::egui_wgpu::RenderState, health: materialcraft_render::DeviceHealth) {
        self.gpu = super::device_display::DeviceDisplay::new(&display.device, &display.queue, std::sync::Arc::clone(&display.renderer), health);
    }
}

impl Default for View2dState {
    fn default() -> Self {
        View2dState {
            viewport_side: None,
            shown: None,
            device_shown: None,
            #[cfg(not(target_arch = "wasm32"))]
            gpu: None,
            probe: TexelProbe::default(),
            readouts: [None; 2],
            shown_premultiplied: false,
            shown_revision: None,
            provisional_size: None,
            histogram: None,
            background: None,
            image_size: None,
            parent_size: None,
            hover: None,
            uv_edges: None,
            hand: HandTool::new(NavigationOptions::default()),
        }
    }
}
