//! USRDIR/mods/MODS.IMG for the EBOOT patch modsimg (DECISIONS 121), from generated files.
use gtacore::archive::modsimg::{build, directory_names, entries, targets, GAME_IMAGES};
use gtacore::data::minfo::GameFiles;
use std::fs;
use std::io::{Cursor, Read};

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

fn dirs() -> Vec<(String, Vec<String>)> {
    let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
    vec![
        ("texdb/gta3.img".into(), s(&["INFERNUS.DFF", "ped.ifp", "player.dff"])),
        ("texdb/player.img".into(), s(&["player.dff", "torso.dff"])),
        ("anim/anim.img".into(), s(&["ped.ifp", "onlyanim.ifp"])),
        ("anim/cuts.img".into(), s(&["intro1a.cut", "intro1a.dat"])),
    ]
}

#[test]
fn names_are_read_from_the_directory_only() {
    let names = directory_names(&mut Cursor::new(ver2(&["a.dff", "LONGNAME_23_CHARS_X.txd"])), "x").unwrap();
    assert_eq!(names, vec!["a.dff", "LONGNAME_23_CHARS_X.txd"]);
    assert!(directory_names(&mut Cursor::new(b"VER1\0\0\0\0".to_vec()), "x").is_err());
    assert_eq!(GAME_IMAGES.len(), 8);
}

#[test]
fn each_file_reports_the_archives_it_replaces() {
    let n = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
    let t = targets(&n(&["infernus.dff", "Player.dff", "ped.ifp", "onlyanim.ifp", "intro1a.dat", "intro1a.cut", "new.dff"]), &dirs());
    assert_eq!(t[0].images, vec!["texdb/gta3.img"]);
    assert_eq!(t[0].unused, None);
    assert_eq!(t[1].images, vec!["texdb/gta3.img", "texdb/player.img"]);
    assert_eq!(t[2].unused, None); // also in gta3.img, where the game streams it from
    assert!(t[3].unused.as_deref().unwrap().contains("never reads"));
    assert!(t[4].unused.as_deref().unwrap().contains("mods/anim/cuts/intro1a.dat"));
    assert_eq!((t[5].images.clone(), t[5].unused.clone()), (vec!["anim/cuts.img".to_string()], None));
    assert!(t[6].images.is_empty() && t[6].unused.is_some());
}

#[test]
fn archive_holds_only_the_files_and_refuses_unknown_names() {
    let files = vec![("infernus.dff".to_string(), vec![7u8; 3000]), ("torso.dff".to_string(), vec![1u8; 10])];
    let (bytes, t) = build(&files, &dirs(), false).unwrap();
    assert_eq!(&bytes[2048..2048 + 3000], &[7u8; 3000][..]);
    assert_eq!(bytes.len(), 4 * 2048);
    let e = entries(&mut Cursor::new(bytes)).unwrap();
    assert_eq!((e[0].0.as_str(), e[0].1, e[0].2), ("infernus.dff", 1, 2));
    assert_eq!((e[1].1, e[1].2), (3, 1));
    assert_eq!(t[1].images, vec!["texdb/player.img"]);

    let unknown = vec![("brandnew.dff".to_string(), vec![1u8; 4])];
    assert!(build(&unknown, &dirs(), false).unwrap_err().contains("brandnew.dff"));
    assert!(build(&unknown, &dirs(), true).is_ok());
    let long = vec![("a_name_of_24_characters_.dff".to_string(), vec![1u8; 4])];
    assert!(build(&long, &dirs(), true).is_err());
    let twice = vec![("a.dff".to_string(), vec![1u8]), ("A.DFF".to_string(), vec![2u8])];
    assert!(build(&twice, &dirs(), true).is_err());
}

#[test]
fn game_files_open_mods_img_from_the_mods_folder() {
    let usr = std::env::temp_dir().join(format!("modsimg-usr-{}", std::process::id()));
    let _ = fs::remove_dir_all(&usr);
    fs::create_dir_all(usr.join("mods")).unwrap();
    let mut g = GameFiles::new(&usr).unwrap();
    assert!(g.open("mods/mods.img").unwrap().is_none());
    fs::write(usr.join("mods").join("Mods.img"), ver2(&["a.dff"])).unwrap();
    let mut g = GameFiles::new(&usr).unwrap();
    let mut b = Vec::new();
    g.open("mods/mods.img").unwrap().unwrap().read_to_end(&mut b).unwrap();
    assert_eq!(b, ver2(&["a.dff"]));
    assert_eq!(g.wrong_case.len(), 1); // the patch opens mods/MODS.IMG exactly
    assert!(g.original("mods/mods.img").unwrap().is_none());
    let _ = fs::remove_dir_all(&usr);
}
