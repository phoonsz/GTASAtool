//! RenderWare checks, DFF conversion, the display mesh and the PC TXD reader (port of the Rw_*, Convert_*, Mesh_* and
//! Txd_* tests of tests/test_img.cpp).
mod common;
use common::*;
use gtacore::model::{convert, mesh, rw};
use gtacore::texture::{txd, ImageRGBA};

#[test]
fn valid_clump_passes_and_trailing_zeros_are_ignored() {
    let mut data = clump(64);
    data.resize(data.len() + 100, 0);
    let w = rw::check(&data);
    assert!(w.errors.is_empty());
    assert_eq!(w.top_level.len(), 1);
    assert_eq!(w.top_level[0].kind, rw::CLUMP);
    assert_eq!(w.end, 12 + 12 + 64);
}

#[test]
fn clump_larger_than_its_data_is_reported() {
    let mut data = clump(64);
    data.truncate(40);
    assert!(rw::check(&data).errors[0].contains("runs past its parent"));
}

#[test]
fn non_zero_trailing_bytes_are_reported() {
    let mut data = clump(8);
    data.push(1);
    let w = rw::check(&data);
    assert!(w.errors.is_empty() && !w.warnings.is_empty());
}

#[test]
fn exact_clump_has_no_overrun() {
    assert!(!rw::explain_clump_overrun(&clump(40)).overrun);
}

#[test]
fn wdgl_geometry_is_read_from_its_attribute_table() {
    let g = rw::read_wdgl_geometries(&wdgl_geometry(10, 0, false));
    assert_eq!(g.len(), 1);
    assert_eq!((g[0].vertices, g[0].attributes.len(), g[0].buffer_bytes), (10, 2, 4 + 48 + 160));
    assert!(g[0].readable && g[0].has_positions);
    assert_eq!((g[0].max_pos[0], g[0].min_pos[1]), (9.0, -2.0));
}

#[test]
fn wdgl_geometry_ignores_an_inflated_declared_size() {
    let g = rw::read_wdgl_geometries(&wdgl_geometry(10, 5000, false));
    assert!(g.len() == 1 && g[0].readable);
    assert_eq!(g[0].declared_bytes, g[0].buffer_bytes + 5000);
}

#[test]
fn wdgl_geometry_with_truncated_buffer_is_not_readable() {
    let g = rw::read_wdgl_geometries(&wdgl_geometry(10, 0, true));
    assert!(g.len() == 1 && !g[0].readable);
}

#[test]
fn wdgl_reader_finds_nothing_in_a_plain_clump() {
    assert!(rw::read_wdgl_geometries(&clump(40)).is_empty());
}

#[test]
fn shipped_native_layout_with_understated_sizes_is_not_a_warning() {
    // 0x510 declares 16 bytes less than the buffer it holds, as in the shipped gta_int.img files
    let w = rw::check(&chunk(0x10, &wdgl_geometry(10, 0xFFFFFFF0, false)));
    assert!(w.errors.is_empty() && w.warnings.is_empty());
    assert_eq!(w.notes.len(), 1);
}

#[test]
fn unreadable_native_buffer_keeps_its_warnings() {
    assert!(rw::check(&chunk(0x10, &wdgl_geometry(10, 0xFFFFFFF0, true))).notes.is_empty());
}

// The shipped native files declare their buffer from the geometry flags. The fixture has 3 UV sets in its flags but one
// stored: 4 vertices x 8 bytes.
#[test]
fn overrun_equal_to_the_flag_based_declared_size_is_explained() {
    let r = rw::explain_clump_overrun(&wdgl_clump(32, false));
    assert!(r.overrun && r.explained);
    assert_eq!((r.geometries, r.excess, r.predicted), (1, 32, 32));
}

// sandking.dff: float UVs (8 bytes a set) are counted at that size in the declared size, an overrun of 80.
#[test]
fn overrun_counts_float_uv_sets_at_their_real_size() {
    let with_float_uv = |inflate| {
        let mut d = wdgl_clump(inflate, false);
        let uv_desc = [1u8, 0, 0, 0, 3, 0, 0, 0]; // id 1, type 3 (short)
        let at = d.windows(8).position(|w| w == uv_desc).unwrap();
        d[at + 4] = 0; // type 0 (float)
        d
    };
    let r = rw::explain_clump_overrun(&with_float_uv(80));
    assert_eq!(r.predicted, 80);
    assert!(r.explained);
    assert!(!rw::explain_clump_overrun(&with_float_uv(32)).explained);
}

#[test]
fn overrun_of_any_other_amount_is_not_explained() {
    let r = rw::explain_clump_overrun(&wdgl_clump(40, false));
    assert!(r.overrun && !r.explained);
}

fn geometry_struct(d: &[u8]) -> usize {
    (0..d.len() - 40).find(|&p| at32(d, p) == 0x0F && at32(d, p + 12) == 0x01).unwrap() + 24
}

fn find_chunk(d: &[u8], kind: u32) -> Option<usize> {
    (12..d.len() - 12).find(|&p| at32(d, p) == kind && at32(d, p + 8) == 0x1803FFFF)
}

fn to_pc(d: &[u8]) -> Vec<u8> {
    let r = convert::wdgl_to_pc(d);
    assert!(r.ok, "{}", r.error);
    r.data
}

#[test]
fn wdgl_clump_becomes_pc_clump() {
    let r = convert::wdgl_to_pc(&wdgl_clump(500, false));
    assert!(r.ok);
    assert_eq!((r.geometries, r.vertices, r.triangles), (1, 4, 2));
    assert_eq!(r.textures, ["tex1"]);
    let w = rw::check(&r.data);
    assert!(w.errors.is_empty() && w.warnings.is_empty());
    assert_eq!(at32(&r.data, 4) as usize + 12, r.data.len()); // sizes are exact again
}

#[test]
fn pc_geometry_holds_the_same_vertices_uvs_colours_and_triangles() {
    let d = to_pc(&wdgl_clump(0, false));
    let s = geometry_struct(&d);
    let flags = at32(&d, s);
    assert_eq!(flags & 0x01000000, 0); // not native any more
    assert!(flags & 0x04 != 0 && flags & 0x08 != 0); // textured, prelit
    assert_eq!((flags >> 16) & 0xFF, 1);
    assert_eq!((at32(&d, s + 4), at32(&d, s + 8)), (2, 4));
    let mut p = s + 16;
    assert_eq!(at32(&d, p), 0xFF0080FF);
    p += 4 * 4;
    assert_eq!((at_f(&d, p + 8), at_f(&d, p + 12)), (1.0, 0.0)); // vertex 1: u = 512/512
    p += 4 * 8;
    // strip 0,1,2,3 -> triangles (0,1,2) and (2,1,3), each stored as (b, a, material, c)
    let stored: Vec<u16> = (0..8).map(|i| at16(&d, p + 2 * i)).collect();
    assert_eq!(stored[..4], [1, 0, 1, 2]);
    assert_eq!([stored[4], stored[5], stored[7]], [1, 2, 3]);
}

#[test]
fn keeps_the_plugin_chunks_and_rejects_pc_input() {
    let d = to_pc(&wdgl_clump(0, false));
    assert!(find_chunk(&d, 0x253F2F9).is_some());
    assert!(!convert::wdgl_to_pc(&d).ok);
}

#[test]
fn rejects_truncated_and_non_model_input() {
    let mut d = wdgl_clump(0, false);
    d.truncate(d.len() - 300);
    assert!(!convert::wdgl_to_pc(&d).ok);
    assert!(!convert::wdgl_to_pc(&clump(40)).ok);
}

#[test]
fn keeps_what_is_stored_when_the_file_ends_inside_the_vertex_buffer() {
    // cn2_ringking.dff
    let full = wdgl_clump(0, false);
    let mut saw_cut = false;
    for cut in 1..full.len() / 2 {
        let r = convert::wdgl_to_pc(&full[..full.len() - cut]); // must never panic, whatever the cut
        if r.warnings.iter().any(|w| w.contains("ends inside the vertex buffer")) {
            saw_cut = true;
            assert!(r.ok && r.vertices < 4);
            assert!(rw::check(&r.data).errors.is_empty());
        }
    }
    assert!(saw_cut);
}

#[test]
fn pc_to_mobile_keeps_geometry_after_a_round_trip() {
    let back = convert::pc_to_wdgl(&to_pc(&wdgl_clump(300, false)));
    assert!(back.ok);
    assert_eq!((back.vertices, back.triangles, back.textures.len()), (4, 2, 1));
    let w = rw::check(&back.data);
    assert!(w.errors.is_empty() && w.warnings.is_empty());
    let g = rw::read_wdgl_geometries(&back.data);
    assert!(g.len() == 1 && g[0].readable);
    assert_eq!((g[0].vertices, g[0].attributes.len()), (4, 4)); // the fixture has night colours
    assert_eq!(g[0].buffer_bytes - g[0].declared_bytes, 24 + 4 * 4); // short, as the game's own night models
    assert_eq!((g[0].max_pos[0], g[0].max_pos[1]), (2.0, 2.0));
    let s = geometry_struct(&back.data);
    let flags = at32(&back.data, s);
    assert!(flags & 0x01000000 != 0);
    assert_eq!((flags >> 16) & 0xFF, 1);
    assert_eq!((at32(&back.data, s + 4), at32(&back.data, s + 8)), (2, 4));
}

#[test]
fn pc_to_mobile_writes_fixed_point_uvs_and_triangle_lists() {
    let back = convert::pc_to_wdgl(&to_pc(&wdgl_clump(0, false)));
    assert!(back.ok);
    // bin mesh: flags 0 (list), one mesh, 6 indices, material 1
    let bm = find_chunk(&back.data, 0x50E).unwrap();
    let values: Vec<u32> = (3..8).map(|i| at32(&back.data, bm + 4 * i)).collect();
    assert_eq!(values, [0, 1, 6, 6, 1]);
    // UV of vertex 1 is (1.0, 0.0) -> shorts 512, 0 at offset 12 of the second vertex (stride 24)
    let buffer = find_chunk(&back.data, 0x510).unwrap() + 12 + 4 + 24 * 4;
    assert_eq!((at16(&back.data, buffer + 36), at16(&back.data, buffer + 38)), (512, 0));
}

// miku.dff: every triangle of the struct says material 0, the bin mesh holds the real split.
#[test]
fn pc_to_mobile_takes_materials_from_the_bin_mesh() {
    let mut pc = to_pc(&wdgl_clump(0, false));
    let triangles = geometry_struct(&pc) + 16 + 4 * 4 + 4 * 8;
    for t in 0..2 {
        pc[triangles + 8 * t + 4..triangles + 8 * t + 6].fill(0);
    }
    let back = convert::pc_to_wdgl(&pc);
    assert!(back.ok, "{}", back.error);
    let bm = find_chunk(&back.data, 0x50E).unwrap();
    let values: Vec<u32> = (3..8).map(|i| at32(&back.data, bm + 4 * i)).collect();
    assert_eq!(values, [0, 1, 6, 6, 1]); // one mesh of 6 indices, still material 1
}

#[test]
fn pc_to_mobile_rejects_mobile_input() {
    assert!(!convert::pc_to_wdgl(&wdgl_clump(0, false)).ok);
    assert!(!convert::pc_to_wdgl(&clump(40)).ok);
}

#[test]
fn pc_to_mobile_stores_out_of_range_uvs_as_float_and_reads_them_back() {
    let mut pc = to_pc(&wdgl_clump(0, false));
    let uv0 = geometry_struct(&pc) + 32;
    set32(&mut pc, uv0, 100.0f32.to_bits());
    let r = convert::pc_to_wdgl(&pc);
    assert!(r.ok);
    assert!(r.warnings.iter().any(|w| w.contains("stored as float")));
    let back = to_pc(&r.data);
    assert_eq!(at_f(&back, geometry_struct(&back) + 32), 100.0);
}

#[test]
fn pc_to_wdgl_trusts_an_exact_clump_size_even_when_the_file_ends_in_zeros() {
    let mut pc = to_pc(&wdgl_clump(0, false));
    pc.extend(chunk(0x03, &[0; 4]));
    let size = (pc.len() - 12) as u32;
    set32(&mut pc, 4, size);
    assert!(convert::pc_to_wdgl(&pc).ok);
}

struct Skin {
    bones: u8,
    used: u8,
    max_weights: u8,
    indices: Vec<u8>,
    weights: Vec<f32>,
    matrices: Vec<f32>,
}

/// The skin chunk (0x116) of the first geometry of a PC clump.
fn pc_skin(d: &[u8], verts: usize) -> Skin {
    let b = find_chunk(d, 0x116).unwrap() + 12;
    let (bones, used, max_weights) = (d[b], d[b + 1], d[b + 2]);
    let mut q = b + 4 + used as usize;
    let indices = d[q..q + verts * 4].to_vec();
    q += verts * 4;
    let weights = (0..verts * 4).map(|i| at_f(d, q + 4 * i)).collect();
    q += verts * 16;
    let matrices = (0..bones as usize * 16).map(|i| at_f(d, q + 4 * i)).collect();
    Skin { bones, used, max_weights, indices, weights, matrices }
}

#[test]
fn skinned_mobile_to_pc_keeps_weights_indices_and_matrices() {
    let s = pc_skin(&to_pc(&wdgl_clump(0, true)), 4);
    assert_eq!((s.bones, s.used, s.max_weights), (2, 2, 2));
    assert_eq!(s.indices[4..6], [0, 1]);
    assert!((s.weights[4] - 128.0 / 255.0).abs() < 1e-6);
    assert!((s.weights[9] - 1.0).abs() < 1e-6);
    assert_eq!(s.matrices.len(), 32);
    assert!((s.matrices[16 + 14] - 1.0).abs() < 1e-6);
    assert!((s.matrices[15] - 1.0).abs() < 1e-6); // padding column normalised
}

#[test]
fn skinned_round_trip_mobile_pc_mobile_is_stable() {
    let pc = to_pc(&wdgl_clump(0, true));
    let mobile = convert::pc_to_wdgl(&pc);
    assert!(mobile.ok);
    let (a, b) = (pc_skin(&pc, 4), pc_skin(&to_pc(&mobile.data), 4));
    assert_eq!(a.indices, b.indices);
    assert_eq!(a.matrices, b.matrices);
    assert!(a.weights.iter().zip(&b.weights).all(|(x, y)| (x - y).abs() < 1e-6));
}

#[test]
fn skinned_geometry_missing_its_skin_chunk_is_refused() {
    let mut d = wdgl_clump(0, true);
    // rename the skin chunk so the weights and indices have no bone matrices to go with
    let at = find_chunk(&d, 0x116).unwrap();
    d[at + 1] = 0x7F;
    assert!(!convert::wdgl_to_pc(&d).ok);
}

#[test]
fn prepare_for_target_decides_from_the_data() {
    use convert::{classify_dff, prepare_for_target, DffKind, PrepareOptions, Target};
    let native = wdgl_clump(0, false);
    let pc = to_pc(&native);
    let skinned_pc = to_pc(&wdgl_clump(0, true));
    assert_eq!(classify_dff(&native), DffKind::MobileNative);
    assert_eq!(classify_dff(&pc), DffKind::Pc);
    assert_eq!(classify_dff(&wdgl_clump(0, true)), DffKind::MobileNative);
    assert_eq!(classify_dff(&skinned_pc), DffKind::PcSkinned);
    assert_eq!(classify_dff(&[0; 40]), DffKind::NotADff);

    let run = |name: &str, data: &[u8], target| prepare_for_target(name, data, target, PrepareOptions::default());
    assert_eq!(run("a.dff", &native, Target::Pc).action, "converted to PC");
    assert_eq!(run("a.dff", &pc, Target::Pc).data, pc);
    let to_mobile = run("a.dff", &pc, Target::Mobile);
    assert!(to_mobile.ok);
    assert_eq!(classify_dff(&to_mobile.data), DffKind::MobileNative);
    assert_eq!(run("a.dff", &native, Target::Mobile).data, native);
    // skinned PC models stay PC style for mobile unless asked
    assert_eq!(run("p.dff", &skinned_pc, Target::Mobile).data, skinned_pc);
    let o = PrepareOptions { skinned_to_native: true, ..Default::default() };
    assert_eq!(classify_dff(&prepare_for_target("p.dff", &skinned_pc, Target::Mobile, o).data), DffKind::MobileNative);
    // other files are copied; a TXD for mobile gets a warning
    assert_eq!(run("x.ide", b"hi", Target::Mobile).data, b"hi");
    assert!(!run("x.txd", b"hi", Target::Mobile).warnings.is_empty());
    // a DFF that is not a model is refused
    assert!(!run("bad.dff", &[0; 40], Target::Pc).ok);
}

#[test]
fn mesh_loads_mobile_and_pc_models_the_same() {
    let mobile = mesh::load_dff(&wdgl_clump(0, false)).unwrap();
    let pc = mesh::load_dff(&to_pc(&wdgl_clump(0, false))).unwrap();
    assert!(mobile.from_mobile && !pc.from_mobile);
    assert_eq!((mobile.triangles, mobile.vertices), (pc.triangles, pc.vertices));
    assert!(mobile.triangles > 0 && pc.radius() > 0.0);
}

#[test]
fn mesh_rejects_files_that_are_not_models() {
    assert!(mesh::load_dff(&clump(40)).unwrap_err().contains("no geometry list"));
}

/// The background is a bluish grey (b = r + 6); model pixels are not.
fn model_pixels(i: &ImageRGBA) -> usize {
    i.pixels.chunks_exact(4).filter(|p| u32::from(p[2]) != u32::from(p[0]) + 6).count()
}

#[test]
fn software_render_draws_the_model_and_responds_to_the_camera() {
    let m = mesh::load_dff(&wdgl_clump(0, false)).unwrap();
    let mut o = mesh::RenderOptions { width: 64, height: 64, ..Default::default() };
    let near = mesh::render_software(&m, &o, None);
    assert!(near.valid());
    assert_eq!(near.width, 64);
    assert!(model_pixels(&near) > 5);
    o.camera.distance = 60.0;
    assert!(model_pixels(&mesh::render_software(&m, &o, None)) < model_pixels(&near));
}

fn grid_part(ox: f32, z: f32, n: usize) -> mesh::Part {
    let vertices =
        (0..n).map(|i| mesh::Vertex { pos: [ox + i as f32, (i % 3) as f32, z], ..Default::default() }).collect();
    mesh::Part { vertices, ..Default::default() }
}

#[test]
fn parts_on_top_of_each_other_are_flagged_and_the_first_one_wins() {
    let mut m = mesh::Model {
        // body, a copy of 30 of its vertices (the 'second chassis' case), one elsewhere, one shifted up
        parts: vec![grid_part(0.0, 0.0, 40), grid_part(0.0, 0.0, 30), grid_part(100.0, 0.0, 20), grid_part(0.0, 50.0, 40)],
        bounds_max: [100.0; 3],
        ..Default::default()
    };
    mesh::mark_duplicate_parts(&mut m);
    assert_eq!(m.parts.iter().map(|p| p.duplicate).collect::<Vec<_>>(), [false, true, false, false]);
    assert_eq!(m.duplicates, 1);

    // a part that only touches the body along a seam stays visible
    let mut seam = grid_part(0.0, 0.0, 10);
    for (i, v) in seam.vertices.iter_mut().enumerate().skip(3) {
        v.pos[2] = 25.0 + i as f32;
    }
    let mut s = mesh::Model { parts: vec![grid_part(0.0, 0.0, 40), seam], bounds_max: [100.0; 3], ..Default::default() };
    mesh::mark_duplicate_parts(&mut s);
    assert_eq!(s.duplicates, 0);
}

fn triangle_part(x: f32, name: &str, role: mesh::Role) -> mesh::Part {
    let vertices = [[x, -1.0], [x + 1.5, -1.0], [x + 0.75, 1.0]]
        .map(|q| mesh::Vertex { pos: [q[0], 0.0, q[1]], normal: [0.0, -1.0, 0.0], ..Default::default() });
    mesh::Part {
        vertices: vertices.to_vec(),
        indices: vec![0, 1, 2],
        tri_material: vec![0],
        materials: vec![mesh::Material::default()],
        name: name.into(),
        role,
        ..Default::default()
    }
}

#[test]
fn part_list_decides_what_is_drawn() {
    let m = mesh::Model {
        parts: vec![
            triangle_part(-3.0, "left", mesh::Role::Normal),
            triangle_part(2.0, "right_dam", mesh::Role::Damaged),
            triangle_part(-0.5, "mid_vlo", mesh::Role::LowDetail),
        ],
        bounds_min: [-3.0; 3],
        bounds_max: [3.0; 3],
        triangles: 3,
        ..Default::default()
    };
    assert_eq!(mesh::default_visible_parts(&m), [1, 0, 0]);

    let mut o = mesh::RenderOptions { width: 96, height: 96, ..Default::default() };
    o.camera.yaw = -std::f32::consts::FRAC_PI_2; // look along +y so the triangles face the viewer
    o.camera.pitch = 0.0;
    let lit = |o: &mesh::RenderOptions| model_pixels(&mesh::render_software(&m, o, None));
    let only_default = lit(&o);
    o.part_visible = vec![1, 1, 1];
    let all = lit(&o);
    o.part_visible = vec![0, 0, 0];
    let none = lit(&o);
    o.part_visible = vec![0, 1, 0];
    let damaged = lit(&o);
    assert!(only_default > 20 && all > only_default);
    assert_eq!(none, 0);
    assert!(damaged > 20 && damaged <= all);
}

#[allow(clippy::too_many_arguments)]
fn native_texture(name: &str, raster: u32, d3d: u32, w: u16, h: u16, depth: u8, props: u8, pixels: &[u8]) -> Vec<u8> {
    let mut st = words(&[9]);
    st.extend([0x32, 0x11, 0, 0]);
    let mut field = name.as_bytes().to_vec();
    field.resize(32, 0);
    st.extend(field);
    st.resize(72, 0);
    put32(&mut st, raster);
    put32(&mut st, d3d);
    put16(&mut st, w);
    put16(&mut st, h);
    st.extend([depth, 1, 4, props]);
    put32(&mut st, pixels.len() as u32);
    st.extend_from_slice(pixels);
    chunk(0x15, &[chunk(0x01, &st), chunk(0x03, &[])].concat())
}

fn txd_of(textures: &[Vec<u8>]) -> Vec<u8> {
    let mut st = Vec::new();
    put16(&mut st, textures.len() as u16);
    put16(&mut st, 2);
    let mut body = chunk(0x01, &st);
    textures.iter().for_each(|t| body.extend(t));
    body.extend(chunk(0x03, &[]));
    chunk(0x16, &body)
}

#[test]
fn txd_reads_8888_and_888_as_bgra_with_and_without_alpha() {
    let d = txd::read(&txd_of(&[
        native_texture("tex8888", 0x0500, 21, 2, 1, 32, 1, &[10, 20, 30, 40, 50, 60, 70, 80]),
        native_texture("tex888", 0x0600, 22, 2, 1, 32, 0, &[1, 2, 3, 0xEE, 4, 5, 6, 0xEE]),
    ]))
    .unwrap();
    assert_eq!(d.textures.len(), 2);
    let (a, b) = (&d.textures[0], &d.textures[1]);
    assert_eq!((a.name.as_str(), a.image.width, a.has_alpha), ("tex8888", 2, true));
    assert_eq!(a.image.pixels[..4], [30, 20, 10, 40]);
    assert_eq!(b.image.pixels[3], 255); // 888 has no alpha: the padding byte is ignored
    assert_eq!(b.image.pixels[4], 6);
    assert!(!b.has_alpha);
}

#[test]
fn txd_decodes_a_dxt1_block() {
    let block = [0x00, 0xF8, 0x1F, 0x00, 0, 0, 0, 0];
    let d = txd::read(&txd_of(&[native_texture("dxt", 0x0100, 0x31545844, 4, 4, 16, 8, &block)])).unwrap();
    assert_eq!(d.textures[0].image.pixels[..4], [255, 0, 0, 255]);
    assert_eq!(d.textures[0].image.pixels[4 * 15], 255);
}

#[test]
fn txd_rejects_what_it_cannot_read() {
    assert!(txd::read(&clump(40)).unwrap_err().contains("not a texture dictionary"));
    let cut = txd_of(&[native_texture("t", 0x0500, 21, 4, 4, 32, 1, &[0; 10])]);
    assert!(txd::read(&cut).unwrap_err().contains("shorter than the image needs"));
    let odd = txd_of(&[native_texture("t", 0x0500, 9999, 1, 1, 32, 1, &[0; 4])]);
    assert!(txd::read(&odd).unwrap_err().contains("unsupported Direct3D format"));
}

#[test]
fn uv_animation_dictionary_before_the_clump() {
    let prefix = chunk(0x2B, &[1, 0, 0, 0]);
    let data = [prefix.clone(), wdgl_clump(0, false)].concat();
    assert_eq!(convert::classify_dff(&data), convert::DffKind::MobileNative);
    let pc = convert::wdgl_to_pc(&data);
    assert!(pc.ok, "{}", pc.error);
    assert_eq!(pc.data[..prefix.len()], prefix[..]);
    assert_eq!(pc.data[prefix.len()..], convert::wdgl_to_pc(&wdgl_clump(0, false)).data[..]);
    let understated = [prefix.clone(), wdgl_clump(0, false)].concat();
    let problems = gtacore::ops::check_for_archive("a.dff", &understated, false, &Default::default(), None);
    assert!(problems.is_empty(), "{problems:?}");
    let mobile = convert::pc_to_wdgl(&pc.data);
    assert!(mobile.ok, "{}", mobile.error);
    assert_eq!(mobile.data[..prefix.len()], prefix[..]);
}

#[test]
fn breakable_plugin_that_declares_only_its_header() {
    // magic, then the 52-byte header (1 vertex, 1 triangle, 1 material), then 24 + 8 + 76 bytes of arrays.
    let mut data = words(&[1, 0, 1, 0, 0, 0, 1, 0, 0, 1, 0, 0, 0, 0]);
    data.resize(56 + 108, 0x11);
    let mut mobile = wdgl_clump(0, false);
    let night = mobile.windows(4).position(|w| w == 0x253F2F9u32.to_le_bytes()).unwrap();
    let at = night + 12 + at32(&mobile, night + 4) as usize;
    mobile.splice(at..at, [header(0x253F2FD, 52), data.clone()].concat());
    let r = convert::wdgl_to_pc(&mobile);
    assert!(r.ok, "{}", r.error);
    let out = r.data.windows(4).position(|w| w == 0x253F2FDu32.to_le_bytes()).unwrap();
    assert_eq!(at32(&r.data, out + 4) as usize, data.len());
    assert_eq!(r.data[out + 12..out + 12 + data.len()], data[..]);
    assert!(r.warnings.is_empty(), "{:?}", r.warnings);
}

#[test]
fn explained_overrun_is_not_reported_by_any_check() {
    let dff = wdgl_clump(32, false);
    assert!(gtacore::ops::is_explained_overrun(&dff));
    assert_eq!(gtacore::ops::check_render_ware(&dff).problems, 0);
    assert!(gtacore::ops::check_for_archive("a.dff", &dff, false, &Default::default(), None).is_empty());
}

#[test]
fn night_colours_can_be_shown_instead_of_day_colours() {
    let mut m = mesh::load_dff(&wdgl_clump(0, false)).unwrap();
    assert!(m.has_night());
    let day = m.parts[0].vertices[0].colour;
    m.show_night(true);
    m.show_night(true); // asking twice does not swap back
    assert_eq!(m.parts[0].vertices[0].colour, [0x10, 0x10, 0x10, 0xFF]);
    m.show_night(false);
    assert_eq!(m.parts[0].vertices[0].colour, day);
}

#[test]
fn a_healthy_mobile_archive_says_nothing_about_sizes() {
    let mut a = gtacore::archive::img::Archive::default();
    a.add("a.dff", wdgl_clump(32, false)).unwrap();
    let report = gtacore::ops::validate_archive(&a.build().unwrap());
    let text = format!("{:?}", report.lines.iter().map(|l| &l.text).collect::<Vec<_>>());
    assert_eq!((report.problems, report.warnings), (0, 0));
    assert!(!text.contains("claims"), "{text}");
}

#[test]
fn renaming_a_texture_changes_only_the_name() {
    use gtacore::model::rename::rename_textures;
    let name = |n: &str| vec![("TEX1".to_string(), n.to_string())];
    for model in [wdgl_clump(0, false), to_pc(&wdgl_clump(0, false))] {
        let longer = rename_textures(&model, &name("a_much_longer_name")).unwrap();
        assert_eq!(mesh::load_dff(&longer).unwrap().texture_names(), ["a_much_longer_name"]);
        assert_eq!(rename_textures(&longer, &[("a_much_longer_name".into(), "tex1".into())]).unwrap(), model);
        assert!(rename_textures(&model, &name("two words")).is_err());
        assert!(rename_textures(&model, &[("nothing".into(), "x".into())]).is_err());
    }
}

/// A real mobile model with night colours: converting it to PC and back must give attribute 6 and the same short sizes.
#[test]
fn keeps_night_colours_as_the_game_declares_them() {
    let Ok(path) = std::env::var("GTA_NIGHT_DFF") else { return };
    let original = std::fs::read(path).unwrap();
    let pc = convert::wdgl_to_pc(&original);
    assert!(pc.ok, "{}", pc.error);
    let back = convert::pc_to_wdgl(&pc.data);
    assert!(back.ok, "{}", back.error);
    let word = |d: &[u8], at: usize| u32::from_le_bytes(d[at..at + 4].try_into().unwrap());
    let native = |d: &[u8]| (0..d.len() - 16).find(|&i| word(d, i) == 0x510 && word(d, i + 8) == 0x1803FFFF).unwrap();
    let (a, b) = (native(&original), native(&back.data));
    assert_eq!(word(&original, a + 4), word(&back.data, b + 4), "declared size of the native chunk");
    assert_eq!(word(&original, a + 12), 4);
    assert_eq!(word(&back.data, b + 12), 4);
    let again = convert::wdgl_to_pc(&back.data);
    assert!(again.ok, "{}", again.error);
    assert_eq!(again.data.len(), pc.data.len());
    assert!(gtacore::model::mesh::load_dff(&back.data).unwrap().has_night());
}

#[test]
fn archive_check_accepts_short_night_sizes() {
    let mobile = convert::pc_to_wdgl(&to_pc(&wdgl_clump(0, false)));
    assert!(mobile.ok);
    let archive = gtacore::archive::img::Archive::default();
    let problems = gtacore::ops::check_for_archive("a.dff", &mobile.data, false, &archive, None);
    assert!(problems.is_empty(), "{problems:?}");
}

#[test]
fn file_origin_names_the_format() {
    use gtacore::ops::file_origin;
    let mobile = wdgl_clump(0, false);
    assert_eq!(file_origin("a.dff", &mobile), Some("Mobile / PS3"));
    assert_eq!(file_origin("a.dff", &to_pc(&mobile)), Some("PC format"));
    assert_eq!(file_origin("a.col", b"COL3...."), Some("COL3, shared by PC and PS3"));
    assert_eq!(file_origin("a.dat", b""), None);
}

#[test]
fn a_generated_model_written_for_the_ps2_reads_back_the_same() {
    use convert::{classify_dff, prepare_for_target, DffKind, PrepareOptions, Target};
    use gtacore::model::{mesh, ps2};
    for skinned in [false, true] {
        let native = wdgl_clump(0, skinned);
        let r = prepare_for_target("a.dff", &native, Target::Ps2, PrepareOptions::default());
        if !r.ok {
            // the fixture may lack something the writer needs (UVs, normals); say what, never a crash
            assert!(r.error.contains("not supported"), "{}", r.error);
            continue;
        }
        assert_eq!(r.action, "converted to PS2");
        assert_eq!(classify_dff(&r.data), DffKind::Ps2Native);
        let back = ps2::ps2_to_pc(&r.data).expect("reads back");
        let original = mesh::load_dff(&to_pc(&native)).expect("loads");
        assert_eq!(back.triangles, original.triangles);
        // already PS2: left alone
        let again = prepare_for_target("a.dff", &r.data, Target::Ps2, PrepareOptions::default());
        assert_eq!(again.data, r.data);
    }
}

// A PC geometry with a second UV set (the PS2 cars' env2 parts, sadler geometry 2) keeps that set in the bone weight
// attribute when asked (DECISIONS 95); by default it is dropped with a warning.
#[test]
fn pc_to_mobile_keeps_the_second_uv_set_in_the_weight_attribute_on_request() {
    use convert::{prepare_for_target, PrepareOptions, Target};
    let mut pc = to_pc(&wdgl_clump(0, false));
    let s = geometry_struct(&pc);
    let n = at32(&pc, s + 8) as usize;
    let uv1 = s + 16 + 4 * n; // after the prelit colours
    let flags = at32(&pc, s);
    set32(&mut pc, s, (flags & !0x00FF_0004) | 0x80 | (2 << 16));
    let second: Vec<u8> = (0..2 * n).flat_map(|i| (0.25 * i as f32 + 0.125).to_le_bytes()).collect();
    pc.splice(uv1 + 8 * n..uv1 + 8 * n, second);
    let grow = 8 * n as u32;
    let geometry = s - 24;
    let list = find_chunk(&pc, 0x1A).unwrap();
    for at in [4, list + 4, geometry + 4, geometry + 16] {
        let v = at32(&pc, at);
        set32(&mut pc, at, v + grow);
    }
    let plain = prepare_for_target("a.dff", &pc, Target::Mobile, PrepareOptions::default());
    assert!(plain.ok, "{}", plain.error);
    assert!(plain.warnings.iter().any(|w| w.contains("only the first of 2 UV sets")));
    let o = PrepareOptions { uv2_in_weights: true, ..Default::default() };
    let kept = prepare_for_target("a.dff", &pc, Target::Mobile, o);
    assert!(kept.ok, "{}", kept.error);
    assert!(!kept.warnings.iter().any(|w| w.contains("UV sets")));
    let g = gtacore::model::rw::read_wdgl_geometries(&kept.data);
    assert!(g.len() == 1 && g[0].readable);
    let nd = find_chunk(&kept.data, 0x510).unwrap() + 12;
    let count = at32(&kept.data, nd) as usize;
    let w = (0..count).map(|i| nd + 4 + 24 * i).find(|&d| at32(&kept.data, d) == 4).expect("weight attribute");
    assert_eq!((at32(&kept.data, w + 4), at32(&kept.data, w + 12)), (0, 2)); // float pair
    let (stride, off) = (at32(&kept.data, w + 16) as usize, at32(&kept.data, w + 20) as usize);
    let buffer = nd + 4 + 24 * count;
    for v in 0..n {
        for k in 0..2 {
            assert_eq!(at_f(&kept.data, buffer + stride * v + off + 4 * k), 0.25 * (2 * v + k) as f32 + 0.125);
        }
    }
    // mobile -> PC reads it back as the second UV set
    let back = to_pc(&kept.data);
    let bs = geometry_struct(&back);
    assert_eq!((at32(&back, bs) >> 16) & 0xFF, 2);
    assert!(at32(&back, bs) & 0x80 != 0);
    let uv2_back = bs + 16 + 4 * n + 8 * n;
    for i in 0..2 * n {
        assert_eq!(at_f(&back, uv2_back + 4 * i), 0.25 * i as f32 + 0.125);
    }
    // the option is not left on for the next conversion on this thread
    assert!(prepare_for_target("a.dff", &pc, Target::Mobile, PrepareOptions::default()).warnings.iter().any(|w| w.contains("UV sets")));
}

// ---- DECISIONS 120 ----

/// Inserts `extra` at `pos` and adds its length to every container chunk (clump, geometry list, geometry, struct)
/// that holds the position.
fn insert_in_chunks(d: &mut Vec<u8>, pos: usize, extra: &[u8]) {
    fn walk(d: &[u8], from: usize, to: usize, pos: usize, out: &mut Vec<usize>) {
        let mut p = from;
        while p + 12 <= to {
            let size = at32(d, p + 4) as usize;
            let end = p + 12 + size;
            if p < pos && pos <= end {
                out.push(p);
                if matches!(at32(d, p), 0x10 | 0x1A | 0x0F) {
                    walk(d, p + 12, end.min(to), pos, out);
                }
            }
            p = end;
        }
    }
    let mut headers = Vec::new();
    walk(d, 0, d.len(), pos, &mut headers);
    for h in headers {
        let size = at32(d, h + 4) + extra.len() as u32;
        set32(d, h + 4, size);
    }
    d.splice(pos..pos, extra.iter().copied());
}

#[test]
fn pc_to_mobile_keeps_morph_target_zero_and_says_the_others_are_dropped() {
    let mut pc = to_pc(&wdgl_clump(0, false));
    let s = geometry_struct(&pc);
    let struct_end = s + at32(&pc, s - 8) as usize;
    set32(&mut pc, s + 12, 3); // three morph targets
    let mut extra = Vec::new();
    for _ in 0..2 {
        extra.extend(words(&[0, 0, 0, 0, 1, 0]));
        for v in 0..4u32 {
            for f in [9.0f32 + v as f32, 9.0, 9.0] {
                put32(&mut extra, f.to_bits());
            }
        }
    }
    insert_in_chunks(&mut pc, struct_end, &extra);
    assert!(rw::check(&pc).errors.is_empty());
    let r = convert::pc_to_wdgl(&pc);
    assert!(r.ok, "{}", r.error);
    assert!(r.warnings.iter().any(|w| w.contains("2 morph target(s) after the first dropped")), "{:?}", r.warnings);
    // the vertices are the first target's: x from 0 to 2, not the 9s of the others
    let g = rw::read_wdgl_geometries(&r.data);
    assert_eq!((g[0].max_pos[0], g[0].max_pos[1]), (2.0, 2.0));
    assert_eq!(at32(&r.data, geometry_struct(&r.data) + 12), 1);
}

#[test]
fn wdgl_to_pc_keeps_a_collision_plugin_that_ends_in_zero_bytes() {
    // the clump extension of a vehicle holds the collision plugin; the last words of its COL body can be zero
    let mut d = wdgl_clump(0, false);
    let plugin = chunk(0x0253_F2FA, &[[1u8, 2, 3, 4], [0; 4], [0; 4], [0; 4]].concat());
    let ext = chunk(0x03, &plugin);
    d.extend(&ext);
    let size = (d.len() - 12) as u32;
    set32(&mut d, 4, size);
    let r = convert::wdgl_to_pc(&d);
    assert!(r.ok, "{}", r.error);
    let w = rw::check(&r.data);
    assert!(w.errors.is_empty() && w.warnings.is_empty(), "{:?} {:?}", w.errors, w.warnings);
    assert_eq!(&r.data[r.data.len() - 16..], &[[1u8, 2, 3, 4], [0; 4], [0; 4], [0; 4]].concat()[..]);
}

// Three UV sets (int_boxing07, range_main, int_rest_main of the PC gta_int.img): the PS2 geometry holds two, so the
// first two are written and the third is dropped with a warning (DECISIONS 120).
#[test]
fn pc_to_ps2_keeps_two_of_three_uv_sets_and_says_so() {
    use convert::{prepare_for_target, PrepareOptions, Target};
    let mut pc = to_pc(&wdgl_clump(0, false));
    let s = geometry_struct(&pc);
    let n = at32(&pc, s + 8) as usize;
    let uv1 = s + 16 + 4 * n;
    let flags = at32(&pc, s);
    set32(&mut pc, s, (flags & !0x00FF_0004) | 0x80 | (3 << 16));
    let extra: Vec<u8> = (0..4 * n).flat_map(|i| (0.25 * i as f32 + 0.125).to_le_bytes()).collect();
    pc.splice(uv1 + 8 * n..uv1 + 8 * n, extra);
    let grow = 16 * n as u32;
    let geometry = s - 24;
    let list = find_chunk(&pc, 0x1A).unwrap();
    for at in [4, list + 4, geometry + 4, geometry + 16] {
        let v = at32(&pc, at);
        set32(&mut pc, at, v + grow);
    }
    let r = prepare_for_target("a.dff", &pc, Target::Ps2, PrepareOptions::default());
    assert!(r.ok, "{}", r.error);
    assert!(r.warnings.iter().any(|w| w.contains("3 UV sets: only the first two are written")), "{:?}", r.warnings);
    let back = gtacore::model::ps2::ps2_to_pc(&r.data).expect("reads back");
    assert_eq!(back.triangles, 2);
}
