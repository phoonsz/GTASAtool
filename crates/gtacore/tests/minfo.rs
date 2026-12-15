//! MINFO.BIN for a PS3 USRDIR with a mods folder (DECISIONS 99), from generated files.
use gtacore::data::minfo::{make_for_mods, make_for_mods_with, Outcome, SLOTS};
use std::fs;
use std::io::Write;

fn ver2(names: &[&str]) -> Vec<u8> {
    let mut out = b"VER2".to_vec();
    out.extend((names.len() as u32).to_le_bytes());
    for n in names {
        let mut e = [0u8; 32];
        e[8..8 + n.len()].copy_from_slice(n.as_bytes());
        out.extend(e);
    }
    out
}

/// A stored zip with these entries, as the PS3 .obb archives are.
fn stored_zip(files: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let (mut out, mut dir) = (Vec::new(), Vec::new());
    for (name, data) in files {
        let at = out.len() as u32;
        out.extend([0x50, 0x4B, 3, 4, 10, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        out.extend((data.len() as u32).to_le_bytes());
        out.extend((data.len() as u32).to_le_bytes());
        out.extend((name.len() as u16).to_le_bytes());
        out.extend([0, 0]);
        out.extend(name.as_bytes());
        out.extend(data);
        dir.extend([0x50, 0x4B, 1, 2, 10, 0, 10, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        dir.extend((data.len() as u32).to_le_bytes());
        dir.extend((data.len() as u32).to_le_bytes());
        dir.extend((name.len() as u16).to_le_bytes());
        dir.extend([0u8; 12]);
        dir.extend(at.to_le_bytes());
        dir.extend(name.as_bytes());
    }
    let dir_at = out.len() as u32;
    out.extend(&dir);
    out.extend([0x50, 0x4B, 5, 6, 0, 0, 0, 0]);
    out.extend((files.len() as u16).to_le_bytes());
    out.extend((files.len() as u16).to_le_bytes());
    out.extend((dir.len() as u32).to_le_bytes());
    out.extend(dir_at.to_le_bytes());
    out.extend([0, 0]);
    out
}

fn minfo_of(ids: &[u16]) -> Vec<u8> {
    let mut m: Vec<u8> = ids.iter().flat_map(|i| i.to_le_bytes()).collect();
    m.resize(SLOTS * 2, 0);
    m
}

#[test]
fn mods_folder_gets_its_own_minfo() {
    let usr = std::env::temp_dir().join(format!("minfo-mods-{}", std::process::id()));
    let _ = fs::remove_dir_all(&usr);
    fs::create_dir_all(&usr).unwrap();
    let ide = b"objs\n321, a, t, 100, 0\n322, b, t, 100, 0\nend\n".to_vec();
    let archive = stored_zip(&[
        ("data/default.dat", b"IDE DATA\\MAPS\\x.IDE\n".to_vec()),
        ("data/gta.dat", Vec::new()),
        ("data/maps/x.IDE", ide),
        ("texdb/gta3.img", ver2(&["a.dff", "a.txd"])),
        ("texdb/gta_int.img", ver2(&[])),
        ("texdb/cutscene.img", ver2(&["zz.dff"])),
        ("models/MINFO.BIN", minfo_of(&[321, 0xFFFF])),
    ]);
    fs::File::create(usr.join("PS3Data.obb")).unwrap().write_all(&archive).unwrap();

    // the game's own files: its own MINFO.BIN fits
    assert_eq!(make_for_mods(&usr, false).unwrap().0, Outcome::NotNeeded);
    assert_eq!(make_for_mods_with(&usr, true, true).unwrap().0, Outcome::Written); // --always, dry run: nothing on disk
    assert!(!usr.join("mods/models/MINFO.BIN").exists());
    assert!(!usr.join("mods/models/MINFO.BIN").exists());

    // a mods gta3.img with one more model: a mods MINFO.BIN is needed
    fs::create_dir_all(usr.join("mods/texdb")).unwrap();
    fs::write(usr.join("mods/texdb/gta3.img"), ver2(&["a.dff", "b.dff"])).unwrap();
    let (outcome, files) = make_for_mods(&usr, false).unwrap();
    assert_eq!(outcome, Outcome::Written);
    assert_eq!(files.from_mods, ["texdb/gta3.img"]);
    assert_eq!(fs::read(usr.join("mods/models/MINFO.BIN")).unwrap(), minfo_of(&[321, 322, 0xFFFF]));
    assert_eq!(make_for_mods(&usr, false).unwrap().0, Outcome::Unchanged);

    // an IDE in mods changes an id
    fs::create_dir_all(usr.join("mods/data/maps")).unwrap();
    fs::write(usr.join("mods/data/maps/x.IDE"), "objs\n321, a, t, 100, 0\n400, b, t, 100, 0\nend\n").unwrap();
    assert_eq!(make_for_mods(&usr, false).unwrap().0, Outcome::Written);
    assert_eq!(fs::read(usr.join("mods/models/MINFO.BIN")).unwrap(), minfo_of(&[321, 400, 0xFFFF]));
    assert_eq!(fs::read(usr.join("mods/models/MINFO.BIN.bak")).unwrap(), minfo_of(&[321, 322, 0xFFFF]));
    fs::remove_dir_all(&usr).unwrap();
}
