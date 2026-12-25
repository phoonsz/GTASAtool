//! Bin mesh (0x50E) triangles: reading and writing.
use super::*;

// `bm` is the 0x50e chunk header. PC stores u32 indices (`wide`), mobile u16.
pub(super) fn bin_mesh_triangles(input: In, bm: usize, nv: u32, cut_short: bool, wide: bool) -> CoreResult<Vec<Tri>> {
    let step = if wide { 4 } else { 2 };
    let (flags, meshes) = (input.u32(bm + 12)?, input.u32(bm + 16)?);
    let end = bm + 12 + input.size(bm + 4)?;
    let mut tris = Vec::new();
    let mut mp = bm + 24;
    for _ in 0..meshes {
        if mp + 8 > end {
            return Err("bin mesh is shorter than its mesh table".into());
        }
        let (count, mat) = (input.size(mp)?, input.u32(mp + 4)?);
        mp += 8;
        if mp as u64 + step as u64 * count as u64 > end as u64 {
            return Err("bin mesh indices run past the chunk".into());
        }
        let mut idx = Vec::new();
        for i in 0..count {
            let v = if wide { input.u32(mp + 4 * i)? } else { u32::from(input.u16(mp + 2 * i)?) };
            if v >= nv && !cut_short {
                return Err(format!("bin mesh index {v} is outside the {nv} vertices"));
            }
            idx.push(v);
        }
        mp += step * count;
        if flags == 1 {
            for i in 2..count {
                let (x, y, z) = (idx[i - 2], idx[i - 1], idx[i]);
                if x == y || y == z || x == z {
                    continue;
                }
                tris.push(if i % 2 == 0 { Tri { a: x, b: y, c: z, mat } } else { Tri { a: y, b: x, c: z, mat } });
            }
        } else {
            for t in idx.chunks_exact(3) {
                tris.push(Tri { a: t[0], b: t[1], c: t[2], mat });
            }
        }
    }
    if cut_short {
        tris.retain(|t| t.a < nv && t.b < nv && t.c < nv);
    }
    Ok(tris)
}

// The materials in the order these triangles first use them: for a source's own bin mesh, the order it is drawn in.
pub(super) fn mesh_order(tris: &[Tri]) -> Vec<u32> {
    let mut order = Vec::new();
    for t in tris {
        if !order.contains(&t.mat) {
            order.push(t.mat);
        }
    }
    order
}

// One mesh per material, in the order given; materials that are not in it follow by number (DECISIONS 143).
pub(super) fn by_material(tris: &[Tri], order: &[u32]) -> Vec<(u32, Vec<u32>)> {
    let mut map: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    for t in tris {
        map.entry(t.mat).or_default().extend([t.a, t.b, t.c]);
    }
    let mut meshes: Vec<_> = order.iter().filter_map(|m| map.remove(m).map(|v| (*m, v))).collect();
    meshes.extend(map);
    meshes
}

// A triangle-list bin mesh; PC uses u32 indices, mobile u16.
pub(super) fn bin_mesh(tris: &[Tri], order: &[u32], wide: bool) -> Vec<u8> {
    let meshes = by_material(tris, order);
    let mut out = Vec::new();
    put32(&mut out, 0);
    put32(&mut out, meshes.len() as u32);
    put32(&mut out, meshes.iter().map(|(_, v)| v.len() as u32).sum());
    for (mat, indices) in &meshes {
        put32(&mut out, indices.len() as u32);
        put32(&mut out, *mat);
        for &i in indices {
            if wide {
                put32(&mut out, i);
            } else {
                put16(&mut out, i as u16);
            }
        }
    }
    out
}
