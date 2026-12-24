//! `img prelit`: the PS2 vertex colours (day and night) put into the PS3 (mobile) map models (DECISIONS 127).
//!
//! The PS2 cuts its models into strips, so its vertices are not those of the PS3, but the triangles are the same: each PS3
//! vertex takes the colour the PS2 has at that corner of the same triangle (same material, same three places within 1/64
//! unit; DECISIONS 128). Only a vertex whose triangles the PS2 does not have falls back on the place alone: the PS2 vertex
//! of the geometry there with the nearest UV, else the nearest one. A model is left as it is when it is missing on the
//! PS2, has another number of geometries, or one side has no colours.
//!
//! The phone version, which the PS3 follows, added 18 to every colour of nearly every model, and stops at 255. That sum is
//! undone on the PS3's own value, which is exact; the PS2 vertex says whether the geometry was brightened at all, gives the
//! values lost at 255, and its colour is taken where the PS2 really has another light there (DECISIONS 132).
//!
//! The fallback adds its distances the way Python does (`python_sum`): it was checked against SA_Patcher's prelit_ps2.py.
use crate::archive::img::{ArchiveFile, SECTOR};
use crate::model::convert::{self, PrepareOptions, Target};
use crate::{par, Result};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::hash::{BuildHasherDefault, Hasher};

#[derive(Default)]
pub struct Counts(pub BTreeMap<&'static str, usize>);

impl Counts {
    pub(super) fn add(&mut self, what: &'static str, n: usize) {
        if n > 0 {
            *self.0.entry(what).or_insert(0) += n;
        }
    }
}

/// The file ends inside something that should be there.
struct Short;
type Read<T> = std::result::Result<T, Short>;

fn u32_at(d: &[u8], at: usize) -> Read<u32> {
    d.get(at..at + 4).map(|b| crate::rd32(b, 0)).ok_or(Short)
}

fn f32s<const N: usize>(d: &[u8], at: usize) -> Read<[f64; N]> {
    let mut out = [0.0; N];
    for (i, v) in out.iter_mut().enumerate() {
        *v = f64::from(f32::from_bits(u32_at(d, at + 4 * i)?));
    }
    Ok(out)
}

/// (type, position, size) of the chunks in d[a..b]; ends at the first one that does not fit.
fn chunks(d: &[u8], mut a: usize, b: usize) -> impl Iterator<Item = (u32, usize, usize)> + '_ {
    std::iter::from_fn(move || {
        if a + 12 > b {
            return None;
        }
        let (t, at, s) = (u32_at(d, a).ok()?, a, u32_at(d, a + 4).ok()? as usize);
        if s > b - a - 12 {
            return None;
        }
        a += 12 + s;
        Some((t, at, s))
    })
}

/// The same for a mobile file: a chunk that claims to go on past the end is still one, the last (range_main.dff).
pub(super) fn loose_chunks(d: &[u8], mut a: usize) -> impl Iterator<Item = (u32, usize, usize)> + '_ {
    std::iter::from_fn(move || {
        let (t, at, s) = (u32_at(d, a).ok()?, a, u32_at(d, a.checked_add(4)?).ok()? as usize);
        a = a.checked_add(12)?.checked_add(s)?;
        Some((t, at, s))
    })
}

pub(super) fn geometries(d: &[u8]) -> Vec<(usize, usize)> {
    fn walk(d: &[u8], a: usize, b: usize, out: &mut Vec<(usize, usize)>) {
        for (t, at, s) in chunks(d, a, b) {
            match t {
                0x0F => out.push((at, s)),
                0x10 | 0x1A => walk(d, at + 12, at + 12 + s, out),
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    walk(d, 0, d.len(), &mut out);
    out
}

/// The geometries of a mobile file, by its data: the declared sizes are not trusted. The night colours in the vertex buffer
/// (attribute 6: a 24 byte descriptor and 4 bytes a vertex) are not in them, so the next geometry starts that much further on
/// (bigsprunkpole.dff) or even later (aw_streettree1.dff), and a clump may claim more than the file has (range_main.dff).
pub(super) fn mobile_geometries(d: &[u8]) -> Vec<(usize, usize)> {
    let is = |a: usize, t: u32| u32_at(d, a).is_ok_and(|x| x == t);
    let size = |a: usize| u32_at(d, a + 4).unwrap_or(0) as usize;
    // a geometry begins with its struct, of 16 bytes at least; the last word of both headers is the same library stamp
    let is_geometry = |a: usize| is(a, 0x0F) && is(a + 12, 0x01) && size(a + 12) >= 16 && u32_at(d, a + 8).is_ok_and(|v| is(a + 20, v));
    let find = |mut a: usize, t: u32| {
        while a + 12 <= d.len() && !is(a, t) {
            a = a.saturating_add(12 + size(a));
        }
        (a + 12 <= d.len()).then_some(a)
    };
    let Some(list) = find(0, 0x10).and_then(|c| find(c + 12, 0x1A)) else { return geometries(d) };
    let want = u32_at(d, list + 24).unwrap_or(0) as usize;
    let mut out = Vec::new();
    let mut at = list + 28;
    while out.len() < want && is_geometry(at) {
        out.push((at, size(at)));
        let next = at + 12 + size(at);
        let night = next.saturating_add(24 + 4 * u32_at(d, at + 32).unwrap_or(0) as usize);
        at = [next, night].into_iter().find(|&a| is_geometry(a)).or_else(|| (next..d.len()).find(|&a| is_geometry(a))).unwrap_or(d.len());
    }
    out
}

/// Material and the three vertices.
type Triangle = (u32, [usize; 3]);

struct Mobile {
    triangles: Vec<Triangle>,
    positions: Vec<[f64; 3]>,
    uvs: Vec<[f64; 2]>,
    /// Where the RGB bytes of the day (attribute 3) and night (6) colours are.
    spots: [Option<Vec<usize>>; 2],
}

/// The triangles of the bin mesh chunk at `at` (16 bit indices in a mobile file, 32 bit in a PC one). Those that name a
/// vertex the geometry does not have are left out.
fn bin_mesh(d: &[u8], at: usize, size: usize, vertices: usize) -> Read<Vec<Triangle>> {
    let b = at + 12;
    let (strip, meshes, total) = (u32_at(d, b)? & 1 != 0, u32_at(d, b + 4)? as usize, u32_at(d, b + 8)? as usize);
    let wide = size as u64 >= 12 + 8 * meshes as u64 + 4 * total as u64;
    let mut a = b + 12;
    let mut out = Vec::new();
    for _ in 0..meshes {
        let (count, material) = (u32_at(d, a)? as usize, u32_at(d, a + 4)?);
        a += 8;
        let bytes = count.checked_mul(if wide { 4 } else { 2 }).ok_or(Short)?;
        let raw = d.get(a..a.checked_add(bytes).ok_or(Short)?).ok_or(Short)?;
        a += bytes;
        let index: Vec<usize> = if wide {
            raw.chunks_exact(4).map(|c| crate::rd32(c, 0) as usize).collect()
        } else {
            raw.chunks_exact(2).map(|c| usize::from(u16::from_le_bytes([c[0], c[1]]))).collect()
        };
        let mut add = |t: &[usize]| {
            if t[0] != t[1] && t[1] != t[2] && t[0] != t[2] && t.iter().all(|&v| v < vertices) {
                out.push((material, [t[0], t[1], t[2]]));
            }
        };
        if strip {
            index.windows(3).for_each(&mut add);
        } else {
            index.chunks_exact(3).for_each(&mut add);
        }
    }
    Ok(out)
}

/// None: a geometry without a readable vertex buffer.
fn mobile(d: &[u8]) -> Read<Vec<Option<Mobile>>> {
    mobile_geometries(d)
        .into_iter()
        .map(|(g, _)| {
            u32_at(d, g + 24)?;
            u32_at(d, g + 28)?;
            let vertices = u32_at(d, g + 32)? as usize;
            let mut attributes: HashMap<u32, (u32, usize, usize)> = HashMap::new();
            let mut triangles = Vec::new();
            // The declared sizes of mobile files are not trusted: every chunk may run to the end of the file.
            for (t, at, _) in loose_chunks(d, g + 12) {
                if t == 0x03 {
                    if let Some((_, at, size)) = loose_chunks(d, at + 12).find(|c| c.0 == 0x50E) {
                        triangles = bin_mesh(d, at, size, vertices).unwrap_or_default();
                    }
                    if let Some((_, at, _)) = loose_chunks(d, at + 12).find(|c| c.0 == 0x510) {
                        let b = at + 12;
                        let n = u32_at(d, b)? as usize;
                        if n <= 16 {
                            for i in 0..n {
                                let f = |k: usize| u32_at(d, b + 4 + 24 * i + 4 * k);
                                let (id, kind, _, _, stride, offset) = (f(0)?, f(1)?, f(2)?, f(3)?, f(4)?, f(5)?);
                                attributes.insert(id, (kind, b + 4 + 24 * n + offset as usize, stride as usize));
                            }
                        }
                    }
                    break;
                }
                if t == 0x0F {
                    break;
                }
            }
            let Some(&(_, at, stride)) = attributes.get(&0) else { return Ok(None) };
            let positions = (0..vertices).map(|v| f32s::<3>(d, at + v * stride)).collect::<Read<_>>()?;
            let uvs = match attributes.get(&1) {
                Some(&(_, at, stride)) => (0..vertices)
                    .map(|v| {
                        let w = u32_at(d, at + v * stride)?;
                        Ok([f64::from(w as u16 as i16) / 512.0, f64::from((w >> 16) as u16 as i16) / 512.0])
                    })
                    .collect::<Read<_>>()?,
                None => Vec::new(),
            };
            let spots = [3, 6].map(|id| {
                let &(kind, at, stride) = attributes.get(&id)?;
                (kind == 2).then(|| (0..vertices).map(|v| at + v * stride).collect())
            });
            Ok(Some(Mobile { triangles, positions, uvs, spots }))
        })
        .collect()
}

struct Pc {
    triangles: Vec<Triangle>,
    positions: Vec<[f64; 3]>,
    uvs: Vec<[f64; 2]>,
    colours: [Option<Vec<[u8; 3]>>; 2],
}

fn pc(d: &[u8]) -> Read<Vec<Pc>> {
    let rgb = |at: usize| d.get(at..at + 3).map(|c| [c[0], c[1], c[2]]).ok_or(Short);
    geometries(d)
        .into_iter()
        .map(|(g, size)| {
            let flags = u32_at(d, g + 24)?;
            let (triangles, vertices) = (u32_at(d, g + 28)? as usize, u32_at(d, g + 32)? as usize);
            u32_at(d, g + 36)?;
            let mut a = g + 40;
            let mut day = None;
            if flags & 8 != 0 {
                day = Some((0..vertices).map(|v| rgb(a + 4 * v)).collect::<Read<_>>()?);
                a += 4 * vertices;
            }
            let sets = match (flags >> 16) & 0xFF {
                0 if flags & 0x80 != 0 => 2,
                0 if flags & 4 != 0 => 1,
                n => n as usize,
            };
            let uvs = if sets > 0 { (0..vertices).map(|v| f32s::<2>(d, a + 8 * v)).collect::<Read<_>>()? } else { Vec::new() };
            a += 8 * vertices * sets;
            let half = |at: usize| d.get(at..at + 2).map(|b| usize::from(u16::from_le_bytes([b[0], b[1]]))).ok_or(Short);
            let corners = (0..triangles)
                .map(|i| a + 8 * i)
                .map(|t| Ok((half(t + 4)? as u32, [half(t + 2)?, half(t)?, half(t + 6)?])))
                .collect::<Read<Vec<Triangle>>>()?;
            let corners = corners.into_iter().filter(|(_, t)| t.iter().all(|&v| v < vertices)).collect();
            a += 8 * triangles + 24;
            let positions = (0..vertices).map(|v| f32s::<3>(d, a + 12 * v)).collect::<Read<_>>()?;
            let mut night = None;
            for (_, at, s) in chunks(d, g + 12, g + 12 + size).filter(|c| c.0 == 0x03) {
                for (_, at, _) in chunks(d, at + 12, at + 12 + s).filter(|c| c.0 == 0x253_F2F9 && c.2 >= 4 + 4 * vertices) {
                    night = Some((0..vertices).map(|v| rgb(at + 16 + 4 * v)).collect::<Read<_>>()?);
                }
            }
            Ok(Pc { triangles: corners, positions, uvs, colours: [day, night] })
        })
        .collect()
}

/// Python's sum() of floats (3.12 and later): the rounding errors are added up and put back at the end.
fn python_sum(values: impl IntoIterator<Item = f64>) -> f64 {
    let mut values = values.into_iter();
    let (mut high, mut low) = (values.next().unwrap_or(0.0), 0.0f64);
    for x in values {
        let t = high + x;
        low += if high.abs() >= x.abs() { (high - t) + x } else { (x - t) + high };
        high = t;
    }
    if low != 0.0 && low.is_finite() {
        high + low
    } else {
        high
    }
}

/// A quick hash for places: most of the time goes into looking up the 27 cells around every vertex, and nobody chooses the
/// keys to do harm. Nothing goes through a map in its own order, so the result does not depend on it.
#[derive(Default)]
struct PlaceHasher(u64);

impl Hasher for PlaceHasher {
    fn write(&mut self, bytes: &[u8]) {
        for b in bytes.chunks(8) {
            let mut word = [0; 8];
            word[..b.len()].copy_from_slice(b);
            self.write_u64(u64::from_le_bytes(word));
        }
    }

    fn write_u64(&mut self, x: u64) {
        self.0 = (self.0.rotate_left(23) ^ x).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    }

    fn write_u32(&mut self, x: u32) {
        self.write_u64(u64::from(x));
    }

    fn write_usize(&mut self, x: usize) {
        self.write_u64(x as u64);
    }

    fn finish(&self) -> u64 {
        self.0 ^ (self.0 >> 32)
    }
}

type PlaceMap<K, V> = HashMap<K, V, BuildHasherDefault<PlaceHasher>>;

fn cell(q: &[f64; 3]) -> Result<[i64; 3]> {
    if !q.iter().all(|x| x.is_finite()) {
        return Err("a vertex position is not a number".into());
    }
    Ok(q.map(|x| (x * 64.0).round_ties_even() as i64))
}

/// The cells around `k`, itself included, in a fixed order.
fn around(k: [i64; 3]) -> impl Iterator<Item = [i64; 3]> {
    (0..27).map(move |i| [k[0] + i / 9 - 1, k[1] + i / 3 % 3 - 1, k[2] + i % 3 - 1])
}

fn distance(m: &Mobile, i: usize, p: &Pc, j: usize) -> f64 {
    let square = |x: f64| x * x;
    let c = python_sum((0..3).map(|t| square(m.positions[i][t] - p.positions[j][t])));
    if m.uvs.is_empty() || p.uvs.is_empty() {
        c
    } else {
        c + python_sum((0..2).map(|t| square(m.uvs[i][t] - p.uvs[j][t])))
    }
}

/// For each PS3 vertex the PS2 vertex at the same corner of the same triangle; None where the PS2 has no such triangle.
/// Of several, the one most of the vertex's triangles have, then the nearest UV.
fn by_triangle(m: &Mobile, p: &Pc) -> Result<Vec<Option<usize>>> {
    // PS2 vertices at exactly one place share a number.
    let mut numbers: PlaceMap<[u64; 3], usize> = PlaceMap::default();
    let mut grid = Grid::default();
    let mut place = Vec::with_capacity(p.positions.len());
    for q in &p.positions {
        let new = numbers.len();
        let n = *numbers.entry(q.map(|x| (x + 0.0).to_bits())).or_insert(new);
        if n == new {
            grid.entry(cell(q)?).or_default().push(n);
        }
        place.push(n);
    }
    let mut near: Vec<Vec<usize>> = Vec::with_capacity(m.positions.len());
    for q in &m.positions {
        near.push(around(cell(q)?).filter_map(|k| grid.get(&k)).flatten().copied().collect());
    }
    let sorted = |mut t: [usize; 3]| {
        t.sort_unstable();
        t
    };
    let mut there: PlaceMap<(u32, [usize; 3]), Vec<[usize; 3]>> = PlaceMap::default();
    for &(material, t) in &p.triangles {
        there.entry((material, sorted(t.map(|v| place[v])))).or_default().push(t);
    }
    let mut found: Vec<BTreeMap<usize, usize>> = vec![BTreeMap::new(); m.positions.len()];
    for &(material, t) in &m.triangles {
        for &a in &near[t[0]] {
            for &b in &near[t[1]] {
                for &c in &near[t[2]] {
                    for corners in there.get(&(material, sorted([a, b, c]))).into_iter().flatten() {
                        for (&v, at) in t.iter().zip([a, b, c]) {
                            for &j in corners.iter().filter(|&&j| place[j] == at) {
                                *found[v].entry(j).or_insert(0) += 1;
                            }
                        }
                    }
                }
            }
        }
    }
    let best = |(i, f): (usize, &BTreeMap<usize, usize>)| {
        f.iter()
            .map(|(&j, &n)| (j, n, distance(m, i, p, j)))
            .min_by(|x, y| y.1.cmp(&x.1).then(x.2.total_cmp(&y.2)))
            .map(|x| x.0)
    };
    Ok(found.iter().enumerate().map(best).collect())
}

/// For each PS3 vertex the index of its PS2 vertex, and whether its triangle gave it.
fn matching(m: &Mobile, p: &Pc, counts: &mut Counts) -> Result<Vec<(usize, bool)>> {
    let corners = by_triangle(m, p)?;
    let rest: Vec<usize> = (0..corners.len()).filter(|&i| corners[i].is_none()).collect();
    counts.add("vertices matched by triangle", corners.len() - rest.len());
    let mut out: Vec<(usize, bool)> = corners.iter().map(|c| (c.unwrap_or(0), true)).collect();
    for (&i, j) in rest.iter().zip(nearest(m, p, &rest, counts)?) {
        out[i] = (j, false);
    }
    Ok(out)
}

/// For the PS3 vertices `which` the PS2 vertex by place and UV alone.
fn nearest(m: &Mobile, p: &Pc, which: &[usize], counts: &mut Counts) -> Result<Vec<usize>> {
    let grid = grid(p)?;
    let (mut out, mut near) = (Vec::with_capacity(which.len()), 0);
    let mut candidates: Vec<usize> = Vec::new();
    for &i in which {
        candidates.clear();
        candidates.extend(around(cell(&m.positions[i])?).filter_map(|k| grid.get(&k)).flatten());
        if candidates.is_empty() {
            candidates.extend(0..p.positions.len());
        } else {
            near += 1;
        }
        let mut best = (candidates[0], distance(m, i, p, candidates[0]));
        for &j in &candidates[1..] {
            let c = distance(m, i, p, j);
            if c < best.1 {
                best = (j, c); // the first of equal ones stays
            }
        }
        out.push(best.0);
    }
    counts.add("vertices matched by place", near);
    counts.add("vertices with no PS2 vertex near (nearest taken)", which.len() - near);
    Ok(out)
}

type Writes = Vec<(usize, [u8; 3])>;

/// What the phone version added to each colour.
const ADDED: u8 = 18;

/// The PS2 stops its light at 230 (the PC goes on to 255), but for about 120 models that never went through that step.
const PS2_LIMIT: u8 = 230;

/// The colour before the sum, as the PS2 has it; None in a channel that stopped at 255 and has no PS2 limit to say what it was.
fn undone(c: [u8; 3], added: u8, limit: u8) -> [Option<u8>; 3] {
    c.map(|x| match x {
        255 if added > 0 && limit == 255 => None,
        x => Some(x.saturating_sub(added).min(limit)),
    })
}

/// `want` is what is known of a colour: is `c` that colour?
fn agrees(want: [Option<u8>; 3], c: [u8; 3]) -> bool {
    want.iter().zip(c).all(|(w, c)| match w {
        Some(w) => w.abs_diff(c) <= 1,
        None => c >= 255 - ADDED,
    })
}

/// The colour the vertex should have. `ps2`: that of its PS2 vertex, `sure`: found by its triangle; `there`: all PS2 colours at the place.
fn settled(want: [Option<u8>; 3], ps2: [u8; 3], sure: bool, there: impl Iterator<Item = [u8; 3]>) -> [u8; 3] {
    let with = |c: [u8; 3]| [0, 1, 2].map(|k| want[k].unwrap_or(c[k]));
    if agrees(want, ps2) {
        return with(ps2);
    }
    match { there }.find(|&c| agrees(want, c)) {
        Some(c) => with(c), // the corner of another surface was taken for it
        None if sure => ps2, // the PS2 has another light here
        None => with([255; 3]),
    }
}

/// Where the second copy of the night colours is: a plugin chunk after the vertex buffer, whose chunk sizes cannot be walked.
fn night_copy(d: &[u8], from: usize, vertices: usize) -> Option<usize> {
    let mut head = [0; 8];
    head[..4].copy_from_slice(&0x253_F2F9u32.to_le_bytes());
    head[4..].copy_from_slice(&(4 + 4 * vertices as u32).to_le_bytes());
    let at = from + d.get(from..)?.windows(8).position(|w| w == head)?;
    (u32_at(d, at + 12).ok()? != 0 && at + 16 + 4 * vertices <= d.len()).then_some(at + 16)
}

/// The vertices of each cell.
type Grid = PlaceMap<[i64; 3], Vec<usize>>;

fn grid(p: &Pc) -> Result<Grid> {
    let mut g = Grid::with_capacity_and_hasher(p.positions.len(), Default::default());
    for (j, q) in p.positions.iter().enumerate() {
        g.entry(cell(q)?).or_default().push(j);
    }
    Ok(g)
}

/// For each PS3 geometry the PS2 one that has the most vertices at the same places: the order is not always the same
/// (bar_barrier10.dff). The one of the same number when none is better.
fn pairs(ms: &[&Mobile], grids: &[Grid]) -> Result<Vec<usize>> {
    let shared = |m: &Mobile, g: &Grid| -> Result<usize> {
        let mut n = 0;
        for q in &m.positions {
            n += usize::from(around(cell(q)?).any(|k| g.contains_key(&k)));
        }
        Ok(n)
    };
    let mut out = Vec::with_capacity(ms.len());
    for (i, m) in ms.iter().enumerate() {
        let mut best = (i, shared(m, &grids[i])?);
        if best.1 < m.positions.len() {
            for (j, g) in grids.iter().enumerate() {
                let n = shared(m, g)?;
                if n > best.1 {
                    best = (j, n);
                }
            }
        }
        out.push(best.0);
    }
    Ok(out)
}

/// What changes in one mobile model. `listed`: known to be brightened, whatever the PS2 says. `own`: a mesh of the phone
/// version with a light of its own (sm_veg_tree4.dff: 422 corners for 236), so every vertex takes that of the nearest PS2 one.
fn colours(d: &[u8], ps2: &[u8], listed: bool, own: bool) -> Result<(Writes, Counts)> {
    let mut counts = Counts::default();
    let (ms, ps) = match (mobile(d), pc(ps2)) {
        (Ok(m), Ok(p)) => (m, p),
        _ => {
            counts.add("unreadable (left)", 1);
            return Ok((Vec::new(), counts));
        }
    };
    if ms.len() != ps.len() || ms.iter().any(Option::is_none) {
        counts.add("other geometry count (left)", 1);
        return Ok((Vec::new(), counts));
    }
    let mut writes = Vec::new();
    let ms: Vec<Mobile> = ms.into_iter().flatten().collect();
    let grids = ps.iter().map(grid).collect::<Result<Vec<_>>>()?;
    let pair = pairs(&ms.iter().collect::<Vec<_>>(), &grids)?;
    for (m, &twin) in ms.iter().zip(&pair) {
        let p = &ps[twin];
        if p.positions.is_empty() || m.positions.is_empty() {
            continue;
        }
        // Without day colours the PS2 stores no light here; its night set is then a filler of 255 (otb_machine.dff).
        if m.spots[0].is_none() || p.colours[0].is_none() {
            continue;
        }
        let index = matching(m, p, &mut counts)?;
        let near = m.positions.iter().map(|q| Ok(around(cell(q)?).filter_map(|k| grids[twin].get(&k)).flatten().copied().collect()));
        let near = near.collect::<Result<Vec<Vec<usize>>>>()?;
        let have = |at: usize| d.get(at..at + 3).map(|c| [c[0], c[1], c[2]]).ok_or("a colour lies outside its model");
        // The light each set of the PS3 is compared with. A model with one set that is drawn at night only can hold the night
        // light in it (casinoblock3_nt.dff): the PS2's set that more of its places have.
        let mut light = [p.colours[0].as_ref(), p.colours[1].as_ref()];
        if let ([Some(spots), None], [Some(day), Some(night)]) = (&m.spots, light) {
            let mut votes = [0usize; 2];
            for (&at, there) in spots.iter().zip(&near) {
                let c = have(at)?;
                for (n, source) in votes.iter_mut().zip([day, night]) {
                    let is = |added| there.iter().any(|&j| agrees(undone(c, added, PS2_LIMIT), source[j]));
                    *n += usize::from(is(ADDED) || is(0));
                }
            }
            if votes[1] > votes[0] {
                counts.add("geometries: the one light is the PS2's night light", 1);
                light = [Some(night), None];
            }
        }
        let sets: Vec<_> = m.spots.iter().zip(light).filter_map(|(s, c)| Some((s.as_ref()?, c?))).collect();
        let most = sets.iter().flat_map(|(_, c)| c.iter().flatten()).max().copied().unwrap_or(255);
        let limit = if most <= PS2_LIMIT { PS2_LIMIT } else { 255 };
        // Was this geometry brightened? Every vertex with a PS2 vertex at its place votes.
        let (mut yes, mut no, mut least) = (0usize, 0usize, 255);
        for (spots, source) in &sets {
            for (&at, there) in spots.iter().zip(&near) {
                let c = have(at)?;
                least = c.into_iter().fold(least, u8::min);
                if c.iter().all(|&x| x < 255) {
                    let is = |added| there.iter().any(|&j| agrees(undone(c, added, limit), source[j]));
                    yes += usize::from(is(ADDED));
                    no += usize::from(is(0));
                }
            }
        }
        let added = if least >= ADDED && (listed || yes >= no) { ADDED } else { 0 };
        counts.add(if added > 0 { "geometries: 18 taken off again" } else { "geometries: never brightened" }, 1);
        let mut day_now: Vec<[u8; 3]> = Vec::new();
        for k in 0..2 {
            let Some(spots) = m.spots[k].as_ref() else { continue };
            let copy = if k == 1 { night_copy(d, spots[0], spots.len()) } else { None };
            let Some(source) = light[k] else {
                // No night light on the PS2: it draws the day's at all hours, the PC and the PS3 got one of zeros (ap_jumbo_01.dff).
                if k == 1 && day_now.len() == spots.len() {
                    counts.add("geometries: no night light on the PS2, the day's at all hours", 1);
                    for (v, (&at, &new)) in spots.iter().zip(&day_now).enumerate() {
                        writes.push((at, new));
                        writes.extend(copy.map(|c| (c + 4 * v, new)));
                    }
                }
                continue;
            };
            // Some models have the day colours again where the night ones belong (ryders_wall_stuf.dff). When most of the places
            // have no such colour on the PS2, the PS3's set is not that light: every corner takes the PS2's
            // within 0.1 units (the PS3 moved a picture 0.04 off its wall).
            let (mut same, mut known) = (0usize, 0usize);
            for (&at, there) in spots.iter().zip(&near).filter(|(_, n)| !n.is_empty()) {
                let want = undone(have(at)?, added, limit);
                known += 1;
                same += usize::from(there.iter().any(|&j| agrees(want, source[j])));
            }
            let other_light = 2 * same < known;
            for (v, (&at, &(j, sure))) in spots.iter().zip(&index).enumerate() {
                let old = have(at)?;
                let new = if own || other_light && (sure || distance(m, v, p, j) < 0.01) { source[j] } else { settled(undone(old, added, limit), source[j], sure, near[v].iter().map(|&j| source[j])) };
                counts.add("colours taken from the PS2 (another light there)", usize::from(!agrees(undone(old, added, limit), new)));
                writes.push((at, new));
                writes.extend(copy.map(|c| (c + 4 * v, new)));
                if k == 0 {
                    day_now.push(new);
                }
            }
        }
    }
    counts.add(if writes.is_empty() { "no colours (left)" } else { "PS2 colours written" }, 1);
    Ok((writes, counts))
}

/// A model the PS2 cannot tell about, known to be brightened: 18 off every colour, and the PS2's limit.
fn taken_off(d: &[u8]) -> (Writes, Counts) {
    let mut counts = Counts::default();
    let Ok(ms) = mobile(d) else { return (Vec::new(), counts) };
    let sets = || ms.iter().flatten().flat_map(|m| m.spots.iter().enumerate()).filter_map(|(k, s)| Some((k, s.as_ref()?)));
    let mut writes = Vec::new();
    for (k, spots) in sets() {
        let copy = if k == 1 { spots.first().and_then(|&a| night_copy(d, a, spots.len())) } else { None };
        for (v, &at) in spots.iter().enumerate() {
            let Some(c) = d.get(at..at + 3) else { return (Vec::new(), counts) };
            if c.iter().any(|&x| x < ADDED) {
                counts.add("listed, but never brightened (left)", 1);
                return (Vec::new(), counts);
            }
            let new = undone([c[0], c[1], c[2]], ADDED, PS2_LIMIT).map(|x| x.unwrap_or(255));
            writes.push((at, new));
            writes.extend(copy.map(|c| (c + 4 * v, new)));
        }
    }
    if !writes.is_empty() {
        counts.add("18 taken off without a PS2 model", 1);
    }
    (writes, counts)
}

/// `image`: a PS3 .img. `ps2`: archives of the PS2 game; a model in a later one replaces that of an earlier one.
/// `brightened`: models (lower case, without .dff) known to have the sum, for those the PS2 has not or has cut another way;
/// "=name": a model with a mesh and a light of the phone version's own.
pub fn prelit(image: &mut [u8], ps2: &[ArchiveFile], brightened: &HashSet<String>) -> Result<Counts> {
    if image.len() < 8 || &image[..4] != b"VER2" {
        return Err("not a VER2 .img archive".into());
    }
    // Lower-case name -> place in the archive; of two entries with one name the last counts.
    let mut entries: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    for i in 0..crate::rd32(image, 4) as usize {
        let e = image.get(8 + 32 * i..40 + 32 * i).ok_or("the archive's directory is cut short")?;
        let sectors = [4, 6].map(|k| usize::from(u16::from_le_bytes([e[k], e[k + 1]])));
        let name = e[8..].split(|&b| b == 0).next().unwrap_or_default();
        let name: String = name.iter().map(|&b| char::from(b)).collect::<String>().to_lowercase();
        entries.insert(name, (crate::rd32(e, 0) as usize * SECTOR, if sectors[0] > 0 { sectors[0] } else { sectors[1] } * SECTOR));
    }
    let models: Vec<_> = entries.into_iter().filter(|(n, _)| n.ends_with(".dff")).collect();
    let mut sources: HashMap<String, Vec<(&ArchiveFile, usize)>> = HashMap::new();
    for a in ps2 {
        for (i, name) in a.names().enumerate() {
            sources.entry(name.to_lowercase()).or_default().push((a, i));
        }
    }
    let ps2_model = |name: &str| -> Result<Option<Vec<u8>>> {
        // the last one that can be converted
        for (a, i) in sources.get(name).into_iter().flatten().rev() {
            let c = convert::prepare_for_target(a.name(*i), &a.exact(*i)?, Target::Pc, PrepareOptions::default());
            if c.ok {
                return Ok(Some(c.data));
            }
        }
        Ok(None)
    };
    let whole: &[u8] = image;
    let done = par::map(&models, |(name, (at, size))| -> Result<(Writes, Counts)> {
        let end = (at + size).min(whole.len());
        let d = whole.get(*at..end).ok_or_else(|| format!("{name} lies outside the archive"))?;
        let listed = brightened.contains(name.trim_end_matches(".dff"));
        let own = brightened.contains(&format!("={}", name.trim_end_matches(".dff")));
        let mut r = match ps2_model(name)? {
            Some(source) => colours(d, &source, listed, own).map_err(|e| format!("{name}: {e}"))?,
            None => {
                let mut counts = Counts::default();
                counts.add("no PS2 model (left)", 1);
                (Vec::new(), counts)
            }
        };
        if r.0.is_empty() && listed {
            r = taken_off(d);
        }
        Ok(r)
    });
    let mut counts = Counts::default();
    for ((_, (at, _)), r) in models.iter().zip(done) {
        let (writes, c) = r?;
        for (k, n) in c.0 {
            counts.add(k, n);
        }
        for (spot, rgb) in writes {
            image[at + spot..at + spot + 3].copy_from_slice(&rgb);
        }
    }
    Ok(counts)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sums_as_python_does() {
        // sum([1e100, 1.0, -1e100]) is 1.0 in Python 3.12 and later, 0.0 when added plainly
        assert_eq!(python_sum([1e100, 1.0, -1e100]), 1.0);
        assert_eq!(python_sum([0.1; 10]), 1.0);
        assert_eq!(python_sum([]), 0.0);
    }

    #[test]
    fn nearest_place_then_nearest_uv_and_the_first_of_equals() {
        let m = Mobile { triangles: vec![], positions: vec![[1.0, 2.0, 3.0], [50.0, 0.0, 0.0]], uvs: vec![[0.5, 0.5], [0.0, 0.0]], spots: [None, None] };
        let p = Pc {
            triangles: vec![],
            positions: vec![[9.0, 9.0, 9.0], [1.0, 2.0, 3.0], [1.0, 2.0, 3.005], [1.0, 2.0, 3.0], [1.0, 2.0, 3.0]],
            uvs: vec![[0.0, 0.0], [0.9, 0.5], [0.5, 0.5], [0.5, 0.501], [0.5, 0.501]],
            colours: [None, None],
        };
        let mut counts = Counts::default();
        assert_eq!(matching(&m, &p, &mut counts).unwrap(), [(3, false), (0, false)]);
        assert_eq!(counts.0["vertices matched by place"], 1);
    }

    /// A dark wall and a light floor share an edge, at the same places and with the same UVs (DECISIONS 128).
    #[test]
    fn a_shared_edge_keeps_the_colour_of_each_surface() {
        let (a, b, up, out) = ([0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.0, 0.0]);
        let uvs = vec![[0.0, 0.0]; 6];
        // PS2: the wall (0 1 2) first, then the floor (3 4 5). PS3: the floor first, its corners in another order.
        let p = Pc { triangles: vec![(0, [0, 1, 2]), (0, [3, 4, 5])], positions: vec![a, b, up, a, b, out], uvs: uvs.clone(), colours: [None, None] };
        let mut m = Mobile { triangles: vec![(0, [2, 0, 1]), (0, [3, 4, 5])], positions: vec![a, b, out, a, b, up], uvs, spots: [None, None] };
        let mut counts = Counts::default();
        assert_eq!(matching(&m, &p, &mut counts).unwrap(), [3, 4, 5, 0, 1, 2].map(|j| (j, true)));
        assert_eq!(counts.0["vertices matched by triangle"], 6);
        // Another material is another triangle: back to the place alone.
        m.triangles[0].0 = 1;
        let index: Vec<_> = matching(&m, &p, &mut Counts::default()).unwrap().into_iter().map(|x| x.0).collect();
        assert_eq!(index, [0, 1, 5, 0, 1, 2]);
    }

    /// DECISIONS 132: the sum is undone on the PS3's value; the PS2 fills in what 255 swallowed and its own light stays.
    #[test]
    fn the_added_18_is_taken_off_again() {
        let want = |c| undone(c, ADDED, 255);
        assert_eq!(want([58, 18, 255]), [Some(40), Some(0), None]);
        // the PS2 says the same, one step off by rounding: the PS3's own value, and the PS2's where the PS3 stopped at 255
        assert_eq!(settled(want([58, 18, 255]), [41, 0, 244], true, [].into_iter()), [40, 0, 244]);
        // the wrong corner was taken, but the right colour stands at the same place
        assert_eq!(settled(want([58, 58, 58]), [200, 200, 200], true, [[40, 40, 40]].into_iter()), [40, 40, 40]);
        // no such colour there: the PS2 has another light at that corner, unless the vertex was only the nearest one
        assert_eq!(settled(want([58, 58, 58]), [200, 200, 200], true, [[90, 90, 90]].into_iter()), [200, 200, 200]);
        assert_eq!(settled(want([58, 255, 58]), [200, 200, 200], false, [].into_iter()), [40, 255, 40]);
        // the PS2 stops at 230
        assert_eq!(undone([255, 250, 60], ADDED, PS2_LIMIT), [Some(230), Some(230), Some(42)]);
        // a geometry that was never brightened keeps its colours, 255 too
        assert_eq!(settled(undone([10, 255, 58], 0, 255), [10, 255, 58], true, [].into_iter()), [10, 255, 58]);
    }

    #[test]
    fn geometries_after_one_with_night_colours() {
        // clump > geometry list (2) > two geometries of 3 vertices; the first holds 24 + 12 bytes it does not declare
        let chunk = |t: u32, declared: usize, body: &[u8]| [&t.to_le_bytes(), &(declared as u32).to_le_bytes(), &0x1803_FFFFu32.to_le_bytes(), body].concat();
        let geometry = |extra: usize| {
            let head = chunk(0x01, 16, &[0u32, 1, 3, 1].map(u32::to_le_bytes).concat());
            chunk(0x0F, head.len() + 8, &[head, vec![0xEE; 8 + extra]].concat())
        };
        let list = [chunk(0x01, 4, &2u32.to_le_bytes()), geometry(24 + 12), geometry(0)].concat();
        let d = chunk(0x10, list.len() + 12 - 36, &chunk(0x1A, list.len() - 36, &list));
        assert_eq!(mobile_geometries(&d), [(40, 36), (124, 36)]);
        // a clump that claims more than the file has, and a gap no rule explains before the second geometry
        let list = [chunk(0x01, 4, &2u32.to_le_bytes()), geometry(24 + 12 + 5), geometry(0)].concat();
        let d = chunk(0x10, 1 << 20, &chunk(0x1A, list.len(), &list));
        assert_eq!(mobile_geometries(&d), [(40, 36), (129, 36)]);
    }

    #[test]
    fn bin_mesh_strips_and_lists() {
        let chunk = |strip: u32, index: &[u16]| {
            let mut d = Vec::new();
            for x in [0x50E, 20 + 2 * index.len() as u32, 0x1803_FFFF, strip, 1, index.len() as u32, index.len() as u32, 7] {
                d.extend(x.to_le_bytes());
            }
            index.iter().for_each(|i| d.extend(i.to_le_bytes()));
            d
        };
        let read = |d: &[u8]| bin_mesh(d, 0, d.len() - 12, 5).ok();
        // the doubled corner joins two strips; vertex 9 does not exist
        assert_eq!(read(&chunk(1, &[0, 1, 2, 2, 3, 4, 9])), Some(vec![(7, [0, 1, 2]), (7, [2, 3, 4])]));
        assert_eq!(read(&chunk(0, &[0, 1, 2, 2, 3, 4])), Some(vec![(7, [0, 1, 2]), (7, [2, 3, 4])]));
        let short = chunk(1, &[0, 1, 2]);
        assert_eq!(read(&short[..short.len() - 1]), None);
    }
}
