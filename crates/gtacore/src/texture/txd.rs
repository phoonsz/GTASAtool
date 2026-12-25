//! Reads a PC (Direct3D 9) RenderWare texture dictionary into RGBA images. Only the first mip level is decoded.
//! Supported raster layouts: 8888, 888, 565, 555, 1555, 4444, L8, A8L8, 8-bit and 4-bit palettes, DXT1, DXT3 and
//! DXT5. Anything else raises an error that names the texture, instead of producing a wrong image.
use super::picture::{dxt_level_size, half, Dxt, Picture};
use super::ImageRGBA;
use crate::Result;

#[derive(Clone, Debug, Default)]
pub struct Texture {
    pub name: String,
    pub mask: String,
    pub image: ImageRGBA,
    pub has_alpha: bool,
    /// As stored in the file.
    pub d3d_format: u32,
    pub raster_flags: u32,
    /// Where the first level's data is in the file (PC textures).
    pub first_level: std::ops::Range<usize>,
    /// How many levels the file says it has (PC textures).
    pub levels: u8,
    /// Where the whole native texture chunk is.
    pub native: std::ops::Range<usize>,
}

#[derive(Clone, Debug, Default)]
pub struct Dictionary {
    pub textures: Vec<Texture>,
}

fn bytes(d: &[u8], o: usize, n: usize) -> Result<&[u8]> {
    o.checked_add(n)
        .and_then(|e| d.get(o..e))
        .ok_or_else(|| format!("texture dictionary is cut short at byte {o}"))
}
fn rd32(d: &[u8], o: usize) -> Result<u32> {
    Ok(u32::from_le_bytes(bytes(d, o, 4)?.try_into().unwrap()))
}
fn rd16(d: &[u8], o: usize) -> Result<u16> {
    Ok(u16::from_le_bytes(bytes(d, o, 2)?.try_into().unwrap()))
}

fn expand(v: u32, bits: u32) -> u8 {
    (match bits {
        5 => (v << 3) | (v >> 2),
        6 => (v << 2) | (v >> 4),
        _ => v * 17,
    }) as u8
}

fn rgb565(c: u16) -> [u8; 3] {
    let c = u32::from(c);
    [expand((c >> 11) & 31, 5), expand((c >> 5) & 63, 6), expand(c & 31, 5)]
}

// Colour half of a DXT block (shared by DXT1/3/5): 16 RGB triples and whether each texel is opaque.
fn dxt_colours(blk: &[u8], dxt1: bool) -> ([[u8; 3]; 16], [bool; 16]) {
    let c0 = u16::from_le_bytes([blk[0], blk[1]]);
    let c1 = u16::from_le_bytes([blk[2], blk[3]]);
    let mut p = [rgb565(c0), rgb565(c1), [0; 3], [0; 3]];
    let four = c0 > c1 || !dxt1;
    for k in 0..3 {
        let (a, b) = (u32::from(p[0][k]), u32::from(p[1][k]));
        if four {
            p[2][k] = ((2 * a + b) / 3) as u8;
            p[3][k] = ((a + 2 * b) / 3) as u8;
        } else {
            p[2][k] = ((a + b) / 2) as u8;
        }
    }
    let bits = crate::rd32(blk, 4);
    let code = |i: usize| ((bits >> (2 * i)) & 3) as usize;
    (std::array::from_fn(|i| p[code(i)]), std::array::from_fn(|i| !(dxt1 && !four && code(i) == 3)))
}

fn decode_dxt(data: &[u8], w: usize, h: usize, kind: u8) -> Result<ImageRGBA> {
    let block_bytes = if kind == 1 { 8 } else { 16 };
    let (bw, bh) = (w.div_ceil(4), h.div_ceil(4));
    if data.len() < bw * bh * block_bytes {
        return Err("compressed pixel data is shorter than the image needs".into());
    }
    let mut img = ImageRGBA::new(w as u32, h as u32);
    for (n, blk) in data.chunks_exact(block_bytes).take(bw * bh).enumerate() {
        let (bx, by) = (n % bw, n / bw);
        let (rgb, opaque) = dxt_colours(if kind == 1 { blk } else { &blk[8..] }, kind == 1);
        let mut a = [255u8; 16];
        match kind {
            3 => {
                for (i, v) in a.iter_mut().enumerate() {
                    *v = expand(u32::from(blk[i / 2] >> (4 * (i & 1))) & 15, 4);
                }
            }
            5 => {
                let (x, y) = (u32::from(blk[0]), u32::from(blk[1]));
                let mut al = [0u32; 8];
                al[0] = x;
                al[1] = y;
                if x > y {
                    for k in 1..=6 {
                        al[k as usize + 1] = ((7 - k) * x + k * y) / 7;
                    }
                } else {
                    for k in 1..=4 {
                        al[k as usize + 1] = ((5 - k) * x + k * y) / 5;
                    }
                    al[7] = 255;
                }
                let bits = (0..6).fold(0u64, |v, i| v | u64::from(blk[2 + i]) << (8 * i));
                for (i, v) in a.iter_mut().enumerate() {
                    *v = al[((bits >> (3 * i)) & 7) as usize] as u8;
                }
            }
            _ => {
                for (i, v) in a.iter_mut().enumerate() {
                    *v = if opaque[i] { 255 } else { 0 };
                }
            }
        }
        super::codec::put_block(&mut img, bx * 4, by * 4, &std::array::from_fn(|i| [rgb[i][0], rgb[i][1], rgb[i][2], a[i]]));
    }
    Ok(img)
}

// One level of a PC texture.
fn level_image(s: &[u8], w: usize, h: usize, tex: &Texture, pal: &[u8], depth: u8) -> Result<ImageRGBA> {
    const SHORT: &str = "pixel data is shorter than the image needs";
    let (f, pal_type, n) = (tex.d3d_format, (tex.raster_flags >> 13) & 3, w * h);
    let bad = |what: &str| format!("texture '{}': {what}", tex.name);
    Ok(match f {
        0x3154_5844 => decode_dxt(s, w, h, 1)?, // 'DXT1'
        0x3354_5844 => decode_dxt(s, w, h, 3)?,
        0x3554_5844 => decode_dxt(s, w, h, 5)?,
        0x3254_5844 | 0x3454_5844 => return Err(bad("DXT2/DXT4 (premultiplied alpha) is not supported")),
        _ => {
            // The data must be there before the image is allocated.
            let need = if pal_type != 0 {
                if pal_type != 1 && depth == 4 { n.div_ceil(2) } else { n }
            } else {
                match f {
                    21 | 22 => n * 4,
                    23..=26 | 51 => n * 2,
                    50 => n,
                    _ => return Err(bad(&format!("unsupported Direct3D format {f}"))),
                }
            };
            if s.len() < need {
                return Err(bad(if pal_type != 0 { "palette indices are cut short" } else { SHORT }));
            }
            let mut img = ImageRGBA::new(w as u32, h as u32);
            for (i, px) in img.pixels.chunks_exact_mut(4).enumerate() {
                let rgba: [u8; 4] = if pal_type != 0 {
                    let four = pal_type != 1 && depth == 4;
                    let idx = if !four {
                        usize::from(s[i])
                    } else {
                        // Low nibble first, except for palette type 3.
                        let high = (i & 1 == 1) != (pal_type == 3);
                        usize::from(if high { s[i / 2] >> 4 } else { s[i / 2] & 15 })
                    };
                    let c = pal.get(4 * idx..4 * idx + 4).ok_or_else(|| bad("palette index out of range"))?;
                    [c[2], c[1], c[0], c[3]]
                } else {
                    match f {
                        21 | 22 => [s[4 * i + 2], s[4 * i + 1], s[4 * i], if f == 21 { s[4 * i + 3] } else { 255 }],
                        23..=26 => {
                            let v = u16::from_le_bytes([s[2 * i], s[2 * i + 1]]);
                            let c = u32::from(v);
                            let five = |shift: u32| expand((c >> shift) & 31, 5);
                            let four = |shift: u32| expand((c >> shift) & 15, 4);
                            match f {
                                23 => {
                                    let [r, g, b] = rgb565(v);
                                    [r, g, b, 255]
                                }
                                24 => [five(10), five(5), five(0), 255],
                                25 => [five(10), five(5), five(0), if c & 0x8000 != 0 { 255 } else { 0 }],
                                _ => [four(8), four(4), four(0), four(12)],
                            }
                        }
                        50 => [s[i], s[i], s[i], 255],
                        _ => [s[2 * i], s[2 * i], s[2 * i], s[2 * i + 1]],
                    }
                };
                px.copy_from_slice(&rgba);
            }
            img
        }
    })
}

/// The texture with the smaller levels and the DXT data of its file (`d`, that `read` gave it from). DXT3 becomes DXT5: its colours
/// stay, only the alpha is written the other way.
pub fn picture(d: &[u8], tex: &Texture) -> Picture {
    let mut out = Picture::from(tex.image.clone());
    if tex.first_level.is_empty() {
        out.mips = super::ps2::smaller_levels(d, tex.native.start + 12, tex.native.end);
        out.single = out.mips.is_empty();
        return out;
    }
    let (w, h) = (tex.image.width, tex.image.height);
    // the data of every level, as long as each follows the one before
    let mut stored = vec![&d[tex.first_level.clone()]];
    let mut at = tex.first_level.end;
    for _ in 1..tex.levels {
        let Some(size) = rd32(d, at).ok().filter(|&s| s > 0) else { break };
        let Some(data) = d.get(at + 4..(at + 4).saturating_add(size as usize)).filter(|_| at + 4 + size as usize <= tex.native.end) else { break };
        stored.push(data);
        at += 4 + size as usize;
    }
    let sizes = std::iter::successors(Some((w, h)), |&s| Some(half(s)));
    let (wide, convert): (bool, fn(&[u8]) -> Vec<u8>) = match tex.d3d_format {
        0x3154_5844 => (false, <[u8]>::to_vec),
        0x3354_5844 => (true, super::codec::dxt3_to_dxt5),
        0x3554_5844 => (true, <[u8]>::to_vec),
        _ => {
            let palette = if (tex.raster_flags >> 13) & 3 == 0 { &[][..] } else { &d[tex.native.start + 24 + 88..tex.first_level.start - 4] };
            let depth = d[tex.native.start + 24 + 84];
            out.mips = stored.iter().zip(sizes).skip(1).map_while(|(s, (w, h))| level_image(s, w as usize, h as usize, tex, palette, depth).ok()).collect();
            return out;
        }
    };
    if w % 4 != 0 || h % 4 != 0 {
        return out; // the databases hold such sizes without DXT
    }
    let whole = |(s, size): (&&[u8], (u32, u32))| s.get(..dxt_level_size(wide, size)).map(convert);
    out.dxt = Some(Dxt { dxt5: wide, levels: stored.iter().zip(sizes).map_while(whole).collect() }).filter(|x| !x.levels.is_empty());
    out
}

/// Name and picture of every texture.
pub fn pictures(d: &[u8]) -> Result<Vec<(String, Picture)>> {
    Ok(read(d)?.textures.into_iter().map(|t| (t.name.clone(), picture(d, &t))).collect())
}

pub fn read(d: &[u8]) -> Result<Dictionary> {
    let mut out = Dictionary::default();
    if d.len() < 28 || rd32(d, 0)? != 0x16 {
        return Err("not a texture dictionary (no 0x16 chunk at byte 0)".into());
    }
    let mut p = 12;
    if rd32(d, p)? != 0x01 {
        return Err("texture dictionary has no struct".into());
    }
    let count = rd16(d, p + 12)?;
    p += 12 + rd32(d, p + 4)? as usize;
    for t in 0..count {
        if rd32(d, p)? != 0x15 {
            return Err(format!("texture {t} is not a native texture chunk"));
        }
        let end = p + 12 + rd32(d, p + 4)? as usize;
        if end > d.len() {
            return Err(format!("texture {t} runs past the end of the file"));
        }
        let b = p + 24; // body of the struct inside the native texture
        let platform = rd32(d, b)?;
        if platform == super::ps2::PLATFORM {
            out.textures.push(Texture { native: p..end, ..super::ps2::read(d, p + 12, end)? });
            p = end;
            continue;
        }
        if platform != 8 && platform != 9 {
            return Err(format!("texture {t} is not a Direct3D 8 or 9 texture (platform {platform})"));
        }
        let name_at = |o: usize| -> Result<String> {
            Ok(String::from_utf8_lossy(bytes(d, o, 32)?.split(|&c| c == 0).next().unwrap_or(&[])).into_owned())
        };
        let mut tex = Texture {
            name: name_at(b + 8)?,
            mask: name_at(b + 40)?,
            raster_flags: rd32(d, b + 72)?,
            d3d_format: rd32(d, b + 76)?,
            ..Default::default()
        };
        let (w, h) = (usize::from(rd16(d, b + 80)?), usize::from(rd16(d, b + 82)?));
        let info = bytes(d, b + 84, 4)?;
        let (depth, levels) = (info[0], info[1]);
        // Direct3D 9 stores a format code and a flags byte; Direct3D 8 stores "has alpha" in the format's place and
        // the DXT number in the last byte, and its pixel format follows from the raster flags (DECISIONS 56).
        if platform == 9 {
            tex.has_alpha = info[3] & 1 != 0;
        } else {
            tex.has_alpha = tex.d3d_format != 0;
            tex.d3d_format = match info[3] {
                1 => 0x3154_5844,
                3 => 0x3354_5844,
                5 => 0x3554_5844,
                0 => match tex.raster_flags & 0x0F00 {
                    0x0100 => 25, // 1555
                    0x0200 => 23, // 565
                    0x0300 => 26, // 4444
                    0x0400 => 50, // luminance
                    0x0500 => 21, // 8888
                    0x0600 => 22, // 888
                    0x0A00 => 24, // 555
                    other => return Err(format!("texture '{}': unsupported raster format 0x{other:X}", tex.name)),
                },
                other => return Err(format!("texture '{}': unsupported compression {other}", tex.name)),
            };
        }
        if w == 0 || h == 0 || levels < 1 {
            return Err(format!("texture '{}' has no pixels", tex.name));
        }
        let pal_type = (tex.raster_flags >> 13) & 3;
        let mut q = b + 88;
        let mut pal: &[u8] = &[];
        if pal_type != 0 {
            let pal_bytes = if pal_type == 1 { 1024 } else if depth == 4 { 64 } else { 128 };
            if q + pal_bytes > end {
                return Err(format!("palette of '{}' is cut short", tex.name));
            }
            pal = bytes(d, q, pal_bytes)?;
            q += pal_bytes;
        }
        let size0 = rd32(d, q)? as usize;
        let data0 = q + 4;
        if data0.checked_add(size0).is_none_or(|e| e > end) {
            return Err(format!("pixel data of '{}' runs past its chunk", tex.name));
        }
        let s = &d[data0..data0 + size0];
        tex.first_level = data0..data0 + size0;
        tex.native = p..end;
        tex.levels = levels;
        tex.image = level_image(s, w, h, &tex, pal, depth)?;
        out.textures.push(tex);
        p = end;
    }
    Ok(out)
}
