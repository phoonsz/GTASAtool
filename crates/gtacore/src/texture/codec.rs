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
            for n in 0..16 {
                put(&mut out, bx * 4 + n % 4, by * 4 + n / 4, pal[((bits >> (2 * n)) & 3) as usize]);
            }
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
            for n in 0..16u32 {
                let mut c = pal[((cbits >> (2 * n)) & 3) as usize];
                c[3] = alpha[((abits >> (3 * n)) & 7) as usize];
                put(&mut out, bx * 4 + n % 4, by * 4 + n / 4, c);
            }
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
fn morton_index(x: u32, y: u32, nbx: u32, nby: u32) -> usize {
    let m = nbx.min(nby);
    let major = if nbx > nby { x / m } else if nby > nbx { y / m } else { 0 };
    let mut low = 0u64;
    for i in 0..16 {
        low |= u64::from(((y % m) >> i) & 1) << (2 * i);
        low |= u64::from(((x % m) >> i) & 1) << (2 * i + 1);
    }
    (u64::from(major) * u64::from(m) * u64::from(m) + low) as usize
}

// Colour A (low 16 bits) is RGB554 when opaque and ARGB3443 when translucent; colour B (high 16 bits) is RGB555 and
// ARGB3444. Source: Imagination PVRTDecompress.cpp (getColourA / getColourB), MIT License, Copyright (c)
// Imagination Technologies Ltd.: the full notice is at the top of pvrtc2.rs.
fn pvrtc_colour(c: u16, is_b: bool) -> [i32; 4] {
    let c = i32::from(c);
    if c & 0x8000 != 0 {
        let (r, g) = ((c >> 10) & 31, (c >> 5) & 31);
        let (r8, g8) = ((r << 3) | (r >> 2), (g << 3) | (g >> 2));
        if is_b {
            let b = c & 31;
            return [r8, g8, (b << 3) | (b >> 2), 255];
        }
        return [r8, g8, ((c >> 1) & 15) * 17, 255];
    }
    let (a, r, g) = ((c >> 12) & 7, (c >> 8) & 15, (c >> 4) & 15);
    let alpha = (a * 255 + 3) / 7;
    if is_b {
        return [r * 17, g * 17, (c & 15) * 17, alpha];
    }
    let b = (c >> 1) & 7;
    [r * 17, g * 17, (b << 5) | (b << 2) | (b >> 1), alpha]
}

fn decode_pvrtc4(data: &[u8], w: u32, h: u32) -> Result<ImageRGBA> {
    const TRUNCATED: &str = "PVRTC payload is truncated";
    if data.len() < encoded_mip_size(ENC_PVRTC4_RGBA, w, h) {
        return Err(TRUNCATED.into());
    }
    const BW: u32 = 4;
    const BH: u32 = 4;
    let (nbx, nby) = (w.max(8) / BW, h.max(8) / BH);
    let count = nbx as usize * nby as usize;
    let mut colours = vec![[[0i32; 4]; 2]; count];
    let mut modulation = vec![0u32; count];
    let mut transparent_mode = vec![false; count];
    for by in 0..nby {
        for bx in 0..nbx {
            let at = morton_index(bx, by, nbx, nby) * 8;
            let b = data.get(at..at + 8).ok_or(TRUNCATED)?;
            let (m, col) = (crate::rd32(b, 0), crate::rd32(b, 4));
            let k = by as usize * nbx as usize + bx as usize;
            colours[k] = [pvrtc_colour(col as u16, false), pvrtc_colour((col >> 16) as u16, true)];
            modulation[k] = m;
            transparent_mode[k] = col & 1 != 0; // bit 0 of colour A: modulation table in use
        }
    }
    let wrap = |v: i64, n: u32| v.rem_euclid(i64::from(n)) as usize;
    let mut out = ImageRGBA::new(w, h);
    for y in 0..h {
        for x in 0..w {
            // Colours A and B are sampled at block centres; find the four surrounding centres and their weights.
            let xa = i64::from(x) - i64::from(BW / 2);
            let ya = i64::from(y) - i64::from(BH / 2);
            let x0 = xa.div_euclid(i64::from(BW));
            let y0 = ya.div_euclid(i64::from(BH));
            let fx = (xa - x0 * i64::from(BW)) as i32;
            let fy = (ya - y0 * i64::from(BH)) as i32;
            let at = |bx: i64, by: i64| wrap(by, nby) * nbx as usize + wrap(bx, nbx);
            let (i00, i10, i01, i11) = (at(x0, y0), at(x0 + 1, y0), at(x0, y0 + 1), at(x0 + 1, y0 + 1));
            let own = (y / BH) as usize * nbx as usize + (x / BW) as usize;
            let (lx, ly) = (x % BW, y % BH);
            let mut ab = [[0i32; 4]; 2];
            for k in 0..2 {
                for c in 0..4 {
                    let top = colours[i00][k][c] * (BW as i32 - fx) + colours[i10][k][c] * fx;
                    let bot = colours[i01][k][c] * (BW as i32 - fx) + colours[i11][k][c] * fx;
                    ab[k][c] = (top * (BH as i32 - fy) + bot * fy) / (BW * BH) as i32;
                }
            }
            // Normal table {0,3,5,8}. Transparent table {0,4,4,8}: its code 2 is the punch-through texel.
            let code = ((modulation[own] >> (2 * (ly * 4 + lx))) & 3) as usize;
            let w_b = if transparent_mode[own] { [0, 4, 4, 8][code] } else { [0, 3, 5, 8][code] };
            let punch_through = transparent_mode[own] && code == 2;
            let mix = |ch: usize| ((ab[0][ch] * (8 - w_b) + ab[1][ch] * w_b) / 8).clamp(0, 255) as u8;
            put(&mut out, x, y, [mix(0), mix(1), mix(2), if punch_through { 0 } else { mix(3) }]);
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
    let (mut c0, mut c1) = (pack565(px[hi]), pack565(px[lo]));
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
    // Same palette the decoder builds from the endpoints.
    let (p0, p1) = (rgb565(c0), rgb565(c1));
    let [p2, p3] = thirds(p0, p1);
    let pal = [p0, p1, p2, p3];
    let mut bits = 0u32;
    for (n, p) in px.iter().enumerate() {
        let error = |q: &Color| (0..3).map(|i| (i32::from(p[i]) - i32::from(q[i])).pow(2)).sum::<i32>();
        let best = (0..4).min_by_key(|&k| error(&pal[k])).unwrap_or(0);
        bits |= (best as u32) << (2 * n);
    }
    (c0, c1, bits)
}

// Alpha block for DXT5: 2 endpoints + 16 3-bit indices (48 bits, little-endian).
fn encode_alpha_block(px: &[Color; 16]) -> (u8, u8, u64) {
    let mut high = px.iter().map(|p| i32::from(p[3])).max().unwrap_or(0);
    let mut low = px.iter().map(|p| i32::from(p[3])).min().unwrap_or(0);
    if high == low {
        if high < 255 {
            high += 1;
        } else {
            low -= 1;
        }
    }
    if high < low {
        std::mem::swap(&mut high, &mut low);
    }
    let (a0, a1) = (high as u8, low as u8);
    let mut pal = [0i32; 8];
    pal[0] = high;
    pal[1] = low;
    for i in 1..=6 {
        pal[i as usize + 1] = ((7 - i) * high + i * low) / 7;
    }
    let mut bits = 0u64;
    for (n, p) in px.iter().enumerate() {
        let best = (0..8).min_by_key(|&k| (i32::from(p[3]) - pal[k]).abs()).unwrap_or(0);
        bits |= (best as u64) << (3 * n);
    }
    (a0, a1, bits)
}

/// Encodes one image level. Partial blocks at the right and bottom edges repeat the last row/column.
pub fn encode_dxt_level(img: &ImageRGBA, dxt5: bool) -> Vec<u8> {
    let (bw, bh) = (img.width.div_ceil(4), img.height.div_ceil(4));
    let mut out = Vec::with_capacity(bw as usize * bh as usize * if dxt5 { 16 } else { 8 });
    for by in 0..bh {
        for bx in 0..bw {
            let mut px = [[0u8; 4]; 16];
            for (n, p) in px.iter_mut().enumerate() {
                let x = (bx * 4 + n as u32 % 4).min(img.width - 1);
                let y = (by * 4 + n as u32 / 4).min(img.height - 1);
                p.copy_from_slice(&img.pixels[(y as usize * img.width as usize + x as usize) * 4..][..4]);
            }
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
