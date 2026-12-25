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
fn the_smaller_levels_of_a_ps2_texture_are_read() {
    // 32 bit, 4 x 2 with two more levels: each has its packet, whose word 16 is its length in 16 byte units
    let packet = |colour: [u8; 4], pixels: usize| {
        let mut p = vec![0u8; 80];
        let body = colour.repeat(pixels.max(4));
        p[64..68].copy_from_slice(&((body.len() / 16) as u32).to_le_bytes());
        [p, body].concat()
    };
    let data = [packet([1, 2, 3, 128], 8), packet([10, 20, 30, 64], 2), packet([50, 60, 70, 0], 1)].concat();
    let mut info = words(&[4, 2, 32, 0x20504]);
    info.resize(64, 0);
    info[48..52].copy_from_slice(&(data.len() as u32).to_le_bytes());
    let outer = [chunk(1, &info), chunk(1, &data)].concat();
    let native = [chunk(1, &words(&[0x0032_5350, 0])), chunk(2, b"a\0\0\0"), chunk(2, &[0; 4]), chunk(1, &outer)].concat();
    let file = chunk(0x16, &[chunk(1, &words(&[1])), chunk(0x15, &native)].concat());
    let (name, picture) = &txd::pictures(&file).unwrap()[0];
    assert_eq!((name.as_str(), picture.image.width, picture.dxt.is_none()), ("a", 4, true));
    let levels: Vec<_> = picture.mips.iter().map(|m| (m.width, m.height, m.pixels[..4].to_vec())).collect();
    assert_eq!(levels, [(2, 1, vec![10, 20, 30, 127]), (1, 1, vec![50, 60, 70, 0])]);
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

// One PS2 geometry (the strip of the test above) in a clump with the given atomics.
fn ps2_clump_with(atomics: &[Vec<u8>]) -> Vec<u8> {
    let mut split = words(&[0x3000_0004 - 2, 2, 0, 0x6D04_8000]);
    split.extend(words(&[0x6000_0001, 0, 0, 0]));
    split.extend(words(&[0x0400_0003, 0x1500_0000, 0, 0]));
    for p in [[0i16, 0, 0, 0], [1024, 0, 0, 0], [0, 1024, 0, 0], [30000, 30000, 30000, 0]] {
        split.extend(p.iter().flat_map(|c| c.to_le_bytes()));
    }
    split[4..8].copy_from_slice(&3u32.to_le_bytes());
    let mut native = words(&[4, split.len() as u32, 0]);
    native.extend(&split);
    let ext = [chunk(0x50E, &words(&[1, 1, 3, 3, 0])), chunk(0x510, &chunk(1, &native))].concat();
    let mut st = words(&[0x0100_0003, 1, 3, 1]);
    st.extend([0; 24]);
    let geo = [chunk(1, &st), chunk(8, &chunk(1, &words(&[0]))), chunk(3, &ext)].concat();
    let list = [chunk(1, &words(&[1])), chunk(0x0F, &geo)].concat();
    let mut body = [chunk(1, &words(&[atomics.len() as u32, 0, 0])), chunk(0x1A, &list)].concat();
    for a in atomics {
        body.extend(a);
    }
    chunk(0x10, &body)
}
fn atomic_with_rtr(pipe: u32) -> Vec<u8> {
    let ext = chunk(0x1F, &words(&[0x131, pipe]));
    chunk(0x14, &[chunk(1, &words(&[0, 0, 5, 0])), chunk(3, &ext)].concat())
}
// The extension body of each atomic in a converted clump.
fn atomic_extensions(d: &[u8]) -> Vec<Vec<u8>> {
    let rd = |o: usize| u32::from_le_bytes(d[o..o + 4].try_into().unwrap()) as usize;
    let (mut out, mut p, end) = (Vec::new(), 12, 12 + rd(4));
    while p + 12 <= end {
        let (t, s) = (rd(p), rd(p + 4));
        if t == 0x14 {
            let ext = p + 12 + 12 + rd(p + 16);
            assert_eq!(rd(ext), 3);
            out.push(d[ext + 12..ext + 12 + rd(ext + 4)].to_vec());
        }
        p += 12 + s;
    }
    out
}

#[test]
fn a_ps2_building_atomic_gets_the_pc_building_pipeline() {
    // DECISIONS 125: RtR 0x131/0x53F20080 (PS2 CCustomBuildingPipeline) -> pipeline plugin 0x253F2F3 = 0x53F2009C;
    // the day/night id 0x53F20081 is left alone (night colours pick that pipeline).
    let dff = ps2_clump_with(&[atomic_with_rtr(0x53F20080), atomic_with_rtr(0x53F20081)]);
    let c = ps2::ps2_to_pc(&dff).unwrap();
    let exts = atomic_extensions(&c.data);
    assert_eq!(exts.len(), 2);
    let rtr = chunk(0x1F, &words(&[0x131, 0x53F20080]));
    assert_eq!(exts[0], [rtr, chunk(0x253F2F3, &words(&[0x53F2009C]))].concat());
    assert_eq!(exts[1], chunk(0x1F, &words(&[0x131, 0x53F20081])));
    // Converting the result's twin again changes nothing: the plugin is only added once.
    let again = ps2::ps2_to_pc(&ps2_clump_with(&[chunk(
        0x14,
        &[chunk(1, &words(&[0, 0, 5, 0])), chunk(3, &exts[0])].concat(),
    )]))
    .unwrap();
    assert_eq!(atomic_extensions(&again.data)[0], exts[0]);
}

#[test]
fn an_effect_without_a_ps2_pipeline_is_off_and_cars_outside_vehicles_are_marked() {
    // DECISIONS 141: cstaxi92 asks for 0x1100E, which the PS2 game does not have; cscopcarla92 for the car pipeline.
    let atomic = |pipe: u32, fx: u32| {
        let ext = [chunk(0x1F, &words(&[0x131, pipe])), chunk(0x120, &words(&[fx]))].concat();
        chunk(0x14, &[chunk(1, &words(&[0, 0, 5, 0])), chunk(3, &ext)].concat())
    };
    let ext = |pipe: u32, fx: u32| [chunk(0x1F, &words(&[0x131, pipe])), chunk(0x120, &words(&[fx]))].concat();
    let atomics = [atomic(0x1100E, 1), atomic(0x1100D, 1), atomic(0x1100E, 0), atomic(0x53F20084, 1), atomic(0x53F20085, 1)];
    let exts = atomic_extensions(&ps2::ps2_to_pc(&ps2_clump_with(&atomics)).unwrap().data);
    assert_eq!(exts[0], ext(0x1100E, 0));
    assert_eq!(exts[1], ext(0x1100D, 0));
    assert_eq!(exts[2], ext(0x1100E, 0));
    assert_eq!(exts[3], [ext(0x53F20084, 1), chunk(0x253F2F3, &words(&[0x53F2009A]))].concat());
    assert_eq!(exts[4], ext(0x53F20085, 1));
    // a vehicle (collision in the clump) keeps its atomics: the game sets its pipeline
    let mut car = ps2_clump_with(&[atomic(0x53F20084, 1)]);
    let extension = chunk(3, &chunk(0x253F2FA, &[0; 8]));
    let size = u32::from_le_bytes(car[4..8].try_into().unwrap()) + extension.len() as u32;
    car[4..8].copy_from_slice(&size.to_le_bytes());
    car.extend(extension);
    assert_eq!(atomic_extensions(&ps2::ps2_to_pc(&car).unwrap().data)[0], ext(0x53F20084, 1));
}

// The float form of a skinned model: a REF tag with the weights first, then the positions inline (DECISIONS 129).
#[test]
fn skin_weights_sent_before_the_positions_are_kept_and_night_colours_dropped() {
    let weight = |bone: u32, w: f32| (w.to_bits() & !0x3FF) | ((bone + 1) << 2);
    let float = |x: f32| x.to_bits();
    // tag 0: REF to the weights (3 quadwords at address 6); tag 1: RET with 4 quadwords of inline codes
    let mut split = words(&[0x3000_0003, 6, 0x0100_0404, 0x6C03_8004]);
    split.extend(words(&[0x6000_0004, 0, 0, 0x6803_8000]));
    for p in [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0f32]] {
        split.extend(words(&p.map(float)));
    }
    split.extend(words(&[0x6E03_C002, 0x8000_0001, 0x8000_0002, 0x8000_0003])); // one set of colours
    split.extend(words(&[0x0400_0003, 0x1500_0000, 0]));
    assert_eq!(split.len(), 96);
    split.extend(words(&[weight(0, 1.0), 0, 0, 0]));
    split.extend(words(&[weight(1, 0.75), weight(0, 0.25), 0, 0]));
    split.extend(words(&[weight(1, 1.0), 0, 0, 0]));
    let mut native = words(&[4, split.len() as u32, 0]);
    native.extend(&split);
    let mut skin = words(&[4, 0x0002_0202, 0x0100]); // platform, 2 bones, 2 used, 2 weights, the used list
    skin.truncate(10);
    for _ in 0..2 {
        skin.extend(words(&[1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0f32].map(float)));
    }
    let ext = [
        chunk(0x50E, &words(&[1, 1, 3, 3, 0])),
        chunk(0x510, &chunk(1, &native)),
        chunk(0x116, &chunk(1, &skin)),
        chunk(0x253_F2F9, &words(&[1, 7, 8, 9])),
    ]
    .concat();
    let mut st = words(&[0x0100_000B, 1, 3, 1]);
    st.extend([0; 24]);
    let geo = [chunk(1, &st), chunk(8, &chunk(1, &words(&[0]))), chunk(3, &ext)].concat();
    let list = [chunk(1, &words(&[1])), chunk(0x0F, &geo)].concat();
    let out = ps2::ps2_to_pc(&chunk(0x10, &[chunk(1, &words(&[0, 0, 0])), chunk(0x1A, &list)].concat())).unwrap().data;

    let find = |kind: u32| out.windows(4).step_by(1).position(|w| w == kind.to_le_bytes());
    let at = find(0x116).expect("skin") + 12;
    assert_eq!(out[at..at + 6], [2, 2, 2, 0, 0, 1]);
    assert_eq!(out[at + 6..at + 18], [0, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0]);
    let w: Vec<f32> = out[at + 18..at + 66].chunks_exact(4).map(|b| f32::from_le_bytes(b.try_into().unwrap())).collect();
    assert_eq!(w, [1.0, 0.0, 0.0, 0.0, 0.75, 0.25, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0]);
    assert!(find(0x253_F2F9).is_none(), "the PS2 draws skinned models without night colours");
}

// Two materials whose PS2 order is not their number: the see-through one is drawn last (DECISIONS 143).
#[test]
fn pieces_stay_in_the_order_the_ps2_draws_them() {
    let mut split = words(&[0x3000_0002, 3, 0, 0x6D04_8000]);
    split.extend(words(&[0x6000_0001, 0, 0, 0]));
    split.extend(words(&[0x0400_0003, 0x1500_0000, 0, 0]));
    for p in [[0i16, 0, 0, 0], [1024, 0, 0, 0], [0, 1024, 0, 0], [30000, 30000, 30000, 0]] {
        split.extend(p.iter().flat_map(|c| c.to_le_bytes()));
    }
    let mut native = words(&[4]);
    for _ in 0..2 {
        native.extend(words(&[split.len() as u32, 0]));
        native.extend(&split);
    }
    let ext = [chunk(0x50E, &words(&[1, 2, 6, 3, 1, 3, 0])), chunk(0x510, &chunk(1, &native))].concat();
    let mut st = words(&[0x0100_0003, 2, 6, 1]);
    st.extend([0; 24]);
    let material = chunk(7, &[chunk(1, &words(&[0, 0xFFFF_FFFF, 0, 0, 0x3F80_0000, 0x3F80_0000, 0x3F80_0000])), chunk(3, &[])].concat());
    let materials = chunk(8, &[chunk(1, &words(&[2, u32::MAX, u32::MAX])), material.clone(), material].concat());
    let geo = [chunk(1, &st), materials, chunk(3, &ext)].concat();
    let list = [chunk(1, &words(&[1])), chunk(0x0F, &geo)].concat();
    let frame = words(&[1, 0x3F80_0000, 0, 0, 0, 0x3F80_0000, 0, 0, 0, 0x3F80_0000, 0, 0, 0, u32::MAX, 0]);
    let frames = chunk(0x0E, &[chunk(1, &frame), chunk(3, &[])].concat());
    let dff = chunk(0x10, &[chunk(1, &words(&[0, 0, 0])), frames, chunk(0x1A, &list)].concat());
    let order = |d: &[u8], index: usize| -> Vec<u32> {
        let at = d.windows(4).position(|w| w == 0x50Eu32.to_le_bytes()).expect("bin mesh") + 12;
        let word = |p: usize| u32::from_le_bytes(d[p..p + 4].try_into().unwrap());
        let mut p = at + 12;
        (0..word(at + 4))
            .map(|_| {
                let m = word(p + 4);
                p += 8 + index * word(p) as usize;
                m
            })
            .collect()
    };
    let pc = ps2::ps2_to_pc(&dff).unwrap().data;
    assert_eq!(order(&pc, 4), [1, 0]);
    let r = convert::pc_to_wdgl(&pc);
    assert!(r.ok, "{}", r.error);
    let mobile = r.data;
    assert_eq!(order(&mobile, 2), [1, 0]);
}
