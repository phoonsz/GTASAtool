//! Textures: images, pixel formats, PC TXD, the mobile texture database and the model -> texture lookup.
pub mod codec;
pub mod db;
pub mod imageio;
pub mod lookup;
mod dxt_enc;
pub mod png;
mod ps2;
mod pvrtc2;
mod pvrtc_enc;
pub use pvrtc_enc::{encode_pvrtc_chain, encode_pvrtc_level};
pub mod picture;
pub mod text;
pub mod txd;
pub mod txd_edit;

/// An RGBA8 image, rows top first.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ImageRGBA {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

/// How far apart two pictures of one size look, 0..255: the larger of the mean colour difference (each colour weighted by its
/// own alpha: a colour under alpha 0 is never seen) and the mean alpha difference. Opaque pictures: the RGB mean. Gang-tag masks hold
/// their shape in alpha only (DECISIONS 101): with RGB alone, two black masks of different shapes counted as the same picture.
/// `flip`: the second one stands on its head. Infinity as soon as the result is sure to be above `limit`.
pub fn difference(a: &[u8], b: &[u8], width: usize, flip: bool, limit: f64) -> f64 {
    let seen = |p: &[u8], c: usize| u32::from(p[c]) * u32::from(p[3]) / 255;
    let (pixels, rows) = ((a.len() / 4) as f64, a.len() / (width * 4));
    let (mut colour, mut alpha) = (0u64, 0u64);
    let mean = |colour: u64, alpha: u64| (colour as f64 / (3.0 * pixels)).max(alpha as f64 / pixels);
    for (y, row) in a.chunks_exact(width * 4).enumerate() {
        let other = &b[(if flip { rows - 1 - y } else { y }) * width * 4..][..width * 4];
        for (p, q) in row.chunks_exact(4).zip(other.chunks_exact(4)) {
            colour += (0..3).map(|c| u64::from(seen(p, c).abs_diff(seen(q, c)))).sum::<u64>();
            alpha += u64::from(p[3].abs_diff(q[3]));
        }
        if mean(colour, alpha) > limit {
            return f64::INFINITY; // the sums only grow
        }
    }
    mean(colour, alpha)
}

impl ImageRGBA {
    pub fn new(width: u32, height: u32) -> Self {
        ImageRGBA { width, height, pixels: vec![0; width as usize * height as usize * 4] }
    }

    pub fn valid(&self) -> bool {
        self.width > 0 && self.height > 0 && self.pixels.len() == self.width as usize * self.height as usize * 4
    }

    pub fn has_alpha(&self) -> bool {
        self.valid() && self.pixels.chunks_exact(4).any(|p| p[3] != 255)
    }
}
