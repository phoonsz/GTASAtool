//! Triangle mesh of a DFF for display. Reads PC style DFFs directly and mobile (WDGL) DFFs through
//! convert::wdgl_to_pc. Frame transforms are applied. Skinned models are shown in their bind pose.
use super::{convert, ps2, rw};
use crate::texture::ImageRGBA;
use crate::Result;
use std::collections::{BTreeMap, HashSet};

mod view;
mod render;
pub use view::*;
pub use render::*;

#[derive(Clone, Debug, PartialEq)]
pub struct Material {
    /// Empty = untextured. Lower case.
    pub texture: String,
    /// The texture name as the model writes it (the PS3 game looks rows up case-sensitively, DECISIONS 123).
    pub spelling: String,
    pub colour: [u8; 4],
}

impl Default for Material {
    fn default() -> Self {
        Material { texture: String::new(), spelling: String::new(), colour: [255; 4] }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Vertex {
    pub pos: [f32; 3],
    pub normal: [f32; 3],
    pub uv: [f32; 2],
    /// Prelit, when the geometry has it.
    pub colour: [u8; 4],
    /// The other prelit set: the night colours until Model::show_night swaps the two. Same as colour without them.
    pub night: [u8; 4],
}

impl Default for Vertex {
    fn default() -> Self {
        Vertex { pos: [0.0; 3], normal: [0.0; 3], uv: [0.0; 2], colour: [255; 4], night: [255; 4] }
    }
}

/// Vehicles carry every part twice (intact and damaged) plus a very low detail body; those are listed but not
/// drawn by default.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Role {
    #[default]
    Normal,
    Damaged,
    LowDetail,
}

/// One geometry as placed by one atomic.
#[derive(Clone, Debug, Default)]
pub struct Part {
    pub vertices: Vec<Vertex>,
    /// Three per triangle.
    pub indices: Vec<u32>,
    /// One per triangle, index into materials.
    pub tri_material: Vec<u32>,
    pub materials: Vec<Material>,
    /// Sits exactly on top of an earlier part (see mark_duplicate_parts).
    pub duplicate: bool,
    pub role: Role,
    /// The geometry has night vertex colours (plugin 0x253F2F9).
    pub has_night: bool,
    /// The atomic's frame name when the file has one, else "geometry N".
    pub name: String,
}

#[derive(Clone, Debug, Default)]
pub struct Model {
    pub parts: Vec<Part>,
    pub bounds_min: [f32; 3],
    pub bounds_max: [f32; 3],
    pub triangles: usize,
    pub vertices: usize,
    pub from_mobile: bool,
    /// Parts flagged as duplicates; they are not drawn by default.
    pub duplicates: usize,
    pub warnings: Vec<String>,
    /// Vertex::colour currently holds the night colours.
    pub night_shown: bool,
}

impl Model {
    pub fn has_night(&self) -> bool {
        self.parts.iter().any(|p| p.has_night)
    }

    /// Puts the night or the day prelit colours into Vertex::colour, which is what gets drawn.
    pub fn show_night(&mut self, on: bool) {
        if self.night_shown == on {
            return;
        }
        for v in self.parts.iter_mut().flat_map(|p| &mut p.vertices) {
            std::mem::swap(&mut v.colour, &mut v.night);
        }
        self.night_shown = on;
    }

    /// Distinct, in order of first use.
    /// Texture names as the model writes them, one per lower-case name (the first spelling met).
    pub fn texture_spellings(&self) -> Vec<String> {
        let mut seen: Vec<String> = Vec::new();
        let mut out: Vec<String> = Vec::new();
        for m in self.parts.iter().flat_map(|p| &p.materials) {
            if !m.texture.is_empty() && !seen.contains(&m.texture) {
                seen.push(m.texture.clone());
                out.push(if m.spelling.is_empty() { m.texture.clone() } else { m.spelling.clone() });
            }
        }
        out
    }

    pub fn texture_names(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for m in self.parts.iter().flat_map(|p| &p.materials) {
            if !m.texture.is_empty() && !out.contains(&m.texture) {
                out.push(m.texture.clone());
            }
        }
        out
    }

    /// Half the bounding box diagonal.
    /// RGB of the materials that name no texture (drawn as a flat colour), distinct, in order of first use.
    pub fn untextured_colours(&self) -> Vec<[u8; 3]> {
        let mut out: Vec<[u8; 3]> = Vec::new();
        for m in self.parts.iter().flat_map(|p| &p.materials).filter(|m| m.texture.is_empty()) {
            let rgb = [m.colour[0], m.colour[1], m.colour[2]];
            if !out.contains(&rgb) {
                out.push(rgb);
            }
        }
        out
    }

    pub fn radius(&self) -> f32 {
        let mut s = 0.0f32;
        for c in 0..3 {
            let d = self.bounds_max[c] - self.bounds_min[c];
            s += d * d;
        }
        (0.5 * s.sqrt()).max(1e-4)
    }

    pub fn centre(&self) -> [f32; 3] {
        std::array::from_fn(|c| 0.5 * (self.bounds_min[c] + self.bounds_max[c]))
    }
}

struct Reader<'a> {
    d: &'a [u8],
}

impl Reader<'_> {
    fn bytes(&self, o: usize, n: usize) -> Result<&[u8]> {
        o.checked_add(n).and_then(|e| self.d.get(o..e)).ok_or_else(|| "the file ends inside a chunk".to_string())
    }
    fn u32(&self, o: usize) -> Result<u32> {
        Ok(u32::from_le_bytes(self.bytes(o, 4)?.try_into().unwrap()))
    }
    fn u16(&self, o: usize) -> Result<u16> {
        Ok(u16::from_le_bytes(self.bytes(o, 2)?.try_into().unwrap()))
    }
    fn f32(&self, o: usize) -> Result<f32> {
        Ok(f32::from_bits(self.u32(o)?))
    }
}

#[derive(Clone, Copy)]
struct Child {
    kind: u32,
    body: usize,
    end: usize,
}

fn children(r: &Reader, begin: usize, end: usize) -> Vec<Child> {
    let mut out = Vec::new();
    let mut p = begin;
    let end = end.min(r.d.len());
    while p + 12 <= end {
        let kind = crate::rd32(r.d, p);
        let size = crate::rd32(r.d, p + 4) as usize;
        // Tolerate understated or inflated parents: never read past the data.
        let e = (p + 12).saturating_add(size).min(end);
        out.push(Child { kind, body: p + 12, end: e });
        p = e;
    }
    out
}

fn find(c: &[Child], kind: u32) -> Option<Child> {
    c.iter().find(|x| x.kind == kind).copied()
}

type Matrix = [f32; 16];

const IDENTITY: Matrix = [1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1.];

// Row vector convention: v * a * b.
fn mul(a: &Matrix, b: &Matrix) -> Matrix {
    let mut r = [0.0f32; 16];
    for i in 0..4 {
        for j in 0..4 {
            let mut s = 0.0;
            for k in 0..4 {
                s += a[i * 4 + k] * b[k * 4 + j];
            }
            r[i * 4 + j] = s;
        }
    }
    r
}

fn c_string(r: &Reader, o: usize, end: usize) -> String {
    let end = end.min(r.d.len());
    r.d.get(o..end).unwrap_or(&[]).iter().take_while(|&&b| b != 0).map(|&b| b as char).collect()
}

fn read_materials(r: &Reader, list: Child) -> Vec<Material> {
    let mut out = Vec::new();
    for k in children(r, list.body, list.end).into_iter().filter(|k| k.kind == 0x07) {
        let mut m = Material::default();
        let parts = children(r, k.body, k.end);
        if let Some(st) = find(&parts, 0x01) {
            if st.end - st.body >= 16 {
                m.colour.copy_from_slice(&r.d[st.body + 4..st.body + 8]);
            }
        }
        if let Some(tex) = find(&parts, 0x06) {
            if let Some(t) = find(&children(r, tex.body, tex.end), 0x02) {
                m.spelling = c_string(r, t.body, t.end);
                m.texture = m.spelling.to_ascii_lowercase();
            }
        }
        out.push(m);
    }
    out
}

fn compute_normals(p: &mut Part) {
    for v in &mut p.vertices {
        v.normal = [0.0; 3];
    }
    for t in p.indices.chunks_exact(3) {
        let (a, b, c) = (p.vertices[t[0] as usize].pos, p.vertices[t[1] as usize].pos, p.vertices[t[2] as usize].pos);
        let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let w = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
        let n = [u[1] * w[2] - u[2] * w[1], u[2] * w[0] - u[0] * w[2], u[0] * w[1] - u[1] * w[0]];
        for &v in t {
            for i in 0..3 {
                p.vertices[v as usize].normal[i] += n[i]; // area weighted
            }
        }
    }
    for v in &mut p.vertices {
        let l = (v.normal[0] * v.normal[0] + v.normal[1] * v.normal[1] + v.normal[2] * v.normal[2]).sqrt();
        if l > 1e-12 {
            v.normal.iter_mut().for_each(|c| *c /= l);
        } else {
            v.normal[2] = 1.0;
        }
    }
}

fn read_vec3(r: &Reader, o: usize) -> Result<[f32; 3]> {
    Ok([r.f32(o)?, r.f32(o + 4)?, r.f32(o + 8)?])
}

// One PC geometry (chunk 0x0F body). None = nothing usable in it.
fn read_geometry(r: &Reader, g: Child, warnings: &mut Vec<String>) -> Result<Option<Part>> {
    let kids = children(r, g.body, g.end);
    let Some(st) = find(&kids, 0x01) else { return Ok(None) };
    let mut p = st.body;
    let (flags, tris, verts) = (r.u32(p)?, r.u32(p + 4)? as usize, r.u32(p + 8)? as usize);
    p += 12;
    if flags & 0x0100_0000 != 0 {
        warnings.push("a native geometry was left in the file".into());
        return Ok(None);
    }
    if verts == 0 || verts > 1_000_000 || tris > 2_000_000 {
        return Err("implausible vertex or triangle count".into());
    }
    if r.u32(st.body + 12)? > 1 {
        warnings.push("only the first morph target is shown".into());
    }
    p += 4; // morph target count
    let (prelit, textured, textured2, normals) = (flags & 0x08 != 0, flags & 0x04 != 0, flags & 0x80 != 0, flags & 0x10 != 0);
    let mut sets = ((flags >> 16) & 0xFF) as usize;
    if sets == 0 {
        sets = if textured2 { 2 } else { usize::from(textured) };
    }
    // The counts must fit the data before allocating for them.
    r.bytes(p, tris * 8)?;
    let mut part = Part { vertices: vec![Vertex::default(); verts], ..Default::default() };
    if prelit {
        for (v, c) in part.vertices.iter_mut().zip(r.bytes(p, verts * 4)?.chunks_exact(4)) {
            v.colour.copy_from_slice(c);
        }
        p += verts * 4;
    }
    part.vertices.iter_mut().for_each(|v| v.night = v.colour);
    // Night colours: [u32, zero = none][RGBA per vertex] in the geometry's extension.
    let night = find(&kids, 0x03).and_then(|e| find(&children(r, e.body, e.end), 0x253F2F9));
    if let Some(n) = night.filter(|n| n.end - n.body >= 4 + verts * 4) {
        if r.u32(n.body)? != 0 {
            for (v, c) in part.vertices.iter_mut().zip(r.bytes(n.body + 4, verts * 4)?.chunks_exact(4)) {
                v.night.copy_from_slice(c);
            }
            part.has_night = true;
        }
    }
    for s in 0..sets {
        if s == 0 {
            for (i, v) in part.vertices.iter_mut().enumerate() {
                v.uv = [r.f32(p + i * 8)?, r.f32(p + i * 8 + 4)?];
            }
        }
        p += verts * 8;
    }
    part.indices.reserve(tris * 3);
    part.tri_material.reserve(tris);
    for t in 0..tris {
        let o = p + t * 8;
        let (b, a, mat, c) = (r.u16(o)?, r.u16(o + 2)?, r.u16(o + 4)?, r.u16(o + 6)?);
        if a as usize >= verts || b as usize >= verts || c as usize >= verts {
            return Err("a triangle points past the vertices".into());
        }
        part.indices.extend([u32::from(a), u32::from(b), u32::from(c)]);
        part.tri_material.push(u32::from(mat));
    }
    p += tris * 8;
    p += 16; // bounding sphere
    let (has_verts, has_normals) = (r.u32(p)?, r.u32(p + 4)?);
    p += 8;
    if has_verts == 0 {
        return Err("the geometry has no vertices".into());
    }
    for (i, v) in part.vertices.iter_mut().enumerate() {
        v.pos = read_vec3(r, p + i * 12)?;
    }
    p += verts * 12;
    if has_normals != 0 && normals {
        for (i, v) in part.vertices.iter_mut().enumerate() {
            v.normal = read_vec3(r, p + i * 12)?;
        }
    } else {
        compute_normals(&mut part);
    }
    if let Some(ml) = find(&kids, 0x08) {
        part.materials = read_materials(r, ml);
    }
    let count = part.materials.len() as u32;
    part.tri_material.iter_mut().filter(|m| **m >= count).for_each(|m| *m = 0);
    if part.materials.is_empty() {
        part.materials.push(Material::default());
    }
    Ok(Some(part))
}

fn from_pc(data: &[u8]) -> Result<Model> {
    let r = Reader { d: data };
    let mut model = Model::default();
    let clump = find(&children(&r, 0, data.len()), 0x10).ok_or("not a model: there is no clump")?;
    let kids = children(&r, clump.body, clump.end);
    let geometry_list = find(&kids, 0x1A).ok_or("the clump has no geometry list")?;

    let mut frames: Vec<(Matrix, i32)> = Vec::new();
    let mut frame_names: Vec<String> = Vec::new();
    if let Some(fl) = find(&kids, 0x0E) {
        let fk = children(&r, fl.body, fl.end);
        if let Some(fs) = find(&fk, 0x01) {
            let n = r.u32(fs.body)? as usize;
            let mut i = 0;
            while i < n && fs.body + 4 + (i + 1) * 56 <= fs.end {
                let o = fs.body + 4 + i * 56;
                let mut m = IDENTITY;
                for row in 0..3 {
                    for col in 0..3 {
                        m[row * 4 + col] = r.f32(o + (row * 3 + col) * 4)?;
                    }
                }
                for c in 0..3 {
                    m[12 + c] = r.f32(o + 36 + c * 4)?;
                }
                let parent = r.u32(o + 48)? as i32;
                if m[0].abs() + m[5].abs() + m[10].abs() < 1e-6 {
                    m = IDENTITY; // a zeroed rotation would collapse the model
                }
                frames.push((m, parent));
                i += 1;
            }
        }
        // Frame names (plugin 0x253F2FE inside each frame's extension, in frame order).
        frame_names = vec![String::new(); frames.len()];
        let mut f = 0;
        for k in &fk {
            if k.kind != 0x03 || f >= frame_names.len() {
                continue;
            }
            for pl in children(&r, k.body, k.end) {
                if pl.kind == 0x253F2FE {
                    frame_names[f] = c_string(&r, pl.body, pl.end).to_ascii_lowercase();
                }
            }
            f += 1;
        }
    }
    let world = |mut index: i32| {
        let mut m = IDENTITY;
        let mut guard = 0;
        while index >= 0 && (index as usize) < frames.len() && guard < 64 {
            m = mul(&m, &frames[index as usize].0);
            index = frames[index as usize].1;
            guard += 1;
        }
        m
    };

    let mut geos: Vec<Part> = Vec::new();
    for g in children(&r, geometry_list.body, geometry_list.end) {
        if g.kind == 0x0F {
            geos.push(read_geometry(&r, g, &mut model.warnings)?.unwrap_or_default());
        }
    }
    if geos.is_empty() {
        return Err("the model has no geometry".into());
    }

    let mut atomics: Vec<(u32, u32)> = Vec::new(); // frame, geometry
    for k in kids.iter().filter(|k| k.kind == 0x14) {
        if let Some(a) = find(&children(&r, k.body, k.end), 0x01) {
            if a.end - a.body >= 8 {
                atomics.push((r.u32(a.body)?, r.u32(a.body + 4)?));
            }
        }
    }
    if atomics.is_empty() {
        atomics = (0..geos.len() as u32).map(|i| (0, i)).collect();
    }

    for (frame, geo) in atomics {
        let Some(source) = geos.get(geo as usize).filter(|g| !g.indices.is_empty()) else { continue };
        let name = frame_names.get(frame as usize).cloned().unwrap_or_default();
        let ends = |suffix: &str| name.len() > suffix.len() && name.ends_with(suffix);
        let mut p = source.clone();
        // Only the intact, full detail parts are shown by default; the others are listed.
        if ends("_dam") {
            p.role = Role::Damaged;
        } else if ends("_vlo") {
            p.role = Role::LowDetail;
        }
        p.name = if name.is_empty() { format!("geometry {}", geo + 1) } else { name };
        let w = world(frame as i32);
        for v in &mut p.vertices {
            let [x, y, z] = v.pos;
            v.pos = std::array::from_fn(|c| x * w[c] + y * w[4 + c] + z * w[8 + c] + w[12 + c]);
            let [nx, ny, nz] = v.normal;
            v.normal = std::array::from_fn(|c| nx * w[c] + ny * w[4 + c] + nz * w[8 + c]);
        }
        model.parts.push(p);
    }
    if model.parts.is_empty() {
        return Err("the model has no triangles".into());
    }
    Ok(model)
}

/// Totals and bounds from the parts.
pub fn finish(m: &mut Model) {
    let mut first = true;
    for p in &m.parts {
        m.triangles += p.indices.len() / 3;
        m.vertices += p.vertices.len();
        for v in &p.vertices {
            for c in 0..3 {
                if first {
                    m.bounds_min[c] = v.pos[c];
                    m.bounds_max[c] = v.pos[c];
                }
                m.bounds_min[c] = m.bounds_min[c].min(v.pos[c]);
                m.bounds_max[c] = m.bounds_max[c].max(v.pos[c]);
            }
            first = false;
        }
    }
}

/// Flags every part of which at least half the vertices coincide with vertices of earlier parts, so that the first
/// part wins. Bounds must be set (the tolerance is a fraction of the model radius).
pub fn mark_duplicate_parts(model: &mut Model) {
    model.duplicates = 0;
    let cell = (model.radius() * 2e-4).max(1e-6); // about 1 mm on a car
    let cell_of = |v: f32| (v / cell).floor() as i64;
    let hash = |x: i64, y: i64, z: i64| {
        (x as u64).wrapping_mul(73856093) ^ (y as u64).wrapping_mul(19349663) ^ (z as u64).wrapping_mul(83492791)
    };
    let mut seen: HashSet<u64> = HashSet::new(); // cells that hold a vertex of an accepted part
    for part in &mut model.parts {
        if part.role != Role::Normal {
            continue;
        }
        let mut hits = 0;
        for v in &part.vertices {
            let (cx, cy, cz) = (cell_of(v.pos[0]), cell_of(v.pos[1]), cell_of(v.pos[2]));
            // A neighbouring cell too: the two vertices may straddle a border.
            let hit = (-1..=1).any(|dx: i64| {
                (-1..=1).any(|dy: i64| {
                    (-1..=1).any(|dz: i64| seen.contains(&hash(cx.saturating_add(dx), cy.saturating_add(dy), cz.saturating_add(dz))))
                })
            });
            hits += usize::from(hit);
        }
        if part.vertices.len() >= 3 && hits * 2 >= part.vertices.len() {
            part.duplicate = true;
            model.duplicates += 1;
            continue;
        }
        for v in &part.vertices {
            seen.insert(hash(cell_of(v.pos[0]), cell_of(v.pos[1]), cell_of(v.pos[2])));
        }
    }
}

/// An error holds a readable reason why the file cannot be shown.
pub fn load_dff(dff: &[u8]) -> Result<Model> {
    let mut m = if ps2::is_ps2_native(dff) {
        let mut m = from_pc(&ps2::ps2_to_pc(dff).map_err(|e| format!("PS2 model: {e}"))?.data)?;
        m.warnings.push("converted from PS2 native geometry".into());
        m
    } else if !rw::read_wdgl_geometries(dff).is_empty() {
        let converted = convert::wdgl_to_pc(dff);
        if !converted.ok {
            return Err(format!("mobile model: {}", converted.error));
        }
        let mut m = from_pc(&converted.data)?;
        m.from_mobile = true;
        m.warnings.extend(converted.warnings);
        m
    } else {
        from_pc(dff)?
    };
    finish(&mut m);
    mark_duplicate_parts(&mut m);
    if m.duplicates > 0 {
        m.warnings.push(format!(
            "{} part(s) lie exactly on top of another part and are not shown (they would flicker against it)",
            m.duplicates
        ));
    }
    Ok(m)
}
