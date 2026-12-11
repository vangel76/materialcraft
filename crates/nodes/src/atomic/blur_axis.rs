use super::box_filter;
use craft_texture::Image;
use materialcraft_core::OutputFormat;
use std::sync::{Arc, atomic::AtomicBool};

/// One separable pass in source texels, after resolving size, pixel ratio and tiling.
#[derive(Clone, Copy)]
pub struct BlurAxis {
    pub reach: f32,
    pub horizontal: bool,
    pub tile: bool,
}

impl BlurAxis {
    pub fn supports_normalized_window(self, length: u32) -> bool {
        self.reach > 2.0 && length.is_power_of_two() && self.reach + 0.5 <= length as f32
    }

    /// Ordered taps for one output coordinate, including transverse reads at a sheared seam.
    pub fn normalized_taps(self, length: u32, position: u32, uv_slope: Option<f32>) -> Vec<super::BlurTap> {
        if position >= length || (uv_slope.is_none() && !self.supports_normalized_window(length)) {
            return Vec::new();
        }

        box_filter::normalized_taps(self, length, position, uv_slope)
    }
}

/// A device may decline a job. A successful image must already carry the destination precision and sampler flag.
pub trait BlurExecutor: Send + Sync {
    fn execute(&self, image: &Image, passes: &[BlurAxis], destination: OutputFormat, cancel: Option<&AtomicBool>) -> Option<(Image, super::BlurExecution)>;

    fn directional_warp(
        &self,
        _source: &Image,
        _map: &Image,
        _sampling: super::WarpSampling,
        _cancel: Option<&AtomicBool>,
    ) -> Option<(Image, super::BlurExecution)> {
        None
    }

    /// Evaluate a scalar, image-free pixel program at the cooked output size.
    fn pixel_processor(
        &self,
        _shader: &crate::function::PixelShader,
        _size: [u32; 2],
        _format: OutputFormat,
        _cancel: Option<&AtomicBool>,
    ) -> Option<(Arc<dyn super::MaterialPlane>, super::BlurExecution)> {
        None
    }

    /// Draw ordered grayscale stamps in disjoint image tiles.
    fn fx_map(
        &self,
        _batch: &crate::pattern::GpuRaster<'_>,
        _format: OutputFormat,
        _cancel: Option<&AtomicBool>,
    ) -> Option<(Arc<dyn super::MaterialPlane>, super::BlurExecution)> {
        None
    }

    fn material_pass(
        &self,
        _pass: &super::MaterialPass,
        _inputs: &[Option<super::MaterialInput<'_>>],
        _size: [u32; 2],
        _kind: craft_texture::Kind,
        _destination: OutputFormat,
        _cancel: Option<&AtomicBool>,
    ) -> Option<(std::sync::Arc<dyn super::MaterialPlane>, super::BlurExecution)> {
        None
    }

    /// Evaluate a function with resident inputs, leaving its result on the same device.
    fn gpu_function(
        &self,
        _shader: &crate::function::GpuFunction,
        _inputs: &[&dyn super::MaterialPlane],
        _output: crate::function::GpuFunctionOutput,
        _cancel: Option<&AtomicBool>,
    ) -> Option<(std::sync::Arc<dyn super::MaterialPlane>, super::BlurExecution)> {
        None
    }

    /// Run connected same-grid filters with only their last result crossing back to the host
    fn gray_filters(&self, _inputs: &[&Image], _filters: &[super::GrayFilter], _cancel: Option<&AtomicBool>) -> Option<(Image, super::BlurExecution)> {
        None
    }
}

pub type BlurDispatch<'a> = dyn FnMut(&Image, &[BlurAxis], OutputFormat) -> Result<Option<Image>, String> + 'a;
