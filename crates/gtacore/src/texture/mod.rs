//! Textures: images, pixel formats, PC TXD, the mobile texture database and the model -> texture lookup.
pub mod codec;
pub mod db;
pub mod imageio;
pub mod lookup;
mod ps2;
mod pvrtc2;
mod pvrtc_enc;
pub use pvrtc_enc::{encode_pvrtc_chain, encode_pvrtc_level};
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
