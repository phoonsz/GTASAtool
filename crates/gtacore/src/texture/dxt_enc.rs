//! DXT1 and DXT5 encoding for the smallest squared error of what the decoder shows (DECISIONS 138). Every pixel and channel counts
//! the same: no dithering, no weights for the eye. Slow on purpose; the result depends on nothing but the pixels.
use super::codec::{dxt5_alpha_palette, rgb565, thirds, Color};
use super::ImageRGBA;
use std::sync::atomic::{AtomicU16, Ordering};

#[cfg(target_arch = "x86_64")]
#[path = "dxt_wide.rs"]
mod wide;

/// The palette a pair of endpoints makes: four colours, or (DXT1 only) three and a clear one.
#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Four,
    Three,
}

impl Mode {
    /// Index of each step from the first endpoint to the second.
    #[inline(always)]
    fn steps(self) -> &'static [usize] {
        match self {
            Mode::Four => &[0, 2, 3, 1],
            Mode::Three => &[0, 2, 1],
        }
    }

    /// The palette's values of one channel, by index, as the decoder rounds them.
    #[inline(always)]
    fn values(self, a: i32, b: i32) -> [i32; 4] {
        match self {
            Mode::Four => [a, b, (2 * a + b) / 3, (a + 2 * b) / 3],
            Mode::Three => [a, b, (a + b) / 2, 0],
        }
    }

    #[inline(always)]
    fn colours(self) -> usize {
        self.steps().len()
    }
}

/// The pixels of a block as red, green and blue of 16 values each, so that all 16 are compared at once. `counts` is 0 for
/// the pixels a DXT1 picture with holes leaves clear, and for those outside a picture smaller than a block.
struct Block {
    lanes: [[i16; 16]; 3],
    counts: [i32; 16],
}

/// The indices from which `settle` went on in one mode, with the round it was in: whoever comes there in the same round or a
/// later one finds nothing new.
struct Been {
    bits: [u32; 128],
    rounds: [u8; 128],
    len: usize,
}

impl Been {
    fn new() -> Been {
        Been { bits: [0; 128], rounds: [0; 128], len: 0 }
    }

    #[inline(always)]
    fn before(&mut self, bits: u32, round: u8) -> bool {
        let n = self.len.min(128);
        // whole groups of eight, so that they are compared at once
        for (g, group) in self.bits[..n.next_multiple_of(8)].chunks_exact(8).enumerate() {
            if group.iter().fold(false, |any, &b| any | (b == bits)) {
                if let Some(k) = (8 * g..n.min(8 * g + 8)).find(|&k| self.bits[k] == bits) {
                    let known = self.rounds[k] <= round;
                    self.rounds[k] = self.rounds[k].min(round);
                    return known;
                }
            }
        }
        if n < 128 {
            (self.bits[n], self.rounds[n]) = (bits, round);
            self.len = n + 1;
        }
        false
    }
}

/// The best block found so far. Endpoints are in the order of `mode`'s steps, not yet that of the file.
struct Found {
    error: i32,
    ends: (u16, u16),
    bits: u32,
    mode: Mode,
}

#[inline(always)]
fn index_of(bits: u32, n: usize) -> usize {
    ((bits >> (2 * n)) & 3) as usize
}

// The best index per pixel and the sum of the squared differences.
#[inline(always)]
fn assign(block: &Block, (c0, c1): (u16, u16), mode: Mode) -> (u32, i32) {
    let (e0, e1) = (rgb565(c0), rgb565(c1));
    let palette = [0, 1, 2].map(|c| mode.values(i32::from(e0[c]), i32::from(e1[c])));
    let (mut best, mut index) = ([i32::MAX; 16], [0i32; 16]);
    for k in 0..mode.colours() {
        let mut error = [0i32; 16];
        for (lane, values) in block.lanes.iter().zip(&palette) {
            let value = values[k] as i16;
            for n in 0..16 {
                let d = i32::from(lane[n] - value);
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
    (bits, best.iter().zip(&block.counts).map(|(e, c)| e * c).sum())
}

/// A 5 or 6 bit value as the decoder widens it.
#[inline(always)]
fn widened(v: i32, max: i32) -> i32 {
    if max == 31 { (v << 3) | (v >> 2) } else { (v << 2) | (v >> 4) }
}

/// The best endpoints of one channel for fixed indices, by the decoder's own rounding: from the least-squares ends outwards
/// until no pair around the best one is better; all pairs when the indices do not say where the ends are.
#[inline(always)]
fn best_ends<const WIDE: bool>(count: &[i32; 4], sum: &[i32; 4], mode: Mode, max: i32) -> (i32, i32) {
    let error = |a: i32, b: i32| -> i32 {
        let v = mode.values(widened(a, max), widened(b, max));
        (0..mode.colours()).map(|k| v[k] * (v[k] * count[k] - 2 * sum[k])).sum()
    };
    let (mut aa, mut ab, mut bb, mut ra, mut rb) = (0f64, 0f64, 0f64, 0f64, 0f64);
    for (step, &k) in mode.steps().iter().enumerate() {
        let b = step as f64 / (mode.colours() - 1) as f64;
        let (a, n, s) = (1.0 - b, f64::from(count[k]), f64::from(sum[k]));
        aa += a * a * n;
        ab += a * b * n;
        bb += b * b * n;
        ra += a * s;
        rb += b * s;
    }
    let det = aa * bb - ab * ab;
    if det < 1e-6 {
        let all = || {
            let pairs = (0..=max).flat_map(|a| (0..=max).map(move |b| (a, b)));
            pairs.min_by_key(|&(a, b)| (error(a, b), (a - b).abs())).unwrap_or((0, 0))
        };
        // all pixels at one index and of one colour: the answer depends on nothing else, and is remembered
        let mut used = (0..4).filter(|&k| count[k] > 0);
        let (Some(k), None) = (used.next(), used.next()) else { return all() };
        if sum[k] % count[k] != 0 {
            return all();
        }
        static KNOWN: [AtomicU16; 4096] = [const { AtomicU16::new(0) }; 4096];
        let place = usize::from(mode == Mode::Three) << 11 | usize::from(max == 31) << 10 | k << 8 | (sum[k] / count[k]) as usize;
        let known = i32::from(KNOWN[place].load(Ordering::Relaxed));
        if known > 0 {
            return ((known - 1) >> 6, (known - 1) & 63);
        }
        let (a, b) = all();
        KNOWN[place].store((a << 6 | b) as u16 + 1, Ordering::Relaxed);
        return (a, b);
    }
    let near = |v: f64| ((v * f64::from(max) / 255.0).round() as i32).clamp(0, max);
    let mut at = (near((ra * bb - rb * ab) / det), near((rb * aa - ra * ab) / det));
    let mut least = error(at.0, at.1);
    #[cfg(target_arch = "x86_64")]
    if WIDE {
        // SAFETY: WIDE says that the processor has AVX2.
        return unsafe { wide::ends_around(count, sum, mode == Mode::Three, max, at, least) };
    }
    loop {
        let from = at;
        for a in (from.0 - 2).max(0)..=(from.0 + 2).min(max) {
            for b in (from.1 - 2).max(0)..=(from.1 + 2).min(max) {
                let e = error(a, b);
                if e < least {
                    (least, at) = (e, (a, b));
                }
            }
        }
        if at == from {
            return at;
        }
    }
}

impl Found {
    #[inline(always)]
    fn offer(&mut self, block: &Block, ends: (u16, u16), mode: Mode) -> u32 {
        let (bits, error) = assign(block, ends, mode);
        if error < self.error {
            *self = Found { error, ends, bits, mode };
        }
        bits
    }

    /// Endpoints for the indices, indices for the endpoints, until neither changes. The error never grows on the way.
    /// The way depends on the indices alone: where another one of the same mode went on from, `been` ends it.
    #[inline(always)]
    fn settle<const WIDE: bool>(&mut self, block: &Block, mut bits: u32, mode: Mode, been: &mut Been) {
        for round in 0..12 {
            if self.error == 0 || been.before(bits, round) {
                return;
            }
            let (mut count, mut sums) = ([0i32; 4], [[0i32; 4]; 3]);
            for n in 0..16 {
                let k = index_of(bits, n);
                count[k] += block.counts[n];
                for (sum, lane) in sums.iter_mut().zip(&block.lanes) {
                    sum[k] += block.counts[n] * i32::from(lane[n]);
                }
            }
            let (mut c0, mut c1) = (0, 0);
            for (sum, (shift, max)) in sums.iter().zip([(11, 31), (5, 63), (0, 31)]) {
                let (a, b) = best_ends::<WIDE>(&count, sum, mode, max);
                c0 |= (a as u16) << shift;
                c1 |= (b as u16) << shift;
            }
            let next = self.offer(block, (c0, c1), mode);
            if next == bits {
                return;
            }
            bits = next;
        }
    }

    /// Cluster fit: the pixels in their order along `axis`, cut into the steps of the palette in every way. The cuts whose
    /// unrounded endpoints fit best are settled.
    #[inline(always)]
    fn try_axis<const WIDE: bool>(&mut self, block: &Block, axis: [f32; 3], mode: Mode, keep: usize, seen: &mut Vec<([u8; 16], Mode)>, been: &mut Been) {
        let along: [f32; 16] = std::array::from_fn(|n| (0..3).map(|c| f32::from(block.lanes[c][n]) * axis[c]).sum());
        let mut order: [u8; 16] = std::array::from_fn(|n| n as u8);
        order.sort_by(|&a, &b| along[a as usize].total_cmp(&along[b as usize]).then(a.cmp(&b)));
        if seen.contains(&(order, mode)) {
            return;
        }
        seen.push((order, mode));
        for cut in best_cuts::<WIDE>(block, &order, mode, keep) {
            let mut bits = 0u32;
            for (i, &n) in order.iter().enumerate() {
                let step = cut.iter().filter(|&&c| usize::from(c) <= i).count();
                bits |= (mode.steps()[step] as u32) << (2 * n);
            }
            self.settle::<WIDE>(block, bits, mode, been);
        }
    }

    /// The colour half of the block as it stands in the file.
    fn in_file_order(&self) -> [u8; 8] {
        let ((c0, c1), bits) = (self.ends, self.bits);
        let (c0, c1, bits) = match self.mode {
            Mode::Four if c0 > c1 => (c0, c1, bits),
            Mode::Four if c0 == c1 => (c0, c1, 0), // one colour, whichever way it is read
            Mode::Four => (c1, c0, bits ^ 0x5555_5555),
            Mode::Three if c0 <= c1 => (c0, c1, bits),
            // indices 0 and 1 change places, 2 (the middle) and 3 (clear) stay
            Mode::Three => (c1, c0, bits ^ (!(bits >> 1) & 0x5555_5555)),
        };
        let mut out = [0; 8];
        out[..2].copy_from_slice(&c0.to_le_bytes());
        out[2..4].copy_from_slice(&c1.to_le_bytes());
        out[4..].copy_from_slice(&bits.to_le_bytes());
        out
    }
}

/// The `keep` best ways to cut the ordered pixels: where the second, third and fourth step begin.
fn best_cuts<const WIDE: bool>(block: &Block, order: &[u8; 16], mode: Mode, keep: usize) -> Vec<[u8; 3]> {
    // running sums, a lane for each of red, green, blue and the number of pixels
    let mut run = [[0f32; 17]; 4];
    for (i, &n) in order.iter().enumerate() {
        let n = usize::from(n);
        let w = block.counts[n] as f32;
        for c in 0..3 {
            run[c][i + 1] = run[c][i] + w * f32::from(block.lanes[c][n]);
        }
        run[3][i + 1] = run[3][i] + w;
    }
    #[cfg(target_arch = "x86_64")]
    if WIDE {
        // SAFETY: WIDE says that the processor has AVX2.
        return unsafe { wide::cuts(&run, mode == Mode::Three, keep) };
    }
    let all = run.map(|r| r[16]);
    let mut best: Vec<(f32, [u8; 3])> = Vec::with_capacity(keep + 1);
    let mut offer = |gain: f32, cut: [u8; 3]| {
        if best.len() < keep || gain > best[best.len() - 1].0 {
            let at = best.partition_point(|b| b.0 >= gain);
            best.insert(at, (gain, cut));
            best.truncate(keep);
        }
    };
    // how much of the first endpoint is in the second and third step
    let (s1, s2) = if mode == Mode::Four { (2.0 / 3.0, 1.0 / 3.0) } else { (0.5, 0.0) };
    for i in 0..=16 {
        for j in i..=16 {
            let (w0, w1) = (run[3][i], run[3][j] - run[3][i]);
            let (mut aa, mut ab, mut bb, mut gain) = ([0f32; 17], [0f32; 17], [0f32; 17], [0f32; 17]);
            for k in 0..17 {
                let (w2, w3) = (run[3][k] - run[3][j], all[3] - run[3][k]);
                aa[k] = w0 + s1 * s1 * w1 + s2 * s2 * w2;
                ab[k] = s1 * (1.0 - s1) * w1 + s2 * (1.0 - s2) * w2;
                bb[k] = w3 + (1.0 - s1) * (1.0 - s1) * w1 + (1.0 - s2) * (1.0 - s2) * w2;
            }
            for c in 0..3 {
                let r = &run[c];
                let head = r[i] + (r[j] - r[i]) * s1 - r[j] * s2;
                for k in 0..17 {
                    let ra = head + r[k] * s2;
                    let rb = all[c] - ra;
                    gain[k] += ra * ra * bb[k] - 2.0 * ab[k] * ra * rb + rb * rb * aa[k];
                }
            }
            // three colours have no fourth step: the last cut is at the end of the third one
            let last = if mode == Mode::Four { j..17 } else { j..j + 1 };
            for k in last {
                let det = aa[k] * bb[k] - ab[k] * ab[k];
                if det > 1e-4 {
                    let cut = if mode == Mode::Four { [i, j, k] } else { [i, j, 17] };
                    offer(gain[k] / det, cut.map(|x| x as u8));
                }
            }
        }
    }
    best.into_iter().map(|b| b.1).collect()
}

/// The main axis of the pixels' colours.
#[inline(always)]
fn main_axis(block: &Block) -> [f32; 3] {
    let total = block.counts.iter().sum::<i32>().max(1) as f32;
    let used = || (0..16).filter(|&n| block.counts[n] > 0);
    let mean = [0, 1, 2].map(|c| used().map(|n| f32::from(block.lanes[c][n])).sum::<f32>() / total);
    let cov = [0, 1, 2].map(|i| [0, 1, 2].map(|j| used().map(|n| (f32::from(block.lanes[i][n]) - mean[i]) * (f32::from(block.lanes[j][n]) - mean[j])).sum::<f32>()));
    // the longest column is never at a right angle to the axis
    let long = (0..3).max_by(|&i, &j| cov[i][i].total_cmp(&cov[j][j])).unwrap_or(0);
    let mut axis = cov[long];
    for _ in 0..16 {
        let next = cov.map(|row| (0..3).map(|j| row[j] * axis[j]).sum::<f32>());
        let len = next.iter().map(|v| v * v).sum::<f32>().sqrt();
        if len < 1e-3 {
            break;
        }
        axis = next.map(|v| v / len);
    }
    axis
}

pub(super) fn pack565(c: Color) -> u16 {
    let q = |v: u8, max: u32| ((u32::from(v) * max + 127) / 255).min(max) as u16;
    (q(c[0], 31) << 11) | (q(c[1], 63) << 5) | q(c[2], 31)
}

// Palette of a 4-colour block as the decoder builds it, and the best index per pixel with its total error.
#[inline(always)]
fn dxt_palette(c0: u16, c1: u16) -> [Color; 4] {
    let (p0, p1) = (rgb565(c0), rgb565(c1));
    let [p2, p3] = thirds(p0, p1);
    [p0, p1, p2, p3]
}

// `lanes`: the block's red, green and blue as 16 values each, so that all 16 pixels are compared at once.
#[inline(always)]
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
#[inline(always)]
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

// The first guess, and all there was until GTASAtool 1.4.2: two starting pairs (the extreme pixels by luminance, and the ends of the principal axis of the block), each
// improved by repeating "pick the indices, refit the endpoints, round them to 565" a few times. The pair with the
// smallest error wins.
#[inline(always)]
fn first_try(px: &[Color; 16]) -> (u16, u16) {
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
    let mut best: Option<(i32, u16, u16)> = None;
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
                best = Some((err, c0, c1));
            }
            let Some((f0, f1)) = dxt_refit(px, bits) else { break };
            let (n0, n1) = dxt_order(pack565_f(f0), pack565_f(f1));
            if (n0, n1) == (c0, c1) {
                break;
            }
            (c0, c1) = (n0, n1);
        }
    }
    best.map_or((1, 0), |b| (b.1, b.2))
}

/// The colour half of a block. `inside`: the pixels that are in the picture. `clear`: DXT1 pixels that are holes. `three`: DXT1,
/// where three colours are allowed too.
#[inline(always)]
fn colour_block<const WIDE: bool>(px: &[Color; 16], inside: &[bool; 16], clear: &[bool; 16], three: bool) -> [u8; 8] {
    let holes = clear.contains(&true);
    let counted: [bool; 16] = std::array::from_fn(|n| inside[n] && !clear[n]);
    let Some(first) = counted.iter().position(|&c| c) else { return [0, 0, 0, 0, 0xFF, 0xFF, 0xFF, 0xFF] };
    let block = Block { lanes: [0, 1, 2].map(|c| px.map(|p| i16::from(p[c]))), counts: counted.map(i32::from) };
    let mut best = Found { error: i32::MAX, ends: (0, 0), bits: 0, mode: Mode::Three };
    let modes: &[Mode] = match (three, holes) {
        (true, true) => &[Mode::Three],
        (true, false) => &[Mode::Four, Mode::Three],
        _ => &[Mode::Four],
    };
    let mut been = Been::new();
    if !holes {
        let ends = first_try(px);
        let bits = best.offer(&block, ends, Mode::Four);
        best.settle::<WIDE>(&block, bits, Mode::Four, &mut been);
    }
    let flat = (0..16).all(|n| !counted[n] || px[n][..3] == px[first][..3]);
    for &mode in modes {
        if mode == Mode::Three {
            been.len = 0;
        }
        if flat {
            // one colour: between the endpoints there are more shades than at them
            best.settle::<WIDE>(&block, 0, mode, &mut been);
            best.settle::<WIDE>(&block, 0xAAAA_AAAA, mode, &mut been);
            continue;
        }
        let mut seen = Vec::new();
        best.try_axis::<WIDE>(&block, main_axis(&block), mode, 6, &mut seen, &mut been);
        for axis in [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [1.0, 1.0, 1.0]] {
            best.try_axis::<WIDE>(&block, axis, mode, 2, &mut seen, &mut been);
        }
        // along the line between the best endpoints, as long as that finds better ones
        for _ in 0..4 {
            let (before, e0, e1) = (best.error, rgb565(best.ends.0), rgb565(best.ends.1));
            if before == 0 {
                break;
            }
            best.try_axis::<WIDE>(&block, [0, 1, 2].map(|c| f32::from(e1[c]) - f32::from(e0[c])), mode, 4, &mut seen, &mut been);
            if best.error == before {
                break;
            }
        }
    }
    let mut out = best.in_file_order();
    if holes {
        let bits = clear.iter().enumerate().fold(crate::rd32(&out, 4), |bits, (n, &c)| if c { bits | 3 << (2 * n) } else { bits });
        out[4..].copy_from_slice(&bits.to_le_bytes());
    }
    out
}

/// Two alpha endpoints and their 16 indices of 3 bits: a0 > a1 has six steps between them, a0 <= a1 four and the exact 0
/// and 255. All pairs from a little outside the block's values to a quarter of the way in are tried, for both layouts.
#[inline(always)]
fn alpha_block<const WIDE: bool>(px: &[Color; 16], inside: &[bool; 16]) -> [u8; 8] {
    let alphas = px.map(|p| i32::from(p[3]));
    let counts = inside.map(i32::from);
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
        (best.iter().zip(&counts).map(|(e, c)| e * c).sum(), bits)
    };
    let used = |keep: fn(i32) -> bool| {
        let own = || (0..16).filter(|&n| inside[n]).map(|n| alphas[n]).filter(|&a| keep(a));
        own().min().zip(own().max())
    };
    let (low, high) = used(|_| true).unwrap_or((255, 255));
    let mut best = (i32::MAX, 0, 0, 0);
    let (lanes, counted) = (alphas.map(|a| a as i16), inside.map(|c| -i16::from(c)));
    let mut offer = |a0: i32, a1: i32| {
        #[cfg(target_arch = "x86_64")]
        // SAFETY: WIDE says that the processor has AVX2.
        if WIDE && unsafe { wide::alpha_error(&lanes, &counted, &dxt5_alpha_palette(a0 as u8, a1 as u8)) } >= best.0 {
            return false; // not better: no need for the indices. (An exact one ends the search.)
        }
        let (error, bits) = fit(a0 as u8, a1 as u8);
        if error < best.0 {
            best = (error, a0, a1, bits);
        }
        best.0 == 0
    };
    // the plain ends first: most blocks need no more
    let ends = if high > low { (high, low) } else if high < 255 { (high + 1, low) } else { (high, low - 1) };
    let inner = used(|a| a != 0 && a != 255);
    let mut exact = offer(ends.0, ends.1) || inner.is_some_and(|(lo, hi)| offer(lo, hi));
    let around = |lo: i32, hi: i32| {
        let reach = (hi - lo) / 4 + 2;
        ((lo - 4).max(0)..=(lo + reach).min(255), (hi - reach).max(0)..=(hi + 4).min(255))
    };
    for (layout, range) in [Some((low, high)), inner].into_iter().enumerate() {
        let Some((lows, highs)) = range.map(|(lo, hi)| around(lo, hi)) else { continue };
        for (lo, hi) in lows.flat_map(|lo| highs.clone().map(move |hi| (lo, hi))).filter(|(lo, hi)| lo < hi) {
            if exact {
                break;
            }
            exact = if layout == 0 { offer(hi, lo) } else { offer(lo, hi) };
        }
    }
    let mut out = [best.1 as u8, best.2 as u8, 0, 0, 0, 0, 0, 0];
    out[2..].copy_from_slice(&best.3.to_le_bytes()[..6]);
    out
}

/// DXT3 data as DXT5: the colours stay as they are, only the 4 bit alpha is written the other way.
pub fn dxt3_to_dxt5(data: &[u8]) -> Vec<u8> {
    #[cfg(target_arch = "x86_64")]
    if std::arch::is_x86_feature_detected!("avx2") {
        // SAFETY: the processor has AVX2.
        return unsafe { alpha_wide(data) };
    }
    alpha_blocks::<false>(data)
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn alpha_wide(data: &[u8]) -> Vec<u8> {
    alpha_blocks::<true>(data)
}

#[inline(always)]
fn alpha_blocks<const WIDE: bool>(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len());
    for block in data.chunks_exact(16) {
        let px = std::array::from_fn(|i| [0, 0, 0, ((block[i / 2] >> (4 * (i & 1))) & 15) * 17]);
        out.extend(alpha_block::<WIDE>(&px, &[true; 16]));
        out.extend_from_slice(&block[8..]);
    }
    out
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Dxt1,
    /// Pixels under half alpha are holes.
    Dxt1Holes,
    Dxt5,
}

/// Encodes one image level, as DXT5 or as DXT1 without alpha.
pub fn encode_dxt_level(img: &ImageRGBA, dxt5: bool) -> Vec<u8> {
    encode(img, if dxt5 { Kind::Dxt5 } else { Kind::Dxt1 })
}

/// Encodes one image level as DXT1 with holes where alpha is under a half.
pub fn encode_dxt1_with_holes(img: &ImageRGBA) -> Vec<u8> {
    encode(img, Kind::Dxt1Holes)
}

fn encode(img: &ImageRGBA, kind: Kind) -> Vec<u8> {
    #[cfg(target_arch = "x86_64")]
    if std::arch::is_x86_feature_detected!("avx2") {
        // SAFETY: the processor has AVX2.
        return unsafe { encode_wide(img, kind) };
    }
    encode_blocks::<false>(img, kind)
}

/// The same for processors with AVX2. Every number is computed by the same steps in the same order, so the blocks are the
/// same on all processors (DECISIONS 146).
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn encode_wide(img: &ImageRGBA, kind: Kind) -> Vec<u8> {
    encode_blocks::<true>(img, kind)
}

#[inline(always)]
fn encode_blocks<const WIDE: bool>(img: &ImageRGBA, kind: Kind) -> Vec<u8> {
    let (w, h) = (img.width as usize, img.height as usize);
    let (bw, bh) = (w.div_ceil(4), h.div_ceil(4));
    let size = if kind == Kind::Dxt5 { 16 } else { 8 };
    let mut out = Vec::with_capacity(bw * bh * size);
    let mut last: Option<[Color; 16]> = None;
    for (by, bx) in (0..bh).flat_map(|y| (0..bw).map(move |x| (y, x))) {
        let mut inside = [true; 16];
        // outside the picture its last row and column go on
        let px: [Color; 16] = std::array::from_fn(|n| {
            let (x, y) = (bx * 4 + n % 4, by * 4 + n / 4);
            inside[n] = x < w && y < h;
            let at = (y.min(h - 1) * w + x.min(w - 1)) * 4;
            [img.pixels[at], img.pixels[at + 1], img.pixels[at + 2], img.pixels[at + 3]]
        });
        if inside == [true; 16] && last == Some(px) {
            out.extend_from_within(out.len() - size..); // the same pixels as the block before
            continue;
        }
        last = Some(px).filter(|_| inside == [true; 16]);
        if kind == Kind::Dxt5 {
            out.extend(alpha_block::<WIDE>(&px, &inside));
        }
        let clear = px.map(|p| kind == Kind::Dxt1Holes && p[3] < 128);
        out.extend(colour_block::<WIDE>(&px, &inside, &clear, kind != Kind::Dxt5));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whatever the processor, the blocks are the same.
    #[test]
    fn plain_and_wide_blocks_are_equal() {
        let mut seed = 7u32;
        let mut next = |n: u32| {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (seed >> 16) % n
        };
        for round in 0..40 {
            let (w, h) = (4 * (1 + next(12)), if round % 5 == 0 { 7 } else { 32 });
            let (base, spread) = ([next(256), next(256), next(256), next(256)], 1 + next(200));
            let mut pixels = Vec::new();
            for y in 0..h {
                for x in 0..w {
                    let slope = (x * 3 + y * 5) * (round % 3);
                    pixels.extend(base.map(|b| (b + slope + next(spread)).min(255) as u8));
                    if round % 4 == 1 && (x / 4 + y / 4) % 2 == 0 {
                        let at = pixels.len() - 4;
                        pixels[at..].copy_from_slice(&base.map(|b| b as u8)); // blocks of one colour
                    }
                }
            }
            let img = ImageRGBA { width: w, height: h, pixels };
            for kind in [Kind::Dxt1, Kind::Dxt1Holes, Kind::Dxt5] {
                assert!(encode(&img, kind) == encode_blocks::<false>(&img, kind), "round {round}");
            }
            let some: Vec<u8> = img.pixels[..img.pixels.len() / 16 * 16].to_vec();
            assert!(dxt3_to_dxt5(&some) == alpha_blocks::<false>(&some), "round {round}");
        }
    }
}
