//! `GTASAtool game`: a PS3 USRDIR. import works on unpacked files; minfo reads the .obb archives and the mods folder
//! (DECISIONS 91, 99).
use gtacore::Result;
use std::path::Path;

pub fn import(usrdir: &Path, sources: &[String], dry_run: bool, allow_resize: bool, with_ipl: bool, uv2_in_weights: bool) -> Result<u8> {
    let sources: Vec<_> = sources.iter().map(std::path::PathBuf::from).collect();
    let prepare = gtacore::model::convert::PrepareOptions { uv2_in_weights, ..Default::default() };
    let plan = gtacore::import::ps3::plan_with(usrdir, &sources, allow_resize, with_ipl, prepare)?;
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
