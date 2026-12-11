/// An addressed read from a stored reduction level.
pub struct BlurTap {
    pub level: u32,
    pub sample: BlurSample,
    pub weight: f32,
}

pub enum BlurSample {
    Texel(u32),
    Along { first: u32, second: u32, fraction: u32 },
    Across { index: u32, shift: f32 },
}
