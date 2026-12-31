//! The two busiest parts of the DXT encoder for processors with AVX2, eight numbers at once. Each does what its plain
//! version in dxt_enc.rs does, operation by operation: the rounding, and so the result, is the same.
use std::arch::x86_64::*;

/// What the fit of four colours needs to know of the numbers of pixels: aa, 2 * ab, bb, the determinant and a minus where there
/// is no answer, for every pair of first cuts and half of the last cuts, when all 16 pixels count.
#[repr(align(32))]
struct Weights([[f32; 8]; 5]);

static FULL: std::sync::OnceLock<Vec<Weights>> = std::sync::OnceLock::new();

const S1: f32 = 2.0 / 3.0;
const S2: f32 = 1.0 / 3.0;

fn full_weights() -> Vec<Weights> {
    let mut out = Vec::new();
    for i in 0..=16 {
        for j in i..=16 {
            for from in [1, 9] {
                if from + 7 < j {
                    continue;
                }
                let mut w = Weights([[0.0; 8]; 5]);
                for k in 0..8 {
                    let (w0, w1) = (i as f32, j as f32 - i as f32);
                    let (w2, w3) = ((from + k) as f32 - j as f32, 16.0 - (from + k) as f32);
                    let aa = w0 + S1 * S1 * w1 + S2 * S2 * w2;
                    let ab = S1 * (1.0 - S1) * w1 + S2 * (1.0 - S2) * w2;
                    let bb = w3 + (1.0 - S1) * (1.0 - S1) * w1 + (1.0 - S2) * (1.0 - S2) * w2;
                    let det = aa * bb - ab * ab;
                    w.0[0][k] = aa;
                    w.0[1][k] = 2.0 * ab;
                    w.0[2][k] = bb;
                    w.0[3][k] = if det > 1e-4 { det } else { 1.0 };
                    w.0[4][k] = if det > 1e-4 && from + k >= j { 0.0 } else { -1.0 };
                }
                out.push(w);
            }
        }
    }
    out
}

/// The best cuts so far, the best first; of equal ones the first found comes first.
struct Best {
    gains: [f32; 8],
    cuts: [[u8; 3]; 8],
    len: usize,
    keep: usize,
}

impl Best {
    /// What the next one has to be better than.
    #[inline(always)]
    fn least(&self) -> f32 {
        if self.len < self.keep { f32::NEG_INFINITY } else { self.gains[self.keep - 1] }
    }

    #[inline(always)]
    fn offer(&mut self, gain: f32, cut: [u8; 3]) {
        let mut at = self.len.min(self.keep - 1);
        while at > 0 && self.gains[at - 1] < gain {
            (self.gains[at], self.cuts[at]) = (self.gains[at - 1], self.cuts[at - 1]);
            at -= 1;
        }
        (self.gains[at], self.cuts[at]) = (gain, cut);
        self.len = (self.len + 1).min(self.keep);
    }
}

/// `best_cuts`: `run` holds the running sums of red, green, blue and the pixels. At most 7 are kept.
#[target_feature(enable = "avx2")]
pub(super) unsafe fn cuts(run: &[[f32; 17]; 4], three: bool, keep: usize) -> Vec<[u8; 3]> {
    let set = |v: f32| _mm256_set1_ps(v);
    let all = [set(run[0][16]), set(run[1][16]), set(run[2][16]), set(run[3][16])];
    let (none, small, two) = (set(f32::NEG_INFINITY), set(1e-4), set(2.0));
    // the running sums at 1..9 and at 9..17; a cut with everything before it empty has no answer
    let part = |c: usize, half: usize| unsafe { _mm256_loadu_ps(run[c].as_ptr().add(1 + 8 * half)) };
    let sums: [[__m256; 4]; 2] = std::array::from_fn(|h| std::array::from_fn(|c| part(c, h)));
    // every group of eight: the fits, the first two cuts, and which number the first of the eight has
    let mut fits = [none; 198];
    let mut groups = [[0u8; 3]; 198];
    let mut n = 0;
    // the two best numbers of every lane
    let (mut first, mut second) = (none, none);
    // lanes before the cut they follow stand for nothing
    let lanes = _mm256_setr_epi32(0, 1, 2, 3, 4, 5, 6, 7);
    let behind = |before: usize, from: usize| _mm256_castsi256_ps(_mm256_cmpgt_epi32(_mm256_set1_epi32(before as i32 - from as i32), lanes));
    macro_rules! keep_fit {
        ($fit:expr, $group:expr) => {{
            let fit = $fit;
            fits[n] = fit;
            groups[n] = $group;
            n += 1;
            let lower = _mm256_min_ps(first, fit);
            first = _mm256_max_ps(first, fit);
            second = _mm256_max_ps(second, lower);
        }};
    }
    // the sum of red, green and blue's gains
    macro_rules! gain {
        ($aa:expr, $twice:expr, $bb:expr, $ra:expr) => {{
            let (aa, twice, bb) = ($aa, $twice, $bb);
            let mut gain = _mm256_setzero_ps();
            for c in 0..3 {
                let ra = $ra(c);
                let rb = _mm256_sub_ps(all[c], ra);
                let first = _mm256_mul_ps(_mm256_mul_ps(ra, ra), bb);
                let second = _mm256_mul_ps(_mm256_mul_ps(twice, ra), rb);
                let third = _mm256_mul_ps(_mm256_mul_ps(rb, rb), aa);
                gain = _mm256_add_ps(gain, _mm256_add_ps(_mm256_sub_ps(first, second), third));
            }
            gain
        }};
    }
    // and that over the determinant
    macro_rules! fit {
        ($aa:expr, $ab:expr, $bb:expr, $ra:expr) => {{
            let (aa, ab, bb) = ($aa, $ab, $bb);
            let gain = gain!(aa, _mm256_mul_ps(two, ab), bb, $ra);
            let det = _mm256_sub_ps(_mm256_mul_ps(aa, bb), _mm256_mul_ps(ab, ab));
            let good = _mm256_cmp_ps::<_CMP_GT_OQ>(det, small);
            _mm256_blendv_ps(none, _mm256_div_ps(gain, det), good)
        }};
    }
    if three {
        // the last cut is where the third step begins: eight second cuts at once
        let (quarter, half) = (set(0.25), set(0.5));
        for i in 0..=16 {
            let (w0, at_i) = (set(run[3][i]), [0, 1, 2].map(|c| set(run[c][i])));
            for (h, r) in sums.iter().enumerate() {
                let from = 1 + 8 * h;
                if from + 7 < i {
                    continue;
                }
                let w1 = _mm256_mul_ps(quarter, _mm256_sub_ps(r[3], w0));
                let w3 = _mm256_sub_ps(all[3], r[3]);
                let ra = |c: usize| _mm256_add_ps(at_i[c], _mm256_mul_ps(_mm256_sub_ps(r[c], at_i[c]), half));
                let fit = fit!(_mm256_add_ps(w0, w1), w1, _mm256_add_ps(w3, w1), ra);
                keep_fit!(_mm256_blendv_ps(fit, none, behind(i, from)), [i as u8, 0, from as u8]);
            }
        }
    } else {
        let (t1, t2, vs2) = (1.0 - S1, 1.0 - S2, set(S2));
        let (aa2, ab2, bb2) = (set(S2 * S2), set(S2 * t2), set(t2 * t2));
        let full = (0..17).all(|n| run[3][n] == n as f32).then(|| FULL.get_or_init(full_weights));
        // red, green, blue of every cut side by side, and what the last cut adds to the first end
        let at: [__m128; 17] = std::array::from_fn(|n| _mm_setr_ps(run[0][n], run[1][n], run[2][n], 0.0));
        let (vs1, ws2) = (_mm_set1_ps(S1), _mm_set1_ps(S2));
        let third: [[__m256; 3]; 2] = std::array::from_fn(|h| std::array::from_fn(|c| _mm256_mul_ps(sums[h][c], vs2)));
        for i in 0..=16 {
            for j in i..=16 {
                let head = _mm_sub_ps(_mm_add_ps(at[i], _mm_mul_ps(_mm_sub_ps(at[j], at[i]), vs1)), _mm_mul_ps(at[j], ws2));
                let head = [
                    _mm256_broadcastss_ps(head),
                    _mm256_broadcastss_ps(_mm_shuffle_ps::<0x55>(head, head)),
                    _mm256_broadcastss_ps(_mm_shuffle_ps::<0xAA>(head, head)),
                ];
                for h in usize::from(j > 8)..2 {
                    let r = &sums[h];
                    let ra = |c: usize| _mm256_add_ps(head[c], third[h][c]);
                    let fit = if let Some(w) = full {
                        let w = w[n].0.each_ref().map(|x| unsafe { _mm256_load_ps(x.as_ptr()) });
                        let fit = _mm256_div_ps(gain!(w[0], w[1], w[2], ra), w[3]);
                        _mm256_blendv_ps(fit, none, w[4])
                    } else {
                        let (w0, w1, at_j) = (run[3][i], run[3][j] - run[3][i], set(run[3][j]));
                        let (aa1, ab1, bb1) = (set(w0 + S1 * S1 * w1), set(S1 * t1 * w1), set(t1 * t1 * w1));
                        let (w2, w3) = (_mm256_sub_ps(r[3], at_j), _mm256_sub_ps(all[3], r[3]));
                        let fit = fit!(
                            _mm256_add_ps(aa1, _mm256_mul_ps(aa2, w2)),
                            _mm256_add_ps(ab1, _mm256_mul_ps(ab2, w2)),
                            _mm256_add_ps(_mm256_add_ps(w3, bb1), _mm256_mul_ps(bb2, w2)),
                            ra
                        );
                        _mm256_blendv_ps(fit, none, behind(j, 1 + 8 * h))
                    };
                    keep_fit!(fit, [i as u8, j as u8, 1 + 8 * h as u8]);
                }
            }
        }
    }
    let mut best = Best { gains: [0.0; 8], cuts: [[0; 3]; 8], len: 0, keep: keep.min(7) };
    // 16 of the numbers are known: what is below the last of their best cannot be among the best of all
    let mut some = [0f32; 16];
    _mm256_storeu_ps(some.as_mut_ptr(), first);
    _mm256_storeu_ps(some[8..].as_mut_ptr(), second);
    some.sort_unstable_by(|a, b| b.total_cmp(a));
    let start = some[best.keep - 1].next_down();
    for (fit, &[i, j, from]) in fits[..n].iter().zip(&groups[..n]) {
        let mut better = _mm256_movemask_ps(_mm256_cmp_ps::<_CMP_GT_OQ>(*fit, set(best.least().max(start)))) as u32;
        if better == 0 {
            continue;
        }
        let mut f = [0f32; 8];
        _mm256_storeu_ps(f.as_mut_ptr(), *fit);
        while better != 0 {
            let k = better.trailing_zeros();
            better &= better - 1;
            if f[k as usize] > best.least() {
                let k8 = from + k as u8;
                best.offer(f[k as usize], if three { [i, k8, 17] } else { [i, j, k8] });
            }
        }
    }
    best.cuts[..best.len].to_vec()
}

/// The error of a block's alpha with a palette: for every pixel that counts, the square of the distance to the nearest value.
#[inline]
#[target_feature(enable = "avx2")]
pub(super) unsafe fn alpha_error(alphas: &[i16; 16], counts: &[i16; 16], palette: &[u8; 8]) -> i32 {
    let own = unsafe { _mm256_loadu_si256(alphas.as_ptr().cast()) };
    let mut near = _mm256_set1_epi16(-1);
    for &q in palette {
        let d = _mm256_sub_epi16(own, _mm256_set1_epi16(i16::from(q)));
        near = _mm256_min_epu16(near, _mm256_mullo_epi16(d, d)); // up to 65025: right as a number without a sign
    }
    let near = _mm256_and_si256(near, unsafe { _mm256_loadu_si256(counts.as_ptr().cast()) });
    // the sum of the low bytes and of the high ones
    let zero = _mm256_setzero_si256();
    let low = _mm256_sad_epu8(_mm256_and_si256(near, _mm256_set1_epi16(255)), zero);
    let high = _mm256_sad_epu8(_mm256_srli_epi16::<8>(near), zero);
    let both = _mm256_add_epi64(low, _mm256_slli_epi64::<8>(high));
    let half = _mm_add_epi64(_mm256_castsi256_si128(both), _mm256_extracti128_si256::<1>(both));
    _mm_cvtsi128_si32(_mm_add_epi64(half, _mm_unpackhi_epi64(half, half)))
}

/// The search of `best_ends`: from `at` outwards until no pair around the best one is better.
#[target_feature(enable = "avx2")]
pub(super) unsafe fn ends_around(count: &[i32; 4], sum: &[i32; 4], three: bool, max: i32, mut at: (i32, i32), mut least: i32) -> (i32, i32) {
    let set = |v: i32| _mm256_set1_epi32(v);
    let widened = |v: i32| if max == 31 { (v << 3) | (v >> 2) } else { (v << 2) | (v >> 4) };
    let (n, s) = (count.map(set), sum.map(|s| set(2 * s)));
    // what a step adds to the error: v * (v * count - 2 * sum)
    let part = |v: __m256i, k: usize| _mm256_mullo_epi32(v, _mm256_sub_epi32(_mm256_mullo_epi32(v, n[k]), s[k]));
    // a third of a number up to 765, rounded down
    let third = |v: __m256i| _mm256_mulhi_epu16(v, _mm256_set1_epi32(21846));
    loop {
        let from = at;
        let first = (from.1 - 2).max(0);
        let near = ((from.1 + 2).min(max) - first + 1) as usize;
        // up to five second ends, eight at once
        let b5 = _mm256_add_epi32(set(first), _mm256_setr_epi32(0, 1, 2, 3, 4, 4, 4, 4));
        let b = if max == 31 {
            _mm256_or_si256(_mm256_slli_epi32::<3>(b5), _mm256_srli_epi32::<2>(b5))
        } else {
            _mm256_or_si256(_mm256_slli_epi32::<2>(b5), _mm256_srli_epi32::<4>(b5))
        };
        let of_b = part(b, 1);
        for x in (from.0 - 2).max(0)..=(from.0 + 2).min(max) {
            let a = widened(x);
            let mut error = _mm256_add_epi32(of_b, set(a * (a * count[0] - 2 * sum[0])));
            if three {
                error = _mm256_add_epi32(error, part(_mm256_srli_epi32::<1>(_mm256_add_epi32(set(a), b)), 2));
            } else {
                error = _mm256_add_epi32(error, part(third(_mm256_add_epi32(set(2 * a), b)), 2));
                error = _mm256_add_epi32(error, part(third(_mm256_add_epi32(set(a), _mm256_slli_epi32::<1>(b))), 3));
            }
            if _mm256_movemask_epi8(_mm256_cmpgt_epi32(set(least), error)) != 0 {
                let mut e = [0i32; 8];
                _mm256_storeu_si256(e.as_mut_ptr().cast(), error);
                for (y, &e) in e[..near].iter().enumerate() {
                    if e < least {
                        (least, at) = (e, (x, first + y as i32));
                    }
                }
            }
        }
        if at == from {
            return at;
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_third_is_a_third() {
        assert!((0..=765u32).all(|v| (v * 21846) >> 16 == v / 3));
    }
}
