//! The mobile texture database (TXT / DAT / TOC), port of tests/test_texdb.cpp. Every database is generated here.
//!
//! Record layout of the generator: u16 hash | u16 encoding | u16 width | u16 height | u32 storedSize (= pixel bytes + 4)
//! | u32 rle (0 = raw) | pixel bytes. TOC: u32 datSize | i32 offset per TXT entry (-1 = affiliate, no record).
use gtacore::model::mesh;
use gtacore::texture::db::{self, ListSortKey, StoreAs, TextureDatabase};
use gtacore::texture::text::Endian;
use gtacore::texture::{lookup, ImageRGBA};
use std::fs;
use std::path::{Path, PathBuf};

fn temp(test: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("texdb_rs_{}_{test}", std::process::id()));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).unwrap();
    p
}

fn make_image(width: u32, height: u32, seed: u8) -> ImageRGBA {
    let pixels = (0..width as usize * height as usize * 4).map(|i| seed.wrapping_add((i * 7) as u8)).collect();
    ImageRGBA { width, height, pixels }
}

/// Red ramps along x, green and blue are constant: DXT1 can represent this closely.
fn gradient(width: u32, height: u32) -> ImageRGBA {
    let mut pixels = Vec::new();
    for _ in 0..height {
        for x in 0..width {
            let r = if width > 1 { (x * 255 / (width - 1)) as u8 } else { 0 };
            pixels.extend([r, 96, 160, 255]);
        }
    }
    ImageRGBA { width, height, pixels }
}

fn mean_abs_error(a: &[u8], b: &[u8]) -> f64 {
    assert!(a.len() == b.len() && !a.is_empty());
    a.iter().zip(b).map(|(&x, &y)| f64::from(x.abs_diff(y))).sum::<f64>() / a.len() as f64
}

fn read(p: impl AsRef<Path>) -> Vec<u8> {
    fs::read(p).unwrap()
}
fn text(p: impl AsRef<Path>) -> String {
    fs::read_to_string(p).unwrap()
}

fn be16(b: &[u8], at: usize) -> u16 {
    u16::from_be_bytes([b[at], b[at + 1]])
}
fn be32(b: &[u8], at: usize) -> u32 {
    u32::from_be_bytes(b[at..at + 4].try_into().unwrap())
}

type Spec = (&'static str, ImageRGBA);

/// Writes name.txt plus name.<tag>.dat/.toc built from `specs`. `big` writes TOC and record headers big-endian (PS3).
fn write_database(dir: &Path, base: &str, tag: &str, specs: &[Spec], big: bool) {
    fs::create_dir_all(dir).unwrap();
    let put16 = |o: &mut Vec<u8>, v: u16| o.extend(if big { v.to_be_bytes() } else { v.to_le_bytes() });
    let put32 = |o: &mut Vec<u8>, v: u32| o.extend(if big { v.to_be_bytes() } else { v.to_le_bytes() });
    let txt: String =
        specs.iter().map(|(n, i)| format!("\"{n}\" width={} height={}\r\n", i.width, i.height)).collect();
    fs::write(dir.join(format!("{base}.txt")), txt).unwrap();

    let ps3 = tag.eq_ignore_ascii_case("ps3");
    let (mut dat, mut offsets) = (Vec::new(), Vec::new());
    for (name, image) in specs {
        offsets.push(dat.len() as u32);
        put16(&mut dat, db::hash16(name.as_bytes()));
        put16(&mut dat, 0x1401); // RGBA8888
        put16(&mut dat, image.width as u16);
        // PS3 stores 2 * height (low bit = mip flag).
        put16(&mut dat, if ps3 { image.height * 2 } else { image.height } as u16);
        put32(&mut dat, image.pixels.len() as u32 + 4);
        put32(&mut dat, 0);
        dat.extend(&image.pixels);
    }
    let mut toc = Vec::new();
    put32(&mut toc, dat.len() as u32);
    offsets.into_iter().for_each(|o| put32(&mut toc, o));
    fs::write(dir.join(format!("{base}.{tag}.dat")), dat).unwrap();
    fs::write(dir.join(format!("{base}.{tag}.toc")), toc).unwrap();
}

fn two() -> Vec<Spec> {
    vec![("tex_alpha", make_image(4, 4, 10)), ("tex_beta", make_image(8, 2, 99))]
}

/// A database of two textures in <temp>/<test>/src.
fn source(test: &str, tag: &str) -> PathBuf {
    let root = temp(test);
    write_database(&root.join("src"), "db", tag, &two(), tag.eq_ignore_ascii_case("ps3"));
    root
}

fn open(folder: &Path) -> TextureDatabase {
    TextureDatabase::open(&folder.join("db.txt")).unwrap()
}

fn open_error(folder: &Path) -> String {
    TextureDatabase::open(&folder.join("db.txt")).err().expect("open should fail")
}

fn names(db: &TextureDatabase, order: &[usize]) -> Vec<String> {
    order.iter().map(|&i| db.entries[i].name.clone()).collect()
}

fn append(file: PathBuf, bytes: &[u8]) {
    let mut data = read(&file);
    data.extend_from_slice(bytes);
    fs::write(file, data).unwrap();
}

// ---------------------------------------------------------------- open ---

#[test]
fn open_parses_entries_and_platform() {
    let root = temp("open");
    write_database(&root, "gta_int", "dxt", &two(), false);
    let db = TextureDatabase::open(&root.join("gta_int.txt")).unwrap();
    assert_eq!(names(&db, &[0, 1]), ["tex_alpha", "tex_beta"]);
    assert_eq!(db.entries.len(), 2);
    assert_eq!(db.platforms().len(), 1);
    assert_eq!(db.platforms()[0].tag, "dxt");
    assert_eq!(db.find_by_name("tex_beta"), Some(1));
    assert_eq!(db.find_by_name("missing"), None);
    assert_eq!((db.width_of(1), db.height_of(1)), (8, 2));
}

#[test]
fn open_rejects_empty_txt() {
    let root = temp("empty_txt");
    fs::write(root.join("db.txt"), "\n").unwrap();
    write_database(&root, "other", "dxt", &two(), false); // unrelated pair, must not help
    assert!(open_error(&root).contains("No texture entries"));
}

#[test]
fn open_rejects_missing_toc_pair() {
    let root = temp("no_pair");
    write_database(&root, "db", "dxt", &two(), false);
    fs::remove_file(root.join("db.dxt.toc")).unwrap();
    assert!(open_error(&root).contains("No matching"));
}

#[test]
fn open_rejects_toc_entry_count_mismatch() {
    let root = temp("count");
    write_database(&root, "db", "dxt", &two(), false);
    append(root.join("db.dxt.toc"), &[0; 4]);
    assert!(open_error(&root).contains("TOC entry count mismatch"));
}

#[test]
fn open_falls_back_to_dat_scan_when_toc_size_mismatches() {
    for (tag, test) in [("dxt", "datsize"), ("ps3", "ps3_datsize")] {
        let root = temp(test);
        write_database(&root, "db", tag, &two(), tag == "ps3");
        append(root.join(format!("db.{tag}.dat")), &[0xAB]); // the TOC still records the old size
        let db = open(&root);
        assert_eq!(db.entries.len(), 2);
        assert_eq!(db.platforms()[0].endian == Endian::Big, tag == "ps3");
        for (i, (_, image)) in two().iter().enumerate() {
            assert_eq!(db.decode(i).unwrap().pixels, image.pixels);
        }
    }
}

#[test]
fn open_dat_scan_rejects_hash_mismatch() {
    let root = temp("datscan_hash");
    write_database(&root, "db", "dxt", &two(), false);
    let mut toc = read(root.join("db.dxt.toc"));
    toc[..4].fill(0); // force the scan path
    fs::write(root.join("db.dxt.toc"), toc).unwrap();
    let mut dat = read(root.join("db.dxt.dat"));
    dat[16 + two()[0].1.pixels.len()] ^= 0xFF; // corrupt the second record's hash
    fs::write(root.join("db.dxt.dat"), dat).unwrap();
    assert!(open_error(&root).contains("hash mismatch"));
}

#[test]
fn open_rejects_malformed_toc() {
    let root = temp("malformed");
    write_database(&root, "db", "dxt", &two(), false);
    fs::write(root.join("db.dxt.toc"), [1, 2, 3]).unwrap();
    assert!(open_error(&root).contains("Malformed TOC"));
}

#[test]
fn decoded_records_match_the_source() {
    let root = temp("decode");
    write_database(&root, "db", "dxt", &two(), false);
    let db = open(&root);
    for (i, (_, image)) in two().iter().enumerate() {
        assert_eq!(&db.decode(i).unwrap(), image);
    }
}

// ---------------------------------------------------------------- save ---

#[test]
fn unchanged_database_saves_byte_identical() {
    for (tag, test) in [("dxt", "save_identity"), ("ps3", "ps3_identity")] {
        let root = source(test, tag);
        open(&root.join("src")).save_as(&root.join("out")).unwrap();
        for file in [format!("db.{tag}.dat"), format!("db.{tag}.toc"), "db.txt".into()] {
            assert_eq!(read(root.join("out").join(&file)), read(root.join("src").join(&file)), "{file}");
        }
    }
}

#[test]
fn replaced_texture_is_decoded_after_reopen() {
    let root = source("save_replace", "dxt");
    let mut db = open(&root.join("src"));
    let replacement = gradient(8, 8);
    db.replace(1, replacement.clone(), None).unwrap();
    db.save_as(&root.join("out")).unwrap();

    let reopened = open(&root.join("out"));
    assert_eq!(reopened.entries.len(), 2);
    assert_eq!(reopened.decode(0).unwrap().pixels, two()[0].1.pixels);
    let got = reopened.decode(1).unwrap();
    assert_eq!((got.width, got.height), (8, 8));
    assert!(mean_abs_error(&got.pixels, &replacement.pixels) <= 12.0);
}

#[test]
fn added_texture_is_appended_and_deleted_texture_is_dropped() {
    let root = source("save_add", "dxt");
    let mut db = open(&root.join("src"));
    let added = gradient(4, 8);
    db.add("tex_new", added.clone(), None).unwrap();
    db.save_as(&root.join("out")).unwrap();
    let reopened = open(&root.join("out"));
    assert_eq!(reopened.entries.len(), 3);
    assert_eq!(reopened.entries[2].name, "tex_new");
    assert!(mean_abs_error(&reopened.decode(2).unwrap().pixels, &added.pixels) <= 12.0);

    let mut db = open(&root.join("src"));
    db.erase(0);
    db.save_as(&root.join("deleted")).unwrap();
    let reopened = open(&root.join("deleted"));
    assert_eq!(reopened.entries.len(), 1);
    assert_eq!(reopened.entries[0].name, "tex_beta");
    assert_eq!(reopened.decode(0).unwrap().pixels, two()[1].1.pixels);
}

#[test]
fn save_refuses_to_overwrite_the_source_folder() {
    let root = temp("save_guard");
    write_database(&root, "db", "dxt", &two(), false);
    assert!(open(&root).save_as(&root).unwrap_err().contains("Refusing to overwrite"));
}

// ------------------------------------------------------------------- ps3 ---

#[test]
fn ps3_big_endian_opens_and_decodes_whatever_the_tag_case() {
    for (tag, test) in [("ps3", "ps3_open"), ("PS3", "ps3_case")] {
        let root = temp(test);
        write_database(&root, "db", tag, &two(), true);
        let db = open(&root);
        assert_eq!(db.platforms().len(), 1);
        assert!(db.platforms()[0].endian == Endian::Big);
        assert_eq!((db.width_of(1), db.height_of(1)), (8, 2));
        for (i, (_, image)) in two().iter().enumerate() {
            assert_eq!(db.decode(i).unwrap().pixels, image.pixels);
        }
    }
}

#[test]
fn ps3_replace_and_add_keep_the_big_endian_layout() {
    let root = source("ps3_edit", "ps3");
    let mut db = open(&root.join("src"));
    let (replacement, added) = (gradient(8, 4), gradient(4, 4));
    db.replace(1, replacement.clone(), None).unwrap();
    db.add("tex_new", added.clone(), None).unwrap();
    db.save_as(&root.join("out")).unwrap();

    let toc = read(root.join("out/db.ps3.toc"));
    let dat = read(root.join("out/db.ps3.dat"));
    assert_eq!(be32(&toc, 0) as usize, dat.len());
    let reopened = open(&root.join("out"));
    assert_eq!(reopened.entries.len(), 3);
    assert_eq!(reopened.decode(0).unwrap().pixels, two()[0].1.pixels);
    assert!(mean_abs_error(&reopened.decode(1).unwrap().pixels, &replacement.pixels) <= 12.0);
    assert!(mean_abs_error(&reopened.decode(2).unwrap().pixels, &added.pixels) <= 12.0);
}

#[test]
fn no_sz_is_written_when_the_source_has_none() {
    let root = source("no_sz", "dxt");
    let mut db = open(&root.join("src"));
    db.replace(1, gradient(8, 4), None).unwrap();
    db.save_as(&root.join("out")).unwrap();
    assert!(root.join("out/db.dxt.dat").exists());
    assert!(!root.join("out/db.dxt.sz").exists());
}

#[test]
fn ps3_save_writes_sz_matching_the_record_headers() {
    let root = source("ps3_sz", "ps3");
    fs::write(root.join("src/db.ps3.sz"), [0; 4]).unwrap(); // the source has an .sz, so one is written
    let mut db = open(&root.join("src"));
    db.replace(1, gradient(8, 4), None).unwrap();
    db.add("tex_new", gradient(4, 4), None).unwrap();
    db.save_as(&root.join("out")).unwrap();

    let sz = read(root.join("out/db.ps3.sz"));
    let toc = read(root.join("out/db.ps3.toc"));
    let dat = read(root.join("out/db.ps3.dat"));
    assert_eq!(sz.len(), 4 + 4 * 3);
    assert_eq!(be32(&sz, 0) as usize, dat.len());
    for i in 0..3 {
        let offset = be32(&toc, 4 + 4 * i) as usize;
        assert_eq!(be32(&sz, 4 + 4 * i), be32(&dat, offset + 8));
    }
}

#[test]
fn ps3_tmb_follows_replace_and_add() {
    let root = source("ps3_tmb", "ps3");
    // One record per texture: 16-byte big-endian header + 32 bytes of 8x8 DXT1.
    let mut tmb = Vec::new();
    for (name, _) in two() {
        for v in [db::hash16(name.as_bytes()), 0x83F0, 8, 16, 0, 36, 0, 0] {
            tmb.extend(v.to_be_bytes());
        }
        tmb.extend([0xAB; 32]);
    }
    fs::write(root.join("src/db.ps3.tmb"), &tmb).unwrap();

    let mut db = open(&root.join("src"));
    db.replace(1, gradient(8, 4), None).unwrap();
    db.add("tex_new", gradient(4, 4), None).unwrap();
    db.save_as(&root.join("out")).unwrap();

    let out = read(root.join("out/db.ps3.tmb"));
    let (mut at, mut starts) = (0, Vec::new());
    while at < out.len() {
        starts.push(at);
        at += 12 + be32(&out, at + 8) as usize;
    }
    assert_eq!((starts.len(), at), (3, out.len()));
    assert_eq!(out[..52], tmb[..52]); // unchanged record copied byte for byte
    assert_eq!(be16(&out, starts[1]), db::hash16(b"tex_beta"));
    assert_eq!((be16(&out, starts[1] + 4), be16(&out, starts[1] + 6)), (8, 16));
    assert_eq!(be16(&out, starts[2]), db::hash16(b"tex_new"));
    assert_eq!(be16(&out, starts[2] + 4), 8);
}

// ---------------------------------------- model textures from texdb folders ---

fn model_using(textures: &[&str]) -> mesh::Model {
    let materials = textures.iter().map(|&t| mesh::Material { texture: t.into(), ..Default::default() }).collect();
    mesh::Model { parts: vec![mesh::Part { materials, ..Default::default() }], ..Default::default() }
}

#[test]
fn texture_comes_from_the_database_beside_the_archive() {
    let root = temp("texdb_lookup");
    write_database(&root.join("texdb/gta3"), "gta3", "dxt", &[("wall", make_image(4, 4, 1))], false);
    let mobile = [("wall", make_image(8, 8, 2)), ("roof", make_image(2, 2, 3))];
    write_database(&root.join("texdb/mobile"), "mobile", "dxt", &mobile, false);
    let model = model_using(&["Wall", "roof", "nothere"]);

    // The model came from gta3.img: gta3.txt is read first, so "wall" is the 4x4 one.
    let files = lookup::texdb_files_for(&root.join("texdb").join("gta3.img"));
    assert_eq!(files.len(), 2);
    assert_eq!(files[0].file_stem().unwrap(), "gta3");

    let result = lookup::textures_from_databases(&model, &files);
    assert_eq!(result.uses.len(), 3);
    assert!(result.uses[0].found && result.uses[1].found && !result.uses[2].found);
    assert_eq!((result.uses[0].width, result.uses[0].source.as_str()), (4, "gta3.txt"));
    assert_eq!((result.uses[1].width, result.uses[1].source.as_str()), (2, "mobile.txt"));
    assert_eq!(result.textures["wall"].width, 4);
    assert!(result.textures.contains_key("roof"));

    // Rows are shown as stored (DECISIONS 40, 43).
    let own = TextureDatabase::open(&files[0]).unwrap();
    let decoded = own.decode(own.find_by_name("wall").unwrap()).unwrap();
    assert_eq!(result.textures["wall"].pixels, decoded.pixels);
}

#[test]
fn the_pvr_record_is_preferred() {
    let root = temp("texdb_pvr_pref");
    let folder = root.join("texdb/gta3");
    write_database(&folder, "gta3", "dxt", &[("wall", make_image(4, 4, 1))], false);
    write_database(&folder, "gta3", "pvr", &[("wall", make_image(4, 4, 2))], false);
    let files = lookup::texdb_files_for(&root.join("texdb").join("gta3.img"));
    let result = lookup::textures_from_databases(&model_using(&["wall"]), &files);
    assert!(result.uses[0].found);
    let pvr = TextureDatabase::open(&folder.join("gta3.txt")).unwrap().decode_platform(0, "pvr").unwrap();
    assert_eq!(result.textures["wall"].pixels, pvr.pixels);
}

#[test]
fn no_texdb_folder_means_no_files() {
    let img = temp("texdb_none").join("models").join("gta3.img");
    assert!(lookup::texdb_folder_for(&img).is_none());
    assert!(lookup::texdb_files_for(&img).is_empty());
}

// ------------------------------------------------------ png= / img= hashes ---

#[test]
fn image_hash_matches_a_known_white_texture() {
    // From a real database: a 4x4 opaque white texture has img=fc1c05de.
    assert_eq!(db::image_hash(&ImageRGBA { width: 4, height: 4, pixels: vec![255; 64] }), 0xfc1c05de);
}

#[test]
fn added_texture_row_has_png_and_img() {
    let root = source("hash_add", "dxt");
    let mut db = open(&root.join("src"));
    let image = gradient(4, 8);
    db.add("tex_new", image.clone(), Some(0x12345678)).unwrap();
    db.add("no_png", gradient(4, 4), None).unwrap();
    let mut seen_through = gradient(4, 4);
    seen_through.pixels[3] = 0;
    db.add("with_alpha", seen_through, None).unwrap();
    db.save_as(&root.join("out")).unwrap();
    let out = text(root.join("out/db.txt"));
    let expected = format!(
        "\"tex_new\" width=4 height=8 png=12345678 img={:08x} mipmode=0",
        db::image_hash(&image)
    );
    assert!(out.contains(&expected), "{out}");
    let row = out.lines().find(|l| l.starts_with("\"no_png\"")).unwrap();
    assert!(!row.contains("png=") && row.contains("img="));
    // only a picture with alpha is drawn with the alpha test and blending (DECISIONS 140)
    assert!(!row.contains("alphamode"));
    assert!(out.lines().find(|l| l.starts_with("\"with_alpha\"")).unwrap().contains("alphamode=2"));
}

#[test]
fn a_picture_drawn_from_one_level_gets_no_smaller_ones() {
    // DECISIONS 142: the PS2 has one level of nearly every texture; the PS3 database says so with mipmode=0 and the mip bit clear
    use gtacore::texture::picture::Picture;
    let root = source("one_level", "ps3");
    let mut db = open(&root.join("src"));
    let picture = |single: bool, mips: Vec<ImageRGBA>| Picture { image: gradient(16, 16), mips, dxt: None, single };
    let first = db.entries[0].name.clone();
    db.replace_picture(0, picture(true, Vec::new()), None).unwrap();
    db.add_picture("chain", picture(false, Vec::new()), None).unwrap();
    db.add_picture("one", picture(true, Vec::new()), None).unwrap();
    db.save_as(&root.join("out")).unwrap();
    let mut out = open(&root.join("out"));
    let row = |db: &gtacore::texture::db::TextureDatabase, n: &str| db.find_by_name(n).unwrap();
    assert!(!out.mip_mode_of(row(&out, &first)) && !out.mip_mode_of(row(&out, "one")) && out.mip_mode_of(row(&out, "chain")));
    // the same picture again: only the row with smaller levels has something to gain
    let (one, chain) = (row(&out, "one"), row(&out, "chain"));
    let p = Picture { image: out.decode(one).unwrap(), single: true, ..Default::default() };
    assert_eq!(out.held_worse(&[(one, &p), (chain, &p)]), [false, true]);
    // a picture that brings smaller levels takes the mark away
    out.replace_picture(one, picture(false, vec![gradient(8, 8)]), None).unwrap();
    assert!(out.mip_mode_of(one));
}

#[test]
fn replace_updates_or_drops_the_existing_fingerprints() {
    let root = source("hash_replace", "dxt");
    let txt = text(root.join("src/db.txt")).replacen(
        "\r\n",
        " png=deadbeef img=cafebabe alphamode=2 streammode=1\r\n",
        1,
    );
    fs::write(root.join("src/db.txt"), txt).unwrap();

    let image = gradient(8, 8);
    let mut db = open(&root.join("src"));
    db.replace(0, image.clone(), Some(0x0badf00d)).unwrap();
    db.save_as(&root.join("out")).unwrap();
    let out = text(root.join("out/db.txt"));
    assert!(out.contains("png=0badf00d") && out.contains(&format!("img={:08x}", db::image_hash(&image))));
    assert!(!out.contains("deadbeef") && !out.contains("cafebabe") && out.contains("streammode=1"));

    let mut db = open(&root.join("src"));
    db.replace(0, gradient(4, 4), None).unwrap();
    db.save_as(&root.join("nopng")).unwrap();
    let out = text(root.join("nopng/db.txt"));
    assert!(!out.contains("deadbeef") && !out.contains("cafebabe"));
    let first = out.lines().next().unwrap();
    assert!(!first.contains("png=") && first.contains("img="));
}

// ---------------------------------------------------------- list sorting ---

fn sort_database(test: &str) -> TextureDatabase {
    let root = temp(test);
    let specs = [
        ("tex10", make_image(4, 4, 1)),
        ("Tex2", make_image(16, 16, 2)),
        ("alpha", make_image(8, 2, 3)),
        ("tex2b", make_image(4, 4, 4)),
    ];
    write_database(&root, "db", "dxt", &specs, false);
    open(&root)
}

fn sorted(db: &TextureDatabase, key: ListSortKey, ascending: bool) -> Vec<String> {
    let mut order: Vec<usize> = (0..db.entries.len()).collect();
    db.sort_indices(&mut order, key, ascending);
    names(db, &order)
}

#[test]
fn name_sort_is_case_insensitive_and_numeric() {
    let db = sort_database("sort_name");
    assert_eq!(sorted(&db, ListSortKey::Name, true), ["alpha", "Tex2", "tex2b", "tex10"]);
    assert_eq!(sorted(&db, ListSortKey::Name, false), ["tex10", "tex2b", "Tex2", "alpha"]);
}

#[test]
fn size_sort_uses_area_and_keeps_database_order_on_ties() {
    let db = sort_database("sort_size");
    // equal area: narrower first; identical sizes keep database order
    assert_eq!(sorted(&db, ListSortKey::Size, true), ["tex10", "tex2b", "alpha", "Tex2"]);
    assert_eq!(sorted(&db, ListSortKey::Size, false), ["Tex2", "alpha", "tex10", "tex2b"]);
}

#[test]
fn state_sort_orders_new_modified_original() {
    let mut db = sort_database("sort_state");
    db.replace(2, make_image(8, 2, 50), None).unwrap();
    db.add("zzz_new", make_image(4, 4, 60), None).unwrap();
    assert_eq!(sorted(&db, ListSortKey::State, true)[..2], ["zzz_new", "alpha"]);
}

#[test]
fn no_sort_restores_database_order_and_sorting_changes_no_output() {
    let db = sort_database("sort_none");
    let mut order: Vec<usize> = (0..4).collect();
    db.sort_indices(&mut order, ListSortKey::Name, false);
    db.sort_indices(&mut order, ListSortKey::None, true);
    assert_eq!(order, [0, 1, 2, 3]);

    let root = source("sort_save", "dxt");
    let db = open(&root.join("src"));
    sorted(&db, ListSortKey::Name, false);
    db.save_as(&root.join("out")).unwrap();
    assert_eq!(read(root.join("out/db.txt")), read(root.join("src/db.txt")));
    assert_eq!(read(root.join("out/db.dxt.dat")), read(root.join("src/db.dxt.dat")));
}

// ------------------------------------------------------------- save in place ---

fn in_place(test: &str) -> PathBuf {
    let root = temp(test);
    write_database(&root, "db", "dxt", &two(), false);
    root
}

#[test]
fn save_in_place_overwrites_files_and_keeps_the_original_backup() {
    let root = in_place("inplace");
    let originals: Vec<Vec<u8>> = ["db.txt", "db.dxt.dat", "db.dxt.toc"].map(|f| read(root.join(f))).to_vec();
    let mut db = open(&root);
    db.add("tex_added", gradient(8, 8), None).unwrap();
    db.save_in_place(true).unwrap();

    assert_ne!(read(root.join("db.dxt.dat")), originals[1]);
    assert_ne!(read(root.join("db.txt")), originals[0]);
    assert_eq!(read(root.join("db.txt.bak")), originals[0]);
    assert_eq!(read(root.join("db.dxt.dat.bak")), originals[1]);
    assert_eq!(read(root.join("db.dxt.toc.bak")), originals[2]);
    let reopened = open(&root);
    assert_eq!(reopened.entries.len(), 3);
    assert_eq!(reopened.entries[2].name, "tex_added");
    assert_eq!(reopened.decode(2).unwrap().width, 8);
    // No staging folder is left behind.
    let leftover = fs::read_dir(&root)
        .unwrap()
        .any(|e| e.unwrap().file_name().to_string_lossy().starts_with(".texdb_save_"));
    assert!(!leftover);

    // A second save does not overwrite the original backup.
    let mut db = open(&root);
    db.add("second", gradient(4, 4), None).unwrap();
    db.save_in_place(true).unwrap();
    assert_eq!(read(root.join("db.txt.bak")), originals[0]);
    assert_eq!(open(&root).entries.len(), 4);
}

#[test]
fn save_in_place_of_an_unchanged_database_touches_nothing() {
    let root = in_place("inplace_same");
    let dat = read(root.join("db.dxt.dat"));
    open(&root).save_in_place(true).unwrap();
    assert_eq!(read(root.join("db.dxt.dat")), dat);
    assert!(!root.join("db.txt.bak").exists() && !root.join("db.dxt.dat.bak").exists());
}

#[test]
fn save_in_place_without_backup() {
    let root = in_place("inplace_nobak");
    let mut db = open(&root);
    db.add("x", gradient(4, 4), None).unwrap();
    db.save_in_place(false).unwrap();
    assert!(!root.join("db.txt.bak").exists());
    assert_eq!(open(&root).entries.len(), 3);
}

#[test]
fn save_in_place_keeps_delete_and_replace() {
    let root = in_place("inplace_edit");
    let mut db = open(&root);
    db.replace(0, gradient(8, 8), None).unwrap();
    db.erase(1);
    db.save_in_place(true).unwrap();
    let reopened = open(&root);
    assert_eq!(reopened.entries.len(), 1);
    assert_eq!(reopened.decode(0).unwrap().width, 8);
}

// ------------------------------------------------------------- affiliates ---

/// Two real textures followed by `affiliates` rows that have no record.
fn affiliate_database(test: &str, specs: &[Spec], txt: &str, affiliates: usize) -> PathBuf {
    let root = temp(test);
    write_database(&root, "db", "dxt", specs, false);
    fs::write(root.join("db.txt"), txt).unwrap();
    append(root.join("db.dxt.toc"), &vec![0xFF; 4 * affiliates]);
    root
}

fn base_and_other() -> Vec<Spec> {
    vec![("base", gradient(16, 8)), ("other", gradient(4, 4))]
}

const ROWS: &str = "\"base\" width=16 height=8 img=00000000 alphamode=2\r\n\
                    \"other\" width=4 height=4 img=00000000 alphamode=2\r\n";

#[test]
fn an_affiliate_shows_the_size_of_the_texture_it_points_to() {
    let txt = format!(
        "{ROWS}\"aff\" \"affiliate=base\"\r\n\"aff_chain\" \"affiliate=aff\"\r\n\"aff_missing\" \"affiliate=nothing\"\r\n"
    );
    let root = affiliate_database("affiliate_size", &base_and_other(), &txt, 3);
    let db = open(&root);
    assert_eq!((db.width_of(2), db.height_of(2)), (16, 8));
    assert_eq!((db.width_of(3), db.height_of(3)), (16, 8)); // chain
    assert_eq!((db.width_of(4), db.height_of(4)), (0, 0)); // target does not exist
    assert_eq!(db.width_of(1), 4);
    // Showing the size does not alter the row that gets saved.
    db.save_as(&root.join("out")).unwrap();
    assert_eq!(text(root.join("out/db.txt")), txt);
}

#[test]
fn an_affiliate_name_with_a_space_is_read_whole() {
    let txt = "\"example text\" width=16 height=8 img=00000000 alphamode=2\r\n\
               \"example\" width=4 height=4 img=00000000 alphamode=2\r\n\
               \"aff_space\" \"affiliate=example text\"\r\n\
               \"aff_plain\" \"affiliate=example\"\r\n";
    let specs = [("example text", gradient(16, 8)), ("example", gradient(4, 4))];
    let db = open(&affiliate_database("affiliate_space", &specs, txt, 2));
    assert_eq!(db.affiliate_target_name(2), "example text");
    assert_eq!((db.affiliate_target_of(2), db.width_of(2)), (Some(0), 16));
    assert_eq!(db.affiliate_target_name(3), "example");
    assert_eq!((db.affiliate_target_of(3), db.width_of(3)), (Some(1), 4));
}

/// base(0) 16x8, other(1) 4x4, aff(2) -> base, aff2(3) -> base, aff_missing(4) -> nothing, aff_chain(5) -> aff
fn linked(test: &str) -> TextureDatabase {
    let txt = format!(
        "{ROWS}\"aff\" \"affiliate=base\"\r\n\"aff2\" \"affiliate=base\" hassibling=1\r\n\
         \"aff_missing\" \"affiliate=nothing\"\r\n\"aff_chain\" \"affiliate=aff\"\r\n"
    );
    open(&affiliate_database(test, &base_and_other(), &txt, 4))
}

#[test]
fn replacing_an_affiliate_is_refused_and_changes_nothing() {
    let mut db = linked("aff_replace");
    let before = db.entries[2].line.clone();
    let error = db.replace(2, gradient(8, 8), Some(0x1234)).unwrap_err();
    assert!(error.contains("base"), "{error}"); // names the texture it uses
    assert_eq!(db.entries[2].line, before);
    assert!(db.is_affiliate(2) && !db.is_modified(2));
    db.replace(0, gradient(8, 8), None).unwrap();
    assert!(db.is_modified(0));
}

#[test]
fn affiliate_targets_users_and_roots() {
    let mut db = linked("aff_links");
    assert_eq!(db.affiliate_target_of(2), Some(0));
    assert_eq!(db.affiliate_target_of(3), Some(0));
    assert_eq!(db.affiliate_target_of(4), None);
    assert_eq!(db.affiliate_target_of(0), None);
    assert_eq!(db.affiliate_target_name(4), "nothing");
    assert_eq!(db.affiliate_target_name(0), "");
    assert_eq!(db.affiliates_of(0), [2, 3]); // the chain member points at aff, not base
    assert!(db.affiliates_of(1).is_empty());
    assert_eq!(db.affiliate_root_of(2), Some(0));
    assert_eq!(db.affiliate_root_of(5), Some(0));
    assert_eq!(db.affiliate_root_of(4), None);
    assert_eq!(db.affiliate_root_of(0), None);
    db.erase(3);
    assert_eq!(db.affiliates_of(0).len(), 1);
}

#[test]
fn decoding_an_affiliate_shows_the_image_it_uses() {
    let db = linked("aff_decode");
    let (image, description) = db.decode_described(2).unwrap();
    assert_eq!(image, db.decode(0).unwrap());
    assert!(description.contains("affiliate of") && description.contains("base"), "{description}");
    assert!(db.decode(4).is_err()); // target missing: an error instead of a wrong image
}

#[test]
fn name_index_finds_added_and_forgets_erased() {
    let mut db = open(&in_place("name_index"));
    assert_eq!(db.find_by_name("does_not_exist"), None);
    assert_eq!(db.find_by_name("tex_alpha"), Some(0));
    let added = db.add("brand_new", gradient(4, 4), None).unwrap();
    assert_eq!(db.find_by_name("brand_new"), Some(added));
    db.erase(added);
    assert_eq!(db.find_by_name("brand_new"), None);
    let again = db.add("brand_new", gradient(4, 4), None).unwrap();
    assert_eq!(db.find_by_name("brand_new"), Some(again));
    db.erase(0);
    assert_eq!(db.find_by_name("tex_alpha"), None);
}

// ------------------------------------------------------- row properties ---

#[test]
fn flags_and_numbers_are_written_without_touching_other_keys() {
    let root = temp("props_edit");
    write_database(&root, "db", "dxt", &[("base", gradient(4, 4)), ("other", gradient(4, 4))], false);
    let txt = "\"base\" width=4 height=4 img=00000000 alphamode=2 camnorm=1\r\n\
               \"other\" width=4 height=4 img=00000000 mipmode=0\r\n";
    fs::write(root.join("db.txt"), txt).unwrap();
    let mut db = open(&root);
    assert_eq!(db.property_of(0, "camnorm").as_deref(), Some("1"));
    assert_eq!(db.property_of(0, "decalz"), None);
    assert!(!db.mip_mode_of(1));
    assert!(db.mip_mode_of(0)); // no mipmode key means 1

    db.set_property_of(0, "decalz", db::flag_value_text("decalz", true));
    db.set_property_of(0, "camnorm", db::flag_value_text("camnorm", false));
    db.set_property_of(0, "isdetail", "7");
    db.set_property_of(1, "mipmode", db::flag_value_text("mipmode", true));
    db.save_as(&root.join("out")).unwrap();
    let out = text(root.join("out/db.txt"));
    assert!(out.contains("\"base\" width=4 height=4 img=00000000 alphamode=2 decalz=1 isdetail=7"), "{out}");
    assert!(out.contains("\"other\" width=4 height=4 img=00000000 mipmode=1"));
    assert!(!out.contains("camnorm"));
}

#[test]
fn mipmode_off_is_written_as_zero_and_every_property_is_listed() {
    assert_eq!(db::flag_value_text("mipmode", false), "0");
    assert_eq!(db::flag_value_text("camnorm", false), "");
    assert_eq!(db::flag_value_text("forcez", true), "1");
    // Keys seen in the game's .txt files (DECISIONS 37).
    for key in [
        "camnorm", "decalz", "forcez", "hassibling", "mipmode", "noalphatest", "streammode", "alphamode", "detailtile",
        "format", "hasdetail", "isdetail",
    ] {
        assert!(db::texture_properties().iter().any(|s| s.key == key), "{key}");
    }
}

// ------------------------------------------------------- store format ---

#[test]
fn the_chosen_store_format_is_written_and_reads_back() {
    let root = temp("store_as");
    write_database(&root, "db", "dxt", &[("base", gradient(8, 8))], false);
    let mut db = open(&root);
    db.replace(0, gradient(8, 8), None).unwrap();
    // Auto = the mobile default, raw RGBA8888.
    for (how, encoding, folder) in
        [(StoreAs::Dxt1, 0x83F0, "dxt"), (StoreAs::Rgba4444, 0x8033, "4444"), (StoreAs::Auto, 0x1401, "auto")]
    {
        db.set_store_as(0, how);
        db.save_as(&root.join(folder)).unwrap();
        let dat = read(root.join(folder).join("db.dxt.dat"));
        assert_eq!(u16::from_le_bytes([dat[2], dat[3]]), encoding, "{folder}");
        assert_eq!(open(&root.join(folder)).decode(0).unwrap().width, 8);
    }
}

// ------------------------------------------------------------ ps3 import ---

fn rw(kind: u32, body: &[u8]) -> Vec<u8> {
    let mut v: Vec<u8> = [kind, body.len() as u32, 0x1803FFFF].iter().flat_map(|x| x.to_le_bytes()).collect();
    v.extend(body);
    v
}

/// A PC (Direct3D 9) dictionary of one 2x1 8888 texture.
fn pc_txd(name: &str, bgra: [u8; 8]) -> Vec<u8> {
    let mut body = Vec::new();
    body.extend(9u32.to_le_bytes());
    body.extend(0u32.to_le_bytes());
    let mut field = name.as_bytes().to_vec();
    field.resize(32, 0);
    body.extend(&field);
    body.extend([0u8; 32]);
    body.extend(0x0500u32.to_le_bytes());
    body.extend(21u32.to_le_bytes());
    body.extend(2u16.to_le_bytes());
    body.extend(1u16.to_le_bytes());
    body.extend([32, 1, 4, 1]);
    body.extend(8u32.to_le_bytes());
    body.extend(bgra);
    let native = rw(0x15, &[rw(1, &body), rw(3, &[])].concat());
    rw(0x16, &[rw(1, &1u32.to_le_bytes()), native].concat())
}

/// A PS2 dictionary of one 2x1 32-bit texture (the layout tests/ps2.rs reads).
fn ps2_txd(name: &str, rgba: [u8; 8]) -> Vec<u8> {
    let words = |w: &[u32]| -> Vec<u8> { w.iter().flat_map(|x| x.to_le_bytes()).collect() };
    let mut data = vec![0u8; 80];
    data.extend(rgba);
    let mut info = words(&[2, 1, 32, 0x20504]);
    info.resize(64, 0);
    info[48..52].copy_from_slice(&88u32.to_le_bytes());
    let outer = [rw(1, &info), rw(1, &data)].concat();
    let mut field = name.as_bytes().to_vec();
    field.resize((name.len() + 4) / 4 * 4, 0);
    let native = [rw(1, &words(&[0x0032_5350, 0])), rw(2, &field), rw(2, &[0; 4]), rw(1, &outer)].concat();
    rw(0x16, &[rw(1, &words(&[1])), rw(0x15, &native)].concat())
}

#[test]
fn ps3_import_takes_a_retexture_but_keeps_the_game_picture_against_a_ps2_name_clash() {
    // DECISIONS 89: the "other picture" rule judges PS2 dictionaries only.
    let root = temp("ps3_import_retexture");
    let usrdir = root.join("USRDIR");
    let grey = ImageRGBA { width: 2, height: 1, pixels: vec![128; 8] };
    write_database(&usrdir.join("texdb/gta3"), "gta3", "ps3", &[("pcrow", grey.clone()), ("ps2row", grey)], true);
    let mut archive = gtacore::archive::img::Archive::default();
    let mut clump = rw(0x10, &[]);
    clump.resize(2048, 0);
    archive.add("a.dff", clump).unwrap();
    fs::write(usrdir.join("texdb/gta3.img"), archive.build().unwrap()).unwrap();
    let bright = [250, 10, 10, 255, 10, 250, 10, 255];
    fs::write(root.join("mod.txd"), pc_txd("pcrow", bright)).unwrap();
    fs::write(root.join("clash.txd"), ps2_txd("ps2row", [250, 10, 10, 128, 10, 250, 10, 128])).unwrap();

    let plan = gtacore::import::ps3::plan(&usrdir, &[root.join("mod.txd"), root.join("clash.txd")], false, false).unwrap();
    assert_eq!(plan.count("replaced"), 1, "{}", plan.report());
    assert_eq!(plan.count("other picture"), 1, "{}", plan.report());
    assert!(plan.report().lines().any(|l| l.contains("ps2row") && l.contains("other picture")));
    // DECISIONS 105: the PS2 picture goes in for its TXD only, as ps2row_clash, and ps2row gets hassibling=1.
    assert_eq!(plan.count("txd texture"), 1, "{}", plan.report());
    gtacore::import::ps3::apply(&plan).unwrap();
    let db = TextureDatabase::open(&usrdir.join("texdb/gta3/gta3.txt")).unwrap();
    let base = db.find_by_name("ps2row").unwrap();
    assert_eq!(db.property_of(base, "hassibling").as_deref(), Some("1"));
    assert_eq!(db.decode(base).unwrap().pixels, vec![128; 8]);
    let child = db.find_by_name("ps2row_clash").unwrap();
    assert_eq!(db.decode(child).unwrap().pixels, vec![250, 10, 10, 255, 10, 250, 10, 255]); // PS2 alpha 128 = opaque
}

#[test]
fn ps3_import_gives_each_txd_its_own_picture_when_the_sources_differ() {
    // DECISIONS 105: two TXDs with other pictures of one name. The picture most TXDs give (here the first read of a
    // tie) takes the row; the other TXD gets NAME_<txd>, as the game's own databases hold such clashes.
    let root = temp("ps3_import_txd_children");
    let usrdir = root.join("USRDIR");
    let grey = ImageRGBA { width: 2, height: 1, pixels: vec![128; 8] };
    write_database(&usrdir.join("texdb/gta3"), "gta3", "ps3", &[("wall", grey)], true);
    let mut archive = gtacore::archive::img::Archive::default();
    let mut clump = rw(0x10, &[]);
    clump.resize(2048, 0);
    archive.add("a.dff", clump).unwrap();
    fs::write(usrdir.join("texdb/gta3.img"), archive.build().unwrap()).unwrap();
    let red = [250, 10, 10, 255, 250, 10, 10, 255];
    let blue = [10, 10, 250, 255, 10, 10, 250, 255];
    fs::write(root.join("one.txd"), pc_txd("wall", red)).unwrap();
    fs::write(root.join("two.txd"), pc_txd("wall", blue)).unwrap();
    let plan = gtacore::import::ps3::plan(&usrdir, &[root.join("one.txd"), root.join("two.txd")], false, false).unwrap();
    assert_eq!(plan.count("conflict"), 0, "{}", plan.report());
    assert_eq!(plan.count("replaced"), 1, "{}", plan.report());
    assert_eq!(plan.count("txd texture"), 1, "{}", plan.report());
    gtacore::import::ps3::apply(&plan).unwrap();
    let db = TextureDatabase::open(&usrdir.join("texdb/gta3/gta3.txt")).unwrap();
    let base = db.find_by_name("wall").unwrap();
    let child = db.find_by_name("wall_two").unwrap();
    assert_eq!(db.property_of(base, "hassibling").as_deref(), Some("1"));
    // pc_txd holds BGRA
    assert_eq!(db.decode(base).unwrap().pixels[..4], [10, 10, 250, 255]);
    assert_eq!(db.decode(child).unwrap().pixels[..4], [250, 10, 10, 255]);
}

#[test]
fn ps3_rgba4444_is_written_as_big_endian_words() {
    let root = source("ps3_4444", "ps3");
    let mut db = open(&root.join("src"));
    // Only values a 4 bit channel can hold, so the round trip must be exact.
    let image = ImageRGBA { width: 4, height: 4, pixels: [0x11u8, 0x44, 0xAA, 0xFF].repeat(16) };
    db.replace(0, image.clone(), None).unwrap();
    db.set_store_as(0, StoreAs::Rgba4444);
    db.save_as(&root.join("out")).unwrap();
    let dat = read(root.join("out/db.ps3.dat"));
    assert_eq!(be16(&dat, 2), 0x8033);
    assert_eq!(be16(&dat, 16), 0x14AF);
    assert_eq!(open(&root.join("out")).decode(0).unwrap().pixels, image.pixels);
}

/// A PC (Direct3D 9) dictionary of one DXT texture with the data of its levels.
fn dxt_txd(name: &str, format: &[u8; 4], width: u16, height: u16, levels: &[Vec<u8>]) -> Vec<u8> {
    let mut field = name.as_bytes().to_vec();
    field.resize(32, 0);
    let mut body = [9u32, 0].map(u32::to_le_bytes).concat();
    body.extend(field);
    body.extend([0u8; 32]);
    body.extend(0x0200u32.to_le_bytes());
    body.extend(format);
    body.extend(width.to_le_bytes());
    body.extend(height.to_le_bytes());
    body.extend([16, levels.len() as u8, 4, 8]);
    for l in levels {
        body.extend((l.len() as u32).to_le_bytes());
        body.extend(l);
    }
    let native = rw(0x15, &[rw(1, &body), rw(3, &[])].concat());
    rw(0x16, &[rw(1, &1u32.to_le_bytes()), native].concat())
}

fn pictures(txd: &[u8]) -> gtacore::texture::picture::Picture {
    gtacore::texture::txd::pictures(txd).unwrap().remove(0).1
}

/// The payload of the last record of a PS3 database.
fn last_payload(dat: &[u8]) -> Vec<u8> {
    let mut at = 0;
    loop {
        let end = at + 12 + be32(dat, at + 8) as usize;
        if end == dat.len() {
            return dat[at + 16..].to_vec();
        }
        at = end;
    }
}

#[test]
fn dxt_data_of_a_txd_is_stored_byte_for_byte() {
    // blocks no encoder of ours makes: equal endpoints with mixed indices, three colours, index 3
    let block = |n: u8| vec![n, 0x12, n.wrapping_mul(7), 0x34, 0x1B, n, 0xE4, 0x55];
    let blocks = |from: u8, count: u8| (from..from + count).flat_map(block).collect::<Vec<u8>>();
    let root = source("dxt_copied", "ps3");
    let store = |picture, folder: &str| {
        let mut db = open(&root.join("src"));
        db.add_picture("tex", picture, None).unwrap();
        db.save_as(&root.join(folder)).unwrap();
        (last_payload(&read(root.join(folder).join("db.ps3.dat"))), open(&root.join(folder)))
    };
    // every level is in the file: 8x8, 4x4, 2x2, 1x1
    let all = [blocks(1, 4), blocks(5, 1), blocks(6, 1), blocks(7, 1)];
    let whole = pictures(&dxt_txd("tex", b"DXT1", 8, 8, &all));
    assert_eq!(store(whole.clone(), "whole").0, all.concat());
    // the levels it lacks are made from the first one
    let (part, db) = store(pictures(&dxt_txd("tex", b"DXT1", 8, 8, &all[..2])), "part");
    assert_eq!(part.len(), all.concat().len());
    assert_eq!(part[..40], all.concat()[..40]);
    assert_eq!(db.decode(db.find_by_name("tex").unwrap()).unwrap(), whole.image);
    // DXT3: the colour halves stay in every level
    let wide: Vec<Vec<u8>> = all.iter().map(|l| l.chunks(8).flat_map(|b| [&[0x0F, 0xF0, 0x73, 0x21, 0, 0xFF, 0x10, 0x32][..], b].concat()).collect()).collect();
    let (stored, _) = store(pictures(&dxt_txd("tex", b"DXT3", 8, 8, &wide)), "dxt3");
    assert_eq!(stored.len(), 2 * all.concat().len());
    assert!(stored.chunks(16).zip(wide.concat().chunks(16)).all(|(a, b)| a[8..] == b[8..]));
    let (stored, _) = store(pictures(&dxt_txd("tex", b"DXT5", 8, 8, &wide)), "dxt5");
    assert_eq!(stored, wide.concat());
    // the phone's other formats do not get DXT
    let mut phone = open(&source("dxt_copied_etc", "etc").join("src"));
    phone.add_picture("tex", whole, None).unwrap();
    let out = root.join("phone");
    phone.save_as(&out).unwrap();
    assert_eq!(open(&out).encoding_of(phone.entries.len() - 1, "etc"), Some(0x1401));
}

#[test]
fn levels_a_picture_brings_are_used_and_the_rest_come_from_the_first() {
    let root = source("own_levels", "ps3");
    let solid = |w: u32, v: u8| ImageRGBA { width: w, height: w, pixels: [v, v, v, 255].repeat((w * w) as usize) };
    let picture = gtacore::texture::picture::Picture { image: solid(16, 0), mips: vec![solid(8, 255)], dxt: None, single: false };
    let mut db = open(&root.join("src"));
    db.add_picture("tex", picture, None).unwrap();
    db.save_as(&root.join("out")).unwrap();
    let payload = last_payload(&read(root.join("out/db.ps3.dat")));
    let shade = |from: usize, w: u32| gtacore::texture::codec::decode_dxt1(&payload[from..], w, w, Endian::Little).unwrap().pixels[0];
    assert_eq!((shade(0, 16), shade(128, 8), shade(160, 4), shade(168, 2)), (0, 255, 0, 0));
}

#[test]
fn a_worse_copy_of_the_same_picture_is_stored_again_once() {
    let root = source("held_worse", "ps3");
    let image = confetti(16, 16);
    let mut db = open(&root.join("src"));
    // the copy in the database: compressed from a picture that is a little off
    let mut off = image.clone();
    off.pixels.chunks_exact_mut(4).for_each(|p| p[0] = p[0].saturating_add(40));
    db.replace(0, off, None).unwrap();
    db.save_as(&root.join("bad")).unwrap();
    let mut db = open(&root.join("bad"));
    let picture = image.into();
    assert_eq!(db.held_worse(&[(0, &picture)]), [true]);
    db.replace_picture(0, picture.clone(), None).unwrap();
    db.save_as(&root.join("good")).unwrap();
    assert_eq!(open(&root.join("good")).held_worse(&[(0, &picture)]), [false]);
}

/// Blocks of many colours, which DXT cannot hold.
fn confetti(width: u32, height: u32) -> ImageRGBA {
    let mut image = make_image(width, height, 0);
    for (i, p) in image.pixels.chunks_exact_mut(4).enumerate() {
        let n = (i as u32).wrapping_mul(2_654_435_761) >> 13;
        p.copy_from_slice(&[(n & 1) as u8 * 200, (n >> 1 & 1) as u8 * 200, (n >> 2 & 1) as u8 * 200, 255]);
    }
    image
}

#[test]
fn pictures_dxt_spoils_are_stored_without_it() {
    let root = temp("exact");
    let specs: Vec<Spec> = ["plain", "signs", "neon", "wide", "old"].map(|n| (n, gradient(16, 16))).into();
    write_database(&root.join("src"), "db", "ps3", &specs, true);
    let mut db = open(&root.join("src"));
    let mut neon = confetti(16, 16);
    neon.pixels[3] = 0;
    db.replace(0, gradient(16, 16), None).unwrap();
    db.replace(1, confetti(32, 16), None).unwrap();
    db.replace(2, neon.clone(), None).unwrap();
    db.replace(3, confetti(512, 256), None).unwrap();
    let done = db.keep_exact(6.0);
    assert_eq!((done.rgb565, done.rgba8888), (vec![1], vec![2]));
    assert_eq!(done.kept.iter().map(|k| k.0).collect::<Vec<_>>(), [3]); // larger than any the game has
    // the smaller levels keep the line length in video memory, not in the file
    let (mut file, mut video) = (0, 0);
    for n in 0..6 {
        let (w, h) = ((32usize >> n).max(1), (16usize >> n).max(1));
        file += 2 * w * h - w.div_ceil(4) * h.div_ceil(4) * 8;
        video += 2 * 32 * h - w.div_ceil(4) * h.div_ceil(4) * 8;
    }
    for n in 0..5 {
        let w = 16usize >> n;
        file += 4 * w * w - w.div_ceil(4) * w.div_ceil(4) * 16;
        video += 4 * 16 * w - w.div_ceil(4) * w.div_ceil(4) * 16;
    }
    assert_eq!((done.file_bytes, done.video_bytes), (file, video));
    db.save_as(&root.join("out")).unwrap();
    let out = open(&root.join("out"));
    let encodings: Vec<_> = (0..5).map(|i| out.encoding_of(i, "ps3").unwrap()).collect();
    assert_eq!(encodings[..4], [0x83F0, 0x8363, 0x1401, 0x83F0]);
    assert_eq!(out.property_of(1, "format").as_deref(), Some("8"));
    assert_eq!(out.property_of(2, "format").as_deref(), Some("1"));
    assert_eq!(out.property_of(0, "format"), None);
    // 565 is within half a step (5 bits: 4 of 255), 8888 exact
    let signs = out.decode(1).unwrap().pixels;
    assert!(signs.iter().zip(&confetti(32, 16).pixels).all(|(a, b)| a.abs_diff(*b) <= 4));
    assert_eq!(out.decode(2).unwrap(), neon);
    // the mobile platforms store pictures in another way
    let mut mobile = open(&source("exact_mobile", "dxt").join("src"));
    mobile.replace(0, confetti(4, 4), None).unwrap();
    assert_eq!(mobile.keep_exact(0.0), db::Exact::default());
}

#[test]
fn the_text_file_keeps_its_line_ends() {
    for (test, end) in [("ends_lf", "\n"), ("ends_crlf", "\r\n")] {
        let root = source(test, "dxt");
        let path = root.join("src/db.txt");
        let lines = text(&path).replace("\r\n", end);
        fs::write(&path, &lines).unwrap();
        open(&root.join("src")).save_as(&root.join("out")).unwrap();
        assert_eq!(text(root.join("out/db.txt")), lines);
    }
}

#[test]
fn ps3_import_puts_a_txd_picture_on_the_row_its_affiliate_points_to() {
    // DECISIONS 108: the game reads NAME_<txd> for a TXD when NAME has hassibling=1, and an affiliate row shows the
    // picture of the row it points to. So the TXD's picture replaces that parent; when TXDs sharing the parent give
    // different pictures, the parent takes the first and the others get their own rows.
    let root = temp("ps3_import_affiliate_parent");
    let usrdir = root.join("USRDIR");
    let dir = usrdir.join("texdb/gta3");
    let grey = ImageRGBA { width: 2, height: 1, pixels: vec![128; 8] };
    write_database(&dir, "gta3", "ps3", &[("wall", grey.clone()), ("brick", grey.clone()), ("slate", grey)], true);
    fs::write(
        dir.join("gta3.txt"),
        "\"wall\" width=2 height=1 hassibling=1\r\n\"brick\" width=2 height=1\r\n\"slate\" width=2 height=1\r\n\
         \"wall_one\" \"affiliate=brick\"\r\n\"wall_two\" \"affiliate=wall\"\r\n\"tile\" \"affiliate=slate\" hassibling=1\r\n",
    )
    .unwrap();
    append(dir.join("gta3.ps3.toc"), &[0xFF; 12]);
    let mut archive = gtacore::archive::img::Archive::default();
    let mut clump = rw(0x10, &[]);
    clump.resize(2048, 0);
    archive.add("a.dff", clump).unwrap();
    fs::write(usrdir.join("texdb/gta3.img"), archive.build().unwrap()).unwrap();
    let red = [250, 10, 10, 255, 250, 10, 10, 255];
    let blue = [10, 10, 250, 255, 10, 10, 250, 255];
    let green = [10, 250, 10, 255, 10, 250, 10, 255];
    fs::write(root.join("one.txd"), pc_txd("wall", red)).unwrap();
    fs::write(root.join("two.txd"), pc_txd("wall", blue)).unwrap();
    fs::write(root.join("three.txd"), pc_txd("brick", green)).unwrap();
    fs::write(root.join("four.txd"), pc_txd("tile", red)).unwrap();
    fs::write(root.join("five.txd"), pc_txd("tile", blue)).unwrap();
    let files = [root.join("one.txd"), root.join("two.txd"), root.join("three.txd"), root.join("four.txd"), root.join("five.txd")];
    let plan = gtacore::import::ps3::plan(&usrdir, &files, false, false).unwrap();
    assert_eq!(plan.count("conflict"), 0, "{}", plan.report());
    gtacore::import::ps3::apply(&plan).unwrap();
    let db = TextureDatabase::open(&dir.join("gta3.txt")).unwrap();
    let pixel = |name: &str| db.decode(db.find_by_name(name).unwrap()).unwrap().pixels[..4].to_vec();
    // pc_txd holds BGRA
    assert_eq!(pixel("wall_one"), [10, 10, 250, 255]); // one.txd: through brick
    assert_eq!(pixel("brick"), [10, 10, 250, 255]);
    assert_eq!(pixel("wall_two"), [250, 10, 10, 255]); // two.txd: through wall
    assert_eq!(pixel("wall"), [250, 10, 10, 255]);
    assert_eq!(pixel("brick_three"), [10, 250, 10, 255]); // three.txd shares brick with one.txd, other picture
    assert!(db.is_affiliate(db.find_by_name("wall_one").unwrap()));
    // A base row that is itself an affiliate stays one for the first TXD; the other gets NAME_<txd>.
    assert!(db.is_affiliate(db.find_by_name("tile").unwrap()));
    // (a tie: the first read wins, and files are read in name order, five before four)
    assert_eq!(pixel("slate"), [250, 10, 10, 255]);
    assert_eq!(pixel("tile_four"), [10, 10, 250, 255]);
}

#[test]
fn ps3_import_spells_a_txd_row_as_the_ide_does() {
    // DECISIONS 130: the game looks for NAME_<txd> with the TXD's name as the first IDE line writes it, case-sensitive.
    // A row in another case is never read, so the picture must not go there.
    let root = temp("ps3_import_txd_case");
    let usrdir = root.join("USRDIR");
    let dir = usrdir.join("texdb/gta3");
    let grey = ImageRGBA { width: 2, height: 1, pixels: vec![128; 8] };
    write_database(&dir, "gta3", "ps3", &[("wall", grey.clone()), ("brick", grey.clone()), ("wall_gap", grey)], true);
    fs::write(
        dir.join("gta3.txt"),
        "\"wall\" width=2 height=1 hassibling=1\r\n\"brick\" width=2 height=1\r\n\"wall_gap\" width=2 height=1\r\n\
         \"wall_GAP\" \"affiliate=brick\"\r\n",
    )
    .unwrap();
    append(dir.join("gta3.ps3.toc"), &[0xFF; 4]);
    let mut archive = gtacore::archive::img::Archive::default();
    let mut clump = rw(0x10, &[]);
    clump.resize(2048, 0);
    archive.add("a.dff", clump).unwrap();
    fs::write(usrdir.join("texdb/gta3.img"), archive.build().unwrap()).unwrap();
    fs::create_dir_all(usrdir.join("data/maps")).unwrap();
    fs::write(usrdir.join("data/gta.dat"), "IDE DATA\\MAPS\\A.IDE\r\n").unwrap();
    fs::write(usrdir.join("data/maps/a.ide"), "objs\n1, shop, GAP, 100, 0\n2, shop2, gap, 100, 0\n3, bar, BarX, 100, 0\nend\ntxdp\nCafe, bar\nend\n").unwrap();
    let colours = [("aaa", 250u8), ("aab", 250), ("bar", 60), ("brk", 200), ("cafe", 30), ("gap", 90)];
    for (txd, v) in colours {
        let name = if txd == "brk" { "brick" } else { "wall" };
        fs::write(root.join(format!("{txd}.txd")), pc_txd(name, [v, v, v, 255, v, v, v, 255])).unwrap();
    }
    fs::remove_file(root.join("bar.txd")).unwrap();
    fs::write(root.join("barx.txd"), pc_txd("wall", [60, 60, 60, 255, 60, 60, 60, 255])).unwrap();
    let files: Vec<_> = ["aaa", "aab", "barx", "brk", "cafe", "gap"].iter().map(|t| root.join(format!("{t}.txd"))).collect();
    let plan = gtacore::import::ps3::plan(&usrdir, &files, false, false).unwrap();
    gtacore::import::ps3::apply(&plan).unwrap();
    let db = TextureDatabase::open(&dir.join("gta3.txt")).unwrap();
    let pixel = |name: &str| db.decode(db.find_by_name(name).unwrap_or_else(|| panic!("{name}: {}", plan.report()))).unwrap().pixels[0];
    assert_eq!(pixel("wall"), 250);
    assert_eq!(pixel("wall_BarX"), 60); // objs
    assert_eq!(pixel("wall_Cafe"), 30); // txdp
    // The game's lowercase row stays as it was; the row it reads, an affiliate of brick, gives the TXD's picture.
    assert_eq!(pixel("wall_gap"), 128);
    let read = db.find_by_name("wall_GAP").unwrap();
    let shown = if db.is_affiliate(read) { db.affiliate_root_of(read).unwrap() } else { read };
    assert_eq!(db.decode(shown).unwrap().pixels[0], 90);
    assert!(db.find_by_name("wall_barx").is_none() && db.find_by_name("wall_cafe").is_none());
}

#[test]
fn ps3_import_gives_every_txd_the_row_the_game_reads() {
    // DECISIONS 130: a whole map with a row shared by several TXDs, a NAME_<txd> row whose NAME lacks hassibling, a mark
    // on the row NAME points to, and a name held in two spellings. Each TXD must end with its own picture.
    let root = temp("ps3_import_rows_read");
    let usrdir = root.join("USRDIR");
    let dir = usrdir.join("texdb/gta3");
    let grey = ImageRGBA { width: 2, height: 1, pixels: vec![128; 8] };
    let rows = ["wall", "wall_own", "wire", "other", "ivy_leaf", "blockLOD", "blocklod"];
    write_database(&dir, "gta3", "ps3", &rows.map(|n| (n, grey.clone())), true);
    let mut text: String = rows.iter().map(|n| format!("\"{n}\" width=2 height=1\r\n")).collect();
    text = text.replace("\"wall\" width=2 height=1", "\"wall\" width=2 height=1 hassibling=1");
    text = text.replace("\"ivy_leaf\" width=2 height=1", "\"ivy_leaf\" width=2 height=1 hassibling=1");
    text += "\"wall_two\" \"affiliate=wall_own\"\r\n\"wall_three\" \"affiliate=wall_own\"\r\n\"wire_pole\" \"affiliate=other\"\r\n";
    text += "\"ivy\" \"affiliate=ivy_leaf\"\r\n\"ivy_hotel\" \"affiliate=ivy_leaf\"\r\n";
    fs::write(dir.join("gta3.txt"), text).unwrap();
    append(dir.join("gta3.ps3.toc"), &[0xFF; 20]);
    let mut archive = gtacore::archive::img::Archive::default();
    let mut clump = rw(0x10, &[]);
    clump.resize(2048, 0);
    archive.add("a.dff", clump).unwrap();
    fs::write(usrdir.join("texdb/gta3.img"), archive.build().unwrap()).unwrap();
    let sources = [
        ("own", "wall", 10u8), ("two", "wall", 20), ("three", "wall", 20), // two TXDs against the owner of wall_own
        ("yard", "wire", 30), ("pole", "wire", 40), ("shed", "other", 45), // wire_pole is there, wire is not marked
        ("leaf", "ivy", 50), ("hotel", "ivy", 60), ("street", "ivy", 70), ("park", "ivy", 70), // the mark is on ivy_leaf
        ("far1", "blocklod", 80), ("far2", "blocklod", 90), // blockLOD and blocklod
    ];
    let mut files = Vec::new();
    for (txd, name, v) in sources {
        files.push(root.join(format!("{txd}.txd")));
        fs::write(files.last().unwrap(), pc_txd(name, [v, v, v, 255, v, v, v, 255])).unwrap();
    }
    let plan = gtacore::import::ps3::plan_full(&usrdir, &files, false, false, true, false, Default::default(), None).unwrap();
    gtacore::import::ps3::apply(&plan).unwrap();
    let db = TextureDatabase::open(&dir.join("gta3.txt")).unwrap();
    // GetTexture (PS3 0x81ef0): NAME, then NAME_<txd> when a row on the way to NAME's picture has hassibling.
    let entry = |name: &str, sibling: &mut bool| {
        let mut row = db.find_by_name(name)?;
        loop {
            *sibling |= db.property_of(row, "hassibling").is_some();
            match db.affiliate_target_of(row) {
                Some(next) => row = next,
                None => return Some(row),
            }
        }
    };
    let read = |name: &str, txd: &str| {
        let mut sibling = false;
        let base = entry(name, &mut sibling);
        let own = if sibling { entry(&format!("{name}_{txd}"), &mut sibling) } else { None };
        db.decode(own.or(base).unwrap()).unwrap().pixels[0]
    };
    for (txd, name, v) in sources {
        let spellings: &[&str] = if name == "blocklod" { &["blocklod", "blockLOD"] } else { &[name] };
        for name in spellings {
            assert_eq!(read(name, txd), v, "{name} of {txd}.txd\n{}", plan.report());
        }
    }
}

/// A PC model of one triangle with one material that asks for `texture`; `size` is its side.
fn pc_dff(texture: &str, size: f32) -> Vec<u8> {
    let words = |w: &[u32]| -> Vec<u8> { w.iter().flat_map(|x| x.to_le_bytes()).collect() };
    let floats = |w: &[f32]| -> Vec<u8> { w.iter().flat_map(|x| x.to_le_bytes()).collect() };
    let string = |t: &str| {
        let mut b = t.as_bytes().to_vec();
        b.resize(t.len() / 4 * 4 + 4, 0);
        rw(2, &b)
    };
    let texture = rw(6, &[rw(1, &words(&[0x1106])), string(texture), string(""), rw(3, &[])].concat());
    let material = rw(7, &[rw(1, &[words(&[0, 0xFFFF_FFFF, 0, 1]), floats(&[1.0, 1.0, 1.0])].concat()), texture, rw(3, &[])].concat());
    let materials = rw(8, &[rw(1, &words(&[1, u32::MAX])), material].concat());
    let mut body = words(&[0x0001_0006, 1, 3, 1]); // positions + UV
    body.extend(floats(&[0.0, 0.0, 1.0, 0.0, 0.0, 1.0]));
    body.extend([1u16, 0, 0, 2].iter().flat_map(|x| x.to_le_bytes()));
    body.extend(floats(&[0.0, 0.0, 0.0, 2.0]));
    body.extend(words(&[1, 0]));
    body.extend(floats(&[0.0, 0.0, 0.0, size, 0.0, 0.0, 0.0, size, 0.0]));
    let geometry = rw(15, &[rw(1, &body), materials, rw(3, &[])].concat());
    let mut frame = words(&[1]);
    frame.extend(floats(&[1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0]));
    frame.extend(words(&[u32::MAX, 0]));
    let frames = rw(14, &[rw(1, &frame), rw(3, &[])].concat());
    let atomic = rw(20, &[rw(1, &words(&[0, 0, 5, 0])), rw(3, &[])].concat());
    let geometries = rw(26, &[rw(1, &words(&[1])), geometry].concat());
    rw(16, &[rw(1, &words(&[1, 0, 0])), frames, geometries, atomic, rw(3, &[])].concat())
}

#[test]
fn ps3_import_gives_a_txd_the_picture_of_its_parent() {
    // DECISIONS 130: the PS2 shows the parent TXD's texture (txdp) where the model's own TXD has none.
    let root = temp("ps3_import_parent");
    let usrdir = root.join("USRDIR");
    let dir = usrdir.join("texdb/gta3");
    let grey = ImageRGBA { width: 2, height: 1, pixels: vec![128; 8] };
    write_database(&dir, "gta3", "ps3", &[("roof", grey)], true);
    let mut archive = gtacore::archive::img::Archive::default();
    archive.add("house.dff", pc_dff("roof", 1.0)).unwrap();
    fs::write(usrdir.join("texdb/gta3.img"), archive.build().unwrap()).unwrap();
    let source = root.join("source/data");
    fs::create_dir_all(usrdir.join("data/maps")).unwrap();
    fs::create_dir_all(source.join("maps")).unwrap();
    fs::write(usrdir.join("data/gta.dat"), "IDE DATA\\MAPS\\A.IDE\r\n").unwrap();
    let ide = "objs\n1, house, House_t, 100, 0\nend\ntxdp\nHouse_t, generic\nend\n";
    fs::write(usrdir.join("data/maps/a.ide"), ide).unwrap();
    fs::write(source.join("maps/a.ide"), ide).unwrap();
    let mut files = vec![source.join("maps/a.ide"), root.join("source/house.dff")];
    fs::write(&files[1], pc_dff("roof", 2.0)).unwrap();
    for (txd, v) in [("one", 10u8), ("two", 10), ("three", 10), ("generic", 90)] {
        files.push(root.join(format!("{txd}.txd")));
        fs::write(files.last().unwrap(), pc_txd("roof", [v, v, v, 255, v, v, v, 255])).unwrap();
    }
    let plan = gtacore::import::ps3::plan_full(&usrdir, &files, false, false, true, false, Default::default(), None).unwrap();
    gtacore::import::ps3::apply(&plan).unwrap();
    let db = TextureDatabase::open(&dir.join("gta3.txt")).unwrap();
    let pixel = |name: &str| db.decode(db.find_by_name(name).unwrap_or_else(|| panic!("{name}: {}", plan.report()))).unwrap().pixels[0];
    assert_eq!([pixel("roof"), pixel("roof_generic"), pixel("roof_House_t")], [10, 90, 90]);
}

#[test]
fn ps3_import_of_a_new_txd_keeps_the_game_picture_of_a_shared_name() {
    // DECISIONS 109: a new map's TXD with a texture name the game uses gets NAME_<txd>; the game's row stays.
    let root = temp("ps3_import_new_txd");
    let usrdir = root.join("USRDIR");
    let grey = ImageRGBA { width: 2, height: 1, pixels: vec![128; 8] };
    write_database(&usrdir.join("texdb/gta3"), "gta3", "ps3", &[("wall", grey)], true);
    let mut archive = gtacore::archive::img::Archive::default();
    let mut clump = rw(0x10, &[]);
    clump.resize(2048, 0);
    archive.add("a.dff", clump).unwrap();
    fs::write(usrdir.join("texdb/gta3.img"), archive.build().unwrap()).unwrap();
    fs::write(root.join("arena.txd"), pc_txd("wall", [250, 10, 10, 255, 250, 10, 10, 255])).unwrap();
    let plan = gtacore::import::ps3::plan_full(&usrdir, &[root.join("arena.txd")], false, false, false, true, Default::default(), None).unwrap();
    gtacore::import::ps3::apply(&plan).unwrap();
    let db = TextureDatabase::open(&usrdir.join("texdb/gta3/gta3.txt")).unwrap();
    let base = db.find_by_name("wall").unwrap();
    assert_eq!(db.decode(base).unwrap().pixels[..4], [255, 255, 255, 255][..4].iter().map(|_| 128).collect::<Vec<u8>>()[..]);
    assert_eq!(db.property_of(base, "hassibling").as_deref(), Some("1"));
    assert_eq!(db.decode(db.find_by_name("wall_arena").unwrap()).unwrap().pixels[..4], [10, 10, 250, 255]);
}
