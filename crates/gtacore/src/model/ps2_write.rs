//! PC DFF -> PS2 native DFF (the reverse of `ps2.rs`; layout in docs/PS2-DFF-WRITER-NOTES.md). Every geometry becomes
//! one split per material; each split is a DMA chain of batches, a batch being a run of unit strips (3 vertices per
//! triangle, the first two flagged "do not draw") so the output is valid without a strip optimiser. Everything outside
//! the geometries is copied unchanged.
use super::ps2::{children, chunk, find, get, put32, u32_at};
use crate::model::rw;
use crate::Result;
use std::collections::BTreeMap;

const NATIVE: u32 = 0x0100_0000;

struct Skin {
    head: Vec<u8>, // [bones, used, max weights, pad] and the used list
    matrices: Vec<u8>,
    bones: Vec<[u8; 4]>,
    weights: Vec<[f32; 4]>,
}

struct Geo {
    flags: u32,
    ntri: u32,
    nv: usize,
    sets: usize,
    day: Vec<[u8; 4]>,
    uv: [Vec<[f32; 2]>; 2],
    tris: Vec<([u32; 3], u32)>,
    sphere: Vec<u8>,
    pos: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    night: Option<Vec<[u8; 4]>>,
    skin: Option<Skin>,
}

type Kids = Vec<(u32, usize, usize, usize)>;

fn f32_at(d: &[u8], o: usize) -> f32 {
    f32::from_bits(crate::rd32(d, o))
}

fn read_geo(d: &[u8], body: usize, end: usize) -> Result<(Geo, Kids, (usize, usize, usize))> {
    let kids = children(d, body, end);
    let st = find(&kids, 0x01).ok_or("geometry has no struct")?;
    let materials = find(&kids, 0x08).ok_or("geometry has no material list")?;
    let ext = find(&kids, 0x03).ok_or("geometry has no extension")?;
    let flags = u32_at(d, st.1)?;
    if flags & NATIVE != 0 {
        return Err("geometry is already native".into());
    }
    let (ntri, nv) = (u32_at(d, st.1 + 4)?, u32_at(d, st.1 + 8)? as usize);
    let mut sets = ((flags >> 16) & 0xFF) as usize;
    if sets == 0 {
        sets = if flags & 0x80 != 0 { 2 } else { usize::from(flags & 0x04 != 0) };
    }
    // The PS2 geometry holds two UV sets at most (the second is the cars' environment map). A third one is dropped and
    // said (DECISIONS 120): it is read past, the first two are written.
    let stored = sets;
    if sets > 2 {
        NOTES.with(|n| n.borrow_mut().push(format!("{stored} UV sets: only the first two are written, the others dropped")));
        sets = 2;
    }
    let mut p = st.1 + 16;
    let mut day = Vec::new();
    if flags & 0x08 != 0 {
        for i in 0..nv {
            day.push(<[u8; 4]>::try_from(get(d, p + 4 * i, 4)?).unwrap());
        }
        p += 4 * nv;
    }
    let mut uv = [Vec::new(), Vec::new()];
    for set in uv.iter_mut().take(sets) {
        for i in 0..nv {
            let v = get(d, p + 8 * i, 8)?;
            set.push([f32_at(v, 0), f32_at(v, 4)]);
        }
        p += 8 * nv;
    }
    p += 8 * nv * (stored - sets);
    let mut tris = Vec::new();
    for i in 0..ntri as usize {
        let t = get(d, p + 8 * i, 8)?;
        let w = |k: usize| u32::from(crate::rd16(t, 2 * k));
        // stored as vertex2, vertex1, material, vertex3
        tris.push(([w(1), w(0), w(3)], w(2)));
    }
    p += 8 * ntri as usize;
    let sphere = get(d, p, 16)?.to_vec();
    let (has_pos, has_normals) = (u32_at(d, p + 16)? != 0, u32_at(d, p + 20)? != 0);
    p += 24;
    let mut pos = Vec::new();
    let mut normals = Vec::new();
    if has_pos {
        for i in 0..nv {
            let v = get(d, p + 12 * i, 12)?;
            pos.push([f32_at(v, 0), f32_at(v, 4), f32_at(v, 8)]);
        }
        p += 12 * nv;
    }
    if has_normals {
        for i in 0..nv {
            let v = get(d, p + 12 * i, 12)?;
            normals.push([f32_at(v, 0), f32_at(v, 4), f32_at(v, 8)]);
        }
    }
    if pos.len() != nv {
        return Err("geometry has no vertex positions".into());
    }
    if tris.iter().any(|(t, _)| t.iter().any(|&i| i as usize >= nv)) {
        return Err("a triangle uses a vertex that does not exist".into());
    }
    let plugins = children(d, ext.1, ext.2);
    let mut night = None;
    if let Some(n) = find(&plugins, 0x253F2F9) {
        let v: Vec<[u8; 4]> = (0..nv).filter_map(|i| d.get(n.1 + 4 + 4 * i..n.1 + 8 + 4 * i)?.try_into().ok()).collect();
        if v.len() == nv {
            night = Some(v);
        }
    }
    let mut skin = None;
    if let Some(s) = find(&plugins, 0x116) {
        let h = get(d, s.1, 4)?;
        let (bones, used) = (usize::from(h[0]), usize::from(h[1]));
        let head = get(d, s.1, 4 + used)?.to_vec();
        let at = s.1 + 4 + used;
        let idx = get(d, at, 4 * nv)?;
        let w = get(d, at + 4 * nv, 16 * nv)?;
        let matrices = get(d, at + 20 * nv, 64 * bones)?.to_vec();
        skin = Some(Skin {
            head,
            matrices,
            bones: idx.chunks_exact(4).map(|c| [c[0], c[1], c[2], c[3]]).collect(),
            weights: (0..nv).map(|i| [0, 1, 2, 3].map(|k| f32_at(w, 16 * i + 4 * k))).collect(),
        });
    }
    Ok((Geo { flags, ntri, nv, sets, day, uv, tris, sphere, pos, normals, night, skin }, plugins, materials))
}

/// One vertex stream: UNPACK command, address, bytes per vertex and the padded data of every batch.
struct Stream {
    cmd: u32,
    imm: u32,
    size: usize,
    blocks: Vec<Vec<u8>>,
}

fn pack_i16(v: f32, scale: f32) -> [u8; 2] {
    ((v * scale).round().clamp(-32768.0, 32767.0) as i16).to_le_bytes()
}

fn weight_bits(w: f32, bone: u8) -> u32 {
    if w == 0.0 {
        0
    } else {
        (w.to_bits() & !0x3FF) | ((u32::from(bone) + 1) * 4)
    }
}

fn uv_of(g: &Geo, set: usize, v: u32) -> [f32; 2] {
    g.uv[set].get(v as usize).copied().unwrap_or([0.0; 2])
}

/// True when the 16 bit pipeline would lose something: a value outside its range, or two vertices of one triangle that
/// differ in the source but not after rounding (small models; their triangles would vanish).
fn needs_float(g: &Geo) -> bool {
    let prelit = g.flags & 0x08 != 0;
    // a skinned geometry with vertex colours or without normals only exists in the float form
    if g.skin.is_some() && (prelit || g.flags & 0x10 == 0) {
        return true;
    }
    let scale = if prelit { 128.0 } else { 1024.0 };
    let q = |v: usize| -> [i64; 7] {
        let p = g.pos[v];
        let (a, b) = (uv_of(g, 0, v as u32), uv_of(g, 1, v as u32));
        let r = |x: f32, k: f32| (x * k).round() as i64;
        [r(p[0], scale), r(p[1], scale), r(p[2], scale), r(a[0], 4096.0), r(a[1], 4096.0), r(b[0], 4096.0) * 65536 + r(b[1], 4096.0), 0]
    };
    if g.pos.iter().any(|p| p.iter().any(|c| (c * scale).abs() > 32767.0)) {
        return true;
    }
    if g.uv.iter().take(g.sets).flatten().any(|u| u.iter().any(|c| (c * 4096.0).abs() > 32767.0)) {
        return true;
    }
    // a small model: the grid step (1/1024, or 1/128 with vertex colours) would be a visible part of its size
    let extent = (0..3)
        .map(|k| {
            let (lo, hi) = g.pos.iter().fold((f32::MAX, f32::MIN), |(l, h), p| (l.min(p[k]), h.max(p[k])));
            hi - lo
        })
        .fold(0.0f32, f32::max);
    if extent > 0.0 && 1.0 / scale / extent > 0.004 {
        return true;
    }
    // two corners of a triangle that differ in the source but land on one grid point would make a sliver vanish
    g.tris.iter().any(|(t, _)| {
        [(0, 1), (1, 2), (0, 2)].iter().any(|&(i, j)| {
            let (a, b) = (t[i] as usize, t[j] as usize);
            g.pos[a] != g.pos[b] && q(a)[..3] == q(b)[..3]
        })
    })
}

fn check_supported(g: &Geo) -> Result<()> {
    let normals = g.flags & 0x10 != 0;
    if g.sets > 2 {
        return Err("more than two UV sets are not supported".into());
    }
    if normals && g.normals.len() != g.nv {
        return Err("geometry has no normals".into());
    }
    Ok(())
}

// Strips of one triangle each. With `adc` the first two vertices of a unit carry the "do not draw" flag; without it
// (float pipeline) triangles are joined by repeating vertices, keeping every real triangle on an even index.
fn unit_strips(tris: &[[u32; 3]], cap: usize, adc: bool) -> Vec<Vec<(u32, bool)>> {
    let mut batches = Vec::new();
    let mut b: Vec<(u32, bool)> = Vec::new();
    let mut in_batch = 0;
    for t in tris {
        let mut add: Vec<(u32, bool)> = Vec::new();
        if adc {
            // the reader (and the hardware) flips every second strip triangle; undo it for odd positions
            let (x, y) = if in_batch % 2 == 1 { (t[1], t[0]) } else { (t[0], t[1]) };
            add.extend([(x, true), (y, true), (t[2], false)]);
        } else if b.is_empty() {
            add.extend([(t[0], false), (t[1], false), (t[2], false)]);
        } else {
            let last = b[b.len() - 1].0;
            add.extend([(last, false), (t[0], false), (t[0], false)]);
            if (b.len() + add.len()) % 2 == 0 {
                add.push((t[0], false));
            }
            add.extend([(t[1], false), (t[2], false)]);
        }
        if !b.is_empty() && b.len() + add.len() > cap {
            batches.push(std::mem::take(&mut b));
            in_batch = 0;
            // the first triangle of the new batch sits at position 0 again
            add = vec![(t[0], adc), (t[1], adc), (t[2], false)];
        }
        b.extend(add);
        in_batch += 1;
    }
    if !b.is_empty() {
        batches.push(b);
    }
    batches
}

fn normal_bytes(g: &Geo, v: u32, with_pad: bool) -> Vec<u8> {
    let n = g.normals.get(v as usize).copied().unwrap_or([0.0; 3]);
    let mut o: Vec<u8> = n.iter().map(|&c| (c * 128.0).round().clamp(-128.0, 127.0) as i8 as u8).collect();
    if with_pad {
        o.push(0);
    }
    o
}

// One split (all triangles of one material) as a DMA chain of the 16 bit pipeline (the common one); returns the chain
// and its vertex count.
fn split_bytes(g: &Geo, tris: &[[u32; 3]]) -> Result<(Vec<u8>, usize)> {
    let prelit = g.flags & 0x08 != 0;
    let lit = g.flags & 0x10 != 0 && !prelit; // normals are only stored without vertex colours
    // 4 slots with normals, 3 with colours; largest batches seen in the game's own files: 78, 54, 46 (skinned)
    let (cl, cap): (u32, usize) = if g.skin.is_some() {
        (4, 45)
    } else if lit {
        (4, 51)
    } else {
        (3, 72)
    };
    let batches = unit_strips(tris, cap, true);
    let pos_scale = if prelit { 128.0 } else { 1024.0 };

    let mut streams: Vec<Stream> = Vec::new();
    let mut add = |cmd: u32, imm: u32, size: usize, f: &dyn Fn(u32, bool) -> Vec<u8>| {
        let mut s = Stream { cmd, imm, size, blocks: Vec::new() };
        for b in &batches {
            let mut bytes: Vec<u8> = b.iter().flat_map(|&(v, skip)| f(v, skip)).collect();
            bytes.resize(bytes.len().div_ceil(16) * 16, 0);
            s.blocks.push(bytes);
        }
        streams.push(s);
    };
    let pos = &g.pos;
    add(0x6D, 0x8000, 8, &|v, skip| {
        let mut o: Vec<u8> = pos[v as usize].iter().flat_map(|&c| pack_i16(c, pos_scale)).collect();
        o.extend(if skip { 0x8000u16 } else { 0 }.to_le_bytes());
        o
    });
    if g.sets == 2 {
        add(0x6D, 0x8001, 8, &|v, _| [uv_of(g, 0, v), uv_of(g, 1, v)].iter().flatten().flat_map(|&c| pack_i16(c, 4096.0)).collect());
    } else {
        add(0x65, 0x8001, 4, &|v, _| uv_of(g, 0, v).iter().flat_map(|&c| pack_i16(c, 4096.0)).collect());
    }
    if g.skin.is_none() && !lit {
        // vertex colours: day (white when the geometry has none) and, with the night plugin, night
        let day = |v: u32| g.day.get(v as usize).copied().unwrap_or([255; 4]);
        if let Some(night) = &g.night {
            add(0x6D, 0xC002, 8, &|v, _| {
                let (d, n) = (day(v), night[v as usize]);
                (0..4).flat_map(|k| [d[k], n[k]]).collect()
            });
        } else {
            add(0x6E, 0xC002, 4, &|v, _| day(v).to_vec());
        }
    }
    if lit || g.skin.is_some() {
        let imm = if g.skin.is_some() { 0x8002 } else { 0x8003 };
        add(0x6E, imm, 4, &|v, _| normal_bytes(g, v, true));
    }
    if let Some(sk) = &g.skin {
        add(0x6C, 0x8003, 16, &|v, _| {
            (0..4).flat_map(|k| weight_bits(sk.weights[v as usize][k], sk.bones[v as usize][k]).to_le_bytes()).collect()
        });
    }

    // Layout: the tag area (2 tags per stream and 2 per batch), then each stream's blocks one after the other.
    let tag_qw = batches.len() * (2 * streams.len() + 2);
    let mut addr = tag_qw;
    let mut starts: Vec<Vec<usize>> = Vec::new();
    for s in &streams {
        let mut v = Vec::new();
        for b in &s.blocks {
            v.push(addr);
            addr += b.len() / 16;
        }
        starts.push(v);
    }
    let mut out: Vec<u8> = Vec::new();
    let n = batches.len();
    for (bi, b) in batches.iter().enumerate() {
        for (si, s) in streams.iter().enumerate() {
            let qwc = (s.blocks[bi].len() / 16) as u32;
            let num = (qwc as usize * 16 / s.size) as u32;
            for x in [0x3000_0000 | qwc, starts[si][bi] as u32, 0x0100_0100 | cl, (s.cmd << 24) | (num << 16) | s.imm] {
                put32(&mut out, x);
            }
            for x in [0x1000_0000u32, 0, 0, 0] {
                put32(&mut out, x);
            }
        }
        let last = bi + 1 == n;
        for x in [if last { 0x6000_0001u32 } else { 0x1000_0001 }, 0, 0, 0] {
            put32(&mut out, x);
        }
        let flush = if last { 0x1100_0000 } else { 0 };
        for x in [0x0400_0000 | b.len() as u32, if bi == 0 { 0x1500_0000 } else { 0x1700_0000 }, flush, flush] {
            put32(&mut out, x);
        }
    }
    for s in &streams {
        for b in &s.blocks {
            out.extend_from_slice(b);
        }
    }
    Ok((out, batches.iter().map(Vec::len).sum()))
}

// The same split for the float pipeline (positions and UVs as floats, colours, normals; everything inline in one RET
// tag, no 0x134 chunk). Triangles are joined by repeated vertices because positions carry no "do not draw" bit.
fn split_bytes_float(g: &Geo, tris: &[[u32; 3]]) -> Result<(Vec<u8>, usize)> {
    let batches = unit_strips(tris, 64, false);
    let mut words: Vec<u32> = Vec::new();
    let le = |w: &mut Vec<u32>, bytes: &[u8]| {
        for c in bytes.chunks(4) {
            let mut x = [0u8; 4];
            x[..c.len()].copy_from_slice(c);
            w.push(u32::from_le_bytes(x));
        }
    };
    let stream = |w: &mut Vec<u32>, cmd: u32, imm: u32, count: usize, bytes: Vec<u8>| {
        w.extend([0, 0x0500_0000, 0x0100_0104, (cmd << 24) | ((count as u32) << 16) | imm]);
        le(w, &bytes);
    };
    for (bi, b) in batches.iter().enumerate() {
        let n = b.len();
        stream(&mut words, 0x68, 0x8000, n, b.iter().flat_map(|&(v, _)| g.pos[v as usize].iter().flat_map(|c| c.to_le_bytes())).collect());
        if g.sets == 2 {
            stream(&mut words, 0x6C, 0x8001, n, b.iter().flat_map(|&(v, _)| [uv_of(g, 0, v), uv_of(g, 1, v)].into_iter().flatten().flat_map(|c| c.to_le_bytes())).collect());
        } else {
            stream(&mut words, 0x64, 0x8001, n, b.iter().flat_map(|&(v, _)| uv_of(g, 0, v).into_iter().flat_map(|c| c.to_le_bytes())).collect());
        }
        let day = |v: u32| g.day.get(v as usize).copied().unwrap_or([255; 4]);
        stream(&mut words, 0x6E, 0xC002, n, b.iter().flat_map(|&(v, _)| day(v)).collect());
        stream(&mut words, 0x6A, 0x8003, n, b.iter().flat_map(|&(v, _)| normal_bytes(g, v, false)).collect());
        words.extend([0x0400_0000 | n as u32, if bi == 0 { 0x1500_0000 } else { 0x1700_0000 }]);
    }
    // The tag carries the first two words; the rest is whole quadwords ending in the two FLUSH.
    while (words.len() + 2) % 4 != 0 {
        let at = words.len() - 2 * (batches.len().min(1)); // keep ITOP/MSCAL last: pad before the first ITOP of the batch end
        words.insert(at.min(words.len()), 0);
    }
    words.extend([0x1100_0000, 0x1100_0000]);
    while words.len() % 4 != 0 {
        words.push(0);
    }
    let qwc = words.len() / 4;
    let mut out = Vec::new();
    for x in [0x6000_0000 | qwc as u32, 0, 0x1100_0000, 0x1100_0000] {
        put32(&mut out, x);
    }
    for w in &words {
        put32(&mut out, *w);
    }
    Ok((out, batches.iter().map(Vec::len).sum()))
}

// The float pipeline for a skinned geometry: per batch a REF tag for the weights (5 slots) and one inline tag holding
// positions, UVs, colours and normals; the weight blocks follow all batches.
fn split_bytes_float_skin(g: &Geo, tris: &[[u32; 3]]) -> Result<(Vec<u8>, usize)> {
    let sk = g.skin.as_ref().ok_or("no skin")?;
    let batches = unit_strips(tris, 40, false);
    let le = |w: &mut Vec<u32>, bytes: &[u8]| {
        for c in bytes.chunks(4) {
            let mut x = [0u8; 4];
            x[..c.len()].copy_from_slice(c);
            w.push(u32::from_le_bytes(x));
        }
    };
    // (inline words, weight block) per batch
    let mut parts: Vec<(Vec<u32>, Vec<u8>)> = Vec::new();
    for (bi, b) in batches.iter().enumerate() {
        let n = b.len();
        let mut w: Vec<u32> = Vec::new();
        let mut stream = |cmd: u32, imm: u32, bytes: Vec<u8>| {
            w.extend([0, 0, 0x0500_0000, 0x0100_0105, (cmd << 24) | ((n as u32) << 16) | imm]);
            le(&mut w, &bytes);
        };
        stream(0x68, 0x8000, b.iter().flat_map(|&(v, _)| g.pos[v as usize].iter().flat_map(|c| c.to_le_bytes())).collect());
        stream(0x64, 0x8001, b.iter().flat_map(|&(v, _)| uv_of(g, 0, v).into_iter().flat_map(|c| c.to_le_bytes())).collect());
        let day = |v: u32| g.day.get(v as usize).copied().unwrap_or([255; 4]);
        stream(0x6E, 0xC002, b.iter().flat_map(|&(v, _)| day(v)).collect());
        stream(0x6A, 0x8003, b.iter().flat_map(|&(v, _)| normal_bytes(g, v, false)).collect());
        let last = bi + 1 == batches.len();
        // the data after the tag is whole quadwords: ITOP, MSCALF/MSCNT and on the last batch the two FLUSH
        let tail = if last { 4 } else { 2 };
        while (w.len() + tail) % 4 != 0 {
            w.push(0);
        }
        w.extend([0x0400_0000 | n as u32, if bi == 0 { 0x1500_0000 } else { 0x1700_0000 }]);
        if last {
            w.extend([0x1100_0000, 0x1100_0000]);
        }
        let weights: Vec<u8> = b
            .iter()
            .flat_map(|&(v, _)| (0..4).flat_map(move |k| weight_bits(sk.weights[v as usize][k], sk.bones[v as usize][k]).to_le_bytes()))
            .collect();
        parts.push((w, weights));
    }
    let tag_area: usize = parts.iter().map(|(w, _)| 3 + w.len() / 4).sum();
    let mut addr = tag_area;
    let mut out: Vec<u8> = Vec::new();
    for (bi, (w, weights)) in parts.iter().enumerate() {
        let n = batches[bi].len();
        for x in [0x3000_0000 | (weights.len() / 16) as u32, addr as u32, 0x0100_0105, (0x6C << 24) | ((n as u32) << 16) | 0x8004] {
            put32(&mut out, x);
        }
        addr += weights.len() / 16;
        for x in [0x1000_0000u32, 0, 0, 0] {
            put32(&mut out, x);
        }
        let last = bi + 1 == parts.len();
        for x in [(if last { 0x6000_0000u32 } else { 0x1000_0000 }) | (w.len() / 4) as u32, 0, 0, 0] {
            put32(&mut out, x);
        }
        for x in w {
            put32(&mut out, *x);
        }
    }
    for (_, weights) in &parts {
        out.extend_from_slice(weights);
    }
    Ok((out, batches.iter().map(Vec::len).sum()))
}

/// The pipeline id the PS2 game keeps in each material's extension (plugin 0x1F, body 0x131 then 0x53F200xx); it picks
/// the vertex program, so it has to fit the stream layout. None for the float pipeline, which has no such plugin.
fn pipeline_id(g: &Geo, float: bool, effect: u32, coefficient: f32, alpha: bool) -> Option<u32> {
    let prelit = g.flags & 0x08 != 0;
    let normals = g.flags & 0x10 != 0;
    if float {
        return None;
    }
    let id = if g.skin.is_some() {
        0x89
    } else if prelit || !normals {
        match (g.night.is_some(), effect == 2 && normals) {
            (true, true) => 0x8F,
            (true, false) => 0x83,
            _ => 0x81,
        }
    } else if effect == 2 {
        // an environment map: 0x87, or 0x8B when it has strength and the geometry has two UV sets or the material alpha
        if coefficient > 0.0 && (g.sets != 1 || alpha) { 0x8B } else { 0x87 }
    } else {
        0x85
    };
    Some(0x53F2_0000 | id)
}

// (effect type of plugin 0x120 or 0, its strength, alpha below 255) of every material of a material list chunk.
fn material_facts(d: &[u8], list: (usize, usize, usize)) -> Vec<(u32, f32, bool)> {
    children(d, list.1, list.2)
        .iter()
        .filter(|m| m.0 == 0x07)
        .map(|m| {
            let kids = children(d, m.2, m.3);
            let alpha = find(&kids, 0x01).is_some_and(|s| d.get(s.1 + 7).is_some_and(|&a| a < 255));
            let fx = find(&kids, 0x03).and_then(|e| find(&children(d, e.1, e.2), 0x120));
            let effect = fx.and_then(|f| u32_at(d, f.1).ok()).unwrap_or(0);
            let coefficient = fx.and_then(|f| u32_at(d, f.1 + 8).ok()).map_or(0.0, f32::from_bits);
            (effect, coefficient, alpha)
        })
        .collect()
}

// The material list with plugin 0x1F set (or removed) in every material.
fn with_pipeline_ids(d: &[u8], list: (usize, usize, usize), ids: &[Option<u32>]) -> Vec<u8> {
    let mut body = Vec::new();
    let mut n = 0;
    for (kind, start, b, e) in children(d, list.1, list.2) {
        if kind != 0x07 {
            body.extend_from_slice(&d[start..e]);
            continue;
        }
        let mut material = Vec::new();
        let mut had_ext = false;
        for (k, st, kb, ke) in children(d, b, e) {
            if k != 0x03 {
                material.extend_from_slice(&d[st..ke]);
                continue;
            }
            had_ext = true;
            let mut ext = Vec::new();
            if let Some(id) = ids.get(n).copied().flatten() {
                let mut pipe = Vec::new();
                put32(&mut pipe, 0x131);
                put32(&mut pipe, id);
                chunk(&mut ext, 0x1F, &pipe);
            }
            for (pk, ps, _, pe) in children(d, kb, ke) {
                if pk != 0x1F {
                    ext.extend_from_slice(&d[ps..pe]);
                }
            }
            chunk(&mut material, 0x03, &ext);
        }
        if !had_ext {
            let mut ext = Vec::new();
            if let Some(id) = ids.get(n).copied().flatten() {
                let mut pipe = Vec::new();
                put32(&mut pipe, 0x131);
                put32(&mut pipe, id);
                chunk(&mut ext, 0x1F, &pipe);
            }
            chunk(&mut material, 0x03, &ext);
        }
        chunk(&mut body, 0x07, &material);
        n += 1;
    }
    let mut out = Vec::new();
    chunk(&mut out, 0x08, &body);
    out
}

fn geometry(d: &[u8], body: usize, end: usize) -> Result<Vec<u8>> {
    let (g, plugins, materials) = read_geo(d, body, end)?;
    let float = needs_float(&g);
    check_supported(&g)?;
    let mut by_material: BTreeMap<u32, Vec<[u32; 3]>> = BTreeMap::new();
    for (t, m) in &g.tris {
        by_material.entry(*m).or_default().push(*t);
    }
    // 0x510: struct header, platform, then size / 0 / chain per split.
    if by_material.is_empty() && g.nv > 0 {
        by_material.insert(0, vec![[0, 0, 0]]);
    }
    let mut native = Vec::new();
    put32(&mut native, 4);
    let mut total = 0;
    let mut table = Vec::new();
    for (m, tris) in &by_material {
        let (chain, count) = match (float, g.skin.is_some()) {
            (true, true) => split_bytes_float_skin(&g, tris)?,
            (true, false) => split_bytes_float(&g, tris)?,
            _ => split_bytes(&g, tris)?,
        };
        put32(&mut native, chain.len() as u32);
        put32(&mut native, u32::from(float));
        native.extend_from_slice(&chain);
        total += count;
        put32(&mut table, count as u32);
        put32(&mut table, *m);
    }
    let mut mesh = Vec::new();
    for x in [1, by_material.len() as u32, total as u32] {
        put32(&mut mesh, x);
    }
    mesh.extend_from_slice(&table);
    // The game's own files declare 436 bytes more per split than the struct holds.
    let declared = native.len() as u32 + 436 * by_material.len() as u32;
    let mut native_chunk = Vec::new();
    for x in [1, declared, 0x1803_FFFF] {
        put32(&mut native_chunk, x);
    }
    native_chunk.extend_from_slice(&native);

    let mut e = Vec::new();
    chunk(&mut e, 0x50E, &mesh);
    chunk(&mut e, 0x510, &native_chunk);
    if let Some(sk) = &g.skin {
        let mut s = Vec::new();
        put32(&mut s, 4);
        s.extend_from_slice(&sk.head);
        s.extend_from_slice(&sk.matrices);
        s.extend([0; 28]);
        let mut body = Vec::new();
        chunk(&mut body, 0x01, &s);
        chunk(&mut e, 0x116, &body);
    }
    if !float {
        let mut pipeline = Vec::new();
        chunk(&mut pipeline, 0x134, &[0; 4]);
        chunk(&mut e, 0x134, &pipeline);
    }
    if let Some(n) = find(&plugins, 0x253F2F9) {
        e.extend_from_slice(&d[n.0..n.2]);
    }
    for &(kind, start, _, stop) in &plugins {
        if !matches!(kind, 0x50E | 0x510 | 0x116 | 0x134 | 0x253F2F9) {
            let at = e.len();
            e.extend_from_slice(&d[start..stop]);
            e[at + 4..at + 8].copy_from_slice(&((stop - start - 12) as u32).to_le_bytes());
        }
    }

    let mut s = Vec::new();
    for x in [g.flags | 0x01 | NATIVE, g.ntri, g.nv as u32, 1] {
        put32(&mut s, x);
    }
    s.extend_from_slice(&g.sphere);
    put32(&mut s, 0);
    put32(&mut s, 0);
    let mut out = Vec::new();
    chunk(&mut out, 0x01, &s);
    let ids: Vec<Option<u32>> = material_facts(d, materials).iter().map(|&(fx, coef, alpha)| pipeline_id(&g, float, fx, coef, alpha)).collect();
    out.extend_from_slice(&with_pipeline_ids(d, materials, &ids));
    chunk(&mut out, 0x03, &e);
    Ok(out)
}

thread_local! {
    static NOTES: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// `pc_to_ps2` with what it dropped on the way (the warnings of the conversion).
pub fn pc_to_ps2_noted(d: &[u8]) -> Result<(Vec<u8>, Vec<String>)> {
    NOTES.with(|n| n.borrow_mut().clear());
    let r = pc_to_ps2(d);
    let notes = NOTES.with(|n| n.take());
    r.map(|bytes| (bytes, notes))
}

/// Rewrites every PC geometry of every clump as PS2 native geometry; chunks outside them are kept as they are.
pub fn pc_to_ps2(d: &[u8]) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    for (kind, start, body, end) in children(d, 0, d.len()) {
        if kind == 0 {
            break; // sector padding
        }
        if kind != rw::CLUMP {
            out.extend_from_slice(&d[start..end]);
            continue;
        }
        let mut clump = Vec::new();
        for (kind, start, body, end) in children(d, body, end) {
            if kind == 0x03 {
                // A vehicle's collision goes back to the headerless COL1 body the PS2 reads.
                chunk(&mut clump, 0x03, &super::colconv::unfix_extension(&d[body..end]));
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
                chunk(&mut list, 0x0F, &geometry(d, body, end)?);
            }
            chunk(&mut clump, 0x1A, &list);
        }
        chunk(&mut out, rw::CLUMP, &clump);
    }
    Ok(out)
}

fn each_geometry(d: &[u8], mut f: impl FnMut(usize, usize)) {
    for (kind, _, body, end) in children(d, 0, d.len()) {
        if kind != rw::CLUMP {
            continue;
        }
        for (kind, _, body, end) in children(d, body, end) {
            if kind != 0x1A {
                continue;
            }
            for (kind, _, body, end) in children(d, body, end) {
                if kind == 0x0F {
                    f(body, end);
                }
            }
        }
    }
}

/// Per geometry of a PC model: whether the writer would use the float pipeline (see `needs_float`).
pub fn chosen_pipelines(pc: &[u8]) -> Vec<bool> {
    let mut v = Vec::new();
    each_geometry(pc, |b, e| {
        if let Ok((g, _, _)) = read_geo(pc, b, e) {
            v.push(needs_float(&g));
        }
    });
    v
}

/// Per geometry of a PS2 native model: whether the file uses the float pipeline (split header word 1).
pub fn original_pipelines(ps2: &[u8]) -> Vec<bool> {
    let mut v = Vec::new();
    each_geometry(ps2, |b, e| {
        let kids = children(ps2, b, e);
        let native = find(&kids, 0x03)
            .and_then(|ext| find(&children(ps2, ext.1, ext.2), 0x510))
            .and_then(|n| u32_at(ps2, n.1 + 20).ok());
        if let Some(second) = native {
            v.push(second == 1);
        }
    });
    v
}

/// Per geometry of a PC model, the pipeline id the writer gives each material.
pub fn chosen_material_ids(pc: &[u8]) -> Vec<Vec<Option<u32>>> {
    let mut v = Vec::new();
    each_geometry(pc, |b, e| {
        if let Ok((g, _, materials)) = read_geo(pc, b, e) {
            let float = needs_float(&g);
            v.push(material_facts(pc, materials).iter().map(|&(fx, coef, alpha)| pipeline_id(&g, float, fx, coef, alpha)).collect());
        }
    });
    v
}

/// Per geometry of a PS2 native model, the pipeline id (plugin 0x1F) of each material.
pub fn original_material_ids(ps2: &[u8]) -> Vec<Vec<Option<u32>>> {
    let mut v = Vec::new();
    each_geometry(ps2, |b, e| {
        let kids = children(ps2, b, e);
        let Some(list) = find(&kids, 0x08) else { return };
        v.push(
            children(ps2, list.1, list.2)
                .iter()
                .filter(|m| m.0 == 0x07)
                .map(|m| {
                    let ext = find(&children(ps2, m.2, m.3), 0x03)?;
                    let p = find(&children(ps2, ext.1, ext.2), 0x1F)?;
                    u32_at(ps2, p.1 + 4).ok()
                })
                .collect(),
        );
    });
    v
}

/// Per geometry of a PC model: its largest extent along any axis (survey helper).
pub fn extents(pc: &[u8]) -> Vec<f32> {
    let mut v = Vec::new();
    each_geometry(pc, |b, e| {
        if let Ok((g, _, _)) = read_geo(pc, b, e) {
            let ext = (0..3)
                .map(|k| {
                    let (lo, hi) = g.pos.iter().fold((f32::MAX, f32::MIN), |(l, h), p| (l.min(p[k]), h.max(p[k])));
                    hi - lo
                })
                .fold(0.0f32, f32::max);
            v.push(ext);
        }
    });
    v
}
