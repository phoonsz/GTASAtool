//! models/CINFO.BIN computed from a generated mini game (DECISIONS 110): a COL file with two models, a text IPL that
//! places the LOD, a streamed IPL that places the model with that LOD.
use gtacore::data::cinfo::{compute, Cinfo};
use std::collections::HashMap;
use std::io::Cursor;

fn col3(name: &str, id: u16, min: [f32; 3], max: [f32; 3], volumes: bool) -> Vec<u8> {
    let mut b = b"COL3".to_vec();
    b.extend((24u32 + 72).to_le_bytes());
    let mut n = name.as_bytes().to_vec();
    n.resize(22, 0);
    b.extend(n);
    b.extend(id.to_le_bytes());
    for v in min.iter().chain(&max) {
        b.extend(v.to_le_bytes());
    }
    for v in [0.0f32, 0.0, 0.0, 2.0] {
        b.extend(v.to_le_bytes()); // centre, radius
    }
    let mut body = vec![0u8; 72 - 40];
    body[48 - 40] = if volumes { 2 } else { 0 };
    b.extend(body);
    b
}

fn image(entries: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let mut out = b"VER2".to_vec();
    out.extend((entries.len() as u32).to_le_bytes());
    for (i, (n, _)) in entries.iter().enumerate() {
        let mut e = [0u8; 32];
        e[0..4].copy_from_slice(&(1 + i as u32).to_le_bytes());
        e[4..6].copy_from_slice(&1u16.to_le_bytes());
        e[8..8 + n.len()].copy_from_slice(n.as_bytes());
        out.extend(e);
    }
    for (_, d) in entries {
        out.resize((out.len() / 2048 + 1) * 2048, 0);
        out.extend(d);
    }
    out.resize(out.len().next_multiple_of(2048), 0);
    out
}

fn binary_ipl(model: u32, pos: [f32; 3], lod: i32) -> Vec<u8> {
    let mut b = b"bnry".to_vec();
    b.extend(1u16.to_le_bytes());
    b.resize(28, 0);
    b.extend(76u32.to_le_bytes());
    b.resize(76, 0);
    for v in pos.iter().chain(&[0.0f32, 0.0, 0.0, 1.0]) {
        b.extend(v.to_le_bytes());
    }
    b.extend(model.to_le_bytes());
    b.extend(0u32.to_le_bytes());
    b.extend(lod.to_le_bytes());
    b
}

fn files() -> HashMap<String, Vec<u8>> {
    let mut f = HashMap::new();
    f.insert("data/default.dat".into(), b"IDE DATA\\a.IDE\r\n".to_vec());
    f.insert("data/gta.dat".into(), b"IPL DATA\\MAPS\\a.IPL\r\n".to_vec());
    f.insert("data/a.ide".into(), b"objs\r\n100, house, t, 299, 0\r\n101, lodhouse, t, 1000, 0\r\nend\r\n".to_vec());
    f.insert("data/maps/a.ipl".into(), b"inst\r\n101, lodhouse, 0, 10, 20, 5, 0, 0, 0, 1, -1\r\nend\r\n".to_vec());
    let col = [col3("house", 100, [-1.0, -1.0, -1.0], [1.0, 1.0, 1.0], true), col3("lodhouse", 101, [-1.0, -1.0, -1.0], [1.0, 1.0, 1.0], true)].concat();
    f.insert("texdb/gta3.img".into(), image(&[("a_1.col", col), ("a_stream0.ipl", binary_ipl(100, [11.0, 21.0, 5.0], 0))]));
    f
}

fn run(f: HashMap<String, Vec<u8>>) -> gtacore::data::cinfo::Computed {
    compute(&mut |n: &str| Ok(f.get(n).map(|b| Box::new(Cursor::new(b.clone())) as Box<dyn std::io::Read>))).unwrap()
}

#[test]
fn mini_game_gives_the_records_the_game_would_cache() {
    let c = run(files()).cinfo;
    assert_eq!(c.col_items.len(), 2);
    assert_eq!((c.col_items[0].model, c.col_items[0].level, c.col_items[0].has_volumes), (100, 1, 1));
    assert_eq!(c.col_items[1].model, 101);
    assert_eq!(c.col_items[0].bounds, [-1.0, -1.0, -1.0, 1.0, 1.0, 1.0, 0.0, 0.0, 0.0, 2.0]);
    assert_eq!(c.sections, vec![1]);
    // the model of 299 metres makes the IPL large (350 metres of margin); the streamed placement (list index 1, after the one text placement) has the LOD at 0, which has one child
    // and a collision model of its own: its collision is shared
    assert_eq!(c.ipl_items.len(), 1);
    let i = &c.ipl_items[0];
    assert_eq!((i.index, i.lod_index, i.model, i.lod_model, i.actions), (1, 0, 100, 101, 2));
    let d = &c.ipl_defs[1];
    assert_eq!(d.name_str(), "a_stream0");
    assert_eq!(d.bb, [-340.0, 372.0, 362.0, -330.0]);
    assert_eq!((d.first_building, d.last_building, d.first_dummy, d.last_dummy), (1, 1, 32767, -32768));
    assert_eq!((d.static_ipl_index, d.flags), (0, [0, 0, 0, 0, 0, 1]));
    assert_eq!(c.ipl_defs[0], gtacore::data::cinfo::IplDef::unset());
    assert_eq!(c.col_defs.len(), 1);
    assert_eq!((c.col_defs[0].bb, c.col_defs[0].first_model, c.col_defs[0].last_model), ([-111.0, 142.0, 132.0, -101.0], 100, 101));
}

#[test]
fn file_round_trip_and_comparison() {
    let c = run(files()).cinfo;
    let bytes = c.to_bytes();
    assert_eq!(Cinfo::parse(&bytes).unwrap(), c);
    assert_eq!(Cinfo::parse(&bytes).unwrap().to_bytes(), bytes);
    let mut other = c.clone();
    other.ipl_items[0].actions = 3;
    let diffs = gtacore::data::cinfo::compare(&c, &other);
    assert!(diffs.iter().find(|d| d.table == "collision items").unwrap().identical());
    let d = diffs.iter().find(|d| d.table == "IPL items").unwrap();
    assert_eq!(d.different, 1);
    assert!(d.first.as_ref().unwrap().contains("record 0"));
}

#[test]
fn game_build_writes_cinfo_next_to_minfo() {
    let usr = std::env::temp_dir().join(format!("cinfo-build-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&usr);
    for (n, b) in files() {
        let p = usr.join(&n);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, b).unwrap();
    }
    let mods = usr.join("out").join("mods");
    let text = gtacore::import::build::write_cinfo(&usr, &mods).unwrap();
    assert!(text.contains("written"), "{text}");
    let written = std::fs::read(mods.join("models").join("CINFO.BIN")).unwrap();
    assert_eq!(written, run(files()).cinfo.to_bytes());
    let _ = std::fs::remove_dir_all(&usr);
}

#[test]
fn mods_img_entry_replaces_the_collision_file() {
    // patch modsimg (DECISIONS 121): a_1.col of mods/MODS.IMG is read instead of the one in gta3.img
    let mut f = files();
    let big = [col3("house", 100, [-3.0, -3.0, -3.0], [3.0, 3.0, 3.0], false), col3("lodhouse", 101, [-1.0, -1.0, -1.0], [1.0, 1.0, 1.0], true)].concat();
    f.insert("mods/mods.img".into(), image(&[("A_1.COL", big)]));
    let c = run(f).cinfo;
    assert_eq!(c.col_items[0].bounds[..6], [-3.0, -3.0, -3.0, 3.0, 3.0, 3.0]);
    assert_eq!(c.col_items[0].has_volumes, 0);
    assert_eq!(c.col_items.len(), 2);
    // without it, the same as before
    assert_eq!(run(files()).cinfo.col_items[0].bounds[..6], [-1.0, -1.0, -1.0, 1.0, 1.0, 1.0]);
}
