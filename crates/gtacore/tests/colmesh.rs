//! The COL reader used by the 3D view (port of tests/test_colmesh.cpp).
use gtacore::model::colmesh::{load_col_models, Info};

fn put32(o: &mut Vec<u8>, v: u32) {
    o.extend(v.to_le_bytes());
}
fn put_f(o: &mut Vec<u8>, v: &[f32]) {
    v.iter().for_each(|f| o.extend(f.to_le_bytes()));
}

/// COL1 model with one box and one triangle.
fn col1_box() -> Vec<u8> {
    let mut body = Vec::new();
    put_f(&mut body, &[1.0, 0.0, 0.0, 0.0]); // bounds radius + centre
    put_f(&mut body, &[0.0; 6]); // min, max
    put32(&mut body, 0); // spheres
    put32(&mut body, 0); // unknown
    put32(&mut body, 1); // boxes
    put_f(&mut body, &[0.0, 0.0, 0.0, 1.0, 1.0, 1.0]);
    body.extend([0; 4]);
    put32(&mut body, 3); // vertices
    put_f(&mut body, &[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0]);
    put32(&mut body, 1); // faces
    [0, 1, 2].iter().for_each(|&i| put32(&mut body, i));
    body.extend([7, 0, 0, 0]);
    let mut out = b"COLL".to_vec();
    put32(&mut out, (22 + 2 + body.len()) as u32); // size counts name + id + body
    let mut name = [0u8; 22];
    name[0] = b'b';
    out.extend(name);
    out.extend(0u16.to_le_bytes());
    out.extend(body);
    out
}

#[test]
fn col1_box_and_face() {
    let mut info = Info::default();
    let models = load_col_models(&col1_box(), Some(&mut info)).unwrap();
    assert_eq!((info.models, models.len()), (1, 1));
    assert_eq!((models[0].faces, models[0].boxes), (1, 1));
    // one triangle from the face, 12 from the box
    assert_eq!(models[0].model.triangles, 13);
}

#[test]
fn rejects_files_without_a_col_model() {
    assert!(load_col_models(&[0x41; 64], None).is_err());
}

#[test]
fn truncated_model_is_a_warning_not_a_crash() {
    let mut b = col1_box();
    b.truncate(b.len() - 20);
    let mut info = Info::default();
    let result = load_col_models(&b, Some(&mut info));
    assert!(result.is_err() || !info.warnings.is_empty());
}
