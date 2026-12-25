//! PC -> mobile native geometry.
use super::*;

thread_local! {
    /// Set by `prepare_for_target` (PrepareOptions::uv2_in_weights) for the conversion running on this thread.
    pub(super) static UV2_IN_WEIGHTS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

// One PC geometry (at `gp`) rewritten as mobile native data; returns the offset of the next one.
pub(super) fn mobile_geometry(input: In, gp: usize, list_end: usize, g: u32, list: &mut Vec<u8>, res: &mut Result) -> CoreResult<usize> {
    let number = g + 1;
    if input.u32(gp)? != 0x0F {
        return Err(format!("expected geometry {g} at byte {gp}"));
    }
    let g_end = gp + 12 + input.size(gp + 4)?;
    if g_end > list_end {
        return Err(format!("geometry {g} runs past its list"));
    }
    if input.u32(gp + 12)? != 0x01 {
        return Err("geometry has no struct".into());
    }
    let sb = gp + 24; // struct body
    let (flags, num_tris, nv, morphs) = (input.u32(sb)?, input.u32(sb + 4)?, input.u32(sb + 8)?, input.u32(sb + 12)?);
    if flags & 0x01000000 != 0 {
        return Err(format!("geometry {g} is already native (mobile) data"));
    }
    if morphs == 0 {
        return Err("the geometry has no morph target (no vertices)".into());
    }
    // The game draws morph target 0 only (RpGeometryGetMorphTarget(geometry, 0) everywhere; the instancers read the
    // count and ignore it), so the others are dropped and said (DECISIONS 120).
    if morphs > 1 {
        res.warnings.push(format!("geometry {number}: {} morph target(s) after the first dropped (the game draws target 0 only)", morphs - 1));
    }
    if nv > 65535 {
        return Err("more than 65535 vertices cannot be indexed with 16 bits".into());
    }
    let n = nv as usize;
    let mut q = sb + 16;
    let prelit = flags & 0x08 != 0;
    let mut sets = (flags >> 16) & 0xFF;
    if sets == 0 {
        sets = if flags & 0x80 != 0 { 2 } else { u32::from(flags & 0x04 != 0) };
    }
    let mut colours: &[u8] = &[];
    if prelit {
        colours = input.slice(q, 4 * n)?;
        q += 4 * n;
    }
    let uv_base = q;
    q += 8 * n * sets as usize;
    let mut tris = Vec::new();
    let mut order = Vec::new(); // of the materials, as the source draws them
    for _ in 0..num_tris {
        let get = |o| input.u16(o).map(u32::from);
        let t = Tri { b: get(q)?, a: get(q + 2)?, mat: get(q + 4)?, c: get(q + 6)? };
        if t.a >= nv || t.b >= nv || t.c >= nv {
            return Err("a triangle refers to a vertex that does not exist".into());
        }
        tris.push(t);
        q += 8;
    }
    // morph target
    let sphere = [input.f32(q)?, input.f32(q + 4)?, input.f32(q + 8)?, input.f32(q + 12)?];
    let (has_verts, has_normals) = (input.u32(q + 16)? != 0, input.u32(q + 20)? != 0);
    q += 24;
    if !has_verts {
        return Err("the geometry has no vertices".into());
    }
    let v_base = q;
    q += 12 * n;
    let n_base = q;
    if has_normals {
        q += 12 * n;
    }
    if q > g_end {
        return Err("geometry data runs past the geometry chunk".into());
    }

    // The rest of the geometry: material list, then the extension.
    let mut c = gp + 24 + input.size(gp + 16)?;
    if input.u32(c)? != 0x08 {
        return Err("geometry has no material list".into());
    }
    let mat_start = c;
    c += 12 + input.size(c + 4)?;
    let mat_end = c;
    if input.u32(c)? != 0x03 {
        return Err("geometry has no extension".into());
    }
    let ext_end = c + 12 + input.size(c + 4)?;
    c += 12;
    let mut plugins = Vec::new();
    let mut skin: Option<Range<usize>> = None;
    while c + 12 <= ext_end {
        let (t, s) = (input.u32(c)?, input.size(c + 4)?);
        if c + 12 + s > ext_end {
            return Err("an extension chunk runs past its parent".into());
        }
        if t == 0x116 {
            skin = Some(c + 12..c + 12 + s);
        } else if t == 0x50E {
            // The game draws from the bin mesh. Some exporters give every triangle of the struct material 0 and keep
            // the real split only here (DECISIONS 60).
            let wide = s >= 12 && {
                let (meshes, total) = (input.u32(c + 16)?, input.u32(c + 20)?);
                s as u64 == 12 + 8 * u64::from(meshes) + 4 * u64::from(total)
            };
            if wide {
                let drawn = bin_mesh_triangles(input, c, nv, false, true)?;
                order = mesh_order(&drawn);
                let materials = |t: &[Tri]| t.iter().map(|t| t.mat).collect::<std::collections::BTreeSet<_>>();
                if !drawn.is_empty() && materials(&drawn) != materials(&tris) {
                    tris = drawn;
                }
            }
        } else {
            plugins.push(c..c + 12 + s);
        }
        c += 12 + s;
    }

    // The mobile vertex format has one texture coordinate attribute. On request the second set of an unskinned
    // geometry goes into the bone weight attribute (id 4, float pair): the PS3 car shaders of the sa_patches env2 work
    // read it there (DECISIONS 95); stock shaders ignore it.
    let uv2 = sets == 2 && skin.is_none() && UV2_IN_WEIGHTS.with(|c| c.get());
    if sets > 1 && !uv2 {
        res.warnings.push(format!("geometry {number}: only the first of {sets} UV sets is kept"));
    }
    let uv = sets >= 1;

    // The mobile short pair is fixed point (1/512), so it holds -64..64. Larger UVs are stored as floats.
    let mut float_uv = false;
    if uv {
        'scan: for v in 0..n {
            for k in 0..2 {
                let r = (input.f32(uv_base + 8 * v + 4 * k)? * 512.0).round();
                if !(-32768.0..=32767.0).contains(&r) {
                    float_uv = true;
                    break 'scan;
                }
            }
        }
        if float_uv {
            res.warnings.push(format!("geometry {number}: UVs outside +-64 stored as float"));
        }
    }

    // attribute table: id, type, normalized, components, offset
    let mut attrs: Vec<[u32; 5]> = Vec::new();
    let mut off = 0u32;
    let mut add = |id, kind, norm, comps, size| {
        let at = off;
        attrs.push([id, kind, norm, comps, at]);
        off += size;
        at as usize
    };
    add(0, 0, 0, 3, 12);
    if uv {
        add(1, if float_uv { 0 } else { 3 }, 0, 2, if float_uv { 8 } else { 4 });
    }
    let nrm_off = if has_normals { add(2, 1, 1, 3, 4) } else { 0 };
    let col_off = if prelit { add(3, 2, 1, 4, 4) } else { 0 };
    // The night colours go into the vertex buffer too (attribute 6), as in the game's own models; the plugin stays.
    // Plugin body: [u32, zero = none][RGBA per vertex].
    let night = plugins.iter().find(|p| {
        prelit && p.len() >= 16 + 4 * n && input.u32(p.start).is_ok_and(|t| t == 0x253F2F9) && input.u32(p.start + 12).is_ok_and(|f| f != 0)
    });
    let night = match night {
        Some(p) => Some(input.slice(p.start + 16, 4 * n)?),
        None => None,
    };
    let night_off = if night.is_some() { add(6, 2, 1, 4, 4) } else { 0 };
    // Mobile keeps skin weights (normalised bytes) and indices in the vertex buffer.
    let (mut bones, mut wgt_off, mut idx_off) = (0u32, 0, 0);
    let (mut skin_idx, mut skin_wgt, mut skin_mat) = (0, 0, 0);
    if let Some(skin) = &skin {
        bones = u32::from(input.u8(skin.start)?);
        let used = input.u8(skin.start + 1)? as usize;
        skin_idx = skin.start + 4 + used;
        skin_wgt = skin_idx + 4 * n;
        skin_mat = skin_wgt + 16 * n;
        if bones == 0 || skin_mat + 64 * bones as usize > skin.end {
            return Err(format!("geometry {number}: the skin chunk is shorter than its vertices and bone matrices"));
        }
        wgt_off = add(4, 2, 1, 4, 4);
        idx_off = add(5, 2, 0, 4, 4);
    }
    let uv2_off = if uv2 { add(4, 0, 0, 2, 8) } else { 0 };
    let stride = off as usize;

    let mut native = Vec::new();
    put32(&mut native, attrs.len() as u32);
    for [id, kind, norm, comps, offset] in &attrs {
        for x in [*id, *kind, *norm, *comps, stride as u32, *offset] {
            put32(&mut native, x);
        }
    }
    let buffer = native.len();
    native.resize(buffer + stride * n, 0);
    for v in 0..n {
        let at = buffer + v * stride;
        native[at..at + 12].copy_from_slice(input.slice(v_base + 12 * v, 12)?);
        if uv && float_uv {
            native[at + 12..at + 20].copy_from_slice(input.slice(uv_base + 8 * v, 8)?);
        } else if uv {
            for k in 0..2 {
                let r = (input.f32(uv_base + 8 * v + 4 * k)? * 512.0).round();
                native[at + 12 + 2 * k..at + 14 + 2 * k].copy_from_slice(&(r as i16).to_le_bytes());
            }
        }
        if has_normals {
            for k in 0..3 {
                let f = input.f32(n_base + 12 * v + 4 * k)?.clamp(-1.0, 1.0);
                native[at + nrm_off + k] = (f * 127.0).round() as i8 as u8;
            }
        }
        if prelit {
            native[at + col_off..at + col_off + 4].copy_from_slice(&colours[4 * v..4 * v + 4]);
        }
        if let Some(night) = night {
            native[at + night_off..at + night_off + 4].copy_from_slice(&night[4 * v..4 * v + 4]);
        }
        if uv2 {
            native[at + uv2_off..at + uv2_off + 8].copy_from_slice(input.slice(uv_base + 8 * n + 8 * v, 8)?);
        }
        if skin.is_some() {
            let mut q8 = [0i32; 4];
            let (mut total, mut top) = (0, 0);
            for k in 0..4 {
                let f = input.f32(skin_wgt + 16 * v + 4 * k)?.clamp(0.0, 1.0);
                q8[k] = (f * 255.0).round() as i32;
                total += q8[k];
                if q8[k] > q8[top] {
                    top = k;
                }
                let bone = input.u8(skin_idx + 4 * v + k)?;
                if f > 0.0 && u32::from(bone) >= bones {
                    return Err(format!("vertex {v} uses bone {bone} but the skin has {bones}"));
                }
                native[at + idx_off + k] = bone;
            }
            if total > 0 {
                q8[top] += 255 - total; // the four bytes must add up to exactly 1.0
            }
            for k in 0..4 {
                native[at + wgt_off + k] = q8[k].clamp(0, 255) as u8;
            }
        }
    }

    let new_flags = 0x01000000
        | 0x02
        | (flags & 0x60)
        | if uv { 0x04 | (1 << 16) } else { 0 }
        | if prelit { 0x08 } else { 0 }
        | if has_normals { 0x10 } else { 0 };
    let mut st = Vec::new();
    for x in [new_flags, tris.len() as u32, nv, 1] {
        put32(&mut st, x);
    }
    for f in sphere {
        putf(&mut st, f);
    }
    put32(&mut st, 0);
    put32(&mut st, 0);

    let mut ext = Vec::new();
    chunk(&mut ext, 0x50E, &bin_mesh(&tris, &order, false));
    chunk(&mut ext, 0x510, &native);
    if skin.is_some() {
        // struct-like sub chunk: platform (2 = OpenGL), bone count, matrices
        let mut sub = Vec::new();
        put32(&mut sub, 2);
        put32(&mut sub, bones);
        put_bone_matrices(&mut sub, input, skin_mat, bones)?;
        let mut sk = Vec::new();
        chunk(&mut sk, 0x01, &sub);
        chunk(&mut ext, 0x116, &sk);
    }
    for plugin in &plugins {
        ext.extend_from_slice(input.range(plugin)?);
    }
    let mut body = Vec::new();
    chunk(&mut body, 0x01, &st);
    body.extend_from_slice(input.slice(mat_start, mat_end - mat_start)?);
    chunk(&mut body, 0x03, &ext);
    chunk(list, 0x0F, &body);

    add_textures(res, texture_names(input, mat_start, mat_end)?);
    res.vertices += n;
    res.triangles += tris.len();
    Ok(g_end)
}

pub(super) fn to_mobile(src: &[u8], res: &mut Result) -> CoreResult<()> {
    let input = In { d: src };
    let mut end = src.len();
    if end >= 12 && input.u32(0)? == rw::CLUMP && 12 + input.size(4)? <= end {
        end = 12 + input.size(4)?; // trust an exact clump size
    } else {
        end = src.iter().rposition(|&b| b != 0).map_or(0, |i| i + 1);
    }
    if end < 12 || input.u32(0)? != rw::CLUMP {
        return Err("not a DFF (no clump at byte 0)".into());
    }
    if input.u32(8)? != LIB {
        return Err("only GTA SA PC files (library 0x1803FFFF) are supported".into());
    }
    if 12 + input.size(4)? > end {
        return Err("the clump claims more bytes than the file holds".into());
    }
    let mut head = Vec::new();
    let list_start = copy_head(input, end, &mut head)?;
    let list_end = list_start + 12 + input.size(list_start + 4)?;
    if list_end > end {
        return Err("geometry list runs past the end of the file".into());
    }
    let count = input.u32(list_start + 24)?;
    let mut list = Vec::new();
    chunk(&mut list, 0x01, &count.to_le_bytes());
    let mut gp = list_start + 24 + input.size(list_start + 16)?;
    for g in 0..count {
        gp = mobile_geometry(input, gp, list_end, g, &mut list, res)?;
    }
    let mut body = head;
    chunk(&mut body, 0x1A, &list);
    body.extend_from_slice(input.slice(list_end, end - list_end)?);
    chunk(&mut res.data, rw::CLUMP, &body);
    res.geometries = count as usize;
    Ok(())
}
