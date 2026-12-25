//! `GTASAtool game`: a PS3 USRDIR. import works on unpacked files; minfo reads the .obb archives and the mods folder
//! (DECISIONS 91, 99).
use gtacore::Result;
use std::path::Path;

pub fn import(usrdir: &Path, sources: &[String], dry_run: bool, allow_resize: bool, with_ipl: bool, whole_map: bool, uv2_in_weights: bool, exact: Option<f64>) -> Result<u8> {
    let sources: Vec<_> = sources.iter().map(std::path::PathBuf::from).collect();
    let prepare = gtacore::model::convert::PrepareOptions { uv2_in_weights, ..Default::default() };
    let plan = gtacore::import::ps3::plan_full(usrdir, &sources, allow_resize, with_ipl, whole_map, false, prepare, exact)?;
    let report = Path::new("ps3-import-report.csv");
    std::fs::write(report, plan.report()).map_err(|e| format!("{}: {e}", report.display()))?;
    print!("{}", plan.summary());
    if dry_run || plan.changes() == 0 {
        println!("nothing was written to the game (details in {})", report.display());
    } else {
        gtacore::import::ps3::apply(&plan)?;
        println!("imported; the originals are kept as .bak (details in {})", report.display());
    }
    Ok(u8::from(plan.count("failed") > 0))
}

/// `game minfo USRDIR [--dry-run]`: USRDIR/mods/models/MINFO.BIN made for the files the game loads with the mods folder.
pub fn minfo(usrdir: &Path, dry_run: bool, always: bool) -> Result<u8> {
    use gtacore::data::minfo::{make_for_mods_with, Outcome, MODS_PATH};
    let (outcome, files) = make_for_mods_with(usrdir, dry_run, always)?;
    if !files.has_archives() {
        println!("no .obb archives in {}: the loose files there were read instead", usrdir.display());
    }
    if !files.from_mods.is_empty() {
        println!("read from mods: {}", files.from_mods.join(", "));
    }
    for w in &files.wrong_case {
        println!("WARNING: {w}: the game does not load a mods file whose name case differs");
    }
    match outcome {
        Outcome::Written if dry_run => println!("{MODS_PATH} would be written (--dry-run: nothing written)"),
        Outcome::Written => println!("wrote {MODS_PATH} (an older one is kept as .bak)"),
        Outcome::Unchanged => println!("{MODS_PATH} is already right"),
        Outcome::NotNeeded => println!("the game's own MINFO.BIN fits these files: no {MODS_PATH} needed"),
    }
    Ok(u8::from(!files.wrong_case.is_empty()))
}

/// `game limits USRDIR [--mapcache]`: every map count of the files the game will load against its fixed limits
/// (DECISIONS 105). Exit 1 when one is passed.
pub fn limits(usrdir: &Path, mapcache: bool) -> Result<u8> {
    let mut files = gtacore::data::minfo::GameFiles::new(usrdir)?;
    let (limits, problems) = gtacore::data::limits::check(&mut |name: &str| files.open(name), mapcache)?;
    let mut bad = 0;
    for l in &limits {
        if !mapcache && l.what == "collision models" {
            continue;
        }
        let mark = if l.over() { bad += 1; "OVER" } else if l.used * 100 >= l.room * 98 { "full" } else { "" };
        println!("{:<4} {:>6} of {:<6} {}{}", mark, l.used, l.room, l.what, if l.note.is_empty() { String::new() } else { format!("  ({})", l.note) });
    }
    for p in &problems {
        println!("PROBLEM: {p}");
    }
    if !mapcache {
        println!("NOTE: without the SA_Patcher patch mapcache the game loads models/CINFO.BIN, made for the original map:");
        println!("      any change to models, ids or collision crashes it (add --mapcache when the EBOOT has that patch)");
    }
    if !files.from_mods.is_empty() {
        println!("read from mods: {} file(s)", files.from_mods.len());
    }
    Ok(u8::from(bad > 0 || !problems.is_empty()))
}

/// `game build USRDIR LIST OUT [--mapcache]`: OUT/mods made from the game's own files and the mods LIST names, in
/// order (DECISIONS 106). Exit 1 when the result passes a limit.
pub fn build(usrdir: &Path, list: &Path, out: &Path, mapcache: bool) -> Result<u8> {
    use gtacore::import::build;
    let text = std::fs::read_to_string(list).map_err(|e| format!("{}: {e}", list.display()))?;
    let mods = build::read_list(&text, list.parent().unwrap_or(Path::new(".")))?;
    let work = out.join(".work");
    let result = build::build(usrdir, &mods, out, &work, mapcache, &mut |m| println!("{m}"));
    let _ = std::fs::remove_dir_all(&work);
    let report = result?;
    print!("{report}");
    println!("report: {}", out.join("build-report.txt").display());
    Ok(u8::from(report.contains("THE GAME WILL NOT LOAD")))
}

/// `game cinfo USRDIR OUT.BIN [--compare ORIGINAL.BIN] [--no-mods]`: models/CINFO.BIN computed from the game's own
/// IDE, IPL and COL files (DECISIONS 110). --no-mods reads the archives only. Exit 1 when --compare finds a difference.
pub fn cinfo(usrdir: &Path, out: &Path, o: &crate::Options) -> Result<u8> {
    use gtacore::data::cinfo::{compare, compute, Cinfo};
    let mut files = gtacore::data::minfo::GameFiles::new(usrdir)?;
    let computed = if o.no_mods { compute(&mut |n: &str| files.original(n))? } else { compute(&mut |n: &str| files.open(n))? };
    let bytes = computed.cinfo.to_bytes();
    std::fs::write(out, &bytes).map_err(|e| format!("{}: {e}", out.display()))?;
    let c = &computed.cinfo;
    println!("{}: {} bytes; {} collision items, {} sections, {} IPL items, {} collision files", out.display(), bytes.len(), c.col_items.len(), c.sections.len(), c.ipl_items.len(), c.col_defs.len());
    for n in computed.notes.iter().take(20) {
        println!("NOTE: {n}");
    }
    if o.compare.is_empty() {
        return Ok(0);
    }
    let orig = std::fs::read(&o.compare).map_err(|e| format!("{}: {e}", o.compare))?;
    if orig == bytes {
        println!("identical to {} (byte for byte)", o.compare);
        return Ok(0);
    }
    let diffs = compare(c, &Cinfo::parse(&orig)?);
    for d in &diffs {
        if d.identical() {
            println!("{:<22} identical ({} records)", d.table, d.ours);
        } else {
            println!("{:<22} {} of {} differ (original {})", d.table, d.different, d.ours, d.theirs);
            if let Some(f) = &d.first {
                println!("    first: {f}");
            }
        }
    }
    println!("bytes: {} computed, {} original", bytes.len(), orig.len());
    Ok(1)
}
