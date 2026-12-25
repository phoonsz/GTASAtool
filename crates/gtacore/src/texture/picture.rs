//! A picture with everything its own file holds of it, so that it is compressed once at most (DECISIONS 138).
use super::codec::{decode_dxt1, decode_dxt5, encode_dxt1_with_holes, encode_dxt_level, encoded_mip_size, ENC_DXT1, ENC_DXT5};
use super::text::Endian;
use super::ImageRGBA;

/// DXT data as a file stores it: the first level, then the smaller ones it has.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Dxt {
    /// DXT5; else DXT1, whose clear pixels stay clear.
    pub dxt5: bool,
    pub levels: Vec<Vec<u8>>,
}

impl Dxt {
    pub fn decode(&self, level: usize, width: u32, height: u32) -> Option<ImageRGBA> {
        let decode = if self.dxt5 { decode_dxt5 } else { decode_dxt1 };
        decode(self.levels.get(level)?, width, height, Endian::Little).ok()
    }
}

#[derive(Clone, Debug, Default)]
pub struct Picture {
    pub image: ImageRGBA,
    /// The smaller levels the file has (none when they are in `dxt`).
    pub mips: Vec<ImageRGBA>,
    pub dxt: Option<Dxt>,
    /// Its game draws it at every distance from this one level, as the PS2 does with nearly all of its textures (DECISIONS 142).
    pub single: bool,
}

/// Two dictionaries hold one picture when its first level is the same.
impl PartialEq for Picture {
    fn eq(&self, other: &Self) -> bool {
        self.image == other.image
    }
}

impl From<ImageRGBA> for Picture {
    fn from(image: ImageRGBA) -> Self {
        Picture { image, mips: Vec::new(), dxt: None, single: false }
    }
}

pub fn half(size: (u32, u32)) -> (u32, u32) {
    ((size.0 / 2).max(1), (size.1 / 2).max(1))
}

/// Squared error of a picture as it is shown, over all pixels: (red, green and blue; alpha).
pub fn squared_error(shown: &ImageRGBA, original: &ImageRGBA) -> (u64, u64) {
    let (mut colour, mut alpha) = (0, 0);
    for (a, b) in shown.pixels.chunks_exact(4).zip(original.pixels.chunks_exact(4)) {
        let d = |c: usize| u64::from(a[c].abs_diff(b[c])).pow(2);
        colour += d(0) + d(1) + d(2);
        alpha += d(3);
    }
    (colour, alpha)
}

impl Picture {
    /// The first level as DXT: the file's own, or encoded, as DXT5 when there is alpha.
    pub fn first_level(&self) -> (bool, Vec<u8>) {
        match self.dxt.as_ref().and_then(|d| Some((d.dxt5, d.levels.first()?))) {
            Some((dxt5, data)) => (dxt5, data.clone()),
            None => {
                let dxt5 = self.image.has_alpha();
                (dxt5, encode_dxt_level(&self.image, dxt5))
            }
        }
    }

    /// Whether `first_level` shows the picture better than `held` does (of the same size): less error in colour and alpha together.
    pub fn better_than(&self, held: &ImageRGBA) -> bool {
        let sum = |(c, a): (u64, u64)| c + a;
        let now = sum(squared_error(held, &self.image));
        let (width, height) = (self.image.width, self.image.height);
        if now == 0 || width % 4 != 0 || height % 4 != 0 {
            return false;
        }
        let (dxt5, data) = self.first_level();
        Dxt { dxt5, levels: vec![data] }.decode(0, width, height).is_some_and(|new| sum(squared_error(&new, &self.image)) < now)
    }
}

/// The level of DXT data that the file does not have, made like those it has.
pub fn encode_like(dxt: &Dxt, holes: bool, level: &ImageRGBA) -> Vec<u8> {
    if holes && !dxt.dxt5 {
        encode_dxt1_with_holes(level)
    } else {
        encode_dxt_level(level, dxt.dxt5)
    }
}

/// Bytes of one level.
pub fn dxt_level_size(dxt5: bool, (width, height): (u32, u32)) -> usize {
    encoded_mip_size(if dxt5 { ENC_DXT5 } else { ENC_DXT1 }, width, height)
}
