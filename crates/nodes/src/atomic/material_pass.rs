use super::MaterialInput;
use crate::CookContext;
use craft_texture::{Image, Kind};
use materialcraft_core::OutputFormat;

/// Same-grid normalized material filters accepted by the native executor.
pub enum MaterialPass {
    Blend { mode: i32, opacity: f32, alpha: bool, color_blending: i32 },
    Gradient { table: Image },
    Blur { passes: [super::BlurAxis; 2] },
    ShearedBlur { axis: super::BlurAxis, uv_slope: f32 },
    Levels { curve: super::LevelsCurve },
    Grayscale { weights: [f32; 4], flatten: bool, matte: f32 },
    Shuffle { selectors: [u32; 4] },
    Sharpen { weights: [f32; 3], tile: [bool; 2] },
    Hsl { shifts: [f32; 3] },
    Warp { scale: [f32; 2], tile: [bool; 2], directional: bool, nearest: bool },
    Uniform { color: [f32; 4] },
    Normal { intensity: f32, directx: bool, tile: bool, height_alpha: bool },
}

impl MaterialPass {
    /// Resolve a pass from the same parameters used by the CPU implementation.
    pub fn prepare(definition: &str, context: &CookContext<'_>, inputs: &[Option<MaterialInput<'_>>]) -> Option<(Self, Kind)> {
        if !matches!(context.format, OutputFormat::U8 | OutputFormat::U16 | OutputFormat::Inherit)
            || inputs.iter().flatten().any(|input| input.size() != [context.w, context.h])
        {
            return None;
        }

        let input = |index: usize| inputs.get(index).copied().flatten();
        match definition {
            "blend" => {
                let foreground = input(0)?;
                let background = input(1)?;
                let mask = input(2);
                let mode = context.i("mode");
                let color_blending = context.i("color_blending");
                let opacity = context.f("opacity").clamp(0.0, 1.0);
                if !matches!(mode, 0..=3 | 7) || !matches!(color_blending, 0 | 1) || mask.is_some_and(|mask| mask.kind() != Kind::Gray) {
                    return None;
                }
                // Leave fully selected inputs to the CPU bridge, which retains their sampling levels.
                if mask.is_none() && (opacity == 0.0 || opacity == 1.0 && (mode == 7 || mode == 0 && foreground.kind() == Kind::Gray)) {
                    return None;
                }
                let kind = if foreground.kind() == Kind::Color || background.kind() == Kind::Color { Kind::Color } else { Kind::Gray };
                let alpha = context.b("alpha") && foreground.kind() == Kind::Color;
                Some((Self::Blend { mode, opacity, alpha, color_blending }, kind))
            }
            "gradient_map" if input(0)?.kind() == Kind::Gray => {
                let gray = !context.b("color_mode");
                let table = super::gradient_map::lookup_table(context.gradient("gradient"), context.i("interpolation") == 1, context.format, gray).ok()?;
                Some((Self::Gradient { table }, if gray { Kind::Gray } else { Kind::Color }))
            }
            "blur" if matches!(input(0)?, MaterialInput::Device(_)) && input(0)?.kind() == Kind::Gray => {
                let size = input(0)?.size();
                let passes = super::blur::resolved_passes(context);
                passes.iter().all(|axis| axis.supports_normalized_window(size[usize::from(!axis.horizontal)])).then_some((Self::Blur { passes }, Kind::Gray))
            }
            "directional_blur" if input(0)?.kind() == Kind::Gray => {
                let (axis, uv_slope) = super::directional_blur::gpu_shear(context)?;
                Some((Self::ShearedBlur { axis, uv_slope }, Kind::Gray))
            }
            "levels" => {
                let kind = input(0)?.kind();
                Some((Self::Levels { curve: super::levels::resolved_curve(context, kind) }, kind))
            }
            "grayscale_conversion" if input(0).is_some() => {
                let (weights, flatten, matte) = super::grayscale_conversion::controls(context);
                weights.into_iter().chain([matte]).all(f32::is_finite).then_some((Self::Grayscale { weights, flatten, matte }, Kind::Gray))
            }
            "channels_shuffle" => Some((Self::Shuffle { selectors: super::channels_shuffle::selectors(context) }, Kind::Color)),
            "sharpen" => {
                let weights = super::sharpen::weights(context);
                let kind = input(0)?.kind();
                weights.into_iter().all(f32::is_finite).then_some((Self::Sharpen { weights, tile: context.tiling_axes() }, kind))
            }
            "hsl" if input(0).is_some() => {
                let shifts = super::hsl::shifts(context);
                shifts.into_iter().all(f32::is_finite).then_some((Self::Hsl { shifts }, Kind::Color))
            }
            "directional_warp" | "warp" if input(1)?.kind() == Kind::Gray => {
                let kind = input(0)?.kind();
                let tile = context.tiling_axes();
                let directional = definition == "directional_warp";
                let size = [context.w, context.h];
                if !size.into_iter().all(u32::is_power_of_two) {
                    return None;
                }
                let scale = if directional {
                    super::WarpSampling::new(context.w, context.h, context.f("intensity"), context.f("angle"), tile, context.format).step
                } else {
                    let size = size.map(|side| side as f32);
                    super::warp::scale(context, size, size)
                };
                // The GPU address calculation uses signed indices before wrapping
                let fits_address = scale.into_iter().zip(size).all(|(step, side)| step.abs() * (side as f32) < i32::MAX as f32 * 0.5);
                fits_address.then_some((Self::Warp { scale, tile, directional, nearest: !directional && context.b("nearest") }, kind))
            }
            "uniform" => {
                let (kind, color) = super::uniform::resolved_color(context);
                color.into_iter().all(f32::is_finite).then_some((Self::Uniform { color }, kind))
            }
            "normal" if input(0)?.kind() == Kind::Gray => {
                let intensity = super::normal::resolved_intensity(context);
                if !intensity.is_finite() {
                    return None;
                }
                Some((Self::Normal { intensity, directx: !context.b("opengl"), tile: context.tile, height_alpha: context.b("height_alpha") }, Kind::Color))
            }
            _ => None,
        }
    }
}
