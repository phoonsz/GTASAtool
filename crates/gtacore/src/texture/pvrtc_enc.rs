//! PVRTC encoder (4bpp RGBA and 2bpp RGB), written for this project. DECISIONS 112.
//!
//! The decoder is the reference arithmetic (codec.rs decode_pvrtc4, pvrtc2.rs). A block stores two colours A and B
//! and a modulation; every pixel mixes the A and B colours *interpolated across the four neighbouring blocks* with
//! its own modulation weight. So the blocks cannot be solved one at a time: the encoder works on the whole image.
//!
//!  1. Start: A and B of a block come from the principal axis of its pixels (the two ends of the projection, the
//!     darker end is A, so neighbours agree on which end is which).
//!  2. Quantise A and B to what the format can store (RGB554/RGB555 for opaque, ARGB3443/ARGB3444 where alpha is in
//!     play), and choose the modulation of every pixel with the exact decoder arithmetic (4bpp: the four weights of
//!     the block, with or without the punch-through table, whichever is closer; 2bpp: direct bits or interpolated
//!     cells, with the stored cells tuned together with the pixels that are derived from them).
//!  3. With the modulation fixed, the best A and B are a linear least-squares problem over the whole image (each
//!     pixel is a bilinear blend of four blocks). It is solved by Gauss-Seidel sweeps, each block being a 2 x 2 solve.
//!  4. Repeat from 2; the iteration with the smallest real error (measured through the decoder arithmetic) is kept.
//!
//! The pixel error weighs colour by the pixel's alpha, so what is invisible does not steal precision.
use super::codec::morton_index;
use super::ImageRGBA;
use crate::Result;

/// Alpha is worth more than one colour channel: a wrong edge is seen, a slightly wrong colour is not.
const ALPHA_WEIGHT: f32 = 1.5;
/// The interpolated-cell mode has to beat the direct bits by this factor in error before it is used: its texels that
/// are derived from the stored cells make a checkerboard along edges.
fn interp_bias() -> f32 {
    2.5
}
fn smooth_mod() -> f32 {
    10.0
}
const LEVELS: [i32; 4] = [0, 3, 5, 8];
const PUNCH_LEVELS: [i32; 4] = [0, 4, 4, 8];

struct Layout {
    bw: usize, // block width in pixels: 4 (4bpp) or 8 (2bpp); blocks are always 4 pixels high
    four: bool,
    nbx: usize,
    nby: usize,
    table: Vec<([usize; 4], [i32; 4])>, // corners of every canvas pixel, computed once
}

impl Layout {
    fn new(bw: usize, four: bool, nbx: usize, nby: usize) -> Layout {
        let mut lay = Layout { bw, four, nbx, nby, table: Vec::new() };
        let (cw, ch) = (lay.cw(), lay.ch());
        lay.table = (0..cw * ch).map(|p| lay.compute_corners(p % cw, p / cw)).collect();
        lay
    }
    fn corners(&self, x: usize, y: usize) -> ([usize; 4], [i32; 4]) {
        self.table[y * self.cw() + x]
    }
    fn cw(&self) -> usize {
        self.nbx * self.bw
    }
    fn ch(&self) -> usize {
        self.nby * 4
    }
    fn channels(&self) -> usize {
        if self.four {
            4
        } else {
            3
        }
    }
    /// The four blocks whose colours blend into canvas pixel (x, y), and their integer weights (4bpp: sum 16,
    /// 2bpp: sum 32).
    fn compute_corners(&self, x: usize, y: usize) -> ([usize; 4], [i32; 4]) {
        let (bw, bh) = (self.bw as i64, 4i64);
        let (xa, ya) = (x as i64 - bw / 2, y as i64 - bh / 2);
        let (x0, y0) = (xa.div_euclid(bw), ya.div_euclid(bh));
        let (fx, fy) = ((xa - x0 * bw) as i32, (ya - y0 * bh) as i32);
        let wrap = |v: i64, n: usize| v.rem_euclid(n as i64) as usize;
        let at = |bx: i64, by: i64| wrap(by, self.nby) * self.nbx + wrap(bx, self.nbx);
        let (wx, wy) = ([self.bw as i32 - fx, fx], [4 - fy, fy]);
        (
            [at(x0, y0), at(x0 + 1, y0), at(x0, y0 + 1), at(x0 + 1, y0 + 1)],
            [wx[0] * wy[0], wx[1] * wy[0], wx[0] * wy[1], wx[1] * wy[1]],
        )
    }
}

#[derive(Clone, Default)]
struct Block {
    /// Wanted colours A and B (RGBA, 0..255), before quantising.
    cont: [[f32; 4]; 2],
    /// Alpha form (ARGB3443 / ARGB3444) instead of opaque RGB554 / RGB555.
    trans: bool,
    /// Stored codes of A and B: r, g, b, a.
    code: [[i32; 4]; 2],
    /// What the decoder works with: r, g, b at 5 bits and alpha at 4 bits.
    dec: [[i32; 4]; 2],
}

fn expand(code: i32, bits: u32) -> i32 {
    match bits {
        5 => code,
        4 => (code << 1) | (code >> 3),
        _ => (code << 2) | (code >> 1),
    }
}

/// The stored code nearest to `v` (0..255) and the decoder value it turns into.
fn nearest(v: f32, bits: u32, alpha: bool) -> (i32, i32) {
    let (mut best, mut best_e, mut best_d) = (0, 0, f32::MAX);
    for code in 0..(1i32 << bits) {
        let (e, val) = if alpha {
            let e = code << 1; // alpha is stored with 3 bits and used as code * 2 of 15 (the reference decoder)
            (e, e as f32 * 255.0 / 15.0)
        } else {
            let e = expand(code, bits);
            (e, e as f32 * 255.0 / 31.0)
        };
        let d = (val - v).abs();
        if d < best_d {
            (best, best_e, best_d) = (code, e, d);
        }
    }
    (best, best_e)
}

fn quantise(b: &mut Block, alpha: bool) {
    for e in 0..2 {
        let bits: [u32; 3] = match (b.trans, e) {
            (false, 0) => [5, 5, 4],
            (false, _) => [5, 5, 5],
            (true, 0) => [4, 4, 3],
            (true, _) => [4, 4, 4],
        };
        for c in 0..3 {
            let (code, dec) = nearest(b.cont[e][c], bits[c], false);
            b.code[e][c] = code;
            b.dec[e][c] = dec;
        }
        if alpha && b.trans {
            let (code, dec) = nearest(b.cont[e][3], 3, true);
            b.code[e][3] = code;
            b.dec[e][3] = dec;
        } else {
            b.code[e][3] = 0;
            b.dec[e][3] = 15;
        }
    }
}

/// Image on the padded canvas (edge pixels repeated) and the weight of each pixel's colour error.
struct Source {
    px: Vec<[f32; 4]>,
    weight: Vec<f32>,
}

fn load(lay: &Layout, img: &ImageRGBA) -> Source {
    let (cw, ch) = (lay.cw(), lay.ch());
    let mut px = vec![[0f32; 4]; cw * ch];
    let mut weight = vec![1f32; cw * ch];
    for y in 0..ch {
        for x in 0..cw {
            let (sx, sy) = (x.min(img.width as usize - 1), y.min(img.height as usize - 1));
            let p = &img.pixels[(sy * img.width as usize + sx) * 4..][..4];
            let a = if lay.four { f32::from(p[3]) } else { 255.0 };
            px[y * cw + x] = [f32::from(p[0]), f32::from(p[1]), f32::from(p[2]), a];
            weight[y * cw + x] = 0.1 + 0.9 * a / 255.0;
        }
    }
    Source { px, weight }
}

/// The decoder's A and B colours at one pixel (8 bits per channel).
fn pixel_ab(lay: &Layout, blocks: &[Block], x: usize, y: usize) -> ([i32; 4], [i32; 4]) {
    let (idx, wt) = lay.corners(x, y);
    let (mut a, mut b) = ([0i32; 4], [0i32; 4]);
    for c in 0..lay.channels() {
        let sum = |e: usize| (0..4).map(|i| blocks[idx[i]].dec[e][c] * wt[i]).sum::<i32>();
        let scale = |s: i32| match (lay.four, c) {
            (true, 3) => s + (s >> 4),
            (true, _) => (s >> 1) + (s >> 6),
            (false, _) => (s >> 2) + (s >> 7),
        };
        a[c] = scale(sum(0));
        b[c] = scale(sum(1));
    }
    (a, b)
}

fn mix(a: i32, b: i32, w: i32) -> i32 {
    ((a * (8 - w) + b * w) / 8).clamp(0, 255)
}

fn pixel_error(lay: &Layout, src: &Source, p: usize, got: [i32; 4]) -> f32 {
    let s = src.px[p];
    let mut e = 0.0;
    for c in 0..3 {
        let d = s[c] - got[c] as f32;
        e += d * d;
    }
    e *= src.weight[p];
    if lay.four {
        let d = s[3] - got[3] as f32;
        e += ALPHA_WEIGHT * d * d;
    }
    e
}

/// Principal axis of a block's pixels gives the first A and B.
fn initial_endpoints(lay: &Layout, src: &Source, bx: usize, by: usize) -> [[f32; 4]; 2] {
    let (cw, bw) = (lay.cw(), lay.bw);
    let n = lay.channels();
    let mut pts = Vec::with_capacity(bw * 4);
    for y in 0..4 {
        for x in 0..bw {
            pts.push(src.px[(by * 4 + y) * cw + bx * bw + x]);
        }
    }
    let mut mean = [0f32; 4];
    for p in &pts {
        for c in 0..n {
            mean[c] += p[c] / pts.len() as f32;
        }
    }
    let mut cov = [[0f32; 4]; 4];
    for p in &pts {
        for i in 0..n {
            for j in 0..n {
                cov[i][j] += (p[i] - mean[i]) * (p[j] - mean[j]);
            }
        }
    }
    let mut axis = [1f32; 4];
    if n == 3 {
        axis[3] = 0.0;
    }
    for _ in 0..8 {
        let mut next = [0f32; 4];
        for i in 0..n {
            for j in 0..n {
                next[i] += cov[i][j] * axis[j];
            }
        }
        let len = next.iter().map(|v| v * v).sum::<f32>().sqrt();
        if len < 1e-6 {
            return [mean, mean];
        }
        for c in 0..4 {
            axis[c] = next[c] / len;
        }
    }
    if axis.iter().take(n).sum::<f32>() < 0.0 {
        axis.iter_mut().for_each(|v| *v = -*v);
    }
    let (mut lo, mut hi) = (f32::MAX, f32::MIN);
    for p in &pts {
        let t: f32 = (0..n).map(|c| (p[c] - mean[c]) * axis[c]).sum();
        lo = lo.min(t);
        hi = hi.max(t);
    }
    let mut out = [mean, mean];
    for c in 0..n {
        out[0][c] = (mean[c] + axis[c] * lo).clamp(0.0, 255.0);
        out[1][c] = (mean[c] + axis[c] * hi).clamp(0.0, 255.0);
    }
    out
}

/// Per pixel blend weight of B in eighths, and a flag for the punched-through (alpha 0) pixels of 4bpp.
struct Modulation {
    weight: Vec<i32>,
    punched: Vec<bool>,
    error: f32,
}

/// One round of least squares over the whole image with the modulation fixed (Gauss-Seidel over the blocks).
fn refine(lay: &Layout, src: &Source, blocks: &mut [Block], m: &Modulation, sweeps: usize) {
    let (cw, bw, n) = (lay.cw(), lay.bw, lay.channels());
    let total_w = if lay.four { 16.0 } else { 32.0 };
    for _ in 0..sweeps {
        for j in 0..blocks.len() {
            let (jx, jy) = ((j % lay.nbx) as i64, (j / lay.nbx) as i64);
            // Blocks whose pixels are blended with block j.
            let mut near: Vec<usize> = Vec::with_capacity(9);
            for dy in -1..=1i64 {
                for dx in -1..=1i64 {
                    let k = (jy + dy).rem_euclid(lay.nby as i64) as usize * lay.nbx
                        + (jx + dx).rem_euclid(lay.nbx as i64) as usize;
                    if !near.contains(&k) {
                        near.push(k);
                    }
                }
            }
            // Sums for the rgb group (weight = pixel weight) and the alpha channel (weight 1).
            let (mut s_rgb, mut s_a) = ([0f32; 3], [0f32; 3]);
            let (mut ra, mut rb) = ([0f32; 4], [0f32; 4]);
            for &k in &near {
                let (kx, ky) = (k % lay.nbx, k / lay.nbx);
                for y in 0..4 {
                    for x in 0..bw {
                        let (px, py) = (kx * bw + x, ky * 4 + y);
                        let p = py * cw + px;
                        if m.punched[p] {
                            continue;
                        }
                        let (idx, wt) = lay.corners(px, py);
                        let alpha_j: i32 = (0..4).filter(|&i| idx[i] == j).map(|i| wt[i]).sum();
                        if alpha_j == 0 {
                            continue;
                        }
                        let al = alpha_j as f32 / total_w;
                        let mu = m.weight[p] as f32 / 8.0;
                        let (ca, cb) = (al * (1.0 - mu), al * mu);
                        let pw = src.weight[p];
                        for c in 0..n {
                            // Part of the pixel that the other blocks provide.
                            let mut other = 0f32;
                            for i in 0..4 {
                                if idx[i] != j {
                                    let b = &blocks[idx[i]];
                                    other += wt[i] as f32 / total_w
                                        * ((1.0 - mu) * b.cont[0][c] + mu * b.cont[1][c]);
                                }
                            }
                            let r = src.px[p][c] - other;
                            let w = if c == 3 { 1.0 } else { pw };
                            if c == 3 {
                                s_a[0] += w * ca * ca;
                                s_a[1] += w * ca * cb;
                                s_a[2] += w * cb * cb;
                            } else if c == 0 {
                                s_rgb[0] += w * ca * ca;
                                s_rgb[1] += w * ca * cb;
                                s_rgb[2] += w * cb * cb;
                            }
                            ra[c] += w * ca * r;
                            rb[c] += w * cb * r;
                        }
                    }
                }
            }
            let cur = blocks[j].cont;
            let solve = |s: [f32; 3], ra: f32, rb: f32, cur: [f32; 2]| -> [f32; 2] {
                let (saa, sab, sbb) = (s[0], s[1], s[2]);
                if saa + sbb < 1e-6 {
                    return cur;
                }
                // A little pull towards the current value keeps a block with a flat modulation stable.
                let lam = 0.01 * (saa + sbb);
                let (a11, a22) = (saa + lam, sbb + lam);
                let (b1, b2) = (ra + lam * cur[0], rb + lam * cur[1]);
                let det = a11 * a22 - sab * sab;
                if det.abs() < 1e-9 {
                    return cur;
                }
                [((b1 * a22 - b2 * sab) / det).clamp(0.0, 255.0), ((a11 * b2 - sab * b1) / det).clamp(0.0, 255.0)]
            };
            for c in 0..n {
                if c == 3 && !blocks[j].trans {
                    continue;
                }
                let s = if c == 3 { s_a } else { s_rgb };
                let v = solve(s, ra[c], rb[c], [cur[0][c], cur[1][c]]);
                blocks[j].cont[0][c] = v[0];
                blocks[j].cont[1][c] = v[1];
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// 4bpp modulation: independent per pixel.

fn choose_modulation4(lay: &Layout, src: &Source, blocks: &[Block]) -> (Vec<[u8; 16]>, Vec<bool>, Modulation) {
    let cw = lay.cw();
    let nb = lay.nbx * lay.nby;
    let mut codes = vec![[0u8; 16]; nb];
    let mut modes = vec![false; nb];
    let mut m = Modulation { weight: vec![0; cw * lay.ch()], punched: vec![false; cw * lay.ch()], error: 0.0 };
    for by in 0..lay.nby {
        for bx in 0..lay.nbx {
            let j = by * lay.nbx + bx;
            // Both tables; the punch-through one only makes sense when the block has an alpha form.
            let mut best = (f32::MAX, false, [0u8; 16], [0i32; 16], [false; 16]);
            for punch in [false, true] {
                // The punch-through table gives alpha 0 pixels in an opaque-form block; useless if no pixel is clear.
                if punch && (0..16).all(|i| src.px[(by * 4 + i / 4) * cw + bx * 4 + i % 4][3] >= 128.0) {
                    continue;
                }
                let table = if punch { PUNCH_LEVELS } else { LEVELS };
                let (mut err, mut cs, mut ws, mut pu) = (0f32, [0u8; 16], [0i32; 16], [false; 16]);
                for y in 0..4 {
                    for x in 0..4 {
                        let (px, py) = (bx * 4 + x, by * 4 + y);
                        let (a, b) = pixel_ab(lay, blocks, px, py);
                        let mut pb = (f32::MAX, 0usize);
                        for (code, &w) in table.iter().enumerate() {
                            let mut got = [0i32; 4];
                            for c in 0..4 {
                                got[c] = mix(a[c], b[c], w);
                            }
                            if punch && code == 2 {
                                got[3] = 0;
                            }
                            let e = pixel_error(lay, src, py * cw + px, got);
                            if e < pb.0 {
                                pb = (e, code);
                            }
                        }
                        let i = y * 4 + x;
                        err += pb.0;
                        cs[i] = pb.1 as u8;
                        ws[i] = table[pb.1];
                        pu[i] = punch && pb.1 == 2;
                    }
                }
                if err < best.0 {
                    best = (err, punch, cs, ws, pu);
                }
            }
            codes[j] = best.2;
            modes[j] = best.1;
            m.error += best.0;
            for y in 0..4 {
                for x in 0..4 {
                    let p = (by * 4 + y) * cw + bx * 4 + x;
                    m.weight[p] = best.3[y * 4 + x];
                    m.punched[p] = best.4[y * 4 + x];
                }
            }
        }
    }
    (codes, modes, m)
}

// ---------------------------------------------------------------------------------------------------------------
// 2bpp modulation: direct bits per block, or stored cells (every second pixel) with the others derived from them.

struct Mod2 {
    mode1: Vec<bool>, // per block
    val: Vec<u8>,     // per pixel: 0..3 for stored cells; 0 or 3 for direct pixels
}

impl Mod2 {
    fn level(&self, p: usize) -> i32 {
        LEVELS[self.val[p] as usize]
    }
    /// The weight the decoder will use for canvas pixel (x, y).
    fn weight(&self, lay: &Layout, x: usize, y: usize) -> i32 {
        let (cw, ch) = (lay.cw(), lay.ch());
        let block = (y / 4) * lay.nbx + x / lay.bw;
        let p = y * cw + x;
        if !self.mode1[block] || (x ^ y) & 1 == 0 {
            return self.level(p);
        }
        let at = |xx: usize, yy: usize| self.level(yy * cw + xx);
        let (l, r) = (at((x + cw - 1) % cw, y), at((x + 1) % cw, y));
        let (u, d) = (at(x, (y + ch - 1) % ch), at(x, (y + 1) % ch));
        (l + r + u + d + 2) / 4
    }
}

fn choose_modulation2(lay: &Layout, src: &Source, blocks: &[Block]) -> (Mod2, Modulation) {
    let (cw, ch) = (lay.cw(), lay.ch());
    let n = cw * ch;
    let mut ab = Vec::with_capacity(n);
    for y in 0..ch {
        for x in 0..cw {
            ab.push(pixel_ab(lay, blocks, x, y));
        }
    }
    let err_at = |p: usize, w: i32| {
        let (a, b) = &ab[p];
        pixel_error(lay, src, p, [mix(a[0], b[0], w), mix(a[1], b[1], w), mix(a[2], b[2], w), 255])
    };
    let ideal: Vec<u8> = (0..n)
        .map(|p| (0..4u8).min_by(|&i, &j| err_at(p, LEVELS[i as usize]).total_cmp(&err_at(p, LEVELS[j as usize]))).unwrap_or(0))
        .collect();
    let bit: Vec<u8> = (0..n).map(|p| if err_at(p, 8) < err_at(p, 0) { 3 } else { 0 }).collect();
    // Flat or smooth areas must come out with one modulation, not a dither: every difference of the weights of two
    // side-by-side texels costs a little, which decides ties and near-ties but never a real edge.
    let sm = smooth_mod();
    let nbrs = |p: usize| {
        let (x, y) = (p % cw, p / cw);
        [y * cw + (x + 1) % cw, y * cw + (x + cw - 1) % cw, ((y + 1) % ch) * cw + x, ((y + ch - 1) % ch) * cw + x]
    };
    let energy = |m: &Mod2, q: usize| -> f32 {
        let w = m.weight(lay, q % cw, q / cw);
        let rough: i32 = nbrs(q).iter().map(|&r| (w - m.weight(lay, r % cw, r / cw)).abs()).sum();
        err_at(q, w) + 0.5 * sm * rough as f32
    };
    let total = |m: &Mod2| -> f32 { (0..n).map(|p| energy(m, p)).sum() };

    // All blocks interpolated: stored cells from the ideal levels, then tuned together with the derived pixels.
    let mut cells = Mod2 { mode1: vec![true; lay.nbx * lay.nby], val: vec![0; n] };
    for p in 0..n {
        let (x, y) = (p % cw, p / cw);
        let first = x % lay.bw == 0 && y % 4 == 0; // cell 0 of a block can only be 0 or 3
        cells.val[p] = if first { bit[p] } else { ideal[p] };
    }
    for _ in 0..2 {
        for p in 0..n {
            let (x, y) = (p % cw, p / cw);
            if (x ^ y) & 1 != 0 {
                continue;
            }
            let first = x % lay.bw == 0 && y % 4 == 0;
            let nb = nbrs(p);
            let around = [p, nb[0], nb[1], nb[2], nb[3]];
            let local = |m: &Mod2| -> f32 { around.iter().map(|&q| energy(m, q)).sum() };
            let mut best = (local(&cells), cells.val[p]);
            for v in 0..4u8 {
                if v == cells.val[p] || first && v != 0 && v != 3 {
                    continue;
                }
                let old = cells.val[p];
                cells.val[p] = v;
                let e = local(&cells);
                cells.val[p] = old;
                if e < best.0 {
                    best = (e, v);
                }
            }
            cells.val[p] = best.1;
        }
    }
    // Direct bits (the ICM pass tunes them against their neighbours), then block by block: the interpolated cells give
    // finer weights, so a smooth block keeps them when they are closer; but along an edge they make a checkerboard,
    // so a contrasty block takes the direct bits even when they are somewhat worse in error.
    let mut direct = Mod2 { mode1: vec![false; lay.nbx * lay.nby], val: bit.clone() };
    for _ in 0..2 {
        for p in 0..n {
            let nb = nbrs(p);
            let around = [p, nb[0], nb[1], nb[2], nb[3]];
            let local = |m: &Mod2| -> f32 { around.iter().map(|&q| energy(m, q)).sum() };
            let before = local(&direct);
            let old = direct.val[p];
            direct.val[p] = 3 - old;
            if local(&direct) >= before {
                direct.val[p] = old;
            }
        }
    }
    let mut mixed = cells;
    for j in 0..mixed.mode1.len() {
        let (bx, by) = (j % lay.nbx, j / lay.nbx);
        let cell_px = |x: usize, y: usize| (by * 4 + y) * cw + bx * lay.bw + x;
        let contrast = (0..3)
            .map(|c| {
                let v = |i: usize| src.px[cell_px(i % lay.bw, i / lay.bw)][c];
                let (lo, hi) = (0..lay.bw * 4).fold((f32::MAX, f32::MIN), |(l, h), i| (l.min(v(i)), h.max(v(i))));
                hi - lo
            })
            .fold(0.0, f32::max);
        let bias = if contrast > 60.0 { interp_bias() } else { 1.0 };
        let own = |m: &Mod2| -> f32 {
            (0..4).flat_map(|y| (0..lay.bw).map(move |x| (x, y))).map(|(x, y)| energy(m, cell_px(x, y))).sum()
        };
        let was_vals = collect_vals(&mixed, lay, bx, by);
        let before = own(&mixed);
        mixed.mode1[j] = false;
        for y in 0..4 {
            for x in 0..lay.bw {
                mixed.val[cell_px(x, y)] = direct.val[cell_px(x, y)];
            }
        }
        if own(&mixed) > before * bias {
            mixed.mode1[j] = true;
            restore_vals(&mut mixed, lay, bx, by, &was_vals);
        }
    }
    let best = (total(&mixed), mixed);

    let (error, m2) = best;
    let mut m = Modulation { weight: vec![0; n], punched: vec![false; n], error };
    for p in 0..n {
        m.weight[p] = m2.weight(lay, p % cw, p / cw);
    }
    (m2, m)
}

fn collect_vals(m: &Mod2, lay: &Layout, bx: usize, by: usize) -> Vec<u8> {
    let cw = lay.cw();
    (0..4).flat_map(|y| (0..lay.bw).map(move |x| (y, x))).map(|(y, x)| m.val[(by * 4 + y) * cw + bx * lay.bw + x]).collect()
}

fn restore_vals(m: &mut Mod2, lay: &Layout, bx: usize, by: usize, vals: &[u8]) {
    let cw = lay.cw();
    for (i, v) in vals.iter().enumerate() {
        let (y, x) = (i / lay.bw, i % lay.bw);
        m.val[(by * 4 + y) * cw + bx * lay.bw + x] = *v;
    }
}

// ---------------------------------------------------------------------------------------------------------------

fn colour_word(b: &Block, mode: bool) -> u32 {
    let c = |e: usize, i: usize| b.code[e][i] as u32;
    let (a, bb) = if b.trans {
        (
            (c(0, 3) << 12) | (c(0, 0) << 8) | (c(0, 1) << 4) | (c(0, 2) << 1),
            (c(1, 3) << 12) | (c(1, 0) << 8) | (c(1, 1) << 4) | c(1, 2),
        )
    } else {
        (
            0x8000 | (c(0, 0) << 10) | (c(0, 1) << 5) | (c(0, 2) << 1),
            0x8000 | (c(1, 0) << 10) | (c(1, 1) << 5) | c(1, 2),
        )
    };
    (bb << 16) | a | u32::from(mode)
}

fn alpha_form(lay: &Layout, img: &ImageRGBA, bx: usize, by: usize) -> bool {
    if !lay.four {
        return false;
    }
    // Pixels this block's colours reach: its own and the half of each neighbour next to it.
    let (w, h) = (img.width as i64, img.height as i64);
    for y in (by as i64 * 4 - 2)..(by as i64 * 4 + 6) {
        for x in (bx as i64 * 4 - 2)..(bx as i64 * 4 + 6) {
            let (xx, yy) = (x.clamp(0, w - 1), y.clamp(0, h - 1));
            let a = img.pixels[(yy * w + xx) as usize * 4 + 3];
            // Only soft alpha needs the alpha form; 0 and 255 (cut-outs) are done by the punch-through table.
            if (16..240).contains(&a) {
                return true;
            }
        }
    }
    false
}

fn is_pow2(v: u32) -> bool {
    v != 0 && v & (v - 1) == 0
}

fn size_check(img: &ImageRGBA) -> Result<()> {
    if !img.valid() {
        return Err("PVRTC: the image is empty".into());
    }
    if !is_pow2(img.width) || !is_pow2(img.height) {
        return Err(format!("PVRTC needs power-of-two sizes, got {}x{}", img.width, img.height));
    }
    Ok(())
}

/// Encodes one level as PVRTC. `four_bpp`: RGBA 4bpp (0x8C02); otherwise RGB 2bpp (0x8C01, alpha is ignored, as the
/// decoder ignores it). Sizes must be powers of two; levels smaller than 8 x 8 (4bpp) or 16 x 8 (2bpp) are padded by
/// repeating the last row and column, as the decoder expects. Output: `encoded_mip_size` bytes.
pub fn encode_pvrtc_level(img: &ImageRGBA, four_bpp: bool) -> Result<Vec<u8>> {
    size_check(img)?;
    let bw = if four_bpp { 4 } else { 8 };
    let (cw, ch) = if four_bpp { (img.width.max(8) as usize, img.height.max(8) as usize) } else { (img.width.max(16) as usize, img.height.max(8) as usize) };
    let lay = Layout::new(bw, four_bpp, cw / bw, ch / 4);
    let src = load(&lay, img);
    let nb = lay.nbx * lay.nby;

    let mut blocks = vec![Block::default(); nb];
    for by in 0..lay.nby {
        for bx in 0..lay.nbx {
            let b = &mut blocks[by * lay.nbx + bx];
            b.cont = initial_endpoints(&lay, &src, bx, by);
            b.trans = alpha_form(&lay, img, bx, by) && four_bpp;
            if !b.trans {
                b.cont[0][3] = 255.0;
                b.cont[1][3] = 255.0;
            }
        }
    }

    let rounds = 14;
    let mut stale = 0;
    let mut best: Option<(f32, Vec<u8>)> = None;
    for round in 0..rounds {
        for b in blocks.iter_mut() {
            quantise(b, four_bpp);
        }
        let (bytes, m) = if four_bpp {
            let (codes, modes, m) = choose_modulation4(&lay, &src, &blocks);
            let mut out = vec![0u8; nb * 8];
            for by in 0..lay.nby {
                for bx in 0..lay.nbx {
                    let j = by * lay.nbx + bx;
                    let word = codes[j].iter().enumerate().fold(0u32, |v, (i, &c)| v | u32::from(c) << (2 * i));
                    let at = morton_index(bx as u32, by as u32, lay.nbx as u32, lay.nby as u32) * 8;
                    out[at..at + 4].copy_from_slice(&word.to_le_bytes());
                    out[at + 4..at + 8].copy_from_slice(&colour_word(&blocks[j], modes[j]).to_le_bytes());
                }
            }
            (out, m)
        } else {
            let (m2, m) = choose_modulation2(&lay, &src, &blocks);
            let mut out = vec![0u8; nb * 8];
            for by in 0..lay.nby {
                for bx in 0..lay.nbx {
                    let j = by * lay.nbx + bx;
                    let mut word = 0u32;
                    if m2.mode1[j] {
                        let mut n = 0;
                        for y in 0..4 {
                            for x in 0..8 {
                                if (x ^ y) & 1 == 0 {
                                    let v = u32::from(m2.val[(by * 4 + y) * lay.cw() + bx * 8 + x]);
                                    // Cell 0 shares its low bit with the layout selector: stored as 00 or 10.
                                    let raw = if n == 0 { (v >> 1) << 1 } else { v };
                                    word |= raw << (2 * n);
                                    n += 1;
                                }
                            }
                        }
                    } else {
                        for y in 0..4 {
                            for x in 0..8 {
                                if m2.val[(by * 4 + y) * lay.cw() + bx * 8 + x] == 3 {
                                    word |= 1 << (y * 8 + x);
                                }
                            }
                        }
                    }
                    let at = morton_index(bx as u32, by as u32, lay.nbx as u32, lay.nby as u32) * 8;
                    out[at..at + 4].copy_from_slice(&word.to_le_bytes());
                    out[at + 4..at + 8].copy_from_slice(&colour_word(&blocks[j], m2.mode1[j]).to_le_bytes());
                }
            }
            (out, m)
        };
        match &best {
            Some(b) if m.error >= b.0 * 0.995 => {
                // Less than half a percent better: count it, and stop after two such rounds in a row.
                stale += 1;
                if m.error < b.0 {
                    best = Some((m.error, bytes));
                }
            }
            _ => {
                stale = 0;
                best = Some((m.error, bytes));
            }
        }
        if stale >= 2 {
            break;
        }
        if round + 1 < rounds {
            refine(&lay, &src, &mut blocks, &m, 4);
        }
    }
    best.map(|b| b.1).ok_or_else(|| "PVRTC: nothing encoded".into())
}

/// Encodes the level and every smaller one down to 1 x 1 (each from the one above by a 2 x 2 average, alpha-weighted),
/// concatenated as the database stores a mip chain.
pub fn encode_pvrtc_chain(img: &ImageRGBA, four_bpp: bool) -> Result<Vec<u8>> {
    size_check(img)?;
    let mut out = encode_pvrtc_level(img, four_bpp)?;
    let mut cur = img.clone();
    while cur.width > 1 || cur.height > 1 {
        cur = halve(&cur);
        out.extend(encode_pvrtc_level(&cur, four_bpp)?);
    }
    Ok(out)
}

fn halve(img: &ImageRGBA) -> ImageRGBA {
    let (w, h) = ((img.width / 2).max(1), (img.height / 2).max(1));
    let mut out = ImageRGBA::new(w, h);
    for y in 0..h {
        for x in 0..w {
            let (mut acc, mut aw) = ([0u32; 3], 0u32);
            let mut asum = 0u32;
            let mut n = 0u32;
            for j in 0..2 {
                for i in 0..2 {
                    let (sx, sy) = (((x * 2 + i).min(img.width - 1)) as usize, ((y * 2 + j).min(img.height - 1)) as usize);
                    let p = &img.pixels[(sy * img.width as usize + sx) * 4..][..4];
                    let a = u32::from(p[3]);
                    for c in 0..3 {
                        acc[c] += u32::from(p[c]) * a;
                    }
                    aw += a;
                    asum += a;
                    n += 1;
                }
            }
            let o = &mut out.pixels[(y * w + x) as usize * 4..][..4];
            for c in 0..3 {
                o[c] = if aw > 0 { ((acc[c] + aw / 2) / aw) as u8 } else { 0 };
            }
            o[3] = ((asum + n / 2) / n) as u8;
        }
    }
    out
}
