//! COL files as a whole: a strict block walker, a structural check (every offset and count inside its block), and the
//! conversion between platforms (DECISIONS 120).
//!
//! Block: fourcc ("COLL" version 1, "COL2", "COL3", "COL4"), size, name[22], model id u16, bounds[40]. Versions 2 to 4
//! continue with sphere, box, face counts (u16), line count (u8), pad, flags u32, then offsets (relative to the byte
//! after the fourcc) of spheres, boxes, lines, vertices, faces and triangle planes; COL3 adds shadow face count,
//! shadow vertex offset and shadow face offset (flag 0x10 = shadow mesh present), COL4 4 more bytes.
use crate::Result;

/// Target format of a COL file.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ColTarget {
    /// PC, Android, PS3 (the three read the same blocks).
    Pc,
    Mobile,
    Ps2,
}

#[derive(Clone, Copy, Debug)]
pub struct Block {
    pub start: usize,
    pub end: usize,
    /// 1 to 4.
    pub version: u8,
}

fn rd16(d: &[u8], at: usize) -> Option<usize> {
    Some(u16::from_le_bytes(d.get(at..at + 2)?.try_into().ok()?) as usize)
}
fn rd32(d: &[u8], at: usize) -> Option<usize> {
    Some(u32::from_le_bytes(d.get(at..at + 4)?.try_into().ok()?) as usize)
}

/// Header length of a block up to the first data (offsets are never below `header - 4`).
fn header_len(version: u8) -> usize {
    match version {
        1 => 8 + 22 + 2 + 40,
        2 => 108,
        3 => 120,
        _ => 124,
    }
}

pub fn name_of(d: &[u8], b: &Block) -> String {
    d[b.start + 8..b.start + 30].iter().take_while(|&&c| c != 0).map(|&c| c as char).collect()
}

/// The blocks of the file in order. Only zero padding may follow the last one.
pub fn blocks(d: &[u8]) -> Result<Vec<Block>> {
    blocks_noted(d).map(|b| b.0)
}

fn is_magic(d: &[u8], at: usize) -> bool {
    matches!(d.get(at..at + 4), Some(b"COLL" | b"COL2" | b"COL3" | b"COL4"))
}

/// Like `blocks`, with notes. A shipped file can declare a block's size a few bytes off, so that the next block does
/// not start where the size says (peds.col, male01: one byte too long, PC and PS2 alike, DECISIONS 120): the next
/// block is then taken where its fourcc is, within 16 bytes, and the block ends there. Said as a note, never silent.
pub fn blocks_noted(d: &[u8]) -> Result<(Vec<Block>, Vec<String>)> {
    let (mut at, mut out, mut notes) = (0usize, Vec::new(), Vec::new());
    while d.get(at..at + 3) == Some(b"COL") {
        let version = match d.get(at + 3) {
            Some(b'L') => 1,
            Some(&c @ b'2'..=b'4') => c - b'0',
            _ => return Err(format!("unknown collision block type '{}' at byte {at}", String::from_utf8_lossy(&d[at..at + 4]))),
        };
        let size = rd32(d, at + 4).ok_or("block header cut short")?;
        let end = at.checked_add(8).and_then(|e| e.checked_add(size)).filter(|&e| e <= d.len()).ok_or_else(|| format!("block at byte {at} claims {size} bytes, the file ends first"))?;
        if end < at + header_len(version) {
            return Err(format!("block at byte {at} is smaller than its header ({size} bytes)"));
        }
        let mut end = end;
        if !is_magic(d, end) && d.get(end..).is_some_and(|t| t.iter().any(|&b| b != 0)) {
            if let Some(next) = (end.saturating_sub(16).max(at + header_len(version))..(end + 16).min(d.len())).find(|&p| is_magic(d, p)) {
                notes.push(format!(
                    "{}: its size ends the block at byte {end} but the next block starts at byte {next} ({} byte(s) {})",
                    name_of(d, &Block { start: at, end, version }),
                    next.abs_diff(end),
                    if next < end { "too long" } else { "too short" }
                ));
                end = next;
            }
        }
        out.push(Block { start: at, end, version });
        at = end;
    }
    if out.is_empty() {
        return Err("not a COL file (no COLL/COL2/COL3/COL4 block)".into());
    }
    if d[at..].iter().any(|&b| b != 0) {
        return Err(format!("{} byte(s) of something that is not a collision block follow the last block at byte {at}", d.len() - at));
    }
    Ok((out, notes))
}

/// What is wrong with the file; empty when every block reads. Offsets and counts must lie inside their block.
pub fn check(d: &[u8]) -> Vec<String> {
    let blocks = match blocks(d) {
        Ok(b) => b,
        Err(e) => return vec![e],
    };
    let mut problems = Vec::new();
    for b in &blocks {
        let name = name_of(d, b);
        if b.version == 1 || b.version == 4 {
            continue; // COL4 is the Android in-memory layout, not checked; counts follow each other; the 3D reader below walks them
        }
        let (base, end) = (b.start + 4, b.end);
        let r16 = |o| rd16(d, o).unwrap_or(0);
        let r32 = |o| rd32(d, o).unwrap_or(0);
        let (spheres, boxes, faces) = (r16(b.start + 72), r16(b.start + 74), r16(b.start + 76));
        let flags = r32(b.start + 80);
        let (sph_off, box_off, vert_off, face_off) = (r32(b.start + 84), r32(b.start + 88), r32(b.start + 96), r32(b.start + 100));
        let mut found: Vec<String> = Vec::new();
        let part = |what: &str, off: usize, count: usize, size: usize| -> Option<String> {
            (count > 0 && base + off + count * size > end).then(|| format!("{name}: {count} {what} at offset {off} run past the block"))
        };
        found.extend(part("sphere(s)", sph_off, spheres, 20));
        found.extend(part("box(es)", box_off, boxes, 28));
        found.extend(part("face(s)", face_off, faces, 8));
        let mut top = 0usize;
        for i in 0..faces {
            for k in 0..3 {
                top = top.max(rd16(d, base + face_off + i * 8 + 2 * k).unwrap_or(0) + 1);
            }
        }
        if faces > 0 && base + face_off + faces * 8 <= end {
            found.extend(part("vertex(es)", vert_off, top, 6));
            if vert_off + top * 6 > face_off && vert_off < face_off {
                found.push(format!("{name}: vertices ({top}) overlap the faces"));
            }
        }
        if b.version >= 3 && flags & 0x10 != 0 {
            let (n, sv, sf) = (r32(b.start + 108), r32(b.start + 112), r32(b.start + 116));
            found.extend(part("shadow face(s)", sf, n, 8));
            if sv > sf || base + sv > end {
                found.push(format!("{name}: shadow vertices at {sv}, shadow faces at {sf}"));
            }
        }
        problems.extend(found);
    }
    // The 3D view's reader (colmesh) does not read peds.col's COLL blocks (their counts do not follow its COL1 layout;
    // cause not found, DECISIONS 120), so files with version 1 blocks get the offset checks only.
    if blocks.iter().any(|b| b.version == 1 || b.version == 4) {
        return problems;
    }
    let mut info = super::colmesh::Info::default();
    match super::colmesh::load_col_models(d, Some(&mut info)) {
        Ok(models) if models.len() != blocks.len() && info.warnings.is_empty() => problems.push(format!("the reader found {} model(s), the file has {} block(s)", models.len(), blocks.len())),
        Ok(_) => {}
        Err(e) => problems.push(e),
    }
    problems.extend(info.warnings);
    problems
}

/// A COL4 block as COL3: the header word after the shadow fields (`m_pShadEdges`, Android Ver4) is taken out and every
/// offset above it moves up by 4. The shadow edge list it pointed to stays in the block, unused, and is said.
fn col4_to_col3(block: &[u8], name: &str, warnings: &mut Vec<String>) -> Vec<u8> {
    if rd32(block, 120).unwrap_or(0) != 0 {
        warnings.push(format!("{name}: COL4 shadow edge list ignored (COL3 has none)"));
    }
    let mut v = block[..120].to_vec();
    v[3] = b'3';
    for at in (84..108).step_by(4).chain([112, 116]) {
        let off = rd32(block, at).unwrap_or(0);
        if off >= 120 {
            v[at..at + 4].copy_from_slice(&((off - 4) as u32).to_le_bytes());
        }
    }
    v.extend_from_slice(&block[124..]);
    let size = (v.len() - 8) as u32;
    v[4..8].copy_from_slice(&size.to_le_bytes());
    v
}

/// The file written for `target`, with the things it could not keep as warnings.
///  - COLL/COL2/COL3 read the same on PC and mobile: copied as they are.
///  - COL4 is read by the PS3 streaming loader only (FUN_0033bb88); the first-time loader FUN_003edb7c (every COL slot at map
///    load) and the by-name loader stop at it, so every model after a COL4 block would get no bounds at load. COL4 is
///    COL3 plus one pointer (shadow edges, `m_pShadEdges`) at the end of the header (Android LoadCollisionModelVer4 against
///    Ver3): it is written as COL3 for every target, the 4 bytes removed and the offsets moved up, the edge list ignored
///    and said (DECISIONS 120).
///  - PS2 files hold COL2 only: a COL3 block is turned into COL2 (the 12 shadow bytes of the header removed, offsets
///    moved up); its shadow mesh, which COL2 cannot hold, is dropped and said so.
pub fn convert(d: &[u8], target: ColTarget) -> Result<(Vec<u8>, Vec<String>)> {
    let problems = check(d);
    if let Some(p) = problems.first() {
        return Err(format!("the collision file does not read: {p}"));
    }
    let (blocks, mut warnings) = blocks_noted(d)?;
    let mut out = Vec::new();
    for b in &blocks {
        let name = name_of(d, b);
        let converted;
        let (block, version) = if b.version == 4 {
            converted = col4_to_col3(&d[b.start..b.end], &name, &mut warnings);
            (&converted[..], 3)
        } else {
            (&d[b.start..b.end], b.version)
        };
        match (target, version) {
            (ColTarget::Ps2, 3) => {
                let flags = rd32(block, 80).unwrap_or(0);
                if flags & 0x10 != 0 {
                    warnings.push(format!("{name}: shadow mesh of {} face(s) dropped (COL2 has none)", rd32(block, 108).unwrap_or(0)));
                }
                let mut v = block[..108].to_vec();
                v[3] = b'2';
                v[80..84].copy_from_slice(&((flags & !0x10) as u32).to_le_bytes());
                // Offsets of spheres, boxes, lines, vertices, faces, planes move up with the header's end; the shadow
                // mesh is the last part of a block, so cutting the block at its start cuts nothing else.
                for at in (84..108).step_by(4) {
                    let off = rd32(block, at).unwrap_or(0);
                    if off >= 116 {
                        v[at..at + 4].copy_from_slice(&((off - 12) as u32).to_le_bytes());
                    }
                }
                let body_end = if flags & 0x10 != 0 { rd32(block, 112).unwrap_or(block.len() - 4).min(rd32(block, 116).unwrap_or(block.len() - 4)) + 4 } else { block.len() };
                v.extend_from_slice(&block[120..body_end.clamp(120, block.len())]);
                let size = (v.len() - 8) as u32;
                v[4..8].copy_from_slice(&size.to_le_bytes());
                out.extend_from_slice(&v);
            }
            _ => out.extend_from_slice(block),
        }
    }
    out.extend_from_slice(&d[blocks.last().map_or(0, |b| b.end)..]);
    Ok((out, warnings))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A COL3 block with one box, one face (3 vertices) and optionally a shadow mesh (1 face, 3 vertices).
    pub(crate) fn col3(name: &str, shadow: bool) -> Vec<u8> {
        let mut b = vec![0u8; 120];
        b[..4].copy_from_slice(b"COL3");
        b[8..8 + name.len()].copy_from_slice(name.as_bytes());
        let mut body = Vec::new();
        let at = |body: &Vec<u8>| (120 - 4 + body.len()) as u32;
        let box_off = at(&body);
        body.extend([1u8; 28]);
        let vert_off = at(&body);
        body.extend([2u8; 18]);
        let face_off = at(&body);
        for i in [0u16, 1, 2, 0] {
            body.extend(i.to_le_bytes());
        }
        body.extend([0u8; 4]);
        let (mut sv, mut sf) = (0, 0);
        if shadow {
            sv = at(&body);
            body.extend([3u8; 18]);
            sf = at(&body);
            for i in [0u16, 1, 2, 0] {
                body.extend(i.to_le_bytes());
            }
            body.extend([0u8; 4]);
        }
        b[72..74].copy_from_slice(&0u16.to_le_bytes());
        b[74..76].copy_from_slice(&1u16.to_le_bytes());
        b[76..78].copy_from_slice(&1u16.to_le_bytes());
        b[80..84].copy_from_slice(&(if shadow { 0x10u32 } else { 0 }).to_le_bytes());
        for (o, v) in [(88, box_off), (96, vert_off), (100, face_off), (112, sv), (116, sf)] {
            b[o..o + 4].copy_from_slice(&v.to_le_bytes());
        }
        if shadow {
            b[108..112].copy_from_slice(&1u32.to_le_bytes());
        }
        b.extend(body);
        let size = (b.len() - 8) as u32;
        b[4..8].copy_from_slice(&size.to_le_bytes());
        b
    }

    #[test]
    fn a_good_block_checks_and_a_cut_one_does_not() {
        let d = col3("a", true);
        assert!(check(&d).is_empty(), "{:?}", check(&d));
        let mut bad = d.clone();
        bad[76..78].copy_from_slice(&900u16.to_le_bytes());
        assert!(!check(&bad).is_empty());
        assert!(!check(&d[..d.len() - 10]).is_empty());
        assert!(!check(b"nothing").is_empty());
    }

    #[test]
    fn col3_without_shadow_becomes_col2_that_still_reads() {
        let d = col3("a", false);
        let (out, warnings) = convert(&d, ColTarget::Ps2).unwrap();
        assert!(warnings.is_empty());
        assert_eq!(&out[..4], b"COL2");
        assert_eq!(out.len(), d.len() - 12);
        assert!(check(&out).is_empty(), "{:?}", check(&out));
        // the box bytes and the face bytes are where the moved offsets say
        let (box_off, face_off) = (rd32(&out, 88).unwrap(), rd32(&out, 100).unwrap());
        assert_eq!(&out[4 + box_off..4 + box_off + 28], &[1u8; 28][..]);
        assert_eq!(rd16(&out, 4 + face_off + 2), Some(1));
    }

    #[test]
    fn the_shadow_mesh_is_dropped_with_a_warning() {
        let d = col3("a", true);
        let (out, warnings) = convert(&d, ColTarget::Ps2).unwrap();
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].contains("shadow mesh of 1 face"));
        assert!(check(&out).is_empty(), "{:?}", check(&out));
        assert_eq!(rd32(&out, 80).unwrap() & 0x10, 0);
        assert!(out.len() < d.len() - 12);
        // PC and mobile keep it all
        assert_eq!(convert(&d, ColTarget::Pc).unwrap().0, d);
        assert_eq!(convert(&d, ColTarget::Mobile).unwrap().0, d);
    }

    /// The same block as `col3` written as COL4: one more header word (shadow edges) and the offsets 4 higher.
    fn col4(name: &str) -> Vec<u8> {
        let mut d = col3(name, false);
        d[3] = b'4';
        d.splice(120..120, [0u8; 4]);
        let size = (d.len() - 8) as u32;
        d[4..8].copy_from_slice(&size.to_le_bytes());
        for at in (84..108).step_by(4).chain([112, 116]) {
            let off = rd32(&d, at).unwrap();
            if off >= 116 {
                d[at..at + 4].copy_from_slice(&((off + 4) as u32).to_le_bytes());
            }
        }
        d
    }

    #[test]
    fn col4_becomes_col3_for_every_target_and_col2_for_the_ps2() {
        let file = [col3("a", false), col4("b"), col3("c", false)].concat();
        for target in [ColTarget::Mobile, ColTarget::Pc] {
            let (out, warnings) = convert(&file, target).unwrap();
            assert!(warnings.is_empty());
            // three COL3 blocks, the middle one identical to the COL3 it was made from
            assert_eq!(out, [col3("a", false), col3("b", false), col3("c", false)].concat());
            assert!(check(&out).is_empty(), "{:?}", check(&out));
        }
        let (ps2, _) = convert(&file, ColTarget::Ps2).unwrap();
        let bl = blocks(&ps2).unwrap();
        assert!(bl.iter().all(|b| b.version == 2) && bl.len() == 3);
        assert!(check(&ps2).is_empty(), "{:?}", check(&ps2));
    }

    #[test]
    fn a_col4_shadow_edge_list_is_said_to_be_ignored() {
        let mut d = col4("b");
        d[120..124].copy_from_slice(&200u32.to_le_bytes());
        let (_, warnings) = convert(&d, ColTarget::Mobile).unwrap();
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].contains("shadow edge list"));
    }
}
