use std::sync::atomic::AtomicBool;

use super::coordinates::PixelPlanes;

pub const TILE_SIDE: u32 = 8;

/// Grayscale tent stamps and the ordered stamp indices for each tile.
pub struct GpuRaster {
    pub size: [u32; 2],
    pub background: f32,
    pub stamps: Vec<[u32; 12]>,
    pub tiles: Vec<u32>,
}

pub(super) struct RasterPlan<'a> {
    pub batch: GpuRaster,
    tiles: Vec<Vec<u32>>,
    tile_columns: u32,
    pub cancel: Option<&'a AtomicBool>,
}

impl<'a> RasterPlan<'a> {
    pub fn new(size: [u32; 2], background: f32, cancel: Option<&'a AtomicBool>) -> Self {
        let [columns, rows] = size.map(|side| side.div_ceil(TILE_SIDE));
        Self {
            batch: GpuRaster { size, background, stamps: Vec::new(), tiles: Vec::new() },
            tiles: vec![Vec::new(); (columns * rows) as usize],
            tile_columns: columns,
            cancel,
        }
    }

    pub fn add(&mut self, [[left, right], [top, bottom]]: [[u32; 2]; 2], planes: &PixelPlanes, tint: f32, additive: bool) -> Option<()> {
        let [[x_step, x_row, x_base], [y_step, y_row, y_base]] = planes.affine([left, top]);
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
            f32::from(additive).to_bits(),
        ]);
        for y in top / TILE_SIDE..bottom.div_ceil(TILE_SIDE) {
            for x in left / TILE_SIDE..right.div_ceil(TILE_SIDE) {
                self.tiles[(y * self.tile_columns + x) as usize].push(index);
            }
        }
        Some(())
    }

    pub fn finish(mut self) -> Option<GpuRaster> {
        // Put offsets and indices in one storage buffer so the shader uses four storage bindings
        let offsets = self.tiles.len() + 1;
        let mut words = vec![0; offsets];
        for (tile, indices) in self.tiles.into_iter().enumerate() {
            words[tile] = u32::try_from(words.len()).ok()?;
            words.extend(indices);
        }
        words[offsets - 1] = u32::try_from(words.len()).ok()?;
        self.batch.tiles = words;
        Some(self.batch)
    }
}
