//! Generated fixtures shared by the tests. No game files are used.
#![allow(dead_code)]

pub fn put32(o: &mut Vec<u8>, v: u32) {
    o.extend(v.to_le_bytes());
}
pub fn put16(o: &mut Vec<u8>, v: u16) {
    o.extend(v.to_le_bytes());
}
pub fn at32(d: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(d[at..at + 4].try_into().unwrap())
}
pub fn at16(d: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([d[at], d[at + 1]])
}
pub fn at_f(d: &[u8], at: usize) -> f32 {
    f32::from_bits(at32(d, at))
}
pub fn set32(d: &mut [u8], at: usize, v: u32) {
    d[at..at + 4].copy_from_slice(&v.to_le_bytes());
}
pub fn words(v: &[u32]) -> Vec<u8> {
    v.iter().flat_map(|w| w.to_le_bytes()).collect()
}

/// A chunk header with a size that need not match what follows.
pub fn header(kind: u32, size: usize) -> Vec<u8> {
    words(&[kind, size as u32, 0x1803FFFF])
}
pub fn chunk(kind: u32, body: &[u8]) -> Vec<u8> {
    [header(kind, body.len()), body.to_vec()].concat()
}

/// A RenderWare clump: header + one child (a Struct, type 0x01, with `payload` bytes).
pub fn clump(payload: usize) -> Vec<u8> {
    chunk(0x10, &chunk(0x01, &vec![0xAA; payload]))
}

/// Geometry chunk + Struct + a native-data chunk (0x510) in the mobile WDGL layout: attribute count, descriptors, then
/// an interleaved buffer of `verts` vertices (3 floats position + 4 bytes colour = stride 16).
pub fn wdgl_geometry(verts: u32, declared_extra: u32, truncate: bool) -> Vec<u8> {
    let mut st = words(&[0x0103008B, 1, verts, 1]);
    st.resize(40, 0);
    let mut nat = words(&[2, 0, 0, 0, 3, 16, 0, 3, 2, 1, 4, 16, 12]);
    for v in 0..verts {
        for f in [v as f32, -2.0, 0.5] {
            put32(&mut nat, f.to_bits());
        }
        put32(&mut nat, 0xFF804020);
    }
    if truncate {
        nat.truncate(nat.len() - 16);
    }
    let mut out = header(0x0F, 12 + st.len() + 12 + nat.len());
    out.extend(chunk(0x01, &st));
    out.extend(words(&[0x510, (nat.len() as u32).wrapping_add(declared_extra), 0x1803FFFF]));
    out.extend(nat);
    out
}

/// A mobile clump with one native geometry: 4 vertices (a quad, position float x3 + short UV x2 + colour ubyte x4,
/// stride 20), one mesh of a 4-index triangle strip on material 1, one material list with one texture name, and one
/// atomic. The native chunk and the geometry/extension/list/clump sizes are inflated, as in the shipped files.
pub fn wdgl_clump(inflate: usize, skinned: bool) -> Vec<u8> {
    let mut st = words(&[0x0103008B, 2, 4, 1]);
    st.resize(40, 0);

    let stride = if skinned { 28 } else { 20 };
    let mut nat = words(&[if skinned { 5 } else { 3 }]);
    let mut attributes = vec![[0, 0, 0, 3, 0], [1, 3, 0, 2, 12], [3, 2, 1, 4, 16]];
    if skinned {
        attributes.extend([[4, 2, 1, 4, 20], [5, 2, 0, 4, 24]]);
    }
    for [id, kind, normalized, components, offset] in attributes {
        nat.extend(words(&[id, kind, normalized, components, stride, offset]));
    }
    let weights: [[u8; 4]; 4] = [[255, 0, 0, 0], [128, 127, 0, 0], [0, 255, 0, 0], [200, 55, 0, 0]];
    let positions: [[f32; 3]; 4] = [[0.0, 0.0, 0.0], [2.0, 0.0, 0.0], [0.0, 2.0, 0.0], [2.0, 2.0, 0.0]];
    let uvs: [[u16; 2]; 4] = [[0, 0], [512, 0], [0, 512], [512, 512]];
    for v in 0..4 {
        positions[v].iter().for_each(|f| put32(&mut nat, f.to_bits()));
        uvs[v].iter().for_each(|&u| put16(&mut nat, u));
        put32(&mut nat, 0xFF0080FF);
        if skinned {
            nat.extend(weights[v]);
            nat.extend([0, 1, 0, 0]);
        }
    }

    let mut bin_mesh = words(&[1, 1, 4, 4, 1]);
    (0..4).for_each(|i| put16(&mut bin_mesh, i));

    // material list: struct (count 1, index -1), one material with a texture "tex1"
    let texture =
        [chunk(0x01, &words(&[0x1106])), chunk(0x02, b"tex1\0\0\0\0"), chunk(0x02, &[0; 4]), chunk(0x03, &[])].concat();
    let material = [chunk(0x01, &[0; 28]), chunk(0x06, &texture), chunk(0x03, &[])].concat();
    let material_list = chunk(0x08, &[chunk(0x01, &words(&[1, 0xFFFFFFFF])), chunk(0x07, &material)].concat());

    let night = words(&[1, 0xFF101010, 0xFF101010, 0xFF101010, 0xFF101010]);

    // geometry with inflated sizes
    let mut ext = chunk(0x50E, &bin_mesh);
    ext.extend(header(0x510, nat.len() + inflate));
    ext.extend(&nat);
    if skinned {
        let mut sub = words(&[2, 2]);
        for b in 0..2 {
            for k in 0..16 {
                let mut f: f32 = if k % 5 == 0 { 1.0 } else { 0.0 }; // identity
                if b == 1 && k == 14 {
                    f = 1.0; // bone 1 sits one unit up
                }
                put32(&mut sub, f.to_bits());
            }
        }
        ext.extend(chunk(0x116, &chunk(0x01, &sub)));
    }
    ext.extend(chunk(0x253F2F9, &night));
    let mut geometry_body = [chunk(0x01, &st), material_list].concat();
    geometry_body.extend(header(0x03, ext.len() + inflate));
    geometry_body.extend(ext);
    let mut geometry = header(0x0F, geometry_body.len() + inflate);
    geometry.extend(geometry_body);

    let list = [chunk(0x01, &words(&[1])), geometry].concat();
    let mut frames = words(&[1]);
    frames.resize(4 + 56, 0);
    let mut body = chunk(0x01, &words(&[1, 0, 0]));
    body.extend(chunk(0x0E, &chunk(0x01, &frames)));
    body.extend(header(0x1A, list.len() + inflate));
    body.extend(list);
    body.extend(chunk(0x14, &[chunk(0x01, &words(&[0, 0, 5, 0])), chunk(0x03, &[])].concat()));
    body.extend(chunk(0x03, &[]));
    let mut out = header(0x10, body.len() + inflate);
    out.extend(body);
    out
}
