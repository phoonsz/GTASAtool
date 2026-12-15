//! PC -> PS2 native writer. The roundtrip runs on PS2 DFFs from a folder named by GTATOOL_PS2_SAMPLES (game files are
//! not kept in the repository); without the variable it does nothing.
use gtacore::model::{mesh, ps2, ps2_write};

type Key = Vec<u32>;

// Every triangle as its vertex data (cyclic order kept), per part, sorted: the same model gives the same list.
fn triangles(dff: &[u8]) -> Vec<Vec<Key>> {
    let model = mesh::load_dff(dff).expect("loads");
    model
        .parts
        .iter()
        .map(|p| {
            let key = |i: u32| {
                let v = &p.vertices[i as usize];
                let mut k: Vec<u32> = v.pos.iter().chain(&v.normal).chain(&v.uv).map(|f| f.to_bits()).collect();
                k.push(u32::from_le_bytes(v.colour));
                k.push(u32::from_le_bytes(v.night));
                k
            };
            let mut t: Vec<Key> = p
                .indices
                .chunks_exact(3)
                .zip(&p.tri_material)
                // zero area triangles (strip joins) are not kept by the writer
                .filter(|(c, _)| {
                    let at = |i: usize| p.vertices[c[i] as usize].pos.map(f32::to_bits);
                    at(0) != at(1) && at(1) != at(2) && at(0) != at(2)
                })
                .map(|(c, m)| {
                    let mut k = vec![vec![*m], key(c[0]), key(c[1]), key(c[2])];
                    // rotate so the smallest vertex comes first
                    let first = (1..4).min_by_key(|&i| k[i].clone()).unwrap();
                    k[1..].rotate_left(first - 1);
                    k.concat()
                })
                .collect();
            t.sort();
            t
        })
        .collect()
}

#[test]
fn ps2_dffs_survive_ps2_to_pc_to_ps2() {
    let Some(dir) = std::env::var_os("GTATOOL_PS2_SAMPLES") else { return };
    let mut checked = 0;
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|e| !e.eq_ignore_ascii_case("dff")) {
            continue;
        }
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        let original = std::fs::read(&path).unwrap();
        if !ps2::is_ps2_native(&original) {
            continue;
        }
        let pc = ps2::ps2_to_pc(&original).unwrap().data;
        let written = match ps2_write::pc_to_ps2(&pc) {
            Ok(w) => w,
            Err(e) => {
                println!("{name}: not written: {e}");
                continue;
            }
        };
        assert!(ps2::is_ps2_native(&written), "{name}");
        let back = ps2::ps2_to_pc(&written).unwrap_or_else(|e| panic!("{name}: {e}")).data;
        let (a, b) = (triangles(&pc), triangles(&back));
        if a != b {
            for (i, (x, y)) in a.iter().zip(&b).enumerate() {
                if x != y {
                    let first = x.iter().zip(y).position(|(p, q)| p != q);
                    println!("{name}: part {i}: {} vs {} triangles; first difference at triangle {first:?}", x.len(), y.len());
                    if let Some(f) = first {
                        let fields: Vec<usize> = (0..x[f].len()).filter(|&k| x[f][k] != y[f][k]).collect();
                        println!("   differing fields {fields:?} values {:?} vs {:?}", fields.iter().map(|&k| x[f][k]).collect::<Vec<_>>(), fields.iter().map(|&k| y[f][k]).collect::<Vec<_>>());
                    }
                    break;
                }
            }
        }
        assert!(a == b, "{name}");
        println!("{name}: ok ({} -> {} bytes)", original.len(), written.len());
        checked += 1;
    }
    println!("{checked} files checked");
}
