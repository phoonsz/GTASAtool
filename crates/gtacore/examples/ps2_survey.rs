//! Survey: every DFF of the given IMGs written for the PS2 and read back.
//! cargo run --release -p gtacore --example ps2_survey -- IMG...
//! PS2 IMGs: every model must convert to PC, be written again and read back with the same triangles.
//! PC and PS3 IMGs: every model is converted to PS2 (`Target::Ps2`) and read back.
use gtacore::archive::img;
use gtacore::model::{convert, mesh, ps2};
use std::collections::BTreeMap;
use std::path::Path;

// Triangles that draw something: two corners at one place make a zero area triangle (strip joins), which the writer drops.
fn drawn(m: &mesh::Model) -> usize {
    m.parts
        .iter()
        .flat_map(|p| p.indices.chunks_exact(3).map(move |t| (p, t)))
        .filter(|(p, t)| {
            let at = |i: usize| p.vertices[t[i] as usize].pos.map(f32::to_bits);
            at(0) != at(1) && at(1) != at(2) && at(0) != at(2)
        })
        .count()
}

// Per part: the sum of the triangle normals weighted by area and the total area. A triangle written with the wrong
// winding changes the sum, so this catches flips that a triangle count cannot.
fn orientation(m: &mesh::Model) -> Vec<([f64; 3], f64, f64)> {
    m.parts
        .iter()
        .map(|p| {
            let (mut sum, mut area, mut slack) = ([0.0f64; 3], 0.0f64, 0.0f64);
            for t in p.indices.chunks_exact(3) {
                let v = |i: usize| p.vertices[t[i] as usize].pos.map(f64::from);
                let (a, b, c) = (v(0), v(1), v(2));
                let (u, w) = ([b[0] - a[0], b[1] - a[1], b[2] - a[2]], [c[0] - a[0], c[1] - a[1], c[2] - a[2]]);
                let n = [u[1] * w[2] - u[2] * w[1], u[2] * w[0] - u[0] * w[2], u[0] * w[1] - u[1] * w[0]];
                for k in 0..3 {
                    sum[k] += n[k];
                }
                area += (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
                // rounding the positions to 1/1024 moves a cross product by about its edge lengths times that
                slack += ((u[0] * u[0] + u[1] * u[1] + u[2] * u[2]).sqrt() + (w[0] * w[0] + w[1] * w[1] + w[2] * w[2]).sqrt()) * 4.0 / 1024.0;
            }
            (sum, area, slack)
        })
        .collect()
}

fn same_orientation(a: &mesh::Model, b: &mesh::Model) -> bool {
    let (x, y) = (orientation(a), orientation(b));
    x.len() == y.len()
        && x.iter().zip(&y).all(|((s, area, slack), (t, area2, slack2))| {
            let tolerance = 2e-3 * area.max(*area2) + slack.max(*slack2) + 1e-9;
            (0..3).all(|k| (s[k] - t[k]).abs() <= tolerance)
        })
}

fn main() {
    let mut total = 0usize;
    let mut buckets: BTreeMap<(usize, bool), usize> = BTreeMap::new();
    let (mut id_same, mut id_diff) = (0usize, 0usize);
    let mut id_miss: BTreeMap<String, usize> = BTreeMap::new();
    let (mut same, mut mine_float, mut mine_16, mut lost_precision) = (0usize, 0usize, 0usize, 0usize);
    for arg in std::env::args().skip(1) {
        let archive = match img::Archive::load(Path::new(&arg)) {
            Ok(a) => a,
            Err(e) => {
                println!("{arg}: {e}");
                continue;
            }
        };
        let (mut ok, mut skipped) = (0, 0);
        let mut errors: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut kinds: BTreeMap<String, usize> = BTreeMap::new();
        for e in &archive.entries {
            if !e.name.to_ascii_lowercase().ends_with(".dff") {
                continue;
            }
            total += 1;
            let bytes = img::exact_bytes(e);
            let kind = convert::classify_dff(&bytes);
            *kinds.entry(format!("{kind:?}")).or_default() += 1;
            let mut fail = |what: &str, msg: String| {
                errors.entry(format!("{what}: {msg}")).or_default().push(e.name.clone());
            };
            // the model as PC, the form every comparison starts from
            let pc = match kind {
                convert::DffKind::NotADff => {
                    fail("not a model", String::new());
                    continue;
                }
                convert::DffKind::Ps2Native => match ps2::ps2_to_pc(&bytes) {
                    Ok(c) => c.data,
                    Err(m) => {
                        fail("PS2 -> PC", m);
                        continue;
                    }
                },
                convert::DffKind::MobileNative => {
                    let r = convert::wdgl_to_pc(&bytes);
                    if !r.ok {
                        fail("mobile -> PC", r.error);
                        continue;
                    }
                    r.data
                }
                _ => bytes.clone(),
            };
            if kind == convert::DffKind::Ps2Native {
                let (orig, mine) = (gtacore::model::ps2_write::original_pipelines(&bytes), gtacore::model::ps2_write::chosen_pipelines(&pc));
                let ext = gtacore::model::ps2_write::extents(&pc);
                for (gi, o) in orig.iter().enumerate() {
                    if let Some(x) = ext.get(gi) {
                        let b = [0.1f32, 0.25, 0.5, 1.0, 2.0, 4.0, 8.0, 16.0, 32.0, 64.0, 1e9].iter().position(|&l| *x < l).unwrap_or(10);
                        *buckets.entry((b, *o)).or_default() += 1;
                    }
                }
                for (o, m) in orig.iter().zip(&mine) {
                    if o == m {
                        same += 1;
                    } else if *m {
                        mine_float += 1; // the game used 16 bit, the writer floats: bigger file, nothing lost
                    } else {
                        mine_16 += 1; // the game used float, the writer 16 bit: precision the game kept
                        lost_precision += 1;
                    }
                }
            }
            if kind == convert::DffKind::Ps2Native {
                let orig = gtacore::model::ps2_write::original_material_ids(&bytes);
                let mine = gtacore::model::ps2_write::chosen_material_ids(&pc);
                let pipes = (gtacore::model::ps2_write::original_pipelines(&bytes), gtacore::model::ps2_write::chosen_pipelines(&pc));
                for (gi, (o, m)) in orig.iter().zip(&mine).enumerate() {
                    // only where the game and the writer chose the same pipeline: the ids mean something then
                    if pipes.0.get(gi) != pipes.1.get(gi) {
                        continue;
                    }
                    for (a, b) in o.iter().zip(m) {
                        if a == b {
                            id_same += 1;
                        } else {
                            id_diff += 1;
                            *id_miss.entry(format!("game {:x?} writer {:x?}", a.map(|x| x & 0xff), b.map(|x| x & 0xff))).or_default() += 1;
                        }
                    }
                }
            }
            let Ok(before) = mesh::load_dff(&pc) else {
                fail("source does not load", String::new());
                skipped += 1;
                continue;
            };
            let written = convert::prepare_for_target(&e.name, &bytes, convert::Target::Ps2, convert::PrepareOptions::default());
            if !written.ok {
                fail("to PS2", written.error);
                continue;
            }
            let data = if kind == convert::DffKind::Ps2Native {
                // already PS2: write the converted PC form again, which is the writer's own test
                match gtacore::model::ps2_write::pc_to_ps2(&pc) {
                    Ok(d) => d,
                    Err(m) => {
                        fail("PC -> PS2 (from a PS2 model)", m);
                        continue;
                    }
                }
            } else {
                written.data
            };
            if !ps2::is_ps2_native(&data) {
                fail("output is not PS2 native", String::new());
                continue;
            }
            let back = match ps2::ps2_to_pc(&data) {
                Ok(c) => c.data,
                Err(m) => {
                    fail("reads back", m);
                    continue;
                }
            };
            match mesh::load_dff(&back) {
                Ok(after) if drawn(&after) == drawn(&before) && after.parts.len() == before.parts.len() && same_orientation(&before, &after) => ok += 1,
                Ok(after) if drawn(&after) == drawn(&before) && after.parts.len() == before.parts.len() => fail("faces turned the other way", String::new()),
                Ok(after) => fail("differs", format!("{} drawn triangles in {} parts became {} in {}", drawn(&before), before.parts.len(), drawn(&after), after.parts.len())),
                Err(m) => fail("read back does not load", m),
            }
        }
        println!("== {arg}: {ok} ok, {} failed, {skipped} not comparable; kinds {kinds:?}", errors.values().map(Vec::len).sum::<usize>());
        for (msg, names) in &errors {
            println!("   {} x  {msg}   e.g. {}", names.len(), names.iter().take(4).cloned().collect::<Vec<_>>().join(", "));
        }
    }
    println!("{total} DFFs looked at");
    for b in 0..11 {
        println!("extent bucket {b}: game 16 bit {}, game float {}", buckets.get(&(b, false)).unwrap_or(&0), buckets.get(&(b, true)).unwrap_or(&0));
    }
    println!("material pipeline ids against the game's own files: same {id_same}, different {id_diff}");
    let mut miss: Vec<_> = id_miss.into_iter().collect();
    miss.sort_by_key(|m| std::cmp::Reverse(m.1));
    for (k, n) in miss.iter().take(12) {
        println!("   {n} x {k}");
    }
    println!("pipeline choice against the game's own files (per geometry): same {same}, writer uses float where the game used 16 bit {mine_float}, writer uses 16 bit where the game used float {mine_16} ({lost_precision})");
}
