//! IMG archives (port of the Img_* tests of tests/test_img.cpp).
mod common;
use common::*;
use gtacore::archive::img::{self, Archive, ArchiveFile, Entry, SECTOR};

fn named(entries: Vec<(&str, Vec<u8>)>) -> Archive {
    let mut a = Archive::default();
    for (name, data) in entries {
        a.add(name, data).unwrap();
    }
    a
}

/// A hand-written directory: (offset sectors, sectors, name).
fn directory(rows: &[(u32, u16, &str)]) -> Vec<u8> {
    let mut blob = b"VER2".to_vec();
    put32(&mut blob, rows.len() as u32);
    for &(offset, sectors, name) in rows {
        put32(&mut blob, offset);
        put16(&mut blob, sectors);
        put16(&mut blob, 0);
        let mut field = name.as_bytes().to_vec();
        field.resize(24, 0);
        blob.extend(field);
    }
    blob.resize(SECTOR, 0);
    blob
}

fn add_sector(blob: &mut Vec<u8>, data: &[u8]) {
    let end = blob.len() + SECTOR;
    blob.extend_from_slice(data);
    blob.resize(end, 0);
}

fn warns(a: &Archive, needle: &str) -> bool {
    a.warnings.iter().any(|w| w.contains(needle))
}

fn names(a: &Archive) -> Vec<String> {
    a.entries.iter().map(|e| e.name.clone()).collect()
}

#[test]
fn parse_build_round_trip_is_byte_identical() {
    let a = named(vec![("alpha.dff", clump(100)), ("beta.dff", clump(5000))]);
    let blob = a.build().unwrap();
    let again = Archive::parse(&blob).unwrap();
    assert_eq!(again.entries.len(), 2);
    assert_eq!(again.build().unwrap(), blob);
    assert_eq!(blob.len() % SECTOR, 0);
}

#[test]
fn an_archive_read_from_its_file_is_the_parsed_one() {
    let good = named(vec![("a.dff", clump(100)), ("b.col", vec![7; 3000]), ("c.txd", chunk(0x16, &[1; 40]))]).build().unwrap();
    // a gap with data and one without, a second size word, more data after the last entry (not a whole sector)
    let mut gaps = directory(&[(2, 1, "a.dff"), (4, 1, "b.col")]);
    gaps[8 + 6] = 1;
    for data in [&[9; 5][..], &clump(8), &[], &[1; 10]] {
        add_sector(&mut gaps, data);
    }
    gaps.extend([3; 7]);
    let mut drifted = directory(&[(1, 1, "one.dff"), (3, 1, "two.dff")]);
    add_sector(&mut drifted, &clump(100));
    add_sector(&mut drifted, &clump(200));
    let outside = directory(&[(1, 1, "a.col"), (900, 1, "b.col")]);
    let cut = good[..good.len() - SECTOR].to_vec();
    let empty = b"VER2\0\0\0\0".to_vec();
    let file = std::env::temp_dir().join(format!("gtacore_archive_file_{}.img", std::process::id()));
    for blob in [good, gaps, drifted, outside, cut, empty, b"VER2\x09\0\0\0".to_vec(), b"VER1".to_vec()] {
        std::fs::write(&file, &blob).unwrap();
        let (whole, opened) = match (Archive::parse(&blob), ArchiveFile::open(&file)) {
            (Ok(a), Ok(b)) => (a, b),
            (a, b) => {
                assert_eq!(a.err().unwrap(), b.err().unwrap());
                continue;
            }
        };
        assert_eq!(opened.names().collect::<Vec<_>>(), names(&whole));
        assert_eq!(opened.warnings().unwrap(), whole.warnings);
        for (i, e) in whole.entries.iter().enumerate() {
            assert_eq!(opened.stored(i).unwrap(), e.data);
            assert_eq!(opened.exact(i).unwrap(), img::exact_bytes(e));
        }
        let loaded = opened.into_archive().unwrap();
        assert_eq!(format!("{loaded:?}"), format!("{whole:?}"));
        let built = loaded.build().unwrap();
        assert_eq!(loaded.builds_to(&blob).unwrap(), built == blob);
        assert!(loaded.builds_to(&built).unwrap());
        loaded.write_to(&file).unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), built);
    }
    std::fs::remove_file(&file).unwrap();
    assert!(ArchiveFile::open(&file).err().unwrap().starts_with("cannot open"));
}

#[test]
fn keeps_leftover_name_bytes_on_rebuild() {
    let mut blob = named(vec![("gamma.dff", clump(10))]).build().unwrap();
    blob[8 + 8 + 10] = 0x77; // a byte after the terminating zero of the name field
    let parsed = Archive::parse(&blob).unwrap();
    assert_eq!(parsed.entries[0].name, "gamma.dff");
    assert_eq!(parsed.build().unwrap(), blob);
}

#[test]
fn replace_add_erase_find_is_case_insensitive() {
    let mut a = named(vec![("Player.DFF", clump(10))]);
    assert_eq!(a.find("player.dff"), Some(0));
    a.replace(0, clump(3000)).unwrap();
    assert_eq!(a.entries[0].data.len() % SECTOR, 0);
    assert!(a.add("PLAYER.dff", clump(10)).unwrap_err().contains("'PLAYER.dff' already exists"));
    a.add("other.txd", b"x".to_vec()).unwrap();
    assert_eq!(a.find("other.TXD"), Some(1));
    a.erase(0);
    assert_eq!(a.find("player.dff"), None);
    assert_eq!(a.entries.len(), 1);
}

#[test]
fn rejects_bad_names_and_duplicates() {
    let mut a = Archive::default();
    assert_eq!(
        a.add("has space.dff", clump(1)).unwrap_err(),
        "invalid name 'has space.dff': ASCII letters, digits and punctuation only"
    );
    let long = "a".repeat(24);
    assert_eq!(a.add(&long, clump(1)).unwrap_err(), format!("invalid name '{long}': must be 1-23 bytes"));
    a.add("ok.dff", clump(1)).unwrap();
    let mut data = clump(1);
    data.resize(SECTOR, 0);
    a.entries.push(Entry { name: "OK.dff".into(), data, raw_name: Vec::new() });
    assert!(a.build().unwrap_err().contains("duplicate name 'OK.dff'"));
}

#[test]
fn parse_rejects_wrong_header_and_recovers_from_overrun() {
    assert_eq!(Archive::parse(b"VER1xxxxxxxxxxxx").unwrap_err(), "not a VER2 .img archive (missing 'VER2' header)");
    let mut blob = named(vec![("x.dff", clump(10))]).build().unwrap();
    blob[8..12].copy_from_slice(&[0xFF, 0xFF, 0xFF, 0]); // directory offset far past the end
    let recovered = Archive::parse(&blob).unwrap();
    assert!(recovered.layout_recovered);
    assert_eq!(names(&recovered), ["x.dff"]);
}

#[test]
fn exact_bytes_trims_render_ware_padding() {
    let a = named(vec![("trim.dff", clump(300))]);
    assert_eq!(a.entries[0].data.len(), 2048);
    assert_eq!(img::exact_bytes(&a.entries[0]).len(), 324);
}

#[test]
fn exact_bytes_keeps_data_past_the_clump_size() {
    // Mobile files can declare a clump that ends before its data does (cn2_ringking.dff).
    let mut dff = clump(300);
    dff.extend_from_slice(&[7; 100]);
    let a = named(vec![("long.dff", dff.clone())]);
    let exact = img::exact_bytes(&a.entries[0]);
    assert_eq!(exact.len(), a.entries[0].data.len());
    assert_eq!(exact[..dff.len()], dff[..]);
}

#[test]
fn drifted_directory_is_recovered_from_the_data() {
    // The directory puts the second clump one sector too late (the PC player.img problem).
    let mut blob = directory(&[(1, 1, "one.dff"), (3, 1, "two.dff")]);
    add_sector(&mut blob, &clump(100));
    add_sector(&mut blob, &clump(200));
    let a = Archive::parse(&blob).unwrap();
    assert!(a.layout_recovered);
    assert_eq!(names(&a), ["one.dff", "two.dff"]);
    assert_eq!(a.entries[1].data.len(), 2048);

    let again = Archive::parse(&a.build().unwrap()).unwrap();
    assert!(!again.layout_recovered);
    assert_eq!(again.entries.len(), 2);
    assert_eq!(again.entries[1].data, a.entries[1].data);
}

#[test]
fn recovery_warns_on_type_mismatch_and_unnamed_entries() {
    // The data holds a DFF, then a TXD (listed as b.dff), then one more DFF nobody names.
    let mut blob = directory(&[(1, 1, "a.dff"), (5, 1, "b.dff")]);
    add_sector(&mut blob, &clump(40));
    add_sector(&mut blob, &chunk(0x16, &[0; 4]));
    add_sector(&mut blob, &clump(40));
    let a = Archive::parse(&blob).unwrap();
    assert!(a.layout_recovered);
    assert_eq!(a.entries.len(), 3);
    assert_eq!(a.entries[2].name, "unnamed_2.dff");
    assert!(warns(&a, "'b.dff' is listed in the directory but its data is txd"));
    assert!(warns(&a, "data entry 2 has no directory name; kept as 'unnamed_2.dff'"));
}

#[test]
fn unlisted_non_zero_sectors_are_counted_and_warned() {
    // One listed entry at sector 1; sector 2 holds data no entry covers; sector 3 is zero padding.
    let mut blob = directory(&[(1, 1, "a.dff")]);
    add_sector(&mut blob, &clump(40));
    add_sector(&mut blob, &[0, 0, 0, 0, 0, 0x7F]);
    add_sector(&mut blob, &[]);
    let a = Archive::parse(&blob).unwrap();
    assert!(!a.layout_recovered);
    assert_eq!(a.unlisted_sectors, 1);
    assert!(warns(&a, "1 non-zero sector(s)"));
}

#[test]
fn gap_between_entries_keeps_the_directory_layout() {
    // a.dff at sector 1, b.dff at sector 3: sector 2 is a gap (prelit gta3.img had one before bobcat.dff).
    let mut blob = directory(&[(1, 1, "a.dff"), (3, 1, "b.dff")]);
    add_sector(&mut blob, &clump(40));
    add_sector(&mut blob, &[0, 0, 0, 0, 0, 0x7F]);
    add_sector(&mut blob, &clump(48));
    let a = Archive::parse(&blob).unwrap();
    assert!(!a.layout_recovered);
    assert_eq!(a.entries.len(), 2);
    assert_eq!(a.entries[1].name, "b.dff");
    assert_eq!(a.entries[1].data[..], blob[3 * SECTOR..4 * SECTOR]);
    assert_eq!(a.unlisted_sectors, 1);
}

#[test]
fn overlapping_entries_are_not_a_valid_directory() {
    let mut blob = directory(&[(1, 2, "a.dff"), (2, 1, "b.dff")]);
    add_sector(&mut blob, &clump(40));
    add_sector(&mut blob, &clump(40));
    assert!(Archive::parse(&blob).map(|a| a.layout_recovered).unwrap_or(true));
}

#[test]
fn archive_without_unlisted_data_has_no_unlisted_sectors() {
    let mut blob = directory(&[(1, 1, "a.dff")]);
    add_sector(&mut blob, &clump(40));
    assert_eq!(Archive::parse(&blob).unwrap().unlisted_sectors, 0);
}

#[test]
fn overstated_clump_size_survives_rebuild_unchanged() {
    // Shipped cutscene DFFs declare a clump size larger than the entry.
    let mut dff = clump(40);
    let inflated = (dff.len() - 12 + 600) as u32;
    set32(&mut dff, 4, inflated);
    let built = named(vec![("over.dff", dff.clone())]).build().unwrap();
    let b = Archive::parse(&built).unwrap();
    assert_eq!(b.entries.len(), 1);
    assert!(img::exact_bytes(&b.entries[0]).len() >= 12);
    assert_eq!(b.entries[0].data[4..6], dff[4..6]);
    assert_eq!(b.build().unwrap(), built);
}

#[test]
fn non_zero_second_size_word_is_reported() {
    let mut blob = named(vec![("a.dff", clump(40))]).build().unwrap();
    blob[8 + 6] = 3;
    let p = Archive::parse(&blob).unwrap();
    assert!(warns(&p, "second size word"));
    assert_eq!(p.entries.len(), 1);
}

fn ten() -> (Vec<String>, Vec<u8>) {
    let list: Vec<String> = (0..10).map(|i| format!("m{i}.dff")).collect();
    let a = named(list.iter().enumerate().map(|(i, n)| (n.as_str(), clump(1000 + 2200 * i))).collect());
    let blob = a.build().unwrap();
    (list, blob)
}

#[test]
fn names_shifted_by_one_row_are_kept_as_the_directory_lists_them() {
    // The way the PC player.img has it: every row carries the name and size of the previous entry, row 0 carries the
    // last one, and the offsets do not fit. Names stay in directory order (DECISIONS 88): row i names data run i.
    let (list, mut blob) = ten();
    let dir = blob[8..8 + 320].to_vec();
    for r in 0..10 {
        let src = (r + 9) % 10;
        blob[8 + 32 * r + 4..8 + 32 * r + 6].copy_from_slice(&dir[32 * src + 4..32 * src + 6]);
        blob[8 + 32 * r + 8..8 + 32 * r + 32].copy_from_slice(&dir[32 * src + 8..32 * src + 32]);
        blob[8 + 32 * r] = dir[32 * r] + 1;
    }
    let p = Archive::parse(&blob).unwrap();
    assert!(p.layout_recovered);
    assert!(!warns(&p, "shifted by one row"));
    let raw: Vec<String> = (0..10).map(|r| list[(r + 9) % 10].clone()).collect();
    assert_eq!(names(&p), raw);
}

#[test]
fn an_ordinary_drifted_directory_is_not_treated_as_shifted() {
    let (list, mut blob) = ten();
    (0..10).for_each(|r| blob[8 + 32 * r] += 1);
    let p = Archive::parse(&blob).unwrap();
    assert!(p.layout_recovered);
    assert!(!warns(&p, "shifted by one row"));
    assert_eq!(names(&p), list);
}
