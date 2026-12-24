//! `img prelit`: the PS2 vertex colours (day and night) put into the PS3 (mobile) map models (DECISIONS 127).
//!
//! The PS2 cuts its models into strips, so its vertices are not those of the PS3, but the triangles are the same: each PS3
//! vertex takes the colour the PS2 has at that corner of the same triangle (same material, same three places within 1/64
//! unit; DECISIONS 128). Only a vertex whose triangles the PS2 does not have falls back on the place alone: the PS2 vertex
//! of the geometry there with the nearest UV, else the nearest one. A model is left as it is when it is missing on the
//! PS2, has another number of geometries, or one side has no colours.
//!
//! The fallback adds its distances the way Python does (`python_sum`): it was checked against SA_Patcher's prelit_ps2.py.
use crate::archive::img::{self, Archive, SECTOR};
use crate::model::convert::{self, PrepareOptions, Target};
use crate::{par, Result};
use std::collections::{BTreeMap, HashMap};

#[derive(Default)]
pub struct Counts(pub BTreeMap<&'static str, usize>);

impl Counts {
    fn add(&mut self, what: &'static str, n: usize) {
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

fn geometries(d: &[u8]) -> Vec<(usize, usize)> {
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
    geometries(d)
        .into_iter()
        .map(|(g, _)| {
            u32_at(d, g + 24)?;
            u32_at(d, g + 28)?;
            let vertices = u32_at(d, g + 32)? as usize;
            let mut attributes: HashMap<u32, (u32, usize, usize)> = HashMap::new();
            let mut triangles = Vec::new();
            // The declared sizes of mobile files are not trusted: every chunk may run to the end of the file.
            for (t, at, _) in chunks(d, g + 12, d.len()) {
                if t == 0x03 {
                    if let Some((_, at, size)) = chunks(d, at + 12, d.len()).find(|c| c.0 == 0x50E) {
                        triangles = bin_mesh(d, at, size, vertices).unwrap_or_default();
                    }
                    if let Some((_, at, _)) = chunks(d, at + 12, d.len()).find(|c| c.0 == 0x510) {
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
    let mut numbers: HashMap<[u64; 3], usize> = HashMap::new();
    let mut grid: HashMap<[i64; 3], Vec<usize>> = HashMap::new();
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
    let mut there: HashMap<(u32, [usize; 3]), Vec<[usize; 3]>> = HashMap::new();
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

/// For each PS3 vertex the index of its PS2 vertex.
fn matching(m: &Mobile, p: &Pc, counts: &mut Counts) -> Result<Vec<usize>> {
    let corners = by_triangle(m, p)?;
    let rest: Vec<usize> = (0..corners.len()).filter(|&i| corners[i].is_none()).collect();
    counts.add("vertices matched by triangle", corners.len() - rest.len());
    let mut out: Vec<usize> = corners.iter().map(|c| c.unwrap_or(0)).collect();
    for (&i, j) in rest.iter().zip(nearest(m, p, &rest, counts)?) {
        out[i] = j;
    }
    Ok(out)
}

/// For the PS3 vertices `which` the PS2 vertex by place and UV alone.
fn nearest(m: &Mobile, p: &Pc, which: &[usize], counts: &mut Counts) -> Result<Vec<usize>> {
    let mut grid: HashMap<[i64; 3], Vec<usize>> = HashMap::with_capacity(p.positions.len());
    for (j, q) in p.positions.iter().enumerate() {
        grid.entry(cell(q)?).or_default().push(j);
    }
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

/// What changes in one mobile model.
fn colours(d: &[u8], ps2: &[u8]) -> Result<(Writes, Counts)> {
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
    for (m, p) in ms.into_iter().flatten().zip(&ps) {
        if p.positions.is_empty() || m.positions.is_empty() {
            continue;
        }
        let sets: Vec<_> = m.spots.iter().zip(&p.colours).filter_map(|(s, c)| Some((s.as_ref()?, c.as_ref()?))).collect();
        if sets.is_empty() {
            continue;
        }
        let index = matching(&m, p, &mut counts)?;
        for (spots, source) in sets {
            for (&at, &j) in spots.iter().zip(&index) {
                if at + 3 > d.len() {
                    return Err("a colour lies outside its model".into());
                }
                writes.push((at, source[j]));
            }
        }
    }
    counts.add(if writes.is_empty() { "no colours (left)" } else { "PS2 colours written" }, 1);
    Ok((writes, counts))
}

/// `image`: a PS3 .img. `ps2`: archives of the PS2 game; a model in a later one replaces that of an earlier one.
pub fn prelit(image: &mut [u8], ps2: &[Archive]) -> Result<Counts> {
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
    let mut sources: HashMap<String, Vec<&img::Entry>> = HashMap::new();
    for e in ps2.iter().flat_map(|a| &a.entries) {
        sources.entry(e.name.to_lowercase()).or_default().push(e);
    }
    let ps2_model = |name: &str| {
        // the last one that can be converted
        sources.get(name)?.iter().rev().find_map(|e| {
            let c = convert::prepare_for_target(&e.name, &img::exact_bytes(e), Target::Pc, PrepareOptions::default());
            c.ok.then_some(c.data)
        })
    };
    let whole: &[u8] = image;
    let done = par::map(&models, |(name, (at, size))| -> Result<(Writes, Counts)> {
        let Some(source) = ps2_model(name) else {
            let mut counts = Counts::default();
            counts.add("no PS2 model (left)", 1);
            return Ok((Vec::new(), counts));
        };
        let end = (at + size).min(whole.len());
        let d = whole.get(*at..end).ok_or_else(|| format!("{name} lies outside the archive"))?;
        colours(d, &source).map_err(|e| format!("{name}: {e}"))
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
        assert_eq!(matching(&m, &p, &mut counts).unwrap(), [3, 0]);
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
        assert_eq!(matching(&m, &p, &mut counts).unwrap(), [3, 4, 5, 0, 1, 2]);
        assert_eq!(counts.0["vertices matched by triangle"], 6);
        // Another material is another triangle: back to the place alone.
        m.triangles[0].0 = 1;
        assert_eq!(matching(&m, &p, &mut Counts::default()).unwrap(), [0, 1, 5, 0, 1, 2]);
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
