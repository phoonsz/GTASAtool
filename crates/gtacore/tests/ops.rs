//! The checks behind the list's Check column, the report window and the bulk add/replace dialog
//! (port of tests/test_ops.cpp).
use gtacore::archive::img::Archive;
use gtacore::ops::{self, Check};

fn put32(o: &mut Vec<u8>, v: u32) {
    o.extend(v.to_le_bytes());
}

/// A top-level chunk of `kind` holding one Struct child with `payload` bytes.
fn top_chunk(kind: u32, payload: usize) -> Vec<u8> {
    let mut out = Vec::new();
    for v in [kind, payload as u32 + 12, 0x1803FFFF, 0x01, payload as u32, 0x1803FFFF] {
        put32(&mut out, v);
    }
    out.resize(out.len() + payload, 0xAA);
    out
}
fn clump(payload: usize) -> Vec<u8> {
    top_chunk(0x10, payload)
}
fn truncated(payload: usize, cut: usize) -> Vec<u8> {
    let mut b = clump(payload);
    b.truncate(b.len() - cut);
    b
}

#[test]
fn name_helpers() {
    assert_eq!(ops::kind_of("Elegant.DFF"), "DFF");
    assert_eq!(ops::kind_of("noextension"), "");
    assert_eq!(ops::kind_of("trailing."), "");
    assert_eq!(ops::lower("AbC.TxD"), "abc.txd");
}

#[test]
fn check_entry_classifies_like_the_command_line() {
    assert_eq!(ops::check_entry("a.dff", &clump(100)).0, Check::Ok);
    assert_eq!(ops::check_entry("a.col", &[1; 10]).0, Check::Ok); // only DFF/TXD are inspected
    // A top-level clump claiming more than is stored is the shipped cutscene layout: a warning, with the reason.
    let (check, why) = ops::check_entry("b.dff", &truncated(300, 100));
    assert!(check == Check::Warning && !why.is_empty());
    let (check, why) = ops::check_entry("c.txd", &[0x55; 12]);
    assert!(check == Check::Problem && !why.is_empty());
}

#[test]
fn validate_archive_counts_problems_and_warnings() {
    let mut a = Archive::default();
    a.add("good.dff", clump(100)).unwrap();
    a.add("over.dff", truncated(3000, 1500)).unwrap(); // must cross a sector: padding hides small overruns
    a.add("data.col", vec![1; 50]).unwrap();
    let r = ops::validate_archive(&a.build().unwrap());
    assert_eq!((r.problems, r.warnings), (0, 1));
    assert!(r.lines.last().unwrap().text.contains("3 entries"));
    assert!(ops::validate_archive(&[0; 5]).problems >= 1);
}

#[test]
fn check_render_ware_reports_summary() {
    let ok = ops::check_render_ware(&clump(64));
    assert_eq!(ok.problems, 0);
    assert!(ok.lines.last().unwrap().text.contains("1 top-level chunk"));
    assert!(ops::check_render_ware(&[0x55; 12]).problems >= 1);
}

#[test]
fn check_for_archive_guards_names_types_and_structure() {
    let mut a = Archive::default();
    a.add("car.dff", clump(100)).unwrap();
    a.add("car.txd", top_chunk(0x16, 40)).unwrap();
    let check = |name: &str, data: &[u8], allow: bool, existing| ops::check_for_archive(name, data, allow, &a, existing);

    assert!(check("car.dff", &clump(200), false, Some(0)).is_empty());
    assert!(check("new.dff", &clump(200), false, None).is_empty());
    // a name that does not fit the 24-byte directory field
    assert!(!check("this_name_is_far_too_long_for_img.dff", &clump(10), false, None).is_empty());
    // a TXD chunk inside a .dff
    assert!(!check("car.dff", &top_chunk(0x16, 40), false, Some(0)).is_empty());
    // a changed top-level chunk count is refused unless allowed
    let two = [clump(50), clump(60)].concat();
    assert!(!check("car.dff", &two, false, Some(0)).is_empty());
    assert!(check("car.dff", &two, true, Some(0)).is_empty());
}

#[test]
fn describe_wdgl_is_empty_for_plain_clumps() {
    assert!(ops::describe_wdgl(&clump(100)).is_empty());
}

#[test]
fn a_trailing_top_level_extension_after_the_clump_is_normal() {
    let a = Archive::default();
    let mut ext = Vec::new();
    // cars and many props end with an empty extension chunk
    for v in [0x03, 0, 0x1803FFFF] {
        put32(&mut ext, v);
    }
    let with_ext = [clump(100), ext.clone()].concat();
    assert!(ops::check_for_archive("new.dff", &with_ext, false, &a, None).is_empty());
    // but the first chunk must still be the clump
    let wrong_first = [ext, clump(10)].concat();
    assert!(!ops::check_for_archive("new.dff", &wrong_first, false, &a, None).is_empty());
}
