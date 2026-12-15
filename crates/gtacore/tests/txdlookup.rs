//! The IDE map that gives a model's texture dictionary, finding that dictionary in an IMG without loading the archive,
//! and the texture check (port of tests/test_txdlookup.cpp).
use gtacore::archive::img::Archive;
use gtacore::model::mesh;
use gtacore::texture::{lookup, txd, ImageRGBA};
use std::fs;
use std::path::{Path, PathBuf};

fn temp(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("gtatools_rs_{}_{name}", std::process::id()))
}

fn img_with(entry: &str, bytes: usize, file: &Path) {
    let mut a = Archive::default();
    a.add(entry, vec![0x5A; bytes]).unwrap();
    fs::write(file, a.build().unwrap()).unwrap();
}

#[test]
fn ide_gives_the_dictionary_of_each_model() {
    let mut ide = lookup::IdeMap::default();
    ide.add_text("objs\n17471, cuntybitx, cuntwlandse, 299, 0\n17472, Lamp01, Lamp_TXD, 300, 0\nend\n", "countryW.ide");
    assert_eq!(ide.txd_for("cuntybitx"), "cuntwlandse");
    assert_eq!(ide.txd_for("CUNTYBITX"), "cuntwlandse"); // lookup ignores case
    assert_eq!(ide.txd_for("lamp01"), "lamp_txd");
    assert_eq!(ide.txd_for("unknown"), "");
    assert_eq!(ide.models(), 2);
}

#[test]
fn only_object_sections_are_read() {
    let mut ide = lookup::IdeMap::default();
    ide.add_text("2dfx\n1, 2, 3, 4\nend\nobjs\n1, real, realtxd, 1\nend\npath\n5, notmodel, notxd\nend\n", "mixed.ide");
    assert_eq!(ide.txd_for("real"), "realtxd");
    assert_eq!(ide.txd_for("notmodel"), "");
    assert_eq!(ide.models(), 1);
}

#[test]
fn first_entry_wins_and_conflicts_are_counted() {
    let mut ide = lookup::IdeMap::default();
    ide.add_text("objs\n1, m, first, 1\nend\n", "a.ide");
    ide.add_text("objs\n2, m, second, 1\n3, m, first, 1\nend\n", "b.ide");
    assert_eq!(ide.txd_for("m"), "first");
    assert_eq!(ide.conflicts(), 1); // "second" disagrees; the repeated "first" does not count
}

#[test]
fn model_key_drops_the_extension_and_case() {
    assert_eq!(lookup::model_key("CuntyBitX.DFF"), "cuntybitx");
    assert_eq!(lookup::model_key("noext"), "noext");
}

#[test]
fn game_data_folder_is_beside_models() {
    let data = lookup::game_data_folder_for(&Path::new("game").join("models").join("gta3.img")).unwrap();
    assert!(data.ends_with(Path::new("game").join("data")));
    assert!(lookup::game_data_folder_for(&Path::new("game").join("other").join("gta3.img")).is_none());
}

// Android and PS3 keep their IMG archives under texdb, with data beside it (PS3 USRDIR/texdb/gta_int.img).
#[test]
fn game_data_folder_is_beside_texdb() {
    let usrdir = Path::new("USRDIR");
    for file in [usrdir.join("texdb").join("gta_int.img"), usrdir.join("texdb").join("gta_int").join("gta_int.txt")] {
        assert!(lookup::game_data_folder_for(&file).unwrap().ends_with(usrdir.join("data")));
    }
}

#[test]
fn finds_the_dictionary_inside_an_img_without_loading_it() {
    let img = temp("find.img");
    img_with("cuntwlandse.txd", 100, &img);
    let imgs = std::slice::from_ref(&img);
    let found = lookup::find_txd("CuntWlandse", imgs, None).unwrap();
    assert_eq!(found.source, img.file_name().unwrap().to_string_lossy());
    assert_eq!(found.bytes.len(), 2048); // one sector; the entry is sector padded
    assert!(lookup::find_txd("missing", imgs, None).is_none());
    fs::remove_file(img).unwrap();
}

#[test]
fn unreadable_archive_is_skipped() {
    let img = temp("skip.img");
    img_with("wanted.txd", 10, &img);
    assert!(lookup::find_txd("wanted", &[PathBuf::from("no_such_archive.img"), img.clone()], None).is_some());
    fs::remove_file(img).unwrap();
}

#[test]
fn searches_the_game_without_being_given() {
    // A game layout: models/gta3.img holds roadslahills.txd, models/txd holds loose.txd, and a DFF sits in a folder.
    let root = temp("game");
    let _ = fs::remove_dir_all(&root);
    let models = root.join("models");
    fs::create_dir_all(models.join("gta3 extraido")).unwrap();
    fs::create_dir_all(models.join("txd")).unwrap();
    img_with("roadslahills.txd", 64, &models.join("gta3.img"));
    fs::write(models.join("txd").join("loose.txd"), "loose").unwrap();
    let dff = models.join("gta3 extraido").join("road_hill08.dff");

    assert_eq!(lookup::game_imgs_in(&models).len(), 1);
    assert_eq!(lookup::find_txd_for("roadslahills", &dff, &[]).unwrap().source, "gta3.img");
    assert_eq!(lookup::find_txd_for("loose", &dff, &[]).unwrap().source, "loose.txd");
    assert!(lookup::find_txd_for("nothere", &dff, &[]).is_none());
    fs::remove_dir_all(root).unwrap();
}

fn dictionary(name: &str, width: u32, height: u32, pixels: Vec<u8>) -> txd::Dictionary {
    let image = ImageRGBA { width, height, pixels };
    txd::Dictionary { textures: vec![txd::Texture { name: name.into(), image, ..Default::default() }] }
}

#[test]
fn used_textures_are_checked_against_the_dictionary() {
    let material = |name: &str| mesh::Material { texture: name.into(), ..Default::default() };
    let part = mesh::Part { materials: vec![material("Wall"), material("roof")], ..Default::default() };
    let model = mesh::Model { parts: vec![part], ..Default::default() };
    let dict = dictionary("wall", 2, 3, vec![255; 24]);

    let uses = lookup::used_textures(&model, &dict);
    assert_eq!(uses.len(), 2);
    assert!(uses[0].found); // "Wall" matches "wall"
    assert_eq!((uses[0].width, uses[0].height), (2, 3));
    assert!(!uses[1].found);
    assert!(lookup::textures_of(&dict).contains_key("wall"));
}

const RED_OVER_BLUE: [u8; 8] = [255, 0, 0, 255, 0, 0, 255, 255];

#[test]
fn pc_textures_are_shown_as_stored() {
    let images = lookup::textures_of(&dictionary("Crogrl3", 1, 2, RED_OVER_BLUE.to_vec()));
    assert_eq!(images["crogrl3"].pixels[..4], [255, 0, 0, 255]);
}

#[test]
fn every_ide_listing_of_a_model_is_kept_in_order() {
    let mut ide = lookup::IdeMap::default();
    ide.add_text("objs\n1, M, first, 100, 0\nend\n", "a.ide");
    ide.add_text("objs\n2, m, second, 100, 0\nend\n", "b.ide");
    assert_eq!(ide.listings("M"), [("a.ide".to_string(), "first".to_string()), ("b.ide".to_string(), "second".to_string())]);
    assert!(ide.listings("unknown").is_empty());
}

/// A TXD with one 1x1 A8R8G8B8 texture per name.
fn txd_bytes(names: &[&str]) -> Vec<u8> {
    let chunk = |kind: u32, body: Vec<u8>| {
        [&kind.to_le_bytes()[..], &(body.len() as u32).to_le_bytes(), &0x1803FFFFu32.to_le_bytes(), &body].concat()
    };
    let mut body = chunk(1, (names.len() as u32).to_le_bytes().to_vec());
    for name in names {
        let mut st = vec![0u8; 96];
        st[0] = 9; // Direct3D 9
        st[8..8 + name.len()].copy_from_slice(name.as_bytes());
        st[76] = 21;
        st[80] = 1;
        st[82] = 1;
        st[84] = 32;
        st[85] = 1;
        st[88] = 4; // pixel bytes
        body.extend(chunk(0x15, chunk(1, st)));
    }
    chunk(0x16, body)
}

#[test]
fn textures_come_from_parents_and_vehicle_txd() {
    let mut ide = lookup::IdeMap::default();
    ide.add_text("cars\n400, car, carskin, car\nend\nobjs\n1, box, boxtxd, 100, 0\nend\ntxdp\nCarSkin, Shared\nend\n", "v.ide");
    assert_eq!(ide.fallbacks("CAR", "carskin"), ["shared", "vehicle"]);
    assert!(ide.fallbacks("box", "boxtxd").is_empty());

    let material = |name: &str| mesh::Material { texture: name.into(), ..Default::default() };
    let part = mesh::Part { materials: ["own", "Paint", "wheel", "gone"].map(material).to_vec(), ..Default::default() };
    let model = mesh::Model { parts: vec![part], ..Default::default() };
    let mut dict = txd::read(&txd_bytes(&["own"])).unwrap();
    let (from, warnings) = lookup::add_fallback_textures(&model, &mut dict, &ide.fallbacks("car", "carskin"), |name| {
        let names: &[&str] = if name == "shared" { &["paint"] } else { &["paint", "wheel"] };
        Some(lookup::FoundTxd { source: name.into(), bytes: txd_bytes(names) })
    });
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(from["paint"], "shared.txd"); // the parent comes first
    assert_eq!(from["wheel"], "vehicle.txd");
    let found: Vec<bool> = lookup::used_textures(&model, &dict).iter().map(|u| u.found).collect();
    assert_eq!(found, [true, true, true, false]);
}

#[test]
fn texture_databases_are_searched_own_then_txd_then_by_name() {
    let root = temp("dborder");
    for name in ["cutscene", "gta3", "txd", "menu"] {
        let folder = root.join("texdb").join(name);
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join(format!("{name}.txt")), "").unwrap();
    }
    let files = lookup::texdb_files_for(&root.join("texdb").join("gta3.img"));
    let names: Vec<_> = files.iter().map(|f| f.file_stem().unwrap().to_string_lossy().into_owned()).collect();
    assert_eq!(names, ["gta3", "txd", "cutscene", "menu"]);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn direct3d_8_textures_are_read() {
    // wheels.txd: DXT1 named by the compression byte. One 4x4 block of pure red.
    let mut data = txd_bytes(&["a"]);
    let at = data.windows(4).position(|w| w == [9, 0, 0, 0]).unwrap();
    data[at] = 8;
    data[at + 73] = 0x02; // raster flags 0x0200
    data[at + 76] = 0; // no alpha
    data[at + 80] = 4;
    data[at + 82] = 4;
    data[at + 87] = 1; // DXT1
    data[at + 88] = 8; // pixel bytes
    // The block is 8 bytes; the fixture has room for 4, so add the rest and fix the sizes of the chunks around it.
    data[at + 92..at + 96].copy_from_slice(&[0x00, 0xF8, 0x00, 0x00]);
    data.extend([0; 4]);
    let grown = |data: &mut Vec<u8>, header: usize| {
        let size = u32::from_le_bytes(data[header + 4..header + 8].try_into().unwrap()) + 4;
        data[header + 4..header + 8].copy_from_slice(&size.to_le_bytes());
    };
    for header in [0, at - 24, at - 12] {
        grown(&mut data, header);
    }
    let dict = txd::read(&data).unwrap();
    let t = &dict.textures[0];
    assert_eq!((t.image.width, t.image.height, t.has_alpha), (4, 4, false));
    assert_eq!(t.image.pixels[..4], [255, 0, 0, 255]);
}

#[test]
fn a_txd_lists_the_models_that_use_it_and_its_child_dictionaries() {
    let mut ide = lookup::IdeMap::default();
    ide.add_text("objs\n1, LampA, Lamps, 300, 0\n2, lampb, lamps, 300, 0\n3, other, misc, 300, 0\nend\n", "a.ide");
    // a second listing of lampa with another TXD is a conflict, not a second user
    ide.add_text("objs\n4, lampa, misc, 300, 0\nend\ntxdp\nstreetlamps, lamps\nend\n", "b.ide");
    assert_eq!(ide.models_using("LAMPS.TXD"), ["lampa", "lampb"]);
    assert_eq!(ide.models_using("misc"), ["other"]);
    assert!(ide.models_using("none").is_empty());
    assert_eq!(ide.children_of("lamps.txd"), ["streetlamps"]);
    assert_eq!(ide.parent_of("streetlamps"), "lamps");
}
