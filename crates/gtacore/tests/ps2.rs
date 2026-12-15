//! PS2 readers, on generated fixtures (no game files).
use gtacore::model::{convert, ps2};
use gtacore::texture::txd;

fn chunk(kind: u32, body: &[u8]) -> Vec<u8> {
    let mut v = Vec::new();
    for x in [kind, body.len() as u32, 0x1803FFFF] {
        v.extend(x.to_le_bytes());
    }
    v.extend(body);
    v
}
fn words(w: &[u32]) -> Vec<u8> {
    w.iter().flat_map(|x| x.to_le_bytes()).collect()
}

#[test]
fn reads_a_32_bit_ps2_texture() {
    let mut data = vec![0u8; 80];
    data.extend([10, 20, 30, 128, 40, 50, 60, 64]);
    let mut info = words(&[2, 1, 32, 0x20504]);
    info.resize(64, 0);
    info[48..52].copy_from_slice(&88u32.to_le_bytes());
    let outer = [chunk(1, &info), chunk(1, &data)].concat();
    let native = [chunk(1, &words(&[0x0032_5350, 0])), chunk(2, b"a\0\0\0"), chunk(2, &[0; 4]), chunk(1, &outer)].concat();
    let dict = [chunk(1, &words(&[1])), chunk(0x15, &native)].concat();
    let t = &txd::read(&chunk(0x16, &dict)).unwrap().textures[0];
    assert_eq!(t.name, "a");
    assert_eq!(t.image.pixels, [10, 20, 30, 255, 40, 50, 60, 127]);
}

#[test]
fn converts_a_ps2_strip_and_drops_the_padding_vertex() {
    // One split: positions (V4-16, 4 stored, ITOP says 3), then RET.
    let mut split = words(&[0x3000_0004 - 2, 2, 0, 0x6D04_8000]);
    split.extend(words(&[0x6000_0001, 0, 0, 0]));
    split.extend(words(&[0x0400_0003, 0x1500_0000, 0, 0]));
    for p in [[0i16, 0, 0, 0], [1024, 0, 0, 0], [0, 1024, 0, 0], [30000, 30000, 30000, 0]] {
        split.extend(p.iter().flat_map(|c| c.to_le_bytes()));
    }
    // The data sits after the two tags and the RET quadword: address 3.
    split[4..8].copy_from_slice(&3u32.to_le_bytes());
    let mut native = words(&[4, split.len() as u32, 0]);
    native.extend(&split);
    let ext = [chunk(0x50E, &words(&[1, 1, 3, 3, 0])), chunk(0x510, &chunk(1, &native))].concat();
    let mut st = words(&[0x0100_0003, 1, 3, 1]);
    st.extend([0; 24]);
    let geo = [chunk(1, &st), chunk(8, &chunk(1, &words(&[0]))), chunk(3, &ext)].concat();
    let list = [chunk(1, &words(&[1])), chunk(0x0F, &geo)].concat();
    let dff = chunk(0x10, &[chunk(1, &words(&[0, 0, 0])), chunk(0x1A, &list)].concat());

    assert_eq!(convert::classify_dff(&dff), convert::DffKind::Ps2Native);
    let c = ps2::ps2_to_pc(&dff).unwrap();
    assert_eq!((c.geometries, c.vertices, c.triangles), (1, 3, 1));
    assert!(!ps2::is_ps2_native(&c.data));
}

#[test]
fn replaces_a_ps2_texture_with_a_16_bit_palette() {
    // 4 x 4, 4 bit indices, 1555 palette; the mip chain ends with an empty packet.
    let packet = |w: u32, h: u32, quadwords: u32| {
        let mut p = vec![0u8; 80];
        p[32..36].copy_from_slice(&w.to_le_bytes());
        p[36..40].copy_from_slice(&h.to_le_bytes());
        p[64..68].copy_from_slice(&quadwords.to_le_bytes());
        p
    };
    let mut data = [packet(4, 4, 1), vec![0; 16], packet(0, 0, 0)].concat();
    let pixel_bytes = data.len() as u32;
    data.extend(packet(16, 1, 2));
    data.extend([0; 32]);
    let mut info = words(&[4, 4, 4, 0x24104]);
    info.resize(64, 0);
    info[48..52].copy_from_slice(&pixel_bytes.to_le_bytes());
    info[52..56].copy_from_slice(&112u32.to_le_bytes());
    let outer = [chunk(1, &info), chunk(1, &data)].concat();
    let native = [chunk(1, &words(&[0x0032_5350, 0])), chunk(2, b"a\0\0\0"), chunk(2, &[0; 4]), chunk(1, &outer)].concat();
    let dict = chunk(0x16, &[chunk(1, &words(&[1])), chunk(0x15, &native)].concat());

    let mut image = txd::read(&dict).unwrap().textures[0].image.clone();
    for (i, p) in image.pixels.chunks_exact_mut(4).enumerate() {
        p.copy_from_slice(if i % 2 == 0 { &[255, 0, 0, 255] } else { &[0, 0, 255, 255] });
    }
    let mut editor = gtacore::texture::txd_edit::Editor::open(&dict).unwrap();
    editor.replace(0, &image).unwrap();
    assert_eq!(txd::read(&editor.write()).unwrap().textures[0].image, image);
}
