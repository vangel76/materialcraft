use super::MaterialInput;
use crate::CookContext;
use craft_texture::{Image, Kind};
use materialcraft_core::OutputFormat;

/// Same-grid normalized material filters accepted by the native executor.
pub enum MaterialPass {
    Blend { mode: i32, opacity: f32, alpha: bool, color_blending: i32 },
    Gradient { table: Image },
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
