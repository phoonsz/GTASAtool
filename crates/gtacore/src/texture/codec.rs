//! Texture database pixel formats: sizes, RLE, decoding and encoding.
// Derived from MobileTexDBEditor by rod1onov98, https://github.com/rod1onov98/MobileTexDBEditor
// Copyright (c) 2026 rod1onov98, MIT License: see LICENSE-MobileTexDBEditor in the texture folder.
use super::text::Endian;
pub use super::dxt_enc::{dxt3_to_dxt5, encode_dxt1_with_holes, encode_dxt_level};
use super::dxt_enc::pack565;
use super::ImageRGBA;
use crate::Result;

pub const ENC_RGBA8888: u16 = 0x1401;
pub const ENC_RGBA4444: u16 = 0x8033;
pub const ENC_RGB565: u16 = 0x8363;
pub const ENC_DXT1: u16 = 0x83F0;
pub const ENC_DXT5: u16 = 0x83F3;
pub const ENC_RGBA5551: u16 = 0x8034; // GL_UNSIGNED_SHORT_5_5_5_1
pub const ENC_ETC1: u16 = 0x8D64; // GL_ETC1_RGB8_OES, 8 bytes per 4x4 block, no alpha
pub const ENC_PVRTC2_RGB: u16 = 0x8C01; // 1 bit per pixel in the name, 2bpp data
pub const ENC_PVRTC4_RGBA: u16 = 0x8C02;
pub const ENC_LA8: u16 = 0x190A; // GL_LUMINANCE_ALPHA, one byte each (wires in the Android gta3)

pub fn encoded_mip_size(encoding: u16, w: u32, h: u32) -> usize {
    let (wu, hu) = (w as usize, h as usize);
    let blocks = wu.div_ceil(4) * hu.div_ceil(4);
    match encoding {
        ENC_RGBA8888 => wu * hu * 4,
        ENC_RGB565 | ENC_RGBA4444 | ENC_RGBA5551 | ENC_LA8 => wu * hu * 2,
        ENC_DXT1 | ENC_ETC1 => blocks * 8,
        ENC_DXT5 => blocks * 16,
        // A PVRTC level is at least 8x8 pixels (4bpp) or 16x8 pixels (2bpp).
        ENC_PVRTC4_RGBA => wu.max(8) * hu.max(8) / 2,
        ENC_PVRTC2_RGB => wu.max(16) * hu.max(8) / 4,
        _ => 0,
    }
}

pub fn total_encoded_size(encoding: u16, mut w: u32, mut h: u32, has_mip_chain: bool, ps3: bool) -> usize {
    let mut total = encoded_mip_size(encoding, w, h);
    if !has_mip_chain || total == 0 {
        return total;
    }
    // Non-PS3 DXT chains stop at 4x4, as the original reader did. PS3 chains go down to 1x1.
    let stop_at_4 = !ps3 && (encoding == ENC_DXT1 || encoding == ENC_DXT5);
    while if stop_at_4 { w > 4 && h > 4 } else { w > 1 || h > 1 } {
        w = (w / 2).max(1);
        h = (h / 2).max(1);
        total += encoded_mip_size(encoding, w, h);
    }
    total
}

pub fn rle_pixel_block_size(encoding: u16) -> usize {
    match encoding {
        ENC_DXT1 | ENC_ETC1 => 8,
        ENC_DXT5 => 16,
        // Four 64-bit PVRTC 2bpp blocks per RLE unit (DECISIONS 36).
        ENC_PVRTC2_RGB => 32,
        // Two 64-bit PVRTC blocks per RLE unit (DECISIONS 35).
        ENC_PVRTC4_RGBA => 16,
        ENC_RGB565 | ENC_RGBA4444 | ENC_RGBA5551 => 2,
        _ => 4,
    }
}

pub fn rle_decompress(stored: &[u8], expected: usize, pixel_block_size: usize, e: Endian) -> Result<Vec<u8>> {
    if stored.len() < 4 {
        return Err("Broken RLE payload".into());
    }
    // The first 4 bytes are the RLE word; the control byte is its least significant byte.
    let control = if e == Endian::Big { stored[3] } else { stored[0] };
    let block = pixel_block_size.max(4);
    let mut out = Vec::with_capacity(expected.min(1 << 24));
    let mut pos = 4;
    while pos < stored.len() && out.len() < expected {
        if stored[pos] != control {
            let copy = block.min(expected - out.len());
            if pos + copy > stored.len() {
                return Err("Truncated RLE stream".into());
            }
            out.extend_from_slice(&stored[pos..pos + copy]);
            pos += block;
        } else {
            if pos + 2 + block > stored.len() {
                return Err("Truncated RLE repeat".into());
            }
            let count = stored[pos + 1];
            pos += 2;
            for _ in 0..count {
                if out.len() >= expected {
                    break;
                }
                let copy = block.min(expected - out.len());
                out.extend_from_slice(&stored[pos..pos + copy]);
            }
            pos += block;
        }
    }
    if out.len() < expected {
        return Err("RLE stream decoded to fewer bytes than expected".into());
    }
    out.truncate(expected);
    Ok(out)
}

pub(super) type Color = [u8; 4];

pub(super) fn rgb565(c: u16) -> Color {
    let (r, g, b) = (((c >> 11) & 31) as u8, ((c >> 5) & 63) as u8, (c & 31) as u8);
    [(r << 3) | (r >> 2), (g << 2) | (g >> 4), (b << 3) | (b >> 2), 255]
}

fn put(img: &mut ImageRGBA, x: u32, y: u32, c: Color) {
    if x < img.width && y < img.height {
        let p = (y as usize * img.width as usize + x as usize) * 4;
        img.pixels[p..p + 4].copy_from_slice(&c);
    }
}

/// The 16 pixels of a 4x4 block at (x, y); what lies outside the picture is dropped.
pub(super) fn put_block(img: &mut ImageRGBA, x: usize, y: usize, pixels: &[Color; 16]) {
    let (w, h) = (img.width as usize, img.height as usize);
    let across = 4.min(w - x);
    for (row, line) in pixels.chunks_exact(4).enumerate().take(h - y) {
        let at = ((y + row) * w + x) * 4;
        img.pixels[at..at + 4 * across].copy_from_slice(line[..across].as_flattened());
    }
}

// (2a + b) / 3 and (a + 2b) / 3, per channel.
pub(super) fn thirds(a: Color, b: Color) -> [Color; 2] {
    let mix = |x: u8, y: u8| ((2 * u32::from(x) + u32::from(y)) / 3) as u8;
    [
        [mix(a[0], b[0]), mix(a[1], b[1]), mix(a[2], b[2]), 255],
        [mix(b[0], a[0]), mix(b[1], a[1]), mix(b[2], a[2]), 255],
    ]
}

pub(super) fn dxt5_alpha_palette(a0: u8, a1: u8) -> [u8; 8] {
    let (x, y) = (u32::from(a0), u32::from(a1));
    let mut alpha = [0u8; 8];
    alpha[0] = a0;
    alpha[1] = a1;
    if a0 > a1 {
        for i in 1..=6 {
            alpha[i as usize + 1] = (((7 - i) * x + i * y) / 7) as u8;
        }
    } else {
        for i in 1..=4 {
            alpha[i as usize + 1] = (((5 - i) * x + i * y) / 5) as u8;
        }
        alpha[6] = 0;
        alpha[7] = 255;
    }
    alpha
}

pub fn decode_dxt1(data: &[u8], w: u32, h: u32, e: Endian) -> Result<ImageRGBA> {
    if data.len() < encoded_mip_size(ENC_DXT1, w, h) {
        return Err("DXT1 payload is truncated".into());
    }
    let mut out = ImageRGBA::new(w, h);
    let mut blocks = data.chunks_exact(8);
    for by in 0..h.div_ceil(4) {
        for bx in 0..w.div_ceil(4) {
            let b = blocks.next().ok_or("DXT1 payload is truncated")?;
            let (c0, c1, bits) = (e.rd16(&b[0..]), e.rd16(&b[2..]), e.rd32(&b[4..]));
            let mut pal = [rgb565(c0), rgb565(c1), [0; 4], [0; 4]];
            if c0 > c1 {
                [pal[2], pal[3]] = thirds(pal[0], pal[1]);
            } else {
                let half = |i: usize| ((u32::from(pal[0][i]) + u32::from(pal[1][i])) / 2) as u8;
                pal[2] = [half(0), half(1), half(2), 255];
            }
            put_block(&mut out, bx as usize * 4, by as usize * 4, &std::array::from_fn(|n| pal[((bits >> (2 * n)) & 3) as usize]));
        }
    }
    Ok(out)
}

pub fn decode_dxt5(data: &[u8], w: u32, h: u32, e: Endian) -> Result<ImageRGBA> {
    if data.len() < encoded_mip_size(ENC_DXT5, w, h) {
        return Err("DXT5 payload is truncated".into());
    }
    let mut out = ImageRGBA::new(w, h);
    let mut blocks = data.chunks_exact(16);
    for by in 0..h.div_ceil(4) {
        for bx in 0..w.div_ceil(4) {
            let b = blocks.next().ok_or("DXT5 payload is truncated")?;
            let alpha = dxt5_alpha_palette(b[0], b[1]);
            let abits = (0..6).fold(0u64, |v, i| v | u64::from(b[2 + i]) << (8 * i));
            let (c0, c1, cbits) = (e.rd16(&b[8..]), e.rd16(&b[10..]), e.rd32(&b[12..]));
            let mut pal = [rgb565(c0), rgb565(c1), [0; 4], [0; 4]];
            [pal[2], pal[3]] = thirds(pal[0], pal[1]);
            let pixel = |n: usize| {
                let [r, g, b, _] = pal[((cbits >> (2 * n)) & 3) as usize];
                [r, g, b, alpha[((abits >> (3 * n)) & 7) as usize]]
            };
            put_block(&mut out, bx as usize * 4, by as usize * 4, &std::array::from_fn(pixel));
        }
    }
    Ok(out)
}

// ---- ETC1 (GL_ETC1_RGB8_OES): 8 bytes per 4x4 block, RGB only. Both words are big-endian in the file. ----
pub fn decode_etc1(data: &[u8], w: u32, h: u32) -> Result<ImageRGBA> {
    if data.len() < encoded_mip_size(ENC_ETC1, w, h) {
        return Err("ETC1 payload is truncated".into());
    }
    // Index = (msb << 1) | lsb of the pixel's 2-bit index; msb set = negative, lsb set = the large step.
    const MODIFIER: [[i32; 4]; 8] = [
        [2, 8, -2, -8],
        [5, 17, -5, -17],
        [9, 29, -9, -29],
        [13, 42, -13, -42],
        [18, 60, -18, -60],
        [24, 80, -24, -80],
        [33, 106, -33, -106],
        [47, 183, -47, -183],
    ];
    let mut out = ImageRGBA::new(w, h);
    let mut blocks = data.chunks_exact(8);
    for by in 0..h.div_ceil(4) {
        for bx in 0..w.div_ceil(4) {
            let b = blocks.next().ok_or("ETC1 payload is truncated")?;
            let hi = u32::from_be_bytes([b[0], b[1], b[2], b[3]]);
            let lo = u32::from_be_bytes([b[4], b[5], b[6], b[7]]);
            let differential = (hi >> 1) & 1 != 0;
            let flip = hi & 1 != 0;
            let table = [((hi >> 5) & 7) as usize, ((hi >> 2) & 7) as usize];
            let f = |shift: u32, mask: u32| ((hi >> shift) & mask) as i32;
            let mut base = [[0i32; 3]; 2];
            if !differential {
                // Two 4-bit colours per block, each expanded by repeating the nibble.
                base[0] = [f(28, 15) * 17, f(20, 15) * 17, f(12, 15) * 17];
                base[1] = [f(24, 15) * 17, f(16, 15) * 17, f(8, 15) * 17];
            } else {
                // A 5-bit colour, and the second one as a signed 3-bit offset from it.
                let first = [f(27, 31), f(19, 31), f(11, 31)];
                let delta = [f(24, 7), f(16, 7), f(8, 7)];
                let expand5 = |v: i32| (v << 3) | (v >> 2);
                for c in 0..3 {
                    let signed = if delta[c] >= 4 { delta[c] - 8 } else { delta[c] };
                    base[0][c] = expand5(first[c]);
                    base[1][c] = expand5((first[c] + signed).clamp(0, 31));
                }
            }
            for y in 0..4u32 {
                for x in 0..4u32 {
                    // Left/right halves, or top/bottom halves when the flip bit is set.
                    let sub = usize::from(if flip { y >= 2 } else { x >= 2 });
                    // Pixel indices are column by column.
                    let n = x * 4 + y;
                    let idx = (((lo >> (16 + n)) & 1) << 1) | ((lo >> n) & 1);
                    let m = MODIFIER[table[sub]][idx as usize];
                    let ch = |c: usize| (base[sub][c] + m).clamp(0, 255) as u8;
                    put(&mut out, bx * 4 + x, by * 4 + y, [ch(0), ch(1), ch(2), 255]);
                }
            }
        }
    }
    Ok(out)
}

// ---- PVRTC 4bpp: 64-bit blocks in Morton order, bilinear colour interpolation between block centres ----
pub(super) fn morton_index(x: u32, y: u32, nbx: u32, nby: u32) -> usize {
    let m = nbx.min(nby);
    let major = if nbx > nby { x / m } else if nby > nbx { y / m } else { 0 };
    let mut low = 0u64;
    for i in 0..16 {
        low |= u64::from(((y % m) >> i) & 1) << (2 * i);
        low |= u64::from(((x % m) >> i) & 1) << (2 * i + 1);
    }
    (u64::from(major) * u64::from(m) * u64::from(m) + low) as usize
}

// The 4bpp decoder follows the reference arithmetic of Imagination's PVRTDecompress.cpp (the same as the 2bpp one in
// pvrtc2.rs, DECISIONS 111): the endpoint colours of the four blocks around a pixel are kept at 5 bits (alpha 4 bits)
// and mixed with weights that add up to 16; the sum is then scaled to 8 bits with (x >> 1) + (x >> 6) for colour and
// x + (x >> 4) for alpha, and the modulation mixes A and B with weights 0, 3, 5, 8 (of 8). With the mode bit set the
// weights are 0, 4, 4, 8 and code 2 is a fully transparent texel.
fn decode_pvrtc4(data: &[u8], w: u32, h: u32) -> Result<ImageRGBA> {
    const TRUNCATED: &str = "PVRTC payload is truncated";
    if data.len() < encoded_mip_size(ENC_PVRTC4_RGBA, w, h) {
        return Err(TRUNCATED.into());
    }
    const BW: i64 = 4;
    let (nbx, nby) = (w.max(8) / 4, h.max(8) / 4);
    let count = nbx as usize * nby as usize;
    let mut colours = vec![[[0i32; 4]; 2]; count];
    let mut modulation = vec![0u32; count];
    let mut mode = vec![false; count];
    for by in 0..nby {
        for bx in 0..nbx {
            let at = morton_index(bx, by, nbx, nby) * 8;
            let b = data.get(at..at + 8).ok_or(TRUNCATED)?;
            let (m, col) = (crate::rd32(b, 0), crate::rd32(b, 4));
            let k = by as usize * nbx as usize + bx as usize;
            colours[k] = [super::pvrtc2::colour_a(col), super::pvrtc2::colour_b(col)];
            modulation[k] = m;
            mode[k] = col & 1 != 0; // bit 0 of colour A: the punch-through modulation table
        }
    }
    let wrap = |v: i64, n: u32| v.rem_euclid(i64::from(n)) as usize;
    let mut out = ImageRGBA::new(w, h);
    for y in 0..h {
        for x in 0..w {
            // Colours A and B belong to block centres; the four centres around the pixel and their weights.
            let (xa, ya) = (i64::from(x) - BW / 2, i64::from(y) - BW / 2);
            let (x0, y0) = (xa.div_euclid(BW), ya.div_euclid(BW));
            let (fx, fy) = ((xa - x0 * BW) as i32, (ya - y0 * BW) as i32);
            let at = |bx: i64, by: i64| wrap(by, nby) * nbx as usize + wrap(bx, nbx);
            let idx = [at(x0, y0), at(x0 + 1, y0), at(x0, y0 + 1), at(x0 + 1, y0 + 1)];
            let wt = [(4 - fx) * (4 - fy), fx * (4 - fy), (4 - fx) * fy, fx * fy];
            let own = (y / 4) as usize * nbx as usize + (x / 4) as usize;
            let (lx, ly) = (x % 4, y % 4);
            let code = ((modulation[own] >> (2 * (ly * 4 + lx))) & 3) as usize;
            let weight = if mode[own] { [0, 4, 4, 8][code] } else { [0, 3, 5, 8][code] };
            let mut px = [0u8; 4];
            for c in 0..4 {
                let sum = |k: usize| (0..4).map(|i| colours[idx[i]][k][c] * wt[i]).sum::<i32>();
                let scale = |s: i32| if c < 3 { (s >> 1) + (s >> 6) } else { s + (s >> 4) };
                let (a, b) = (scale(sum(0)), scale(sum(1)));
                px[c] = ((a * (8 - weight) + b * weight) / 8).clamp(0, 255) as u8;
            }
            if mode[own] && code == 2 {
                px[3] = 0;
            }
            put(&mut out, x, y, px);
        }
    }
    Ok(out)
}

pub fn decode_pvrtc(data: &[u8], w: u32, h: u32, four_bpp: bool) -> Result<ImageRGBA> {
    if four_bpp {
        decode_pvrtc4(data, w, h)
    } else {
        super::pvrtc2::decode(data, w, h)
    }
}

fn decode_16(data: &[u8], w: u32, h: u32, e: Endian, name: &str, texel: impl Fn(u16) -> Color) -> Result<ImageRGBA> {
    let n = w as usize * h as usize;
    if data.len() < n * 2 {
        return Err(format!("{name} payload is truncated"));
    }
    let mut out = ImageRGBA::new(w, h);
    for (px, v) in out.pixels.chunks_exact_mut(4).zip(data.chunks_exact(2)) {
        px.copy_from_slice(&texel(e.rd16(v)));
    }
    Ok(out)
}

pub fn decode_5551(data: &[u8], w: u32, h: u32, e: Endian) -> Result<ImageRGBA> {
    decode_16(data, w, h, e, "RGBA5551", |v| {
        let ex = |c: u16| ((c << 3) | (c >> 2)) as u8;
        [ex((v >> 11) & 31), ex((v >> 6) & 31), ex((v >> 1) & 31), if v & 1 != 0 { 255 } else { 0 }]
    })
}

pub fn decode_565(data: &[u8], w: u32, h: u32, e: Endian) -> Result<ImageRGBA> {
    decode_16(data, w, h, e, "RGB565", rgb565)
}

pub fn decode_4444(data: &[u8], w: u32, h: u32, e: Endian) -> Result<ImageRGBA> {
    decode_16(data, w, h, e, "RGBA4444", |v| {
        let ex = |shift: u16| ((v >> shift) & 0xF) as u8 * 17;
        [ex(12), ex(8), ex(4), ex(0)]
    })
}

/// RGBA4444 texels, little-endian 16-bit words (the inverse of decode_4444).
pub fn encode_4444(img: &ImageRGBA) -> Vec<u8> {
    img.pixels
        .chunks_exact(4)
        .flat_map(|p| {
            let c = |i: usize| u16::from(p[i] >> 4);
            ((c(0) << 12) | (c(1) << 8) | (c(2) << 4) | c(3)).to_le_bytes()
        })
        .collect()
}

/// RGB565 texels, little-endian 16-bit words, each channel rounded to the nearest (alpha is not kept).
pub fn encode_565(img: &ImageRGBA) -> Vec<u8> {
    img.pixels.chunks_exact(4).flat_map(|p| pack565([p[0], p[1], p[2], 255]).to_le_bytes()).collect()
}

/// Bytes of video memory the PS3 game takes for a record (0x545c8, DECISIONS 139). RGB565 and RGBA8888 lie line by line,
/// and every smaller level keeps the line length of the first one.
pub fn ps3_video_bytes(encoding: u16, w: u32, h: u32, has_mip_chain: bool) -> usize {
    let line = match encoding {
        ENC_RGB565 => 2 * w as usize,
        ENC_RGBA8888 => 4 * w as usize,
        _ => return total_encoded_size(encoding, w, h, has_mip_chain, true),
    };
    let levels = if has_mip_chain { 32 - w.max(h).leading_zeros() } else { 1 };
    (0..levels).map(|n| line * (h >> n).max(1) as usize).sum()
}

pub fn encoding_name(e: u16) -> String {
    match e {
        ENC_RGBA8888 => "RGBA8888".into(),
        ENC_RGBA4444 => "RGBA4444".into(),
        ENC_RGB565 => "RGB565".into(),
        ENC_DXT1 => "DXT1".into(),
        ENC_DXT5 => "DXT5".into(),
        ENC_RGBA5551 => "RGBA5551".into(),
        ENC_ETC1 => "ETC1".into(),
        ENC_PVRTC2_RGB => "PVRTC 2bpp".into(),
        ENC_PVRTC4_RGBA => "PVRTC 4bpp".into(),
        ENC_LA8 => "LA8".into(),
        _ => format!("0x{e:X}"),
    }
}

#[cfg(test)]
mod dxt3_tests {
    use super::*;

    #[test]
    fn dxt3_becomes_dxt5_with_the_same_colours() {
        // alpha rows 0, 5, 10, 15 (of 15); any colour half
        let mut block = vec![0x00, 0x00, 0x55, 0x55, 0xAA, 0xAA, 0xFF, 0xFF];
        block.extend([0x34, 0x12, 0x78, 0x56, 1, 2, 3, 4]);
        let out = dxt3_to_dxt5(&block);
        assert_eq!(out[8..], block[8..]);
        let image = decode_dxt5(&out, 4, 4, Endian::Little).unwrap();
        for (y, want) in [0u8, 85, 170, 255].into_iter().enumerate() {
            assert!(image.pixels[16 * y + 3].abs_diff(want) <= 6, "row {y}: {}", image.pixels[16 * y + 3]);
        }
    }
}
