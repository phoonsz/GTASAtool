//! `GTASAtool game`: an unpacked PS3 USRDIR (the .obb/.zip archives and MINFO.BIN are not handled, DECISIONS 91).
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
