//! COL collision files (COL1, COL2, COL3) as triangles for the 3D view. Port of INU_Core core/col.py read_col:
//! offsets from header+4, COL2 vertices as int16 / 128, COL1 floats. Shown: faces, box primitives and sphere
//! primitives (as a small icosphere). Shadow mesh and face groups are not drawn.
use super::mesh::{Material, Model, Part, Vertex};
use crate::Result;

/// One collision model of the file. Each has its own local frame, so they are shown one at a time.
#[derive(Default, Debug)]
pub struct Entry {
    pub name: String,
    pub faces: usize,
    pub boxes: usize,
    pub spheres: usize,
    pub model: Model,
}

#[derive(Default, Debug)]
pub struct Info {
    pub models: usize,
    /// Truncated models etc.
    pub warnings: Vec<String>,
}

#[derive(Clone, Copy)]
struct Reader<'a> {
    d: &'a [u8],
    limit: usize,
}

impl Reader<'_> {
    fn bytes(&self, at: usize, n: usize) -> Result<&[u8]> {
        at.checked_add(n)
            .filter(|&e| e <= self.limit)
            .and_then(|e| self.d.get(at..e))
            .ok_or_else(|| "COL data cut short".to_string())
    }
    fn u8(&self, at: usize) -> Result<u8> {
        Ok(self.bytes(at, 1)?[0])
    }
    fn u32(&self, at: usize) -> Result<u32> {
        Ok(u32::from_le_bytes(self.bytes(at, 4)?.try_into().unwrap()))
    }
    fn u16(&self, at: usize) -> Result<u16> {
        Ok(u16::from_le_bytes(self.bytes(at, 2)?.try_into().unwrap()))
    }
    fn f32(&self, at: usize) -> Result<f32> {
        Ok(f32::from_bits(self.u32(at)?))
    }
    fn vec(&self, at: usize) -> Result<Vec3> {
        Ok([self.f32(at)?, self.f32(at + 4)?, self.f32(at + 8)?])
    }
    fn vtx2(&self, at: usize) -> Result<Vec3> {
        let c = |o: usize| -> Result<f32> { Ok(f32::from(self.u16(o)? as i16) / 128.0) };
        Ok([c(at)?, c(at + 2)?, c(at + 4)?])
    }
}

type Vec3 = [f32; 3];

#[derive(Default)]
struct Counts {
    faces: usize,
    boxes: usize,
    spheres: usize,
}

// Colour per collision surface material, so different surfaces read differently in the view.
fn surface_colour(material: u8) -> [u8; 4] {
    let h = u32::from(material).wrapping_mul(2654435761);
    [90 + (h & 0x7F) as u8, 90 + ((h >> 8) & 0x7F) as u8, 90 + ((h >> 16) & 0x7F) as u8, 255]
}

// A damaged file could ask for billions of primitives; this is far above any real model.
const MAX_TRIANGLES: usize = 4_000_000;

#[derive(Default)]
struct Builder {
    part: Part,
}

impl Builder {
    // Adds one triangle with its own colour (materials are per triangle).
    fn tri(&mut self, a: Vec3, b: Vec3, c: Vec3, material: u8) -> Result<()> {
        if self.part.tri_material.len() >= MAX_TRIANGLES {
            return Err("implausible number of collision triangles".into());
        }
        let base = self.part.vertices.len() as u32;
        // flat normal
        let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
        let mut n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
        let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        if len > 0.0 {
            n.iter_mut().for_each(|x| *x /= len);
        }
        for pos in [a, b, c] {
            self.part.vertices.push(Vertex { pos, normal: n, ..Default::default() });
        }
        self.part.indices.extend([base, base + 1, base + 2]);
        let colour = surface_colour(material);
        let index = match self.part.materials.iter().position(|m| m.colour == colour) {
            Some(i) => i,
            None => {
                self.part.materials.push(Material { texture: String::new(), colour, ..Default::default() });
                self.part.materials.len() - 1
            }
        };
        self.part.tri_material.push(index as u32);
        Ok(())
    }

    fn cuboid(&mut self, lo: Vec3, hi: Vec3, material: u8) -> Result<()> {
        let p = [
            [lo[0], lo[1], lo[2]],
            [hi[0], lo[1], lo[2]],
            [hi[0], hi[1], lo[2]],
            [lo[0], hi[1], lo[2]],
            [lo[0], lo[1], hi[2]],
            [hi[0], lo[1], hi[2]],
            [hi[0], hi[1], hi[2]],
            [lo[0], hi[1], hi[2]],
        ];
        const Q: [[usize; 4]; 6] = [[0, 3, 2, 1], [4, 5, 6, 7], [0, 1, 5, 4], [2, 3, 7, 6], [1, 2, 6, 5], [0, 4, 7, 3]];
        for f in Q {
            self.tri(p[f[0]], p[f[1]], p[f[2]], material)?;
            self.tri(p[f[0]], p[f[2]], p[f[3]], material)?;
        }
        Ok(())
    }

    // Icosahedron, one subdivision: 80 triangles.
    fn sphere(&mut self, c: Vec3, r: f32, material: u8) -> Result<()> {
        let t = (1.0 + 5.0f32.sqrt()) / 2.0;
        let base: [Vec3; 12] = [
            [-1., t, 0.], [1., t, 0.], [-1., -t, 0.], [1., -t, 0.], [0., -1., t], [0., 1., t],
            [0., -1., -t], [0., 1., -t], [t, 0., -1.], [t, 0., 1.], [-t, 0., -1.], [-t, 0., 1.],
        ];
        const FACES: [[usize; 3]; 20] = [
            [0, 11, 5], [0, 5, 1], [0, 1, 7], [0, 7, 10], [0, 10, 11], [1, 5, 9], [5, 11, 4],
            [11, 10, 2], [10, 7, 6], [7, 1, 8], [3, 9, 4], [3, 4, 2], [3, 2, 6], [3, 6, 8],
            [3, 8, 9], [4, 9, 5], [2, 4, 11], [6, 2, 10], [8, 6, 7], [9, 8, 1],
        ];
        let norm = |v: Vec3| -> Vec3 {
            let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
            [v[0] / l, v[1] / l, v[2] / l]
        };
        let mid = |p: Vec3, q: Vec3| -> Vec3 { [(p[0] + q[0]) / 2.0, (p[1] + q[1]) / 2.0, (p[2] + q[2]) / 2.0] };
        let s = |v: Vec3| -> Vec3 { [c[0] + v[0] * r, c[1] + v[1] * r, c[2] + v[2] * r] };
        for f in FACES {
            let (a, b, d) = (norm(base[f[0]]), norm(base[f[1]]), norm(base[f[2]]));
            let (ab, bd, da) = (norm(mid(a, b)), norm(mid(b, d)), norm(mid(d, a)));
            self.tri(s(a), s(ab), s(da), material)?;
            self.tri(s(ab), s(b), s(bd), material)?;
            self.tri(s(da), s(bd), s(d), material)?;
            self.tri(s(ab), s(bd), s(da), material)?;
        }
        Ok(())
    }
}

// COL1: count-prefixed blocks, float vertices, faces with 3 x u32 indices + surface.
fn read_col1(d: &[u8], start: usize, end: usize, out: &mut Builder, info: &mut Counts) -> Result<()> {
    let r = Reader { d, limit: end };
    let mut pos = start + 32 + 40; // header + bounds
    let count = |pos: &mut usize, stride: usize| -> Result<usize> {
        let n = r.u32(*pos)? as usize;
        *pos += 4;
        if (n as u64) * (stride as u64) > (end.saturating_sub(*pos)) as u64 {
            return Err("COL1 count runs past the model".into());
        }
        Ok(n)
    };
    let spheres = count(&mut pos, 20)?;
    let mut sph = Vec::new();
    for _ in 0..spheres {
        sph.push((r.f32(pos)?, r.vec(pos + 4)?, r.u8(pos + 16)?));
        pos += 20;
    }
    info.spheres += sph.len();
    for (radius, centre, material) in sph {
        out.sphere(centre, radius, material)?;
    }
    pos += 4; // unknown count
    let boxes = count(&mut pos, 28)?;
    for _ in 0..boxes {
        out.cuboid(r.vec(pos)?, r.vec(pos + 12)?, r.u8(pos + 24)?)?;
        pos += 28;
    }
    info.boxes += boxes;
    let verts = count(&mut pos, 12)?;
    let mut vs = Vec::new();
    for _ in 0..verts {
        vs.push(r.vec(pos)?);
        pos += 12;
    }
    let faces = count(&mut pos, 16)?;
    for _ in 0..faces {
        let (a, b, c) = (r.u32(pos)? as usize, r.u32(pos + 4)? as usize, r.u32(pos + 8)? as usize);
        let material = r.u8(pos + 12)?;
        if a >= verts || b >= verts || c >= verts {
            return Err("COL1 face index out of range".into());
        }
        out.tri(vs[a], vs[b], vs[c], material)?;
        pos += 16;
    }
    info.faces += faces;
    Ok(())
}

// COL2/3/4: offset based. Offsets are relative to the magic + 4.
fn read_col2(d: &[u8], start: usize, end: usize, out: &mut Builder, info: &mut Counts) -> Result<()> {
    let r = Reader { d, limit: end };
    let p = start + 32 + 40;
    let (sphere_count, box_count, face_count) = (r.u16(p)? as usize, r.u16(p + 2)? as usize, r.u16(p + 4)? as usize);
    let sph_off = r.u32(p + 12)? as usize;
    let box_off = r.u32(p + 16)? as usize;
    let verts_off = r.u32(p + 24)? as usize;
    let faces_off = r.u32(p + 28)? as usize;
    let base = start + 4;
    let at = |off: usize| -> Result<usize> {
        if base.saturating_add(off) > end {
            return Err("COL2 offset past the model".into());
        }
        Ok(base + off)
    };
    for i in 0..sphere_count {
        let q = at(sph_off)? + i * 20;
        let centre = r.vec(q)?;
        out.sphere(centre, r.f32(q + 12)?, r.u8(q + 16)?)?;
    }
    info.spheres += sphere_count;
    for i in 0..box_count {
        let q = at(box_off)? + i * 28;
        out.cuboid(r.vec(q)?, r.vec(q + 12)?, r.u8(q + 24)?)?;
    }
    info.boxes += box_count;
    let mut max_index = 0usize;
    let mut idx: Vec<usize> = Vec::new();
    let mut mats = Vec::new();
    for i in 0..face_count {
        let q = at(faces_off)? + i * 8;
        for k in 0..3 {
            let v = r.u16(q + k * 2)? as usize;
            idx.push(v);
            max_index = max_index.max(v + 1);
        }
        mats.push(r.u8(q + 6)?);
    }
    // Vertex count is the largest face index + 1, as read_col2_body does.
    let mut vs = Vec::new();
    for i in 0..max_index {
        vs.push(r.vtx2(at(verts_off)? + i * 6)?);
    }
    for (f, &material) in mats.iter().enumerate() {
        out.tri(vs[idx[3 * f]], vs[idx[3 * f + 1]], vs[idx[3 * f + 2]], material)?;
    }
    info.faces += face_count;
    Ok(())
}

/// Every model of the COL file, in file order. Errors when the file holds no COL model.
pub fn load_col_models(col: &[u8], info_out: Option<&mut Info>) -> Result<Vec<Entry>> {
    let mut info = Info::default();
    let mut out = Vec::new();
    let mut pos = 0usize;
    while pos + 32 <= col.len() {
        let version = match &col[pos..pos + 4] {
            b"COLL" => 1,
            b"COL2" => 2,
            b"COL3" => 3,
            b"COL4" => 4,
            _ => break,
        };
        let size = crate::rd32(col, pos + 4) as usize;
        let name: String = col[pos + 8..pos + 30].iter().take_while(|&&b| b != 0).map(|&b| b as char).collect();
        let end = pos + 8 + size;
        info.models += 1;
        if end > col.len() {
            info.warnings.push(format!("{name}: size runs past the end of the file"));
            break;
        }
        let mut builder = Builder::default();
        let mut counts = Counts::default();
        let result = if version == 1 {
            read_col1(col, pos, end, &mut builder, &mut counts)
        } else {
            read_col2(col, pos, end, &mut builder, &mut counts)
        };
        if let Err(message) = result {
            info.warnings.push(format!("{name}: {message}"));
            break;
        }
        let mut e = Entry { name, faces: counts.faces, boxes: counts.boxes, spheres: counts.spheres, model: Model::default() };
        if !builder.part.indices.is_empty() {
            e.model.parts.push(builder.part);
            super::mesh::finish(&mut e.model);
        }
        out.push(e);
        pos = end;
    }
    if info.models == 0 {
        return Err("not a COL file (no COLL/COL2/COL3/COL4 model)".into());
    }
    if let Some(target) = info_out {
        *target = info;
    }
    Ok(out)
}
