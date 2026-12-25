//! PS2 native DFF -> PC DFF (read direction only). Each geometry's 0x510 chunk holds, per material split, a DMA
//! chain that feeds VIF UNPACK blocks (positions, UVs, colours, normals, skin weights) in batches. Everything outside
//! the geometries is copied byte for byte.
use crate::model::rw;
use crate::Result;
use std::collections::HashMap;

const LIB: u32 = 0x1803FFFF;

pub(super) fn get(d: &[u8], o: usize, n: usize) -> Result<&[u8]> {
    o.checked_add(n).and_then(|e| d.get(o..e)).ok_or_else(|| format!("read past the end of the file at byte {o}"))
}
pub(super) fn u32_at(d: &[u8], o: usize) -> Result<u32> {
    Ok(crate::rd32(get(d, o, 4)?, 0))
}
pub(super) fn put32(v: &mut Vec<u8>, x: u32) {
    v.extend_from_slice(&x.to_le_bytes());
}
pub(super) fn chunk(out: &mut Vec<u8>, kind: u32, body: &[u8]) {
    put32(out, kind);
    put32(out, body.len() as u32);
    put32(out, LIB);
    out.extend_from_slice(body);
}

// (type, whole chunk start, body start, body end)
pub(super) fn children(d: &[u8], begin: usize, end: usize) -> Vec<(u32, usize, usize, usize)> {
    let end = end.min(d.len());
    let (mut out, mut p) = (Vec::new(), begin);
    while p + 12 <= end {
        let e = (p + 12).saturating_add(crate::rd32(d, p + 4) as usize).min(end);
        out.push((crate::rd32(d, p), p, p + 12, e));
        p = e;
    }
    out
}
pub(super) fn find(c: &[(u32, usize, usize, usize)], kind: u32) -> Option<(usize, usize, usize)> {
    c.iter().find(|x| x.0 == kind).map(|x| (x.1, x.2, x.3))
}

/// True when any geometry carries native data for the PS2 (platform 4).
pub fn is_ps2_native(data: &[u8]) -> bool {
    let top = children(data, 0, data.len());
    top.iter().filter(|c| c.0 == rw::CLUMP).any(|clump| {
        children(data, clump.2, clump.3).iter().filter(|c| c.0 == 0x1A).any(|list| {
            children(data, list.2, list.3).iter().filter(|c| c.0 == 0x0F).any(|g| {
                let kids = children(data, g.2, g.3);
                let Some(ext) = find(&kids, 0x03) else { return false };
                let Some(nat) = find(&children(data, ext.1, ext.2), 0x510) else { return false };
                // struct header, then the platform id
                nat.1 + 16 <= data.len() && crate::rd32(data, nat.1) == 1 && crate::rd32(data, nat.1 + 12) == 4
            })
        })
    })
}

#[derive(Clone, Copy, Default)]
struct Vert {
    pos: [f32; 3],
    uv: [[f32; 2]; 2],
    day: [u8; 4],
    night: [u8; 4],
    normal: [f32; 3],
    weight: [f32; 4],
    bone: [u8; 4],
}

impl Vert {
    fn key(&self) -> Vec<u32> {
        let mut k: Vec<u32> = self.pos.iter().chain(self.normal.iter()).chain(self.weight.iter()).map(|f| f.to_bits()).collect();
        k.extend(self.uv.iter().flatten().map(|f| f.to_bits()));
        k.extend([self.day, self.night, self.bone].map(u32::from_le_bytes));
        k
    }
}

#[derive(Default)]
struct Batch {
    verts: Vec<Vert>,
    /// The vertex must not complete a triangle.
    skip: Vec<bool>,
    /// Weights (and bones) that came before the positions they belong to.
    early: Vec<([f32; 4], [u8; 4])>,
}

// The bone is kept in the low bits of each weight: (bone + 1) * 4.
fn weights(e: &[u8]) -> ([f32; 4], [u8; 4]) {
    let (mut weight, mut bone) = ([0.0; 4], [0; 4]);
    for c in 0..4 {
        let bits = crate::rd32(e, 4 * c);
        let slot = (bits & 0x3FF) >> 2;
        bone[c] = slot.saturating_sub(1) as u8;
        weight[c] = if slot == 0 { 0.0 } else { f32::from_bits(bits & !0x3FF) };
    }
    (weight, bone)
}

fn i16_at(b: &[u8], o: usize) -> f32 {
    f32::from(i16::from_le_bytes([b[o], b[o + 1]]))
}
fn f32_at(b: &[u8], o: usize) -> f32 {
    f32::from_bits(crate::rd32(b, o))
}

// One UNPACK block. A position block opens a batch; the other streams fill the open one (weights may come first). Blocks are padded to
// whole quadwords, so extra elements past the batch are ignored.
fn unpack(batch: &mut Batch, vif: u32, data: &[u8], prelit: bool, skinned: bool) -> Result<()> {
    let (cmd, num, imm) = (vif >> 24, ((vif >> 16) & 0xFF) as usize, vif & 0xFFFF);
    let num = if num == 0 { 256 } else { num };
    let elements = |size: usize| -> Result<std::slice::ChunksExact<'_, u8>> { Ok(get(data, 0, num * size)?.chunks_exact(size)) };
    let key = (cmd, imm);
    let pos_scale = if prelit { 128.0 } else { 1024.0 }; // `prelit` here = the split's 1/128 grid (see material_grid_128)
    match key {
        (0x68 | 0x69 | 0x6C | 0x6D, 0x8000) => {
            let size = match cmd {
                0x68 => 12,
                0x69 => 6,
                0x6C => 16,
                _ => 8,
            };
            for e in elements(size)? {
                let mut v = Vert { day: [255; 4], night: [255; 4], ..Default::default() };
                for c in 0..3 {
                    v.pos[c] = if cmd == 0x68 || cmd == 0x6C { f32_at(e, 4 * c) } else { i16_at(e, 2 * c) / pos_scale };
                }
                let flag = match cmd {
                    0x6C => crate::rd32(e, 12) & 0xFFFF,
                    0x6D => u32::from(crate::rd16(e, 6)),
                    _ => 0,
                };
                batch.verts.push(v);
                batch.skip.push(flag & 0x8000 != 0);
            }
            for (v, w) in batch.verts.iter_mut().zip(std::mem::take(&mut batch.early)) {
                (v.weight, v.bone) = w;
            }
        }
        (0x64, 0x8001) => {
            for (v, e) in batch.verts.iter_mut().zip(elements(8)?) {
                v.uv[0] = [f32_at(e, 0), f32_at(e, 4)];
            }
        }
        (0x65, 0x8001) => {
            for (v, e) in batch.verts.iter_mut().zip(elements(4)?) {
                v.uv[0] = [i16_at(e, 0) / 4096.0, i16_at(e, 2) / 4096.0];
            }
        }
        (0x6D, 0x8001) => {
            for (v, e) in batch.verts.iter_mut().zip(elements(8)?) {
                v.uv = [[i16_at(e, 0) / 4096.0, i16_at(e, 2) / 4096.0], [i16_at(e, 4) / 4096.0, i16_at(e, 6) / 4096.0]];
            }
        }
        (0x6A | 0x6E, 0x8002 | 0x8003) => {
            for (v, e) in batch.verts.iter_mut().zip(elements(if cmd == 0x6A { 3 } else { 4 })?) {
                for c in 0..3 {
                    v.normal[c] = f32::from(e[c] as i8) / 128.0;
                }
            }
        }
        (0x6E, 0xC002) => {
            for (v, e) in batch.verts.iter_mut().zip(elements(4)?) {
                v.day.copy_from_slice(e);
                v.night = v.day;
            }
        }
        (0x6D, 0xC002) => {
            for (v, e) in batch.verts.iter_mut().zip(elements(8)?) {
                v.day = [e[0], e[2], e[4], e[6]];
                v.night = [e[1], e[3], e[5], e[7]];
            }
        }
        (0x6F, 0xC002 | 0xC003) => {
            for (v, e) in batch.verts.iter_mut().zip(elements(2)?) {
                let w = crate::rd16(e, 0);
                let five = |s: u16| (u32::from((w >> s) & 31) * 255 / 31) as u8;
                let c = [five(0), five(5), five(10), if w & 0x8000 != 0 { 255 } else { 0 }];
                if imm == 0xC002 {
                    v.day = c;
                    v.night = c;
                } else {
                    v.night = c;
                }
            }
        }
        // two UV sets as floats (the float pipeline); with a skin the same command is the weights
        (0x6C, 0x8001) if !skinned => {
            for (v, e) in batch.verts.iter_mut().zip(elements(16)?) {
                v.uv = [[f32_at(e, 0), f32_at(e, 4)], [f32_at(e, 8), f32_at(e, 12)]];
            }
        }
        (0x6C, 0x8001 | 0x8003 | 0x8004) => {
            // The float form sends the weights first (a REF tag), then the positions inline (DECISIONS 129).
            if batch.verts.is_empty() {
                batch.early = elements(16)?.map(weights).collect();
            }
            for (v, e) in batch.verts.iter_mut().zip(elements(16)?) {
                (v.weight, v.bone) = weights(e);
            }
        }
        _ => return Err(format!("unknown VIF block 0x{vif:08X}")),
    }
    Ok(())
}

// A run of VIF codes. Unpacks fill the open batch; ITOP gives the real vertex count (blocks are padded) and ends it.
fn vif_stream(s: &[u8], batch: &mut Batch, batches: &mut Vec<Batch>, prelit: bool, skinned: bool) -> Result<()> {
    let mut p = 0;
    while p + 4 <= s.len() {
        let code = crate::rd32(s, p);
        p += 4;
        let cmd = (code >> 24) & 0x7F;
        match cmd {
            0x04 => {
                let count = (code & 0x3FF) as usize;
                if !batch.verts.is_empty() {
                    batch.verts.truncate(count);
                    batch.skip.truncate(count);
                    batches.push(std::mem::take(batch));
                }
            }
            0x20 => p += 4,
            0x30 | 0x31 => p += 16,
            0x60..=0x7F => {
                let num = match (code >> 16) & 0xFF {
                    0 => 256,
                    n => n as usize,
                };
                let bits = if cmd & 0xF == 0xF { 16 } else { (((cmd >> 2) & 3) as usize + 1) * (32 >> (cmd & 3)) };
                let size = (num * bits).div_ceil(32) * 4;
                unpack(batch, code & 0x7FFF_FFFF, get(s, p, size)?, prelit, skinned)?;
                p += size;
            }
            _ => {}
        }
    }
    Ok(())
}

// Walks one split's DMA chain. A REF tag's second VIF word unpacks data stored elsewhere (address in quadwords from
// the split start); CNT and RET tags carry their VIF codes inline.
fn read_split(s: &[u8], prelit: bool, skinned: bool) -> Result<Vec<Batch>> {
    let mut batches = Vec::new();
    let mut batch = Batch::default();
    let mut p = 0;
    while p + 16 <= s.len() {
        let tag = &s[p..p + 16];
        let (word, addr) = (crate::rd32(tag, 0), crate::rd32(tag, 4) as usize);
        let (id, qwc) = ((word >> 28) & 7, (word & 0xFFFF) as usize);
        match id {
            3 => {
                let mut codes = tag[8..].to_vec();
                codes.extend_from_slice(get(s, addr.saturating_mul(16), qwc * 16)?);
                vif_stream(&codes, &mut batch, &mut batches, prelit, skinned)?;
                p += 16;
            }
            1 | 6 => {
                let mut codes = tag[8..].to_vec();
                codes.extend_from_slice(get(s, p + 16, qwc * 16)?);
                vif_stream(&codes, &mut batch, &mut batches, prelit, skinned)?;
                p += 16 + qwc * 16;
                if id == 6 {
                    break;
                }
            }
            _ => return Err(format!("unexpected DMA tag {id}")),
        }
    }
    if !batch.verts.is_empty() {
        batches.push(batch);
    }
    Ok(batches)
}
struct Out {
    body: Vec<u8>,
    verts: usize,
    tris: usize,
}

/// Per material of the list: are 16 bit positions on the 1/128 grid? The material's vertex program id (plugin 0x1F,
/// 0x53F200xx) decides it, not the geometry's prelit flag: the lit programs 0x85/0x87/0x89/0x8B use 1/1024, the
/// prelit ones (0x80/0x81/0x83/0x8F) 1/128 even on geometry without prelit colours (cylinder.dff and hoop.dff, the
/// 3D markers, are 0x81 without prelit: read at 1/1024 they came out 8 times too small, DECISIONS 122).
/// No id or another id (float geometry, 0x84 vehicles, 0xB0): the prelit flag, as before.
fn material_grid_128(d: &[u8], begin: usize, end: usize, prelit: bool) -> Vec<bool> {
    let kids = children(d, begin, end);
    let uniq: Vec<Option<bool>> = kids
        .iter()
        .filter(|k| k.0 == 0x07)
        .map(|k| {
            let mut o = k.2;
            while o + 4 <= k.3 {
                let v = crate::rd32(d, o);
                if v & 0xFFFF_FF00 == 0x53F2_0000 {
                    // only the ids checked against the PS3 models; others (0x84 vehicles, 0xB0) keep the old rule
                    return match v & 0xFF {
                        0x80 | 0x81 | 0x83 | 0x8F => Some(true),
                        0x85 | 0x87 | 0x89 | 0x8B => Some(false),
                        _ => None,
                    };
                }
                o += 4;
            }
            None
        })
        .collect();
    let Some(st) = find(&kids, 0x01) else { return Vec::new() };
    let n = crate::rd32(d, st.1) as usize;
    let mut out = Vec::with_capacity(n);
    let mut next = 0;
    for i in 0..n.min(4096) {
        let r = crate::rd32(d, st.1 + 4 + 4 * i) as i32;
        let g = if r < 0 {
            next += 1;
            uniq.get(next - 1).copied().flatten()
        } else {
            out.get(r as usize).copied()
        };
        out.push(g.unwrap_or(prelit));
    }
    out
}

fn geometry(d: &[u8], body: usize, end: usize) -> Result<Out> {
    let kids = children(d, body, end);
    let st = find(&kids, 0x01).ok_or("geometry has no struct")?;
    let flags = u32_at(d, st.1)?;
    let sphere = get(d, st.1 + 16, 16)?;
    let materials = find(&kids, 0x08).ok_or("geometry has no material list")?;
    let ext = find(&kids, 0x03).ok_or("geometry has no extension")?;
    let plugins = children(d, ext.1, ext.2);
    if flags & 0x0100_0000 == 0 {
        return Err("geometry is not native".into());
    }
    let strip_mesh = find(&plugins, 0x50E).ok_or("geometry has no bin mesh")?;
    let native = find(&plugins, 0x510).ok_or("geometry has no native data")?;
    let strips = u32_at(d, strip_mesh.1)? == 1;
    let splits = u32_at(d, strip_mesh.1 + 4)? as usize;
    let prelit = flags & 0x08 != 0;
    let grid128 = material_grid_128(d, materials.1, materials.2, prelit);
    let mut sets = ((flags >> 16) & 0xFF) as usize;
    if sets == 0 {
        sets = if flags & 0x80 != 0 { 2 } else { usize::from(flags & 0x04 != 0) };
    }
    // int_boxing07, range_main and int_rest_main (PS2 gta_int) say 3 sets, but the VIF data has no unpack for a third
    // (only 0x64/0x65 one set, 0x6C/0x6D two): read them as the two the data holds (DECISIONS 103).
    sets = sets.min(2);

    let mut verts: Vec<Vert> = Vec::new();
    let mut seen: HashMap<Vec<u32>, u32> = HashMap::new();
    let mut tris: Vec<([u32; 3], u32)> = Vec::new();
    let mut p = native.1 + 16; // struct header + platform
    for split in 0..splits {
        let size = u32_at(d, p)? as usize;
        let material = u32_at(d, strip_mesh.1 + 12 + 8 * split + 4)?;
        let data = get(d, p + 8, size)?;
        p += 8 + size;
        let split_grid128 = grid128.get(material as usize).copied().unwrap_or(prelit);
        for batch in read_split(data, split_grid128, find(&plugins, 0x116).is_some())? {
            let ids: Vec<u32> = batch
                .verts
                .iter()
                .map(|v| {
                    *seen.entry(v.key()).or_insert_with(|| {
                        verts.push(*v);
                        verts.len() as u32 - 1
                    })
                })
                .collect();
            let step = if strips { 1 } else { 3 };
            for i in (2..ids.len()).step_by(step) {
                let (mut a, mut b, c) = (ids[i - 2], ids[i - 1], ids[i]);
                if batch.skip[i] || a == b || b == c || a == c {
                    continue;
                }
                if strips && i % 2 == 1 {
                    std::mem::swap(&mut a, &mut b);
                }
                tris.push(([a, b, c], material));
            }
        }
    }
    let nv = verts.len();
    if nv == 0 || nv > 65535 {
        return Err(format!("{nv} vertices do not fit a PC geometry"));
    }

    let skin = find(&plugins, 0x116);
    // The flag alone does not mean the data has normals: the building pipelines keep the flag and send none (PS2
    // triad_main, 0x1001E). A PC/mobile geometry flagged with all-zero normals is lit with them on the PS3 and
    // comes out black or missing (DECISIONS 124), so the flag goes with the data.
    let normals = flags & 0x10 != 0 && verts.iter().any(|v| v.normal != [0.0; 3]);
    let mut out_flags = (flags & 0x76) | 0x02 | ((sets as u32) << 16);
    if !normals {
        out_flags &= !0x10;
    }
    if sets == 2 {
        out_flags = (out_flags & !0x04) | 0x80;
    }
    if prelit {
        out_flags |= 0x08;
    }
    let mut s = Vec::new();
    for x in [out_flags, tris.len() as u32, nv as u32, 1] {
        put32(&mut s, x);
    }
    if prelit {
        verts.iter().for_each(|v| s.extend_from_slice(&v.day));
    }
    for set in 0..sets {
        verts.iter().flat_map(|v| v.uv[set]).for_each(|f| s.extend_from_slice(&f.to_le_bytes()));
    }
    for (t, m) in &tris {
        for x in [t[1], t[0], *m, t[2]] {
            s.extend_from_slice(&(x as u16).to_le_bytes());
        }
    }
    s.extend_from_slice(sphere);
    put32(&mut s, 1);
    put32(&mut s, u32::from(normals));
    verts.iter().flat_map(|v| v.pos).for_each(|f| s.extend_from_slice(&f.to_le_bytes()));
    if normals {
        verts.iter().flat_map(|v| v.normal).for_each(|f| s.extend_from_slice(&f.to_le_bytes()));
    }

    let mut e = Vec::new();
    let mut mesh = Vec::new();
    // In the order of the PS2's splits, which is the order they are drawn in: see-through materials come last there, whatever
    // their number (DECISIONS 143).
    let mut by_material: Vec<(u32, Vec<u32>)> = Vec::new();
    for (t, m) in &tris {
        match by_material.iter_mut().find(|x| x.0 == *m) {
            Some((_, idx)) => idx.extend(t),
            None => by_material.push((*m, t.to_vec())),
        }
    }
    for x in [0, by_material.len() as u32, 3 * tris.len() as u32] {
        put32(&mut mesh, x);
    }
    for (m, idx) in &by_material {
        put32(&mut mesh, idx.len() as u32);
        put32(&mut mesh, *m);
        idx.iter().for_each(|&i| put32(&mut mesh, i));
    }
    chunk(&mut e, 0x50E, &mesh);

    if let Some(skin) = skin {
        // struct header, platform, then [bones, used, max weights, pad][used list][matrices]
        let head = skin.1 + 16;
        let h = get(d, head, 4)?;
        let (bones, used) = (usize::from(h[0]), usize::from(h[1]));
        let matrices = get(d, head + 4 + used, 64 * bones)?;
        let mut sk = get(d, head, 4 + used)?.to_vec();
        verts.iter().for_each(|v| sk.extend_from_slice(&v.bone));
        verts.iter().flat_map(|v| v.weight).for_each(|f| sk.extend_from_slice(&f.to_le_bytes()));
        for m in matrices.chunks_exact(64) {
            for k in 0..16 {
                let f = match k {
                    3 | 7 | 11 => 0.0,
                    15 => 1.0,
                    _ => f32_at(m, 4 * k),
                };
                sk.extend_from_slice(&f.to_le_bytes());
            }
        }
        sk.extend([0; 12]);
        chunk(&mut e, 0x116, &sk);
    }

    let mut has_night = false;
    for &(kind, start, _, stop) in &plugins {
        match kind {
            0x50E | 0x510 | 0x116 | 0x134 => {} // rebuilt above, or PS2 only
            // The PS2 draws skinned models with one set of colours, never the night ones; kept, they would send the model
            // to the PS3's building pipeline, which has no skinned shader (DECISIONS 129).
            0x253F2F9 => has_night = skin.is_none(),
            _ => {
                let at = e.len();
                e.extend_from_slice(&d[start..stop]);
                e[at + 4..at + 8].copy_from_slice(&((stop - start - 12) as u32).to_le_bytes());
            }
        }
    }
    if has_night {
        let mut n = Vec::new();
        put32(&mut n, 1);
        verts.iter().for_each(|v| n.extend_from_slice(&v.night));
        chunk(&mut e, 0x253F2F9, &n);
    }

    let mut out = Vec::new();
    chunk(&mut out, 0x01, &s);
    out.extend_from_slice(get(d, materials.0, materials.2 - materials.0)?);
    chunk(&mut out, 0x03, &e);
    Ok(Out { body: out, verts: nv, tris: tris.len() })
}

/// A converted model with its vertex and triangle totals.
pub struct Converted {
    pub data: Vec<u8>,
    pub geometries: usize,
    pub vertices: usize,
    pub triangles: usize,
}

/// PS2 ids of CCustomBuildingPipeline in an atomic's Right To Render plugin (0x1F: 0x131, id); PS2 EE 0x4c03f0.
const PS2_BUILDING_PIPES: [u32; 5] = [0x53F20080, 0x53F20082, 0x53F2008C, 0x53F2008E, 0x53F20090];
/// The PC and mobile games' pipeline plugin and their CCustomBuildingPipeline id (DECISIONS 125).
pub(super) const PIPELINE_PLUGIN: u32 = 0x253F2F3;
pub(super) const BUILDING_PIPE: u32 = 0x53F2009C;
/// PS2 id of the car pipeline of a whole atomic, and the PC and mobile games' CCustomCarEnvMapPipeline.
const PS2_CAR_PIPE: u32 = 0x53F20084;
const CAR_PIPE: u32 = 0x53F2009A;
/// RenderWare's MatFX pipelines. The PS2 game never registers them (28 pipelines in its list, 0x60497c in v1.03), so an atomic
/// that asks for one is drawn by the default pipeline, without any effect (DECISIONS 141).
const PS2_MISSING_PIPES: std::ops::RangeInclusive<u32> = 0x1100B..=0x11010;
const MATFX: u32 = 0x120;
/// The collision in the clump of a vehicle. The games set the pipeline of vehicles themselves.
const COLLISION_PLUGIN: u32 = 0x253F2FA;

/// For each atomic of a PS2 model: whether a building pipeline draws it (its Right To Render plugin).
pub fn building_atomics(d: &[u8]) -> Vec<bool> {
    let Some((_, body, end)) = find(&children(d, 0, d.len()), 0x10) else { return Vec::new() };
    let is_building = |a: usize, b: usize| {
        let (_, x, y) = find(&children(d, a, b), 0x03)?;
        let (_, rtr, rtr_end) = find(&children(d, x, y), 0x1F)?;
        Some(rtr_end - rtr >= 8 && u32_at(d, rtr).ok()? == 0x131 && PS2_BUILDING_PIPES.contains(&u32_at(d, rtr + 4).ok()?))
    };
    children(d, body, end).into_iter().filter(|c| c.0 == 0x14).map(|c| is_building(c.2, c.3).unwrap_or(false)).collect()
}

/// The atomic body as the PC and mobile games must read it to draw it like the PS2 (None: as it is): the pipeline plugin where the PS2
/// uses its building pipeline (DECISIONS 125) or, outside vehicles, its car pipeline, and no material effects where the
/// PS2 has no pipeline for them (DECISIONS 141).
fn atomic_as_drawn(d: &[u8], body: usize, end: usize, vehicle: bool) -> Option<Vec<u8>> {
    let kids = children(d, body, end);
    let (_, ext_body, ext_end) = find(&kids, 0x03)?;
    let ext = children(d, ext_body, ext_end);
    let (_, rtr, rtr_end) = find(&ext, 0x1F)?;
    if rtr_end - rtr < 8 || u32_at(d, rtr).ok()? != 0x131 {
        return None;
    }
    let asked = u32_at(d, rtr + 4).ok()?;
    let mut new_ext = d[ext_body..ext_end].to_vec();
    if PS2_MISSING_PIPES.contains(&asked) {
        let (_, fx, fx_end) = find(&ext, MATFX)?;
        if fx_end - fx < 4 || u32_at(d, fx).ok()? == 0 {
            return None;
        }
        new_ext[fx - ext_body..fx - ext_body + 4].fill(0);
    } else {
        let pipe = match asked {
            _ if PS2_BUILDING_PIPES.contains(&asked) => BUILDING_PIPE,
            PS2_CAR_PIPE if !vehicle => CAR_PIPE,
            _ => return None,
        };
        if find(&ext, PIPELINE_PLUGIN).is_some() {
            return None;
        }
        chunk(&mut new_ext, PIPELINE_PLUGIN, &pipe.to_le_bytes());
    }
    let mut out = Vec::new();
    for (kind, start, _, e) in kids {
        if kind == 0x03 {
            chunk(&mut out, 0x03, &new_ext);
        } else {
            out.extend_from_slice(&d[start..e]);
        }
    }
    Some(out)
}

/// Rewrites every geometry of every clump; chunks outside them (including a leading UV animation dictionary) are kept.
pub fn ps2_to_pc(d: &[u8]) -> Result<Converted> {
    if !is_ps2_native(d) {
        return Err("not a PS2 native model".into());
    }
    let mut res = Converted { data: Vec::new(), geometries: 0, vertices: 0, triangles: 0 };
    for (kind, start, body, end) in children(d, 0, d.len()) {
        if kind == 0 {
            break; // sector padding
        }
        if kind != rw::CLUMP {
            res.data.extend_from_slice(&d[start..end]);
            continue;
        }
        let mut clump = Vec::new();
        let vehicle = find(&children(d, body, end), 0x03).is_some_and(|(_, a, b)| find(&children(d, a, b), COLLISION_PLUGIN).is_some());
        for (kind, start, body, end) in children(d, body, end) {
            if kind == 0x03 {
                // A vehicle's collision is a COL1 body here; the other versions read a COL3 block.
                chunk(&mut clump, 0x03, &super::colconv::fix_extension(&d[body..end]));
                continue;
            }
            if kind == 0x14 {
                match atomic_as_drawn(d, body, end, vehicle) {
                    Some(atomic) => chunk(&mut clump, 0x14, &atomic),
                    None => clump.extend_from_slice(&d[start..end]),
                }
                continue;
            }
            if kind != 0x1A {
                clump.extend_from_slice(&d[start..end]);
                continue;
            }
            let mut list = Vec::new();
            for (kind, start, body, end) in children(d, body, end) {
                if kind != 0x0F {
                    list.extend_from_slice(&d[start..end]);
                    continue;
                }
                let g = geometry(d, body, end)?;
                res.geometries += 1;
                res.vertices += g.verts;
                res.triangles += g.tris;
                chunk(&mut list, 0x0F, &g.body);
            }
            chunk(&mut clump, 0x1A, &list);
        }
        chunk(&mut res.data, rw::CLUMP, &clump);
    }
    Ok(res)
}
