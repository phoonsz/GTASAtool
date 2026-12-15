//! Reading mobile native (WDGL) geometry: vertex attributes, material texture names, the clump head.
use super::*;

#[derive(Clone, Copy)]
pub(super) struct Attr {
    pub(super) id: u32,
    pub(super) kind: u32,
    pub(super) norm: u32,
    pub(super) comps: u32,
    pub(super) stride: u32,
    pub(super) offset: u32,
}

// Reads attribute `a` of vertex `v` as floats, applying the normalisation DragonFF applies.
pub(super) fn read_attr(input: In, base: usize, a: &Attr, v: u32) -> CoreResult<Vec<f32>> {
    let at = base + a.offset as usize + v as usize * a.stride as usize;
    let norm = a.norm != 0;
    (0..a.comps as usize)
        .map(|c| {
            let scaled = |x: f32, by: f32| if norm { x / by } else { x };
            Ok(match a.kind {
                0 => input.f32(at + 4 * c)?,
                1 => scaled(f32::from(input.u8(at + c)? as i8), 127.0),
                2 => scaled(f32::from(input.u8(at + c)?), 255.0),
                3 => scaled(f32::from(input.u16(at + 2 * c)? as i16), 32767.0),
                4 => scaled(f32::from(input.u16(at + 2 * c)?), 65535.0),
                t => return Err(format!("unknown vertex attribute type {t}")),
            })
        })
        .collect()
}

#[derive(Default)]
pub(super) struct Geometry {
    pub(super) flags: u32,
    pub(super) num_tris: u32,
    pub(super) num_verts: u32,
    pub(super) mat_list: Range<usize>,  // whole 0x08 chunk including header
    pub(super) bin_mesh: usize,         // 0x50e chunk
    pub(super) plugins: Vec<Range<usize>>,
    pub(super) attrs: Vec<Attr>,
    pub(super) buffer_start: usize,
    pub(super) skin_matrices: usize, // first bone matrix of the native skin chunk, 0 = none
    pub(super) skin_bones: u32,
    pub(super) cut_short: bool, // the file ends inside the vertex buffer
}

// 0x08 material list -> 0x07 materials -> 0x06 texture -> 0x02 string (name), 0x02 string (mask)
pub(super) fn texture_names(input: In, start: usize, end: usize) -> CoreResult<Vec<String>> {
    let mut names = Vec::new();
    let mut p = start + 12;
    while p + 12 <= end {
        let (t, s) = (input.u32(p)?, input.size(p + 4)?);
        if t == 0x07 {
            let mut q = p + 12;
            let mend = p + 12 + s;
            while q + 12 <= mend && q + 12 <= input.d.len() {
                let (t2, s2) = (input.u32(q)?, input.size(q + 4)?);
                if t2 == 0x06 {
                    let mut r = q + 12;
                    let mut index = 0;
                    while r + 12 <= q + 12 + s2 {
                        let (t3, s3) = (input.u32(r)?, input.size(r + 4)?);
                        if t3 == 0x02 {
                            if index == 0 {
                                let raw = input.slice(r + 12, s3)?;
                                let len = raw.iter().position(|&b| b == 0).unwrap_or(raw.len());
                                if len > 0 {
                                    names.push(String::from_utf8_lossy(&raw[..len]).into_owned());
                                }
                            }
                            index += 1;
                        }
                        r += 12 + s3;
                    }
                }
                q += 12 + s2;
            }
        }
        p += 12 + s;
    }
    Ok(names)
}

pub(super) fn add_textures(res: &mut Result, names: Vec<String>) {
    for n in names {
        if !res.textures.contains(&n) {
            res.textures.push(n);
        }
    }
}

pub(super) struct Tri {
    pub(super) a: u32,
    pub(super) b: u32,
    pub(super) c: u32,
    pub(super) mat: u32,
}

// Copies the clump struct and the frame list, and returns the offset of the geometry list.
pub(super) fn copy_head(input: In, end: usize, head: &mut Vec<u8>) -> CoreResult<usize> {
    let mut p = 12;
    for (kind, message) in [(0x01, "clump has no struct"), (0x0E, "clump has no frame list after its struct")] {
        if input.u32(p)? != kind {
            return Err(message.into());
        }
        let e = p + 12 + input.size(p + 4)?;
        if e > end {
            return Err(format!("chunk at byte {p} runs past the end of the file"));
        }
        head.extend_from_slice(input.slice(p, e - p)?);
        p = e;
    }
    if input.u32(p)? != 0x1A {
        return Err("clump has no geometry list after its frame list".into());
    }
    Ok(p)
}

// The length of a breakable plugin (0x253F2FD) body by its own counts: magic, 52-byte header, then the vertex,
// triangle and material arrays. None when the object is not breakable (magic 0).
pub(super) fn breakable_size(input: In, body: usize) -> Option<usize> {
    if input.u32(body).ok()? == 0 {
        return None;
    }
    let count = |at: usize| input.u16(body + at).ok().map(usize::from);
    Some(56 + 24 * count(8)? + 8 * count(24)? + 76 * count(36)?)
}

pub(super) fn read_native_geometry(input: In, end: usize, p: usize, g: u32, res: &mut Result) -> CoreResult<(Geometry, usize)> {
    let mut geo = Geometry::default();
    if input.u32(p)? != 0x0F {
        return Err(format!("expected geometry {g} at byte {p}"));
    }
    if input.u32(p + 12)? != 0x01 {
        return Err("geometry has no struct".into());
    }
    geo.flags = input.u32(p + 24)?;
    geo.num_tris = input.u32(p + 28)?;
    geo.num_verts = input.u32(p + 32)?;
    if geo.flags & 0x01000000 == 0 {
        return Err(format!("geometry {g} is not native (already PC style)"));
    }
    let mut q = p + 24 + input.size(p + 16)?;
    if input.u32(q)? != 0x08 {
        return Err("geometry has no material list".into());
    }
    let mat_start = q;
    q += 12 + input.size(q + 4)?;
    geo.mat_list = mat_start..q;
    if input.u32(q)? != 0x03 {
        return Err("geometry has no extension".into());
    }
    q += 12; // children; the declared size of the extension is not trusted
    let (mut have_native, mut have_mesh) = (false, false);
    while input.rw_header(q)? && q + 12 <= end {
        let (t, s) = (input.u32(q)?, input.size(q + 4)?);
        if matches!(t, 0x0F | 0x14 | 0x03 | 0x01) {
            break;
        }
        if t == 0x50E {
            geo.bin_mesh = q;
            have_mesh = true;
            q += 12 + s;
        } else if t == 0x510 {
            let body = q + 12;
            let n = input.size(body)?;
            if !(1..=8).contains(&n) {
                return Err("native data has an implausible attribute count".into());
            }
            for i in 0..n {
                let a = body + 4 + 24 * i;
                geo.attrs.push(Attr {
                    id: input.u32(a)?,
                    kind: input.u32(a + 4)?,
                    norm: input.u32(a + 8)?,
                    comps: input.u32(a + 12)?,
                    stride: input.u32(a + 16)?,
                    offset: input.u32(a + 20)?,
                });
            }
            geo.buffer_start = body + 4 + 24 * n;
            let real = geo.buffer_start + geo.num_verts as usize * geo.attrs[0].stride as usize;
            have_native = true;
            if real > end {
                // cn2_ringking.dff: chunk sizes written without the extra colour attribute, so the file was cut
                // short. Keep the vertices stored whole and drop the triangles that need the rest.
                let stride = (geo.attrs[0].stride as usize).max(1);
                let have = end.saturating_sub(geo.buffer_start) / stride;
                if have == 0 {
                    return Err("vertex buffer runs past the end of the file".into());
                }
                res.warnings.push(format!(
                    "geometry {}: the file ends inside the vertex buffer; only {have} of {} vertices are stored, triangles that use the others were dropped",
                    g + 1,
                    geo.num_verts
                ));
                geo.num_verts = have as u32;
                geo.cut_short = true;
                q = end;
                break;
            }
            q = real;
        } else {
            if t == 0x116 {
                // Native skin: [sub header 12][platform u32][bone count u32][bone count x 16 floats].
                let body = q + 12;
                if body + 20 > end {
                    return Err("native skin chunk is cut short".into());
                }
                geo.skin_bones = input.u32(body + 16)?;
                if geo.skin_bones == 0 || geo.skin_bones > 255 {
                    return Err("native skin chunk has an implausible bone count".into());
                }
                geo.skin_matrices = body + 20;
                if geo.skin_matrices + 64 * geo.skin_bones as usize > end {
                    return Err("native skin chunk is shorter than its bone matrices".into());
                }
                q = (q + 12 + s).min(end);
                continue;
            }
            let mut s = s;
            // Mobile files can declare only the header of a breakable plugin (DECISIONS 51).
            if t == 0x253F2FD && !input.rw_header(q + 12 + s)? {
                if let Some(real) = breakable_size(input, q + 12).filter(|&real| real > s && q + 12 + real <= end) {
                    s = real;
                }
            }
            if q + 12 + s > end {
                // gta_int.img: the night colour chunk after the vertex buffer declares more than the file holds.
                res.warnings.push(format!("geometry {}: plugin chunk 0x{t:X} is cut short in the file and was dropped", g + 1));
                q = end;
                break;
            }
            geo.plugins.push(q..q + 12 + s);
            q += 12 + s;
        }
    }
    if !have_native {
        return Err(format!("geometry {g} has no native data chunk (0x510)"));
    }
    if !have_mesh {
        return Err(format!("geometry {g} has no bin mesh chunk (0x50e)"));
    }
    let indices = geo.attrs.iter().any(|a| a.id == 5);
    let weights = geo.attrs.iter().any(|a| a.id == 4 && !(a.kind == 0 && a.comps == 2 && !indices && geo.skin_bones == 0));
    // A float pair in the weight attribute without indices or skin is the second UV set (DECISIONS 95).
    if weights != indices || (weights && geo.skin_bones == 0) {
        return Err(format!("skinned geometry {} is incomplete (bone weights, bone indices and the skin chunk must all be present)", g + 1));
    }
    Ok((geo, q))
}
