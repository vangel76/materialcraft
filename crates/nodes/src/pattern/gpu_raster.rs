use std::sync::atomic::AtomicBool;

use super::{coordinates::PixelPlanes, pattern_stamp::PatternStamp, shape};
use crate::atomic::MaterialInput;
use materialcraft_core::OutputFormat;

pub const TILE_SIDE: u32 = 8;

/// Grayscale procedural stamps and the ordered stamp indices for each tile.
pub struct GpuRaster<'a> {
    pub size: [u32; 2],
    pub background: f32,
    pub source: Option<MaterialInput<'a>>,
    pub resize_format: OutputFormat,
    pub tiling: [bool; 2],
    pub stamps: Vec<[u32; 16]>,
    pub tiles: Vec<u32>,
}

pub(super) struct RasterPlan<'a> {
    pub batch: GpuRaster<'a>,
    tiles: Vec<Vec<u32>>,
    half_bell_spans: Vec<u32>,
    tile_columns: u32,
    pub cancel: Option<&'a AtomicBool>,
}

impl<'a> RasterPlan<'a> {
    pub fn new(batch: GpuRaster<'a>, cancel: Option<&'a AtomicBool>) -> Self {
        let [columns, rows] = batch.size.map(|side| side.div_ceil(TILE_SIDE));
        Self { batch, tiles: vec![Vec::new(); (columns * rows) as usize], half_bell_spans: Vec::new(), tile_columns: columns, cancel }
    }

    pub fn add(&mut self, [[left, right], [top, bottom]]: [[u32; 2]; 2], planes: &PixelPlanes, stamp: &PatternStamp, tint: f32) -> Option<()> {
        let [[x_step, x_row, x_base], [y_step, y_row, y_base]] = planes.affine([left, top]);
        if [x_step, x_row, x_base, y_step, y_row, y_base].into_iter().any(|term| !term.is_finite()) {
            return None;
        }
        let variation = stamp.variation;
        let extra = match stamp.pattern {
            // Applying a large wave frequency to affine f32 coordinates loses the phase
            11 if variation <= 1.0 => shape::wave_cycles(variation),
            11 => return None,
            // Signed offsets accumulate. Use the existing CPU path outside the normalized range
            17 | 18 if variation.abs() > 1.0 => return None,
            _ => shape::inverse_width(stamp.pattern, variation),
        };
        if !extra.is_finite() {
            return None;
        }

        let mut flags = u32::from(planes.is_aligned());
        if stamp.pattern == 12 && extra == 0.0 {
            let offset = u32::try_from(self.half_bell_spans.len()).ok()?;
            flags |= offset.checked_add(1)?.checked_mul(2)?;
            self.half_bell_spans.extend((top..bottom).flat_map(|y| planes.positive_u(y, left, right)));
        }
        let index = u32::try_from(self.batch.stamps.len()).ok()?;
        self.batch.stamps.push([
            left,
            top,
            right,
            bottom,
            x_step.to_bits(),
            x_row.to_bits(),
            x_base.to_bits(),
            tint.to_bits(),
            y_step.to_bits(),
            y_row.to_bits(),
            y_base.to_bits(),
            f32::from(stamp.blend == 0).to_bits(),
            stamp.pattern as u32,
            variation.to_bits(),
            extra.to_bits(),
            flags,
        ]);
        for y in top / TILE_SIDE..bottom.div_ceil(TILE_SIDE) {
            for x in left / TILE_SIDE..right.div_ceil(TILE_SIDE) {
                self.tiles[(y * self.tile_columns + x) as usize].push(index);
            }
        }
        Some(())
    }

    pub fn finish(mut self) -> Option<GpuRaster<'a>> {
        // Put offsets and indices in one storage buffer to share a storage binding
        let offsets = self.tiles.len() + 1;
        let mut words = vec![0; offsets];
        for (tile, indices) in self.tiles.into_iter().enumerate() {
            words[tile] = u32::try_from(words.len()).ok()?;
            words.extend(indices);
        }
        words[offsets - 1] = u32::try_from(words.len()).ok()?;
        // The last bin offset also locates the optional Half bell row spans
        words.extend(self.half_bell_spans);
        self.batch.tiles = words;
        Some(self.batch)
    }
}
