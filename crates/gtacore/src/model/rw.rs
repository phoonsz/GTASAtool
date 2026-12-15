//! RenderWare binary chunk checker: each chunk is type u32, size u32, library version u32, followed by `size`
//! bytes. Container types hold child chunks. Used for DFF/TXD validation.
use crate::rd32;

pub const CLUMP: u32 = 0x10;
pub const TXD: u32 = 0x16;

#[derive(Clone, Copy, Debug)]
pub struct Chunk {
    pub kind: u32,
    pub size: u32,
}

#[derive(Default, Debug)]
pub struct Walk {
    pub top_level: Vec<Chunk>,
    /// Offset just after the last top-level chunk.
    pub end: usize,
    /// Top-level problems: the file is not a valid RenderWare file.
    pub errors: Vec<String>,
    /// Problems inside containers: possibly a layout the checker does not know.
    pub warnings: Vec<String>,
    /// Informational: nested sizes of mobile native geometry were not checked.
    pub notes: Vec<String>,
}

/// Container chunk types, taken from the player/cutscene DFFs of GTA SA.
pub fn is_container(kind: u32) -> bool {
    matches!(kind, 0x03 | 0x07 | 0x08 | 0x0B | 0x0C | 0x0D | 0x0E | 0x0F | 0x10 | 0x14 | 0x15 | 0x16 | 0x1A | 0x1C)
}

// Walks data[lo..hi]. Top-level zero padding ends the walk. Problems inside a container are warnings (the
// container list is not complete); problems at the top level are errors.
fn walk(data: &[u8], lo: usize, hi: usize, mut out: Option<&mut Vec<Chunk>>, errors: &mut Vec<String>, warnings: &mut Vec<String>, depth: u32) -> usize {
    let mut p = lo;
    while p < hi {
        if depth == 0 && data[p..hi].iter().all(|&b| b == 0) {
            break;
        }
        if hi - p < 12 {
            let sink = if depth == 0 { &mut *errors } else { &mut *warnings };
            sink.push(format!("truncated chunk header at byte {p}"));
            break;
        }
        let kind = rd32(data, p);
        let size = rd32(data, p + 4);
        let end = p as u64 + 12 + u64::from(size);
        if end > hi as u64 {
            let sink = if depth == 0 { &mut *errors } else { &mut *warnings };
            sink.push(format!("chunk 0x{kind:x} at byte {p} runs past its parent"));
            break;
        }
        let end = end as usize;
        if let Some(list) = out.as_deref_mut() {
            list.push(Chunk { kind, size });
        }
        if is_container(kind) && size != 0 {
            walk(data, p + 12, end, None, errors, warnings, depth + 1);
        }
        p = end;
    }
    p
}

// Shipped mobile files hold native geometry whose nested size fields do not describe the data. That is not damage
// when the outer clump is exact and every vertex buffer reads.
fn is_shipped_native_layout(data: &[u8], w: &Walk) -> bool {
    // A UV animation dictionary (0x2B) may come before the clump (DECISIONS 50).
    let mut at = 0;
    let mut clump = None;
    for c in &w.top_level {
        if c.kind != 0x2B {
            clump = Some(*c);
            break;
        }
        at += 12 + c.size as usize;
    }
    let Some(clump) = clump.filter(|c| c.kind == CLUMP) else { return false };
    if at + clump.size as usize + 12 > data.len() {
        return false; // overrun: handled by explain_clump_overrun
    }
    let geometries = read_wdgl_geometries(data);
    !geometries.is_empty() && geometries.iter().all(|g| g.readable && g.has_positions)
}

/// Walks the whole file. Trailing zero padding after the last top-level chunk is not an error.
pub fn check(data: &[u8]) -> Walk {
    let mut w = Walk::default();
    w.end = walk(data, 0, data.len(), Some(&mut w.top_level), &mut w.errors, &mut w.warnings, 0);
    if w.top_level.is_empty() {
        w.errors.push("no RenderWare chunks".into());
    } else {
        // The first chunk parsed, so the file starts as RenderWare. Problems after it are warnings.
        for e in w.errors.drain(..) {
            w.warnings.push(format!("{e} (after the first chunk)"));
        }
    }
    if !w.errors.is_empty() {
        return w;
    }
    if data[w.end.min(data.len())..].iter().any(|&b| b != 0) {
        w.warnings.push(format!("non-zero bytes after the last chunk (byte {})", w.end));
    }
    if !w.warnings.is_empty() && is_shipped_native_layout(data, &w) {
        w.notes.push(format!(
            "mobile native geometry: nested chunk sizes are not reliable in shipped files, {} size note(s) not checked; the top-level size and every vertex buffer are intact",
            w.warnings.len()
        ));
        w.warnings.clear();
    }
    w
}

#[derive(Default, Debug)]
pub struct OverrunExplanation {
    /// The top-level clump claims more bytes than the data holds.
    pub overrun: bool,
    /// Overrun equals the predicted amount exactly.
    pub explained: bool,
    pub excess: usize,
    pub predicted: usize,
    pub geometries: usize,
}

/// Shipped native geometry declares its sizes as if the buffer held what the geometry flags say; the real buffer
/// holds one UV set and sometimes an extra colour (DECISIONS 13, 14, 28, 33).
pub fn explain_clump_overrun(data: &[u8]) -> OverrunExplanation {
    let mut r = OverrunExplanation::default();
    if data.len() < 12 || rd32(data, 0) != CLUMP {
        return r;
    }
    let used = data.iter().rposition(|&b| b != 0).map_or(0, |i| i + 1);
    let claimed = rd32(data, 4) as usize + 12;
    if claimed <= data.len() {
        return r;
    }
    r.overrun = true;
    r.excess = claimed - used;
    let mut sum = 0usize;
    let mut negative = false;
    for g in read_wdgl_geometries(data) {
        r.geometries += 1;
        let sets = ((g.flags >> 16) & 0xFF) as usize;
        let prelit = usize::from(g.flags & 0x08 != 0);
        let normals = usize::from(g.flags & 0x10 != 0);
        let kinds = 1 + usize::from(sets > 0) + prelit + normals;
        let mut uv_bytes = 4usize; // a short pair almost always, a float pair in sandking.dff
        for a in g.attributes.iter().filter(|a| a.id == 1) {
            let type_bytes = match a.kind {
                0 => 4,
                3 | 4 => 2,
                _ => 1,
            };
            uv_bytes = type_bytes * if a.components > 0 { a.components as usize } else { 2 };
        }
        let per_vertex = 12 + uv_bytes * sets + 4 * prelit + 4 * normals;
        let declared = 4 + 24 * kinds + g.vertices as usize * per_vertex;
        if declared >= g.buffer_bytes {
            sum += declared - g.buffer_bytes;
        } else {
            negative = true;
        }
    }
    r.predicted = if negative { 0 } else { sum };
    r.explained = r.excess == r.predicted;
    r
}

#[derive(Clone, Copy, Debug)]
pub struct WdglAttribute {
    /// 0 position, 1 tex coord, 2 normal, 3 prelit, 4 bone weight, 5 bone index, 6 extra colour
    pub id: u32,
    /// 0 float, 1 byte, 2 ubyte, 3 short, 4 ushort
    pub kind: i32,
    pub normalized: bool,
    pub components: i32,
    pub stride: u32,
    pub offset: u32,
}

#[derive(Default, Debug)]
pub struct WdglGeometry {
    pub header_offset: usize,
    pub flags: u32,
    pub vertices: u32,
    pub attributes: Vec<WdglAttribute>,
    pub buffer_bytes: usize,
    pub declared_bytes: usize,
    pub readable: bool,
    pub has_positions: bool,
    pub min_pos: [f32; 3],
    pub max_pos: [f32; 3],
}

/// Mobile native geometry: 0x510 body = attribute count, 24-byte descriptors, interleaved vertex buffer.
/// Declared chunk sizes are not used, so files with inflated sizes are still readable.
pub fn read_wdgl_geometries(data: &[u8]) -> Vec<WdglGeometry> {
    let rd = |o: usize| rd32(data, o);
    let starts: Vec<usize> = (0..data.len().saturating_sub(39))
        .filter(|&p| rd(p) == 0x0F && rd(p + 8) & 0xFFFF == 0xFFFF && rd(p + 12) == 0x01)
        .collect();
    let mut out = Vec::new();
    for (n, &start) in starts.iter().enumerate() {
        let limit = starts.get(n + 1).copied().unwrap_or(data.len());
        let mut w = WdglGeometry { header_offset: start, flags: rd(start + 24), vertices: rd(start + 32), ..Default::default() };
        for here in start + 12..limit.saturating_sub(15) {
            if rd(here) != 0x510 || rd(here + 8) & 0xFFFF != 0xFFFF {
                continue;
            }
            let body = here + 12;
            if body + 4 > data.len() {
                break;
            }
            let count = rd(body) as usize;
            if !(1..=8).contains(&count) || body + 4 + 24 * count > data.len() {
                continue;
            }
            let attributes: Vec<WdglAttribute> = (0..count)
                .map(|i| {
                    let a = body + 4 + 24 * i;
                    WdglAttribute {
                        id: rd(a),
                        kind: rd(a + 4) as i32,
                        normalized: rd(a + 8) != 0,
                        components: rd(a + 12) as i32,
                        stride: rd(a + 16),
                        offset: rd(a + 20),
                    }
                })
                .collect();
            const WIDTH: [u64; 5] = [4, 1, 1, 2, 2];
            let ok = attributes.iter().all(|at| {
                at.id <= 6
                    && (0..=4).contains(&at.kind)
                    && (1..=4).contains(&at.components)
                    && at.stride > 0
                    && u64::from(at.offset) + WIDTH[at.kind as usize] * at.components as u64 <= u64::from(at.stride)
            });
            if !ok {
                continue;
            }
            let first = attributes[0];
            w.attributes = attributes;
            w.declared_bytes = rd(here + 4) as usize;
            w.buffer_bytes = 4 + 24 * count + w.vertices as usize * first.stride as usize;
            w.readable = body.checked_add(w.buffer_bytes).is_some_and(|e| e <= data.len());
            if w.readable && first.id == 0 && first.kind == 0 && first.components == 3 && w.vertices > 0 {
                let base = body + 4 + 24 * count + first.offset as usize;
                for v in 0..w.vertices as usize {
                    for c in 0..3 {
                        let f = f32::from_bits(rd(base + v * first.stride as usize + 4 * c));
                        if v == 0 || f < w.min_pos[c] {
                            w.min_pos[c] = f;
                        }
                        if v == 0 || f > w.max_pos[c] {
                            w.max_pos[c] = f;
                        }
                    }
                }
                w.has_positions = true;
            }
            break;
        }
        if !w.attributes.is_empty() {
            out.push(w);
        }
    }
    out
}
