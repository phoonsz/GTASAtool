//! PS2 native textures inside a TXD (platform "PS2\0"). Only the first mip level is decoded.
//! Level 0 and the palette each sit behind an 80 byte GIF upload packet; the packet's TRXREG size says whether the
//! indices are swizzled (upload is half the width and height of the texture).
use super::txd::Texture;
use super::ImageRGBA;
use crate::Result;

pub const PLATFORM: u32 = 0x0032_5350;
const GIF: usize = 80;

fn chunk(d: &[u8], p: usize, end: usize) -> Result<(usize, usize)> {
    let head = p.checked_add(12).filter(|&e| e <= end).ok_or("PS2 texture chunk is cut short")?;
    let e = head.checked_add(crate::rd32(d, p + 4) as usize).filter(|&e| e <= end).ok_or("PS2 texture chunk runs past its parent")?;
    Ok((head, e))
}

fn text(s: &[u8]) -> String {
    String::from_utf8_lossy(s.split(|&c| c == 0).next().unwrap_or(&[])).into_owned()
}

// Where the 8 bit index of pixel (x, y) is stored in a swizzled image `w` wide.
fn swizzled_at(x: usize, y: usize, w: usize) -> usize {
    let block = (y & !0xF) * w + (x & !0xF) * 2;
    let row = (((y & !3) >> 1) + (y & 1)) & 7;
    let swap = (((y + 2) >> 2) & 1) * 4;
    block + row * w * 2 + ((x + swap) & 7) * 4 + ((y >> 1) & 1) + ((x >> 2) & 2)
}

// GS alpha runs 0..128.
fn colour(c: &[u8]) -> [u8; 4] {
    [c[0], c[1], c[2], (u32::from(c[3]) * 255 / 128).min(255) as u8]
}

/// What the levels of a texture share.
struct Raster<'a> {
    width: usize,
    height: usize,
    depth: usize,
    format: u32,
    name: String,
    mask: String,
    /// The upload packets of the levels, one after the other, then the palette's.
    data: &'a [u8],
    /// Where the palette's packet begins.
    pixel_bytes: usize,
}

/// `p..end` is the body of one native texture chunk (0x15).
fn raster(d: &[u8], p: usize, end: usize) -> Result<Raster<'_>> {
    let (_, platform_end) = chunk(d, p, end)?;
    let (name_at, name_end) = chunk(d, platform_end, end)?;
    let (mask_at, mask_end) = chunk(d, name_end, end)?;
    let (outer, outer_end) = chunk(d, mask_end, end)?;
    let (info, info_end) = chunk(d, outer, outer_end)?;
    let (data, data_end) = chunk(d, info_end, outer_end)?;
    let name = text(&d[name_at..name_end]);
    let bad = |what: &str| format!("texture '{name}': {what}");
    if info_end - info < 64 {
        return Err(bad("raster header is too short"));
    }
    let word = |i: usize| crate::rd32(d, info + 4 * i) as usize;
    let (w, h, depth, format) = (word(0), word(1), word(2), crate::rd32(d, info + 12));
    let pixel_bytes = word(12);
    if w == 0 || h == 0 || w > 4096 || h > 4096 {
        return Err(bad("implausible size"));
    }
    if format & 0x0002_0000 == 0 {
        return Err(bad("raster without GIF packets is not supported"));
    }
    // 8888 colours, or 1555 in a palette.
    let short_palette = format & 0x0F00 == 0x0100 && depth != 32;
    if !matches!(depth, 4 | 8 | 32) || (format & 0x0F00 != 0x0500 && !short_palette) {
        return Err(bad(&format!("unsupported PS2 raster format 0x{format:X}, depth {depth}")));
    }
    Ok(Raster { width: w, height: h, depth, format, mask: text(&d[mask_at..mask_end]), name, data: &d[data..data_end], pixel_bytes })
}

/// The level of `w` x `h` whose packet is at `at`.
fn level(r: &Raster, at: usize, w: usize, h: usize) -> Result<ImageRGBA> {
    let bad = |what: &str| format!("texture '{}': {what}", r.name);
    let depth = r.depth;
    let short_palette = r.format & 0x0F00 == 0x0100 && depth != 32;
    let s = r.data.get(at..).filter(|s| s.len() >= GIF).ok_or_else(|| bad("pixel data is cut short"))?;
    // TRXREG width and height inside the upload packet. A swizzled image is uploaded at half the size of its storage
    // area, which small textures pad (a 16x16 one is stored 32 wide: radar icons in hud.txd).
    let (uw, uh) = (crate::rd32(s, 32) as usize, crate::rd32(s, 36) as usize);
    let swizzled = depth != 32 && (uw, uh) != (w, h) && uw <= 2048 && uh <= 2048 && 2 * uw >= w && 2 * uh >= h;
    let (sw, sh) = if swizzled { (2 * uw, 2 * uh) } else { (w, h) };
    if swizzled && (sw % 16 != 0 || sh < 4) {
        return Err(bad("swizzled image smaller than a block"));
    }
    let need = (sw * sh * depth).div_ceil(8);
    let pixels = s.get(GIF..GIF + need).ok_or_else(|| bad("pixel data is cut short"))?;

    let mut image = ImageRGBA::new(w as u32, h as u32);
    if depth == 32 {
        for (out, c) in image.pixels.chunks_exact_mut(4).zip(pixels.chunks_exact(4)) {
            out.copy_from_slice(&colour(c));
        }
    } else {
        let entries = 1usize << depth;
        let at = r.pixel_bytes.checked_add(GIF).ok_or_else(|| bad("bad pixel size"))?;
        let entry = if short_palette { 2 } else { 4 };
        let pal = r.data.get(at..at + entry * entries).ok_or_else(|| bad("palette is cut short"))?;
        // Indices as one byte each, in stored order (low nibble first).
        let stored: Vec<u8> = if depth == 8 { pixels.to_vec() } else { pixels.iter().flat_map(|&b| [b & 15, b >> 4]).collect() };
        for (i, out) in image.pixels.chunks_exact_mut(4).enumerate() {
            let from = if swizzled { swizzled_at(i % w, i / w, sw) } else { i };
            let mut idx = usize::from(*stored.get(from).ok_or_else(|| bad("swizzled index out of range"))?);
            if depth == 8 {
                idx = (idx & 0xE7) | ((idx & 0x08) << 1) | ((idx & 0x10) >> 1); // CLUT order
            }
            out.copy_from_slice(&if short_palette {
                let v = crate::rd16(pal, 2 * idx);
                let five = |s: u16| (u32::from((v >> s) & 31) * 255 / 31) as u8;
                [five(0), five(5), five(10), if v & 0x8000 != 0 { 255 } else { 0 }]
            } else {
                colour(&pal[4 * idx..4 * idx + 4])
            });
        }
    }
    Ok(image)
}

pub(super) fn read(d: &[u8], p: usize, end: usize) -> Result<Texture> {
    let r = raster(d, p, end)?;
    let image = level(&r, 0, r.width, r.height)?;
    Ok(Texture {
        has_alpha: image.has_alpha(),
        name: r.name,
        mask: r.mask,
        image,
        d3d_format: 21, // reported as the 8888 it is decoded to
        raster_flags: r.format,
        ..Default::default()
    })
}

/// The levels after the first one, as far as the file has them.
pub(super) fn smaller_levels(d: &[u8], p: usize, end: usize) -> Vec<ImageRGBA> {
    let Ok(r) = raster(d, p, end) else { return Vec::new() };
    // how long a level is stands in its packet
    let after = |at: usize| Some(at + GIF + (crate::rd32(r.data.get(at..at + GIF)?, 64) as usize & 0x7FFF) * 16);
    let (mut out, mut size, mut at) = (Vec::new(), (r.width as u32, r.height as u32), 0);
    while size != (1, 1) {
        let Some(next) = after(at).filter(|&n| n + GIF < r.pixel_bytes) else { break };
        (at, size) = (next, super::picture::half(size));
        // some small textures end their chain with an empty packet
        if after(at).is_none_or(|n| n <= at + GIF || n > r.pixel_bytes) {
            break;
        }
        let Ok(image) = level(&r, at, size.0 as usize, size.1 as usize) else { break };
        out.push(image);
    }
    out
}

// Stored GS alpha for a decoded one; the inverse of `colour`.
fn gs(c: [u8; 4]) -> [u8; 4] {
    [c[0], c[1], c[2], (u32::from(c[3]) * 128).div_ceil(255) as u8]
}

// The PS2 order of an 8 bit palette: index bits 3 and 4 swapped (its own inverse).
fn clut(i: usize) -> usize {
    (i & 0xE7) | ((i & 0x08) << 1) | ((i & 0x10) >> 1)
}

// At most `count` colours for the image: its own when they fit, otherwise by median cut.
fn palette_for(pixels: &[[u8; 4]], count: usize) -> Vec<[u8; 4]> {
    let mut own = pixels.to_vec();
    own.sort_unstable();
    own.dedup();
    if own.len() <= count {
        return own;
    }
    // The widest channel of a box and how wide it is.
    let spread = |b: &[[u8; 4]]| {
        (0..4)
            .map(|c| {
                let (low, high) = b.iter().fold((255, 0), |(l, h): (u8, u8), p| (l.min(p[c]), h.max(p[c])));
                (high.saturating_sub(low), c)
            })
            .max()
            .unwrap_or_default()
    };
    let mut boxes = vec![pixels.to_vec()];
    while boxes.len() < count {
        // Cut the box whose widest channel, weighted by how many pixels it holds, is the largest.
        let pick = (0..boxes.len())
            .map(|i| (u64::from(spread(&boxes[i]).0) * boxes[i].len() as u64, i))
            .max()
            .filter(|&(weight, _)| weight > 0);
        let Some((_, i)) = pick else { break };
        let (_, channel) = spread(&boxes[i]);
        let mut low = boxes.swap_remove(i);
        low.sort_unstable_by_key(|p| p[channel]);
        // Both halves keep pixels, and equal values stay together.
        let middle = low[low.len() / 2][channel];
        let mut at = low.partition_point(|p| p[channel] < middle);
        if at == 0 {
            at = low.partition_point(|p| p[channel] <= middle);
        }
        let high = low.split_off(at);
        boxes.push(low);
        boxes.push(high);
    }
    boxes
        .iter()
        .map(|b| std::array::from_fn(|c| ((b.iter().map(|p| u64::from(p[c])).sum::<u64>() + b.len() as u64 / 2) / b.len() as u64) as u8))
        .collect()
}

fn nearest(palette: &[[u8; 4]], p: [u8; 4]) -> usize {
    let error = |q: &[u8; 4]| (0..4).map(|c| (i32::from(p[c]) - i32::from(q[c])).pow(2)).sum::<i32>();
    (0..palette.len()).min_by_key(|&i| error(&palette[i])).unwrap_or(0)
}

/// Writes `levels` (the new image, then its halves) over the pixels and palette of a whole native texture chunk.
/// Sizes, packets and swizzling stay as they are, so the first image must have the texture's size.
pub(super) fn write(texture: &mut [u8], levels: &[ImageRGBA]) -> Result<()> {
    let end = texture.len();
    let (_, platform_end) = chunk(texture, 12, end)?;
    let (_, name_end) = chunk(texture, platform_end, end)?;
    let (_, mask_end) = chunk(texture, name_end, end)?;
    let (outer, outer_end) = chunk(texture, mask_end, end)?;
    let (info, info_end) = chunk(texture, outer, outer_end)?;
    let (data, data_end) = chunk(texture, info_end, outer_end)?;
    if info_end - info < 64 {
        return Err("raster header is too short".into());
    }
    let [w, h, depth, format, pixel_bytes, palette_bytes] = [0, 1, 2, 3, 12, 13].map(|i| crate::rd32(texture, info + 4 * i) as usize);
    if levels.first().is_none_or(|i| (i.width as usize, i.height as usize) != (w, h)) {
        return Err(format!("a PS2 texture keeps its size: use a {w} x {h} image"));
    }
    // A palette holds 32 bit colours or 16 bit ones (1555).
    let short_palette = depth != 32 && format & 0x0F00 == 0x0100;
    if !matches!(depth, 4 | 8 | 32) || (format & 0x0F00 != 0x0500 && !short_palette) || format & 0x0002_0000 == 0 {
        return Err(format!("writing PS2 raster format 0x{format:X}, depth {depth} is not supported"));
    }
    if pixel_bytes.checked_add(palette_bytes).and_then(|n| n.checked_add(data)).is_none_or(|e| e > data_end) {
        return Err("pixel data is cut short".into());
    }
    let five = |c: u8| (u32::from(c) * 31 + 127) / 255;
    // What a 1555 palette can hold.
    let hold = |p: [u8; 4]| {
        if !short_palette {
            return p;
        }
        let back = |c: u8| (five(c) * 255 / 31) as u8;
        [back(p[0]), back(p[1]), back(p[2]), if p[3] >= 128 { 255 } else { 0 }]
    };
    let colours = |i: &ImageRGBA| i.pixels.chunks_exact(4).map(|p| hold([p[0], p[1], p[2], p[3]])).collect::<Vec<_>>();
    let mut palette = if depth == 32 { Vec::new() } else { palette_for(&colours(&levels[0]), 1 << depth) };
    palette.iter_mut().for_each(|p| *p = hold(*p));

    let (mut at, mut level) = (0, 0);
    while at + GIF <= pixel_bytes {
        let head = data + at;
        let (uw, uh) = (crate::rd32(texture, head + 32) as usize, crate::rd32(texture, head + 36) as usize);
        let bytes = (crate::rd32(texture, head + 64) as usize & 0x7FFF) * 16;
        if level > 0 && bytes == 0 {
            break; // some small textures end their chain with an empty packet
        }
        let image = levels.get(level).ok_or("too few mip levels were made")?;
        let (lw, lh) = (image.width as usize, image.height as usize);
        let swizzled = depth != 32 && (uw, uh) != (lw, lh) && uw <= 2048 && uh <= 2048;
        let (sw, sh) = if swizzled { (2 * uw, 2 * uh) } else { (lw, lh) };
        if at + GIF + bytes > pixel_bytes || (sw * sh * depth).div_ceil(8) > bytes || (swizzled && (sw % 16 != 0 || sh < 4)) {
            return Err(format!("mip level {level} has a layout that cannot be written"));
        }
        let start = head + GIF;
        for (i, p) in colours(image).into_iter().enumerate() {
            let to = if swizzled { swizzled_at(i % lw, i / lw, sw) } else { i };
            if to >= sw * sh {
                return Err("swizzled index out of range".into());
            }
            match depth {
                32 => texture[start + 4 * to..start + 4 * to + 4].copy_from_slice(&gs(p)),
                8 => texture[start + to] = clut(nearest(&palette, p)) as u8,
                _ => {
                    let (byte, shift) = (start + to / 2, 4 * (to % 2));
                    texture[byte] = (texture[byte] & !(15 << shift)) | ((nearest(&palette, p) as u8) << shift);
                }
            }
        }
        at += GIF + bytes;
        level += 1;
    }
    if depth != 32 {
        let entry = if short_palette { 2 } else { 4 };
        if palette_bytes < GIF + (entry << depth) {
            return Err("palette is cut short".into());
        }
        let start = data + pixel_bytes + GIF;
        for i in 0..1usize << depth {
            let c = palette.get(i).copied().unwrap_or_default();
            let at = start + entry * i;
            if short_palette {
                let v = five(c[0]) | five(c[1]) << 5 | five(c[2]) << 10 | u32::from(c[3] >> 7) << 15;
                texture[at..at + 2].copy_from_slice(&(v as u16).to_le_bytes());
            } else {
                texture[at..at + 4].copy_from_slice(&gs(c));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn swizzle_is_a_permutation() {
        let (w, h) = (64, 32);
        let mut seen = vec![false; w * h];
        for y in 0..h {
            for x in 0..w {
                let at = swizzled_at(x, y, w);
                assert!(!seen[at]);
                seen[at] = true;
            }
        }
    }
}
