//! Pictures that DXT changes too much, stored in a format that does not (DECISIONS 139).
use super::*;
use crate::texture::difference;

/// The largest picture that is stored without DXT: the stock databases have no larger one.
const LARGEST: u32 = 256 * 256;

/// What `keep_exact` did.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Exact {
    /// Rows now stored as RGB565, and as RGBA8888.
    pub rgb565: Vec<usize>,
    pub rgba8888: Vec<usize>,
    /// Rows over the limit that stay DXT for their size, with the difference.
    pub kept: Vec<(usize, f64)>,
    /// More bytes than with DXT: in the .dat, and in video memory with all of them loaded.
    pub file_bytes: usize,
    pub video_bytes: usize,
}

/// Mean difference of the first level to what the game shows of it.
fn loss(img: &ImageRGBA, encoding: u16) -> f64 {
    let shown = match encoding {
        ENC_RGB565 => decode_565(&encode_565(img), img.width, img.height, Endian::Little),
        ENC_DXT1 => decode_dxt1(&encode_dxt_level(img, false), img.width, img.height, Endian::Little),
        ENC_DXT5 => decode_dxt5(&encode_dxt_level(img, true), img.width, img.height, Endian::Little),
        _ => return 0.0,
    };
    shown.map_or(0.0, |s| difference(&img.pixels, &s.pixels, img.width as usize, false, f64::INFINITY))
}

impl TextureDatabase {
    /// Every new picture whose DXT copy differs by more than `limit` (0..255, mean of what is seen) is stored as RGB565 when
    /// that is within the limit, else as RGBA8888: the two formats without DXT the PS3 game shows right, and its own databases
    /// use them (rows with format=8 and format=1). Only on PS3 databases.
    pub fn keep_exact(&mut self, limit: f64) -> Exact {
        let mut out = Exact::default();
        if !self.platforms.iter().all(|p| p.tag.eq_ignore_ascii_case("ps3")) {
            return out;
        }
        let new: Vec<usize> = (0..self.entries.len())
            .filter(|&i| {
                let e = &self.entries[i];
                !e.deleted && e.store_as == StoreAs::Auto && e.blocks.is_none() && e.replacement.is_some()
            })
            .collect();
        // (format DXT gives it, the better one) or how far off it stays
        let judged = crate::par::map(&new, |&i| {
            let img = &*self.entries[i].new_picture()?;
            if img.width % 4 != 0 || img.height % 4 != 0 {
                return None; // stored without DXT anyway
            }
            let alpha = img.has_alpha();
            let dxt = if alpha { ENC_DXT5 } else { ENC_DXT1 };
            let off = loss(img, dxt);
            if off <= limit {
                return None;
            }
            if !img.width.is_power_of_two() || !img.height.is_power_of_two() || img.width * img.height > LARGEST {
                return Some((dxt, Err(off)));
            }
            Some((dxt, Ok(if !alpha && loss(img, ENC_RGB565) <= limit { ENC_RGB565 } else { ENC_RGBA8888 })))
        });
        for (i, (dxt, found)) in new.into_iter().zip(judged).filter_map(|(i, j)| Some((i, j?))) {
            let encoding = match found {
                Ok(encoding) => encoding,
                Err(off) => {
                    out.kept.push((i, off));
                    continue;
                }
            };
            let (how, format, list) = if encoding == ENC_RGB565 { (StoreAs::Rgb565, "8", &mut out.rgb565) } else { (StoreAs::Rgba8888, "1", &mut out.rgba8888) };
            list.push(i);
            let e = &mut self.entries[i];
            e.store_as = how;
            // format=7 asks for a copy in main memory: that stays
            if text::get_property(&e.line, "format").as_deref() != Some("7") {
                e.line = text::set_property_after(&e.line, "format", format, "img");
            }
            let chain = text::get_int_property(&e.line, "mipmode", 1) != 0;
            let (w, h) = e.replacement.as_ref().map_or((0, 0), |r| (r.width, r.height));
            out.file_bytes += total_encoded_size(encoding, w, h, chain, true) - total_encoded_size(dxt, w, h, chain, true);
            out.video_bytes += ps3_video_bytes(encoding, w, h, chain) - ps3_video_bytes(dxt, w, h, chain);
        }
        out
    }
}
