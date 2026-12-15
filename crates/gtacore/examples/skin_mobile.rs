//! cargo run --release -p gtacore --example skin_mobile -- IMG...
//! Skinned PC models: PC -> native mobile (pc_to_wdgl) -> PC, compared by drawn triangles.
use gtacore::archive::img;
use gtacore::model::{convert, mesh};
use std::collections::BTreeMap;
use std::path::Path;

fn tris(m: &mesh::Model) -> usize { m.parts.iter().map(|p| p.indices.len() / 3).sum() }
fn verts(m: &mesh::Model) -> usize { m.parts.iter().map(|p| p.vertices.len()).sum() }

fn main() {
    for arg in std::env::args().skip(1) {
        let a = img::Archive::load(Path::new(&arg)).unwrap();
        let (mut n, mut ok) = (0, 0);
        let mut errs: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for e in &a.entries {
            if !e.name.to_ascii_lowercase().ends_with(".dff") { continue; }
            let b = img::exact_bytes(e);
            if convert::classify_dff(&b) != convert::DffKind::PcSkinned { continue; }
            n += 1;
            let mut fail = |m: String| errs.entry(m).or_default().push(e.name.clone());
            let Ok(before) = mesh::load_dff(&b) else { fail("source".into()); continue };
            let w = convert::pc_to_wdgl(&b);
            if !w.ok { fail(format!("to native: {}", w.error)); continue; }
            let back = convert::wdgl_to_pc(&w.data);
            if !back.ok { fail(format!("back to PC: {}", back.error)); continue; }
            let Ok(after) = mesh::load_dff(&back.data) else { fail("read back".into()); continue };
            if tris(&before) != tris(&after) || verts(&before) != verts(&after) {
                fail(format!("differs (tris/verts)")); continue;
            }
            ok += 1;
        }
        println!("== {arg}: {n} skinned, {ok} ok");
        for (m, v) in errs { println!("  {m}: {} e.g. {:?}", v.len(), &v[..v.len().min(5)]); }
    }
}
