//! Texture database pixel formats: sizes, RLE, decoding and encoding.
// Derived from MobileTexDBEditor by rod1onov98, https://github.com/rod1onov98/MobileTexDBEditor
// Copyright (c) 2026 rod1onov98, MIT License: see LICENSE-MobileTexDBEditor in the texture folder.
use super::text::Endian;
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

type Color = [u8; 4];

fn rgb565(c: u16) -> Color {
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
fn thirds(a: Color, b: Color) -> [Color; 2] {
    let mix = |x: u8, y: u8| ((2 * u32::from(x) + u32::from(y)) / 3) as u8;
    [
        [mix(a[0], b[0]), mix(a[1], b[1]), mix(a[2], b[2]), 255],
        [mix(b[0], a[0]), mix(b[1], a[1]), mix(b[2], a[2]), 255],
    ]
}

fn dxt5_alpha_palette(a0: u8, a1: u8) -> [u8; 8] {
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

// ---- DXT encoding: the inverse of decode_dxt1 / decode_dxt5 ----
// Every colour block uses 4-colour mode (c0 > c1), which the decoders expect.
fn pack565(c: Color) -> u16 {
    let q = |v: u8, max: u32| ((u32::from(v) * max + 127) / 255).min(max) as u16;
    (q(c[0], 31) << 11) | (q(c[1], 63) << 5) | q(c[2], 31)
}

// Palette of a 4-colour block as the decoder builds it, and the best index per pixel with its total error.
fn dxt_palette(c0: u16, c1: u16) -> [Color; 4] {
    let (p0, p1) = (rgb565(c0), rgb565(c1));
    let [p2, p3] = thirds(p0, p1);
    [p0, p1, p2, p3]
}

// `lanes`: the block's red, green and blue as 16 values each, so that all 16 pixels are compared at once.
fn dxt_assign(lanes: &[[i16; 16]; 3], pal: &[Color; 4]) -> (u32, i32) {
    let (mut best, mut index) = ([i32::MAX; 16], [0i32; 16]);
    for (k, q) in pal.iter().enumerate() {
        let mut error = [0i32; 16];
        for (lane, &c) in lanes.iter().zip(q) {
            for n in 0..16 {
                let d = i32::from(lane[n] - i16::from(c));
                error[n] += d * d;
            }
        }
        for n in 0..16 {
            let less = error[n] < best[n]; // the first of equal ones stays
            index[n] = if less { k as i32 } else { index[n] };
            best[n] = if less { error[n] } else { best[n] };
        }
    }
    let bits = index.iter().enumerate().fold(0u32, |bits, (n, &k)| bits | (k as u32) << (2 * n));
    (bits, best.iter().sum())
}

// Endpoints that keep c0 > c1 (the decoders expect 4-colour mode), with the two values never equal.
fn dxt_order(mut c0: u16, mut c1: u16) -> (u16, u16) {
    if c0 == c1 {
        if c0 > 0 {
            c1 = c0 - 1;
        } else {
            c0 = c1 + 1;
        }
    }
    if c0 < c1 {
        std::mem::swap(&mut c0, &mut c1);
    }
    (c0, c1)
}

// Least-squares endpoints for fixed indices: every pixel is (1 - t) * c0 + t * c1 with t = 0, 1, 1/3, 2/3 for
// index 0, 1, 2, 3 (DECISIONS 111).
fn dxt_refit(px: &[Color; 16], bits: u32) -> Option<([f32; 3], [f32; 3])> {
    const T: [f32; 4] = [0.0, 1.0, 1.0 / 3.0, 2.0 / 3.0];
    let (mut saa, mut sab, mut sbb) = (0f32, 0f32, 0f32);
    let (mut ra, mut rb) = ([0f32; 3], [0f32; 3]);
    for (n, p) in px.iter().enumerate() {
        let t = T[((bits >> (2 * n)) & 3) as usize];
        let (a, b) = (1.0 - t, t);
        saa += a * a;
        sab += a * b;
        sbb += b * b;
        for c in 0..3 {
            ra[c] += a * f32::from(p[c]);
            rb[c] += b * f32::from(p[c]);
        }
    }
    let det = saa * sbb - sab * sab;
    if det.abs() < 1e-4 {
        return None;
    }
    let (mut c0, mut c1) = ([0f32; 3], [0f32; 3]);
    for c in 0..3 {
        c0[c] = ((ra[c] * sbb - rb[c] * sab) / det).clamp(0.0, 255.0);
        c1[c] = ((saa * rb[c] - sab * ra[c]) / det).clamp(0.0, 255.0);
    }
    Some((c0, c1))
}

fn pack565_f(c: [f32; 3]) -> u16 {
    let q = |v: f32, max: f32| ((v * max / 255.0).round()).clamp(0.0, max) as u16;
    (q(c[0], 31.0) << 11) | (q(c[1], 63.0) << 5) | q(c[2], 31.0)
}

// Two starting pairs (the extreme pixels by luminance, and the ends of the principal axis of the block), each
// improved by repeating "pick the indices, refit the endpoints, round them to 565" a few times. The pair with the
// smallest error wins.
fn encode_colour_block(px: &[Color; 16]) -> (u16, u16, u32) {
    let lum = |c: Color| 2 * i32::from(c[0]) + 5 * i32::from(c[1]) + i32::from(c[2]);
    let (mut lo, mut hi) = (0, 0);
    for i in 1..16 {
        if lum(px[i]) > lum(px[hi]) {
            hi = i;
        }
        if lum(px[i]) < lum(px[lo]) {
            lo = i;
        }
    }
    let mut mean = [0f32; 3];
    for p in px {
        for c in 0..3 {
            mean[c] += f32::from(p[c]) / 16.0;
        }
    }
    let mut cov = [[0f32; 3]; 3];
    for p in px {
        for i in 0..3 {
            for j in 0..3 {
                cov[i][j] += (f32::from(p[i]) - mean[i]) * (f32::from(p[j]) - mean[j]);
            }
        }
    }
    let mut axis = [0.57f32, 0.58, 0.57];
    for _ in 0..8 {
        let mut next = [0f32; 3];
        for i in 0..3 {
            for j in 0..3 {
                next[i] += cov[i][j] * axis[j];
            }
        }
        let len = next.iter().map(|v| v * v).sum::<f32>().sqrt();
        if len < 1e-3 {
            break;
        }
        axis = [next[0] / len, next[1] / len, next[2] / len];
    }
    let proj = |p: &Color| (0..3).map(|c| (f32::from(p[c]) - mean[c]) * axis[c]).sum::<f32>();
    let (mut tmin, mut tmax) = (f32::MAX, f32::MIN);
    for p in px {
        tmin = tmin.min(proj(p));
        tmax = tmax.max(proj(p));
    }
    let end = |t: f32| pack565_f([0, 1, 2].map(|c| mean[c] + axis[c] * t));
    let starts = [(pack565(px[hi]), pack565(px[lo])), (end(tmax), end(tmin))];

    let lanes = [0, 1, 2].map(|c| px.map(|p| i16::from(p[c])));
    let mut best: Option<(i32, u16, u16, u32)> = None;
    // The pairs the first start went through: from one of them on, the second start would only repeat it.
    let mut tried = [None; 4];
    for (start, (s0, s1)) in starts.into_iter().enumerate() {
        let (mut c0, mut c1) = dxt_order(s0, s1);
        for round in 0..4 {
            if best.is_some_and(|b| b.0 == 0) || start > 0 && tried[..=round].contains(&Some((c0, c1))) {
                break;
            }
            if start == 0 {
                tried[round] = Some((c0, c1));
            }
            let (bits, err) = dxt_assign(&lanes, &dxt_palette(c0, c1));
            if best.is_none_or(|b| err < b.0) {
                best = Some((err, c0, c1, bits));
            }
            let Some((f0, f1)) = dxt_refit(px, bits) else { break };
            let (n0, n1) = dxt_order(pack565_f(f0), pack565_f(f1));
            if (n0, n1) == (c0, c1) {
                break;
            }
            (c0, c1) = (n0, n1);
        }
    }
    let (_, c0, c1, bits) = best.unwrap_or((0, 1, 0, 0));
    (c0, c1, bits)
}

// Alpha block for DXT5: 2 endpoints + 16 3-bit indices (48 bits, little-endian). Two layouts are tried: a0 > a1 with
// six steps between them, and a0 <= a1 with four steps plus exact 0 and 255 (better for cut-outs with a soft edge).
fn encode_alpha_block(px: &[Color; 16]) -> (u8, u8, u64) {
    let alphas = px.map(|p| i32::from(p[3]));
    let fit = |a0: u8, a1: u8| -> (i32, u64) {
        let (mut best, mut index) = ([i32::MAX; 16], [0i32; 16]);
        for (k, q) in dxt5_alpha_palette(a0, a1).into_iter().enumerate() {
            for n in 0..16 {
                let d = alphas[n] - i32::from(q);
                let less = d * d < best[n]; // the first of equal ones stays
                index[n] = if less { k as i32 } else { index[n] };
                best[n] = if less { d * d } else { best[n] };
            }
        }
        let bits = index.iter().enumerate().fold(0u64, |bits, (n, &k)| bits | (k as u64) << (3 * n));
        (best.iter().sum(), bits)
    };
    let (mut high, mut low) = (*alphas.iter().max().unwrap_or(&0), *alphas.iter().min().unwrap_or(&0));
    if high == low {
        if high < 255 {
            high += 1;
        } else {
            low -= 1;
        }
    }
    let mut best = {
        let (e, bits) = fit(high as u8, low as u8);
        (e, high as u8, low as u8, bits)
    };
    // Second layout: the end values 0 and 255 are free, the endpoints cover the pixels between.
    let inner = || alphas.iter().copied().filter(|&a| a != 0 && a != 255);
    if let (Some(lo), Some(hi)) = (inner().min(), inner().max()) {
        let (a0, a1) = (lo as u8, hi as u8);
        let (e, bits) = fit(a0, a1);
        if e < best.0 {
            best = (e, a0, a1, bits);
        }
    }
    (best.1, best.2, best.3)
}

/// DXT3 data as DXT5: the colours stay as they are, only the 4 bit alpha is written the other way.
pub fn dxt3_to_dxt5(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len());
    for block in data.chunks_exact(16) {
        let px = std::array::from_fn(|i| [0, 0, 0, ((block[i / 2] >> (4 * (i & 1))) & 15) * 17]);
        let (a0, a1, bits) = encode_alpha_block(&px);
        out.extend([a0, a1]);
        out.extend_from_slice(&bits.to_le_bytes()[..6]);
        out.extend_from_slice(&block[8..]);
    }
    out
}

/// Encodes one image level. Partial blocks at the right and bottom edges repeat the last row/column.
pub fn encode_dxt_level(img: &ImageRGBA, dxt5: bool) -> Vec<u8> {
    let (bw, bh) = (img.width.div_ceil(4), img.height.div_ceil(4));
    let mut out = Vec::with_capacity(bw as usize * bh as usize * if dxt5 { 16 } else { 8 });
    let size = if dxt5 { 16 } else { 8 };
    let mut last: Option<[Color; 16]> = None;
    for by in 0..bh {
        for bx in 0..bw {
            let mut px = [[0u8; 4]; 16];
            for (n, p) in px.iter_mut().enumerate() {
                let x = (bx * 4 + n as u32 % 4).min(img.width - 1);
                let y = (by * 4 + n as u32 / 4).min(img.height - 1);
                p.copy_from_slice(&img.pixels[(y as usize * img.width as usize + x as usize) * 4..][..4]);
            }
            if last == Some(px) {
                out.extend_from_within(out.len() - size..); // the same pixels as the block before
                continue;
            }
            last = Some(px);
            if dxt5 {
                let (a0, a1, bits) = encode_alpha_block(&px);
                out.extend([a0, a1]);
                out.extend_from_slice(&bits.to_le_bytes()[..6]);
            }
            let (c0, c1, bits) = encode_colour_block(&px);
            out.extend_from_slice(&c0.to_le_bytes());
            out.extend_from_slice(&c1.to_le_bytes());
            out.extend_from_slice(&bits.to_le_bytes());
        }
    }
    out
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
