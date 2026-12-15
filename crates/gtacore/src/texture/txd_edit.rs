//! Edits a PC or PS2 texture dictionary: rename, remove, replace and (PC only) add textures. Textures that are not
//! touched keep their bytes. Xbox dictionaries are refused (DECISIONS 79, 80).
use super::codec::encode_dxt_level;
use super::ps2;
use super::ImageRGBA;
use crate::{rd32, Result};

const STRUCT: u32 = 0x01;
const STRING: u32 = 0x02;
const EXTENSION: u32 = 0x03;
const NATIVE: u32 = 0x15;
const DICTIONARY: u32 = 0x16;
// Offsets inside a native texture chunk: chunk header 12, struct header 12, then the struct.
const BODY: usize = 24;
const NAME: usize = BODY + 8;

pub struct Editor {
    version: u32,
    device: u16,
    textures: Vec<Vec<u8>>,
    /// The dictionary's own extension, then whatever follows the dictionary in the file.
    extension: Vec<u8>,
    trailer: Vec<u8>,
}

fn chunk(kind: u32, version: u32, body: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(12 + body.len());
    for word in [kind, body.len() as u32, version] {
        out.extend(word.to_le_bytes());
    }
    out.extend_from_slice(body);
    out
}

// The end of the chunk of `kind` at `at`, if it lies inside the data.
fn chunk_end(data: &[u8], at: usize, kind: u32) -> Result<usize> {
    if at.checked_add(12).is_none_or(|e| e > data.len()) || rd32(data, at) != kind {
        return Err("the texture dictionary is damaged".into());
    }
    (at + 12).checked_add(rd32(data, at + 4) as usize).filter(|&e| e <= data.len()).ok_or_else(|| "the texture dictionary is cut short".into())
}

fn is_ps2(texture: &[u8]) -> bool {
    rd32(texture, BODY) == ps2::PLATFORM
}

// Where a PS2 texture's name chunk starts and ends: it follows the platform struct.
fn ps2_name(texture: &[u8]) -> Result<(usize, usize)> {
    let at = chunk_end(texture, 12, STRUCT)?;
    Ok((at, chunk_end(texture, at, STRING)?))
}

fn name_of(texture: &[u8]) -> String {
    let field = if is_ps2(texture) {
        ps2_name(texture).map_or(&[][..], |(at, end)| &texture[at + 12..end])
    } else {
        &texture[NAME..NAME + 32]
    };
    String::from_utf8_lossy(field.split(|&c| c == 0).next().unwrap_or_default()).into_owned()
}

fn name_field(name: &str) -> Result<[u8; 32]> {
    if name.is_empty() || name.len() > 31 || !name.bytes().all(|c| c.is_ascii_graphic() || c == b' ') {
        return Err(format!("'{name}': a texture name has 1 to 31 plain characters"));
    }
    let mut field = [0u8; 32];
    field[..name.len()].copy_from_slice(name.as_bytes());
    Ok(field)
}

fn half(img: &ImageRGBA) -> ImageRGBA {
    let mut out = ImageRGBA::new((img.width / 2).max(1), (img.height / 2).max(1));
    let (w, out_w) = (img.width as usize, out.width as usize);
    for (i, px) in out.pixels.chunks_exact_mut(4).enumerate() {
        let (x, y) = (i % out_w * 2, i / out_w * 2);
        let (x1, y1) = ((x + 1).min(w - 1), (y + 1).min(img.height as usize - 1));
        for (c, v) in px.iter_mut().enumerate() {
            let sum: u32 = [(x, y), (x1, y), (x, y1), (x1, y1)].iter().map(|&(x, y)| u32::from(img.pixels[(y * w + x) * 4 + c])).sum();
            *v = ((sum + 2) / 4) as u8;
        }
    }
    out
}

struct Layout<'a> {
    platform: u32,
    filter: u32,
    name: &'a [u8],
    mask: &'a [u8],
    compressed: bool,
    mipmaps: bool,
}

// The struct of a Direct3D native texture holding `image`.
fn encode(image: &ImageRGBA, l: &Layout) -> Result<Vec<u8>> {
    let (w, h) = (image.width, image.height);
    let smallest = if l.compressed { 4 } else { 1 };
    if !image.valid() || ![w, h].iter().all(|&s| s.is_power_of_two() && (smallest..=4096).contains(&s)) {
        return Err(format!("{w} x {h}: width and height must be powers of two from {smallest} to 4096"));
    }
    let alpha = image.has_alpha();
    let mut levels = vec![image.clone()];
    while l.mipmaps {
        let last = &levels[levels.len() - 1];
        if last.width.min(last.height) <= smallest {
            break;
        }
        let next = half(last);
        levels.push(next);
    }
    // raster format, Direct3D format, depth, compression number
    let (mut raster, format, depth, dxt): (u32, u32, u8, u8) = match (l.compressed, alpha) {
        (true, false) => (0x0200, 0x3154_5844, 16, 1),
        (true, true) => (0x0300, 0x3554_5844, 16, 5),
        (false, true) => (0x0500, 21, 32, 0),
        (false, false) => (0x0600, 22, 32, 0),
    };
    if levels.len() > 1 {
        raster |= 0x8000;
    }
    let mut out = Vec::new();
    out.extend(l.platform.to_le_bytes());
    out.extend(l.filter.to_le_bytes());
    out.extend_from_slice(l.name);
    out.extend_from_slice(l.mask);
    out.extend(raster.to_le_bytes());
    // Direct3D 8 keeps "has alpha" where Direct3D 9 keeps the format, and the DXT number in the last byte.
    out.extend(if l.platform == 8 { u32::from(alpha) } else { format }.to_le_bytes());
    out.extend((w as u16).to_le_bytes());
    out.extend((h as u16).to_le_bytes());
    let last = if l.platform == 8 { dxt } else { u8::from(alpha) | if l.compressed { 8 } else { 0 } };
    out.extend([depth, levels.len() as u8, 4, last]);
    for level in &levels {
        let data = if l.compressed {
            encode_dxt_level(level, alpha)
        } else {
            level.pixels.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0], if alpha { p[3] } else { 255 }]).collect()
        };
        out.extend((data.len() as u32).to_le_bytes());
        out.extend(data);
    }
    Ok(out)
}

impl Editor {
    pub fn open(data: &[u8]) -> Result<Editor> {
        let end = chunk_end(data, 0, DICTIONARY)?;
        let head = chunk_end(data, 12, STRUCT)?;
        if head < 28 || head > end {
            return Err("the texture dictionary has no struct".into());
        }
        let count = u16::from_le_bytes([data[24], data[25]]);
        let mut at = head;
        let mut textures = Vec::new();
        for _ in 0..count {
            let next = chunk_end(data, at, NATIVE)?;
            if next > end || next - at < BODY + 4 {
                return Err("a texture of the dictionary is cut short".into());
            }
            let texture = &data[at..next];
            if is_ps2(texture) {
                ps2_name(texture)?;
            } else if !matches!(rd32(texture, BODY), 8 | 9) {
                return Err("only PC and PS2 texture dictionaries can be edited".into());
            } else if texture.len() < BODY + 88 {
                return Err("a texture of the dictionary is cut short".into());
            }
            textures.push(texture.to_vec());
            at = next;
        }
        Ok(Editor {
            version: rd32(data, 8),
            device: u16::from_le_bytes([data[26], data[27]]),
            textures,
            extension: data[at..end].to_vec(),
            trailer: data[end..].to_vec(),
        })
    }

    pub fn write(&self) -> Vec<u8> {
        let mut head = (self.textures.len() as u16).to_le_bytes().to_vec();
        head.extend(self.device.to_le_bytes());
        let mut body = chunk(STRUCT, self.version, &head);
        for texture in &self.textures {
            body.extend_from_slice(texture);
        }
        body.extend_from_slice(&self.extension);
        let mut out = chunk(DICTIONARY, self.version, &body);
        out.extend_from_slice(&self.trailer);
        out
    }

    pub fn names(&self) -> Vec<String> {
        self.textures.iter().map(|t| name_of(t)).collect()
    }

    // A name no other texture of the dictionary has; `except` is the one being renamed.
    fn free_name(&self, name: &str, except: Option<usize>) -> Result<[u8; 32]> {
        let field = name_field(name)?;
        let taken = self.names().iter().enumerate().any(|(i, n)| Some(i) != except && n.eq_ignore_ascii_case(name));
        if taken {
            return Err(format!("there is already a texture called '{name}'"));
        }
        Ok(field)
    }

    fn check(&self, index: usize) -> Result<()> {
        if index < self.textures.len() { Ok(()) } else { Err("no such texture".into()) }
    }

    pub fn rename(&mut self, index: usize, name: &str) -> Result<()> {
        self.check(index)?;
        let field = self.free_name(name, Some(index))?;
        let old = &self.textures[index];
        if !is_ps2(old) {
            self.textures[index][NAME..NAME + 32].copy_from_slice(&field);
            return Ok(());
        }
        // PS2 keeps the name in a string chunk padded to four bytes.
        let (at, end) = ps2_name(old)?;
        let text = &field[..(name.len() + 1).next_multiple_of(4).min(field.len())];
        let mut inner = old[12..at].to_vec();
        inner.extend(chunk(STRING, self.version, text));
        inner.extend_from_slice(&old[end..]);
        self.textures[index] = chunk(NATIVE, self.version, &inner);
        Ok(())
    }

    pub fn remove(&mut self, index: usize) -> Result<()> {
        self.check(index)?;
        self.textures.remove(index);
        Ok(())
    }

    /// New pixels under the same name, mask and filter. A compressed or palette texture becomes DXT1 or DXT5 (by the
    /// new image's alpha), an uncompressed one 32 bits; mip levels are made again if there were any.
    pub fn replace(&mut self, index: usize, image: &ImageRGBA) -> Result<()> {
        self.check(index)?;
        if is_ps2(&self.textures[index]) {
            // Written over the old pixels: same size, format and mip levels.
            let mut levels = vec![image.clone()];
            while levels.len() < 12 && levels[levels.len() - 1].width.min(levels[levels.len() - 1].height) > 1 {
                let next = half(&levels[levels.len() - 1]);
                levels.push(next);
            }
            let mut texture = self.textures[index].clone();
            ps2::write(&mut texture, &levels)?;
            self.textures[index] = texture;
            return Ok(());
        }
        let old = &self.textures[index];
        let platform = rd32(old, BODY);
        let raster = rd32(old, BODY + 72);
        let last = old[BODY + 87];
        let palette = raster & 0x6000 != 0;
        let dxt = if platform == 9 { last & 8 != 0 } else { last != 0 };
        let layout = Layout {
            platform,
            filter: rd32(old, BODY + 4),
            name: &old[NAME..NAME + 32],
            mask: &old[NAME + 32..NAME + 64],
            compressed: dxt || palette,
            mipmaps: old[BODY + 85] > 1,
        };
        let body = encode(image, &layout)?;
        let mut inner = chunk(STRUCT, self.version, &body);
        // Keep the texture's own extension.
        inner.extend_from_slice(&old[chunk_end(old, 12, STRUCT)?..]);
        self.textures[index] = chunk(NATIVE, self.version, &inner);
        Ok(())
    }

    /// A new DXT1 or DXT5 texture with mip levels, at the end of the dictionary.
    pub fn add(&mut self, name: &str, image: &ImageRGBA) -> Result<()> {
        if self.textures.iter().any(|t| is_ps2(t)) {
            return Err("textures cannot be added to a PS2 dictionary, only replaced, renamed and removed".into());
        }
        let field = self.free_name(name, None)?;
        if self.textures.len() >= usize::from(u16::MAX) {
            return Err("the dictionary is full".into());
        }
        let layout = Layout {
            platform: self.textures.first().map_or(9, |t| rd32(t, BODY)),
            filter: 0x1106, // trilinear, wrapping both ways
            name: &field,
            mask: &[0; 32],
            compressed: true,
            mipmaps: true,
        };
        let mut inner = chunk(STRUCT, self.version, &encode(image, &layout)?);
        inner.extend(chunk(EXTENSION, self.version, &[]));
        self.textures.push(chunk(NATIVE, self.version, &inner));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::texture::txd;

    fn empty() -> Vec<u8> {
        let v = 0x1803_FFFF;
        let mut body = chunk(STRUCT, v, &[0, 0, 2, 0]);
        body.extend(chunk(EXTENSION, v, &[]));
        chunk(DICTIONARY, v, &body)
    }

    fn solid(size: u32, rgba: [u8; 4]) -> ImageRGBA {
        let mut img = ImageRGBA::new(size, size);
        img.pixels.chunks_exact_mut(4).for_each(|p| p.copy_from_slice(&rgba));
        img
    }

    #[test]
    fn adds_renames_replaces_and_removes() {
        let mut e = Editor::open(&empty()).unwrap();
        assert_eq!(e.write(), empty());
        e.add("one", &solid(8, [255, 0, 0, 255])).unwrap();
        e.add("two", &solid(16, [0, 255, 0, 0])).unwrap();
        assert!(e.add("ONE", &solid(8, [0; 4])).is_err());
        assert!(e.add("odd", &solid(12, [0; 4])).is_err());
        let first = e.textures[0].clone();
        e.rename(1, "second").unwrap();
        assert!(e.rename(1, "one").is_err());
        e.replace(1, &solid(32, [0, 0, 255, 255])).unwrap();

        let d = txd::read(&e.write()).unwrap();
        assert_eq!(d.textures.len(), 2);
        assert_eq!((d.textures[0].name.as_str(), d.textures[1].name.as_str()), ("one", "second"));
        assert_eq!(&d.textures[0].image.pixels[..4], [255, 0, 0, 255]);
        assert_eq!((d.textures[1].image.width, d.textures[1].has_alpha), (32, false));
        assert_eq!(&d.textures[1].image.pixels[..4], [0, 0, 255, 255]);
        assert_eq!(e.textures[0], first, "an untouched texture keeps its bytes");

        e.remove(0).unwrap();
        assert_eq!(Editor::open(&e.write()).unwrap().names(), ["second"]);
    }
}
