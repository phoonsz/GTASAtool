//! Writes PNG files: 8 bits a channel, with alpha. Made for speed (DECISIONS 147): one look back per place, the filter of
//! every row by the smallest sum, codes made for every block.
use super::ImageRGBA;

/// Slicing by 8: the sum is over every byte of a station (up to 260 MB).
fn crc32(data: &[u8]) -> u32 {
    static TABLES: std::sync::OnceLock<Box<[[u32; 256]; 8]>> = std::sync::OnceLock::new();
    let t = TABLES.get_or_init(|| {
        let mut t = Box::new([[0u32; 256]; 8]);
        for i in 0..256u32 {
            t[0][i as usize] = (0..8).fold(i, |c, _| if c & 1 != 0 { c >> 1 ^ 0xEDB8_8320 } else { c >> 1 });
        }
        for k in 1..8 {
            for i in 0..256 {
                let c = t[k - 1][i];
                t[k][i] = c >> 8 ^ t[0][(c & 255) as usize];
            }
        }
        t
    });
    let mut c = !0u32;
    let mut eight = data.chunks_exact(8);
    for b in &mut eight {
        let x = c ^ u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
        c = t[7][(x & 255) as usize] ^ t[6][(x >> 8 & 255) as usize] ^ t[5][(x >> 16 & 255) as usize] ^ t[4][(x >> 24) as usize]
            ^ t[3][usize::from(b[4])] ^ t[2][usize::from(b[5])] ^ t[1][usize::from(b[6])] ^ t[0][usize::from(b[7])];
    }
    for &b in eight.remainder() {
        c = c >> 8 ^ t[0][((c ^ u32::from(b)) & 255) as usize];
    }
    !c
}

/// The row as filter `kind` leaves it, `above` being the row before (0s for the first).
fn filter(kind: u8, row: &[u8], above: &[u8], out: &mut [u8]) {
    let n = row.len();
    match kind {
        1 => {
            out[..4].copy_from_slice(&row[..4]);
            for i in 4..n {
                out[i] = row[i].wrapping_sub(row[i - 4]);
            }
        }
        2 => {
            for i in 0..n {
                out[i] = row[i].wrapping_sub(above[i]);
            }
        }
        4 => {
            for i in 0..4 {
                out[i] = row[i].wrapping_sub(above[i]);
            }
            for i in 4..n {
                let (a, b, c) = (i16::from(row[i - 4]), i16::from(above[i]), i16::from(above[i - 4]));
                let (pa, pb, pc) = ((b - c).abs(), (a - c).abs(), (a + b - 2 * c).abs());
                let near = if pb <= pc { b } else { c };
                let near = if pa <= pb && pa <= pc { a } else { near };
                out[i] = row[i].wrapping_sub(near as u8);
            }
        }
        _ => out.copy_from_slice(row),
    }
}

/// How far a filtered row is from 0.
fn weight(row: &[u8]) -> u32 {
    row.iter().map(|&b| u32::from((b as i8).unsigned_abs())).sum()
}

/// All rows, each after the number of its filter.
fn filtered(image: &ImageRGBA) -> Vec<u8> {
    let line = image.width as usize * 4;
    let mut out = Vec::with_capacity((line + 1) * image.height as usize);
    let zero = vec![0u8; line];
    let (mut best, mut now) = (vec![0u8; line], vec![0u8; line]);
    let mut above = &zero[..];
    for row in image.pixels.chunks_exact(line) {
        let mut least = (u32::MAX, 0);
        for kind in [0, 1, 2, 4] {
            filter(kind, row, above, &mut now);
            let w = weight(&now);
            if w < least.0 {
                least = (w, kind);
                std::mem::swap(&mut best, &mut now);
            }
        }
        out.push(least.1);
        out.extend_from_slice(&best);
        above = row;
    }
    out
}

struct Bits {
    out: Vec<u8>,
    hold: u64,
    count: u32,
}

impl Bits {
    #[inline(always)]
    fn put(&mut self, value: u32, bits: u32) {
        self.hold |= u64::from(value) << self.count;
        self.count += bits;
        if self.count >= 32 {
            self.out.extend_from_slice(&(self.hold as u32).to_le_bytes());
            self.hold >>= 32;
            self.count -= 32;
        }
    }

    fn finish(mut self) -> Vec<u8> {
        let n = self.count.div_ceil(8) as usize;
        self.out.extend_from_slice(&self.hold.to_le_bytes()[..n]);
        self.out
    }
}

/// Code lengths of at most `most` bits for numbers used `counts` times.
fn lengths(counts: &[u32], most: usize) -> Vec<u8> {
    let mut used: Vec<(u32, u16)> = counts.iter().enumerate().filter(|c| *c.1 > 0).map(|(i, &c)| (c, i as u16)).collect();
    let mut out = vec![0u8; counts.len()];
    if used.len() < 2 {
        // a code needs two numbers to be whole
        let one = used.first().map_or(0, |u| usize::from(u.1));
        out[one] = 1;
        out[usize::from(one == 0)] = 1;
        return out;
    }
    used.sort_unstable();
    // two queues, both in order: the numbers, and the pairs made of the two rarest
    let n = used.len();
    let mut weight: Vec<u64> = used.iter().map(|u| u64::from(u.0)).collect();
    let mut parent = vec![0usize; 2 * n - 1];
    let (mut a, mut b) = (0, n);
    for made in n..2 * n - 1 {
        let mut sum = 0;
        for _ in 0..2 {
            let take = if b >= made || a < n && weight[a] <= weight[b] { &mut a } else { &mut b };
            sum += weight[*take];
            parent[*take] = made;
            *take += 1;
        }
        weight.push(sum);
    }
    let mut depth = vec![0usize; 2 * n - 1];
    let mut of_length = vec![0u32; most + 1];
    for i in (0..2 * n - 2).rev() {
        depth[i] = depth[parent[i]] + 1;
        if i < n {
            of_length[depth[i].min(most)] += 1;
        }
    }
    // codes cut to the longest length take too much room: shorter ones are made longer until all fit
    let mut room: u64 = (1..=most).map(|l| u64::from(of_length[l]) << (most - l)).sum();
    while room > 1 << most {
        of_length[most] -= 1;
        let l = (1..most).rev().find(|&l| of_length[l] > 0).unwrap_or(1);
        of_length[l] -= 1;
        of_length[l + 1] += 2;
        room -= 1;
    }
    let mut rarest = used.iter();
    for l in (1..=most).rev() {
        for u in rarest.by_ref().take(of_length[l] as usize) {
            out[usize::from(u.1)] = l as u8;
        }
    }
    out
}

/// The codes for the lengths, turned round as deflate wants them.
fn codes(lengths: &[u8]) -> Vec<u16> {
    let mut first = [0u16; 16];
    let mut code = 0u16;
    let mut count = [0u16; 16];
    lengths.iter().filter(|&&l| l > 0).for_each(|&l| count[usize::from(l)] += 1);
    for l in 1..16 {
        code = (code + count[l - 1]) << 1;
        first[l] = code;
    }
    lengths
        .iter()
        .map(|&l| {
            let l = usize::from(l);
            if l == 0 {
                return 0;
            }
            first[l] += 1;
            (first[l] - 1).reverse_bits() >> (16 - l)
        })
        .collect()
}

/// (number, extra bits, value of those) of a length of 3 to 258.
#[inline(always)]
fn length_code(n: usize) -> (usize, u32, u32) {
    if n == 258 {
        return (285, 0, 0);
    }
    let m = n as u32 - 3;
    if m < 8 {
        return (257 + m as usize, 0, 0);
    }
    let e = m.ilog2() - 2;
    (257 + 4 * e as usize + (m >> e) as usize, e, m & ((1 << e) - 1))
}

/// The same for a distance of 1 to 32768.
#[inline(always)]
fn distance_code(n: usize) -> (usize, u32, u32) {
    let m = n as u32 - 1;
    if m < 4 {
        return (m as usize, 0, 0);
    }
    let e = m.ilog2() - 1;
    (2 * e as usize + (m >> e) as usize, e, m & ((1 << e) - 1))
}

/// A block: its codes, then `tokens` (a byte, or length << 16 | distance).
fn block(bits: &mut Bits, tokens: &[u32], last: bool) {
    let (mut literals, mut distances) = ([0u32; 286], [0u32; 30]);
    literals[256] = 1;
    for &t in tokens {
        if t < 256 {
            literals[t as usize] += 1;
        } else {
            literals[length_code(t as usize >> 16).0] += 1;
            distances[distance_code(t as usize & 0xFFFF).0] += 1;
        }
    }
    let (ll, dl) = (lengths(&literals, 15), lengths(&distances, 15));
    let (lc, dc) = (codes(&ll), codes(&dl));
    let end = |l: &[u8], least: usize| l.iter().rposition(|&x| x > 0).map_or(least, |i| (i + 1).max(least));
    let (nl, nd) = (end(&ll, 257), end(&dl, 1));
    // the lengths themselves, with runs
    let all = [&ll[..nl], &dl[..nd]].concat();
    let mut runs: Vec<(u8, u32, u32)> = Vec::new();
    let mut i = 0;
    while i < all.len() {
        let n = all[i..].iter().take_while(|&&l| l == all[i]).count();
        if all[i] == 0 && n >= 3 {
            let n = n.min(138);
            runs.push(if n <= 10 { (17, n as u32 - 3, 3) } else { (18, n as u32 - 11, 7) });
            i += n;
        } else if n >= 4 {
            let n = n.min(7);
            runs.push((all[i], 0, 0));
            runs.push((16, n as u32 - 4, 2));
            i += n;
        } else {
            runs.push((all[i], 0, 0));
            i += 1;
        }
    }
    let mut counts = [0u32; 19];
    runs.iter().for_each(|r| counts[usize::from(r.0)] += 1);
    let cl = lengths(&counts, 7);
    let cc = codes(&cl);
    const ORDER: [usize; 19] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];
    let nc = ORDER.iter().rposition(|&k| cl[k] > 0).map_or(4, |i| (i + 1).max(4));
    bits.put(u32::from(last) | 2 << 1, 3);
    bits.put((nl as u32 - 257) | (nd as u32 - 1) << 5 | (nc as u32 - 4) << 10, 14);
    ORDER[..nc].iter().for_each(|&k| bits.put(u32::from(cl[k]), 3));
    for (k, extra, n) in runs {
        bits.put(u32::from(cc[usize::from(k)]), u32::from(cl[usize::from(k)]));
        bits.put(extra, n);
    }
    for &t in tokens {
        if t < 256 {
            bits.put(u32::from(lc[t as usize]), u32::from(ll[t as usize]));
        } else {
            let (k, e, v) = length_code(t as usize >> 16);
            bits.put(u32::from(lc[k]) | v << ll[k], u32::from(ll[k]) + e);
            let (k, e, v) = distance_code(t as usize & 0xFFFF);
            bits.put(u32::from(dc[k]) | v << dl[k], u32::from(dl[k]) + e);
        }
    }
    bits.put(u32::from(lc[256]), u32::from(ll[256]));
}

/// The zlib form of `d`.
fn zlib(d: &[u8]) -> Vec<u8> {
    let mut bits = Bits { out: Vec::with_capacity(d.len() / 2 + 64), hold: 0, count: 0 };
    bits.put(0x0178, 16);
    const HASH: u32 = 15;
    let mut seen = vec![0u32; 1 << HASH]; // place + 1
    let four = |i: usize| u32::from_le_bytes([d[i], d[i + 1], d[i + 2], d[i + 3]]);
    let slot = |v: u32| (v.wrapping_mul(0x9E37_79B1) >> (32 - HASH)) as usize;
    let mut tokens: Vec<u32> = Vec::with_capacity(1 << 15);
    let (mut i, mut missed) = (0, 0usize);
    while i < d.len() {
        if tokens.len() >= (1 << 15) - 300 {
            block(&mut bits, &tokens, false);
            tokens.clear();
        }
        if i + 8 > d.len() {
            tokens.push(u32::from(d[i]));
            i += 1;
            continue;
        }
        let v = four(i);
        let s = slot(v);
        let at = seen[s] as usize;
        seen[s] = i as u32 + 1;
        if at > 0 && i + 1 - at < 32768 && four(at - 1) == v {
            let (from, most) = (at - 1, (d.len() - i).min(258));
            let mut n = 4;
            while n < most && d[from + n] == d[i + n] {
                n += 1;
            }
            tokens.push((n as u32) << 16 | (i - from) as u32);
            // a few places inside the match are remembered too
            for k in (i + 1..i + n).step_by(if n > 32 { 8 } else { 2 }).filter(|k| k + 4 <= d.len()) {
                seen[slot(four(k))] = k as u32 + 1;
            }
            i += n;
            missed = 0;
        } else {
            // where nothing repeats, not every place is looked up
            let n = (1 + (missed >> 6)).min(8).min(d.len() - i);
            tokens.extend(d[i..i + n].iter().map(|&b| u32::from(b)));
            i += n;
            missed += 1;
        }
    }
    block(&mut bits, &tokens, true);
    let mut out = bits.finish();
    let (mut a, mut b) = (1u32, 0u32);
    for part in d.chunks(5552) {
        for &x in part {
            a += u32::from(x);
            b += a;
        }
        (a, b) = (a % 65521, b % 65521);
    }
    out.extend((b << 16 | a).to_be_bytes());
    out
}

/// The picture as a PNG file.
pub fn encode(image: &ImageRGBA) -> Vec<u8> {
    let data = zlib(&filtered(image));
    let mut out = Vec::with_capacity(data.len() + 57);
    out.extend([0x89, b'P', b'N', b'G', 13, 10, 26, 10]);
    let mut chunk = |name: &[u8; 4], body: &[u8]| {
        out.extend((body.len() as u32).to_be_bytes());
        let start = out.len();
        out.extend(name);
        out.extend(body);
        let sum = crc32(&out[start..]);
        out.extend(sum.to_be_bytes());
    };
    let head = [&image.width.to_be_bytes()[..], &image.height.to_be_bytes(), &[8, 6, 0, 0, 0]].concat();
    chunk(b"IHDR", &head);
    chunk(b"IDAT", &data);
    chunk(b"IEND", &[]);
    out
}

/// Writes the picture to a file.
pub fn save_png(file: &std::path::Path, image: &ImageRGBA) -> crate::Result<()> {
    if !image.valid() || image.width == 0 || image.height == 0 {
        return Err("Invalid RGBA image".into());
    }
    std::fs::write(file, encode(image)).map_err(|e| format!("Cannot write {}: {e}", file.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_fit_whatever_the_counts() {
        // counts that grow like this ask for codes of 29 bits
        let steep: Vec<u32> = (0..30).scan((1u32, 1u32), |s, _| Some(std::mem::replace(s, (s.1, s.0 + s.1)).0)).collect();
        for (counts, most) in [(&steep[..], 15), (&steep[..19], 7), (&[0, 5, 0], 7), (&[0, 0], 15), (&[9; 286], 15)] {
            let l = lengths(counts, most);
            assert!(counts.iter().zip(&l).all(|(&c, &l)| c == 0 || (1..=most as u8).contains(&l)));
            // every bit pattern is one code: no more, no less
            assert_eq!(l.iter().filter(|&&l| l > 0).map(|&l| 1u32 << (most - usize::from(l))).sum::<u32>(), 1 << most);
        }
    }

    #[test]
    fn every_length_and_distance_has_its_code() {
        const FROM: [usize; 30] = [
            1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537, 2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
        ];
        for d in 1..=32768 {
            let (k, _, v) = distance_code(d);
            assert_eq!(FROM[k] + v as usize, d);
        }
        assert_eq!([3, 10, 11, 12, 13, 257, 258].map(length_code), [(257, 0, 0), (264, 0, 0), (265, 1, 0), (265, 1, 1), (266, 1, 0), (284, 5, 30), (285, 0, 0)]);
    }
}
