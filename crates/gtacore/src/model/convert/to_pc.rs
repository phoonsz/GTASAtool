//! Mobile native -> PC geometry.
use super::*;

// 16 floats per bone; the padding column is cleared, as DragonFF treats it.
pub(super) fn put_bone_matrices(out: &mut Vec<u8>, input: In, at: usize, bones: u32) -> CoreResult<()> {
    for b in 0..bones as usize {
        for k in 0..16 {
            let mut f = input.f32(at + 64 * b + 4 * k)?;
            if matches!(k, 3 | 7 | 11) {
                f = 0.0;
            }
            if k == 15 {
                f = 1.0;
            }
            putf(out, f);
        }
    }
    Ok(())
}

// PC skin chunk: bone count, used bone count, max weights, pad; used bones; 4 index bytes and 4 weight floats per
// vertex; one matrix per bone; 12 zero bytes (no skin split data).
pub(super) fn pc_skin(input: In, geo: &Geometry, weights: &Attr, bones: &Attr) -> CoreResult<Vec<u8>> {
    let mut indices = Vec::new();
    let mut all_weights = Vec::new();
    let mut used = vec![false; geo.skin_bones as usize];
    let mut max_weights = 0;
    for v in 0..geo.num_verts {
        let mut w = read_attr(input, geo.buffer_start, weights, v)?;
        let mut b = read_attr(input, geo.buffer_start, bones, v)?;
        w.resize(4, 0.0);
        b.resize(4, 0.0);
        let mut non_zero = 0;
        for k in 0..4 {
            let bone = b[k].round() as u32;
            if w[k] > 0.0 {
                if bone >= geo.skin_bones {
                    return Err(format!("vertex {v} uses bone {bone} but the skin has {}", geo.skin_bones));
                }
                used[bone as usize] = true;
                non_zero += 1;
            }
            indices.push(bone.min(255) as u8);
            all_weights.push(w[k]);
        }
        max_weights = max_weights.max(non_zero);
    }
    let mut sk = vec![geo.skin_bones as u8, used.iter().filter(|&&u| u).count() as u8, max_weights as u8, 0];
    sk.extend((0..used.len()).filter(|&b| used[b]).map(|b| b as u8));
    sk.extend(indices);
    for f in all_weights {
        putf(&mut sk, f);
    }
    put_bone_matrices(&mut sk, input, geo.skin_matrices, geo.skin_bones)?;
    sk.extend([0; 12]);
    Ok(sk)
}

pub(super) fn pc_geometry(input: In, geo: &Geometry, number: usize, list: &mut Vec<u8>, res: &mut Result) -> CoreResult<()> {
    let nv = geo.num_verts;
    let (mut pos, mut uv, mut nrm, mut col, mut wgt, mut bix) = (None, None, None, None, None, None);
    let mut uv2 = None;
    for a in &geo.attrs {
        match a.id {
            0 => pos = Some(a),
            1 => uv = Some(a),
            2 => nrm = Some(a),
            3 => col = Some(a),
            4 if a.kind == 0 && a.comps == 2 && !geo.attrs.iter().any(|b| b.id == 5) && geo.skin_bones == 0 => uv2 = Some(a), // DECISIONS 95
            4 => wgt = Some(a),
            5 => bix = Some(a),
            6 => {} // extra colour: the night colour plugin chunk is copied when it exists
            id => res.warnings.push(format!("geometry {number}: attribute id {id} was dropped")),
        }
    }
    let pos = pos.filter(|p| p.kind == 0 && p.comps == 3).ok_or("geometry has no float x3 position attribute")?;
    let tris = bin_mesh_triangles(input, geo.bin_mesh, geo.num_verts, geo.cut_short, false)?;
    if tris.len() != geo.num_tris as usize && !geo.cut_short {
        res.warnings.push(format!("geometry {number}: {} triangles were rebuilt but the header says {}", tris.len(), geo.num_tris));
    }

    let mut xyz = Vec::new();
    for v in 0..nv {
        xyz.extend(read_attr(input, geo.buffer_start, pos, v)?);
    }
    let mut lo = [1e30f32; 3];
    let mut hi = [-1e30f32; 3];
    for p in xyz.chunks_exact(3) {
        for c in 0..3 {
            lo[c] = lo[c].min(p[c]);
            hi[c] = hi[c].max(p[c]);
        }
    }
    let centre = [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0, (lo[2] + hi[2]) / 2.0];
    let mut radius = 0.0f32;
    for p in xyz.chunks_exact(3) {
        let (dx, dy, dz) = (p[0] - centre[0], p[1] - centre[1], p[2] - centre[2]);
        radius = radius.max((dx * dx + dy * dy + dz * dz).sqrt());
    }

    let mut flags = 0x02 | (geo.flags & 0x60);
    let uv2 = uv2.filter(|_| uv.is_some());
    if uv2.is_some() {
        flags |= 0x80 | (2 << 16);
    } else if uv.is_some() {
        flags |= 0x04 | (1 << 16);
    }
    if col.is_some() {
        flags |= 0x08;
    }
    if nrm.is_some() {
        flags |= 0x10;
    }

    let mut st = Vec::new();
    for x in [flags, tris.len() as u32, nv, 1] {
        put32(&mut st, x);
    }
    if let Some(col) = col {
        for v in 0..nv {
            let c = read_attr(input, geo.buffer_start, col, v)?;
            for k in 0..4 {
                let f = c.get(k).copied().unwrap_or(1.0);
                let s = if col.kind == 2 && col.norm != 0 { f * 255.0 } else { f };
                st.push(s.clamp(0.0, 255.0).round() as u8);
            }
        }
    }
    if let Some(uv) = uv {
        let div = if uv.kind == 0 { 1.0 } else { 512.0 }; // short coordinates are fixed point, 1/512
        for v in 0..nv {
            let t = read_attr(input, geo.buffer_start, uv, v)?;
            putf(&mut st, t.first().copied().unwrap_or(0.0) / div);
            putf(&mut st, t.get(1).copied().unwrap_or(0.0) / div);
        }
    }
    if let Some(uv2) = uv2 {
        for v in 0..nv {
            let t = read_attr(input, geo.buffer_start, uv2, v)?;
            putf(&mut st, t.first().copied().unwrap_or(0.0));
            putf(&mut st, t.get(1).copied().unwrap_or(0.0));
        }
    }
    for t in &tris {
        for x in [t.b, t.a, t.mat, t.c] {
            put16(&mut st, x as u16);
        }
    }
    for f in [centre[0], centre[1], centre[2], radius] {
        putf(&mut st, f);
    }
    put32(&mut st, 1);
    put32(&mut st, u32::from(nrm.is_some()));
    for &f in &xyz {
        putf(&mut st, f);
    }
    if let Some(nrm) = nrm {
        for v in 0..nv {
            let mut n = read_attr(input, geo.buffer_start, nrm, v)?;
            n.resize(3, 0.0);
            for f in n {
                putf(&mut st, f);
            }
        }
    }

    let mut ext = Vec::new();
    chunk(&mut ext, 0x50E, &bin_mesh(&tris, &mesh_order(&tris), true));
    if let (Some(w), Some(b)) = (wgt, bix) {
        chunk(&mut ext, 0x116, &pc_skin(input, geo, w, b)?);
    }
    for plugin in &geo.plugins {
        let at = ext.len();
        ext.extend_from_slice(input.range(plugin)?);
        // The copy gets the real size, also when the source declared less.
        ext[at + 4..at + 8].copy_from_slice(&((plugin.len() - 12) as u32).to_le_bytes());
    }
    let mut body = Vec::new();
    chunk(&mut body, 0x01, &st);
    body.extend_from_slice(input.range(&geo.mat_list)?);
    chunk(&mut body, 0x03, &ext);
    chunk(list, 0x0F, &body);

    add_textures(res, texture_names(input, geo.mat_list.start, geo.mat_list.end)?);
    res.vertices += nv as usize;
    res.triangles += tris.len();
    Ok(())
}

pub(super) fn to_pc(src: &[u8], res: &mut Result) -> CoreResult<()> {
    let input = In { d: src };
    // Past the last non-zero byte up to the declared clump size: the data may end in zero bytes (a collision plugin's
    // last words, DECISIONS 120). A declared size that is too small (night colours, DECISIONS 31) loses to the data.
    let used = src.iter().rposition(|&b| b != 0).map_or(0, |i| i + 1);
    let end = if src.len() >= 12 && input.u32(0)? == rw::CLUMP && 12 + input.size(4)? <= src.len() { used.max(12 + input.size(4)?) } else { used };
    if end < 12 || input.u32(0)? != rw::CLUMP {
        return Err("not a DFF (no clump at byte 0)".into());
    }
    let mut head = Vec::new();
    let list_start = copy_head(input, end, &mut head)?;
    if input.u32(list_start + 12)? != 0x01 {
        return Err("geometry list has no struct".into());
    }
    let count = input.u32(list_start + 24)?;
    let mut p = list_start + 24 + input.size(list_start + 16)?;
    let mut geometries = Vec::new();
    for g in 0..count {
        let (geo, next) = read_native_geometry(input, end, p, g, res)?;
        geometries.push(geo);
        p = next;
    }
    let rest = p; // atomics + clump extension

    let mut list = Vec::new();
    chunk(&mut list, 0x01, &count.to_le_bytes());
    for (i, geo) in geometries.iter().enumerate() {
        pc_geometry(input, geo, i + 1, &mut list, res)?;
    }
    let mut body = head;
    chunk(&mut body, 0x1A, &list);
    body.extend_from_slice(src.get(rest..end).unwrap_or_default());
    if rest >= end {
        // gta_int.img: the clump ends inside the geometry. Without an atomic nothing would be drawn.
        for gi in 0..geometries.len() as u32 {
            let mut st = Vec::new();
            for x in [0, gi, 5, 0] {
                put32(&mut st, x);
            }
            let mut atomic = Vec::new();
            chunk(&mut atomic, 0x01, &st);
            chunk(&mut atomic, 0x03, &[]);
            chunk(&mut body, 0x14, &atomic);
        }
        chunk(&mut body, 0x03, &[]);
        res.warnings.push(format!("the file ends before its atomics; {} atomic(s) were created on frame 0", geometries.len()));
    }
    chunk(&mut res.data, rw::CLUMP, &body);
    res.geometries = geometries.len();
    Ok(())
}
