//! The collision a PS2 vehicle carries inside its DFF (plugin 0x253F2FA) is a COL1 body without the file header: bounds
//! as radius, centre, min, max; then spheres, boxes, vertices and faces behind counts. PC and mobile read a whole COL3
//! block there, so the PS2 one is rewritten (DECISIONS 81).
use std::convert::TryInto;

fn f(d: &[u8], at: usize) -> Option<f32> {
    Some(f32::from_le_bytes(d.get(at..at + 4)?.try_into().ok()?))
}

// The PS2 surface bytes are material, flag, a byte of lighting and the brightness; the others have material, flag,
// brightness and lighting, and the lighting is left off (the PC models of the same cars have it 0 or unrelated).
fn surface(s: &[u8]) -> [u8; 4] {
    [s[0], s[1], s[3], 0]
}

fn count(d: &[u8], at: usize, stride: usize) -> Option<usize> {
    let n = u32::from_le_bytes(d.get(at..at + 4)?.try_into().ok()?) as usize;
    (n.checked_mul(stride)? <= d.len().saturating_sub(at + 4)).then_some(n)
}

/// A COL3 block (header included) for the collision body of a PS2 model, or None when the body does not read as COL1.
pub fn col1_body_to_col3(name: &str, body: &[u8]) -> Option<Vec<u8>> {
    let radius = f(body, 0)?;
    let centre = [f(body, 4)?, f(body, 8)?, f(body, 12)?];
    let (min, max) = ([f(body, 16)?, f(body, 20)?, f(body, 24)?], [f(body, 28)?, f(body, 32)?, f(body, 36)?]);
    let mut at = 40;
    let spheres = count(body, at, 20)?;
    let sphere_data = body.get(at + 4..at + 4 + 20 * spheres)?;
    at += 4 + 20 * spheres;
    at += 4; // the unknown count, always empty
    let boxes = count(body, at, 28)?;
    let box_data = body.get(at + 4..at + 4 + 28 * boxes)?;
    at += 4 + 28 * boxes;
    let verts = count(body, at, 12)?;
    let vert_data = body.get(at + 4..at + 4 + 12 * verts)?;
    at += 4 + 12 * verts;
    let faces = count(body, at, 16)?;
    let face_data = body.get(at + 4..at + 4 + 16 * faces)?;
    if verts > usize::from(u16::MAX) || faces > usize::from(u16::MAX) || spheres > usize::from(u16::MAX) || boxes > usize::from(u16::MAX) {
        return None;
    }

    let mut out = b"COL3".to_vec();
    out.extend([0u8; 4]); // size, below
    let mut label = name.as_bytes().to_vec();
    label.resize(22, 0);
    out.extend(&label[..22]);
    out.extend([0u8; 2]); // model id
    for v in min.iter().chain(&max).chain(&centre).chain(Some(&radius)) {
        out.extend(v.to_le_bytes());
    }
    // Offsets count from the byte after the fourcc.
    let sphere_at = 120usize;
    let box_at = sphere_at + 20 * spheres;
    let vert_at = box_at + 28 * boxes;
    let face_at = vert_at + (6 * verts).next_multiple_of(4);
    let end = face_at + 8 * faces;
    let offset = |present: bool, at: usize| if present { (at - 4) as u32 } else { 0 };
    out.extend((spheres as u16).to_le_bytes());
    out.extend((boxes as u16).to_le_bytes());
    out.extend((faces as u16).to_le_bytes());
    out.extend([0u8; 2]); // no lines
    out.extend((if faces > 0 { 2u32 } else { 0 }).to_le_bytes());
    for value in [offset(spheres > 0, sphere_at), offset(boxes > 0, box_at), 0, offset(verts > 0, vert_at), offset(faces > 0, face_at), 0, 0, 0, 0] {
        out.extend(value.to_le_bytes());
    }
    for s in sphere_data.chunks_exact(20) {
        // radius, centre, surface -> centre, radius, surface
        out.extend_from_slice(&s[4..16]);
        out.extend_from_slice(&s[0..4]);
        out.extend_from_slice(&surface(&s[16..20]));
    }
    for b in box_data.chunks_exact(28) {
        out.extend_from_slice(&b[..24]);
        out.extend_from_slice(&surface(&b[24..28]));
    }
    for v in vert_data.chunks_exact(4) {
        let value = f32::from_le_bytes(v.try_into().ok()?);
        out.extend(((value * 128.0).round().clamp(-32768.0, 32767.0) as i16).to_le_bytes());
    }
    out.resize(face_at, 0);
    for face in face_data.chunks_exact(16) {
        let index = |i: usize| u32::from_le_bytes(face[i..i + 4].try_into().unwrap_or_default());
        for i in [0, 4, 8] {
            out.extend(u16::try_from(index(i)).ok().filter(|&n| usize::from(n) < verts)?.to_le_bytes());
        }
        out.push(face[12]);
        out.push(face[15]);
    }
    debug_assert_eq!(out.len(), end);
    let size = (out.len() - 8) as u32;
    out[4..8].copy_from_slice(&size.to_le_bytes());
    Some(out)
}

/// The headerless COL1 body a PS2 vehicle carries for a COL3 block (the reverse of `col1_body_to_col3`), or None when
/// the block is not a COL3 one that fits. Vertices are the block's 1/128 fixed point values as floats; the lighting
/// byte PS2 keeps beside the brightness is written as 0.
pub fn col3_to_col1_body(col: &[u8]) -> Option<Vec<u8>> {
    if col.get(..4)? != b"COL3" {
        return None;
    }
    let u16_at = |at: usize| Some(usize::from(u16::from_le_bytes(col.get(at..at + 2)?.try_into().ok()?)));
    let u32_at = |at: usize| Some(u32::from_le_bytes(col.get(at..at + 4)?.try_into().ok()?) as usize);
    let (spheres, boxes, faces) = (u16_at(72)?, u16_at(74)?, u16_at(76)?);
    let (sphere_at, box_at, vert_at, face_at) = (u32_at(84)? + 4, u32_at(88)? + 4, u32_at(96)? + 4, u32_at(100)? + 4);
    let mut out = Vec::new();
    // radius, centre, min, max (COL3 has min, max, centre, radius)
    let fl = |at: usize| col.get(at..at + 4);
    out.extend_from_slice(fl(68)?);
    out.extend_from_slice(col.get(56..68)?);
    out.extend_from_slice(col.get(32..56)?);
    out.extend((spheres as u32).to_le_bytes());
    for i in 0..spheres {
        let s = col.get(sphere_at + 20 * i..sphere_at + 20 * i + 20)?;
        out.extend_from_slice(&s[12..16]);
        out.extend_from_slice(&s[0..12]);
        out.extend([s[16], s[17], 0, s[18]]);
    }
    out.extend(0u32.to_le_bytes());
    out.extend((boxes as u32).to_le_bytes());
    for i in 0..boxes {
        let b = col.get(box_at + 28 * i..box_at + 28 * i + 28)?;
        out.extend_from_slice(&b[..24]);
        out.extend([b[24], b[25], 0, b[26]]);
    }
    let mut tris = Vec::new();
    for i in 0..faces {
        let f = col.get(face_at + 8 * i..face_at + 8 * i + 8)?;
        tris.push(([0, 2, 4].map(|k| usize::from(u16::from_le_bytes([f[k], f[k + 1]]))), f[6], f[7]));
    }
    let verts = tris.iter().flat_map(|t| t.0).max().map_or(0, |m| m + 1);
    out.extend((verts as u32).to_le_bytes());
    for i in 0..verts * 3 {
        let v = col.get(vert_at + 2 * i..vert_at + 2 * i + 2)?;
        out.extend((f32::from(i16::from_le_bytes([v[0], v[1]])) / 128.0).to_le_bytes());
    }
    out.extend((faces as u32).to_le_bytes());
    for (idx, material, light) in tris {
        for k in idx {
            out.extend((k as u32).to_le_bytes());
        }
        out.extend([material, 0, 0, light]);
    }
    Some(out)
}

/// The collision plugin chunk of a clump extension turned back into the PS2 form (COL1 body) when it holds a COL3 block.
pub fn unfix_extension(extension: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(extension.len());
    let mut p = 0;
    while p + 12 <= extension.len() {
        let kind = u32::from_le_bytes(extension[p..p + 4].try_into().unwrap_or_default());
        let size = u32::from_le_bytes(extension[p + 4..p + 8].try_into().unwrap_or_default()) as usize;
        let end = (p + 12).saturating_add(size).min(extension.len());
        match (kind == 0x0253_F2FA).then(|| col3_to_col1_body(&extension[p + 12..end])).flatten() {
            Some(body) => {
                out.extend_from_slice(&extension[p..p + 4]);
                out.extend((body.len() as u32).to_le_bytes());
                out.extend_from_slice(&extension[p + 8..p + 12]);
                out.extend(body);
            }
            None => out.extend_from_slice(&extension[p..end]),
        }
        p = end;
    }
    out.extend_from_slice(&extension[p..]);
    out
}

/// The collision plugin chunk (type 0x253F2FA) of a clump extension, rewritten when it holds a COL1 body.
/// `extension` is the body of the clump's 0x03 chunk; the result is the new body.
pub fn fix_extension(extension: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(extension.len() + 4096);
    let mut p = 0;
    while p + 12 <= extension.len() {
        let kind = u32::from_le_bytes(extension[p..p + 4].try_into().unwrap_or_default());
        let size = u32::from_le_bytes(extension[p + 4..p + 8].try_into().unwrap_or_default()) as usize;
        let end = (p + 12).saturating_add(size).min(extension.len());
        let body = &extension[p + 12..end];
        match (kind == 0x0253_F2FA && !body.starts_with(b"COL"))
            .then(|| col1_body_to_col3("col", body))
            .flatten()
        {
            Some(col) => {
                out.extend_from_slice(&extension[p..p + 4]);
                out.extend((col.len() as u32).to_le_bytes());
                out.extend_from_slice(&extension[p + 8..p + 12]);
                out.extend(col);
            }
            None => out.extend_from_slice(&extension[p..end]),
        }
        p = end;
    }
    out.extend_from_slice(&extension[p..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_col3_block_goes_back_to_the_col1_body() {
        let mut body = Vec::new();
        for v in [2.0f32, 0.0, 0.0, 0.0, -1.0, -1.0, -1.0, 1.0, 1.0, 1.0] {
            body.extend(v.to_le_bytes());
        }
        body.extend(1u32.to_le_bytes());
        for v in [0.5f32, 1.0, 2.0, 3.0] {
            body.extend(v.to_le_bytes());
        }
        body.extend([7, 1, 0, 0xbb]);
        body.extend(0u32.to_le_bytes());
        body.extend(1u32.to_le_bytes());
        for v in [-1.0f32, -1.0, -1.0, 1.0, 1.0, 1.0] {
            body.extend(v.to_le_bytes());
        }
        body.extend([9, 2, 0, 0xcc]);
        body.extend(3u32.to_le_bytes());
        for v in [0.0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.5] {
            body.extend(v.to_le_bytes());
        }
        body.extend(1u32.to_le_bytes());
        for i in [0u32, 1, 2] {
            body.extend(i.to_le_bytes());
        }
        body.extend([4, 0, 0, 0xdd]);
        let col3 = col1_body_to_col3("car", &body).expect("COL3");
        assert_eq!(col3_to_col1_body(&col3).expect("COL1"), body);
    }

    #[test]
    fn makes_a_col3_block_from_a_col1_body() {
        let mut body = Vec::new();
        for v in [2.0f32, 0.0, 0.0, 0.0, -1.0, -1.0, -1.0, 1.0, 1.0, 1.0] {
            body.extend(v.to_le_bytes());
        }
        body.extend(1u32.to_le_bytes()); // one sphere: radius, centre, surface
        for v in [0.5f32, 1.0, 2.0, 3.0] {
            body.extend(v.to_le_bytes());
        }
        body.extend([7, 1, 0x0b, 0xbb]);
        body.extend(0u32.to_le_bytes()); // unknown
        body.extend(0u32.to_le_bytes()); // boxes
        body.extend(3u32.to_le_bytes()); // three vertices
        for v in [0.0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0] {
            body.extend(v.to_le_bytes());
        }
        body.extend(1u32.to_le_bytes()); // one face
        for v in [0u32, 1, 2] {
            body.extend(v.to_le_bytes());
        }
        body.extend([5, 0, 0, 0xff]);
        let col = col1_body_to_col3("car", &body).unwrap();
        assert_eq!(&col[..4], b"COL3");
        assert_eq!(u32::from_le_bytes(col[4..8].try_into().unwrap()) as usize, col.len() - 8);
        // counts: 1 sphere, 0 boxes, 1 face
        assert_eq!(col[72..78], [1, 0, 0, 0, 1, 0]);
        // sphere: centre, radius, surface
        assert_eq!(&col[120 + 12..120 + 16], 0.5f32.to_le_bytes());
        assert_eq!(&col[120 + 16..120 + 20], [7, 1, 0xbb, 0]);
        // vertices 6 bytes each, then the face a, b, c, material, light
        let verts = u32::from_le_bytes(col[84 + 12..84 + 16].try_into().unwrap()) as usize + 4;
        assert_eq!(i16::from_le_bytes([col[verts + 6], col[verts + 7]]), 128);
        assert_eq!(&col[col.len() - 8..], [0, 0, 1, 0, 2, 0, 5, 0xff]);
        assert!(col1_body_to_col3("car", &body[..60]).is_none());
    }
}