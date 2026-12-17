//! `GTASAtool col ...` and `GTASAtool ipl ...`: collision and map placement files converted between platforms
//! (DECISIONS 120).
use crate::common::{read_file, write_file};
use gtacore::import::{ipl, iplfile};
use gtacore::model::colfile::{self, ColTarget};
use gtacore::Result;
use std::path::Path;

pub fn col_check(file: &Path) -> Result<u8> {
    let problems = colfile::check(&read_file(file)?);
    for p in &problems {
        println!("PROBLEM: {p}");
    }
    if problems.is_empty() {
        println!("collision file reads: {} model block(s)", colfile::blocks(&read_file(file)?)?.len());
    }
    Ok(u8::from(!problems.is_empty()))
}

pub fn col_convert(input: &Path, out: &Path, target: &str) -> Result<u8> {
    let target = match target {
        "pc" => ColTarget::Pc,
        "mobile" => ColTarget::Mobile,
        "ps2" => ColTarget::Ps2,
        _ => return Err("col convert target is pc, mobile or ps2".into()),
    };
    match colfile::convert(&read_file(input)?, target) {
        Ok((data, warnings)) => {
            for w in &warnings {
                println!("WARNING: {w}");
            }
            write_file(out, &data)?;
            println!("wrote {}: {} bytes", out.display(), data.len());
            Ok(0)
        }
        Err(e) => {
            println!("CANNOT CONVERT: {e}");
            Ok(1)
        }
    }
}

pub fn ipl_check(file: &Path) -> Result<u8> {
    let data = read_file(file)?;
    let problems = iplfile::check(&data);
    for p in &problems {
        println!("PROBLEM: {p}");
    }
    if problems.is_empty() {
        println!("{} IPL reads", if iplfile::is_binary(&data) { "binary" } else { "text" });
    }
    Ok(u8::from(!problems.is_empty()))
}

pub fn ipl_convert(input: &Path, out: &Path, from_ide: &str, to_ide: &str) -> Result<u8> {
    let data = read_file(input)?;
    let ides = if from_ide.is_empty() && to_ide.is_empty() {
        None
    } else if !from_ide.is_empty() && !to_ide.is_empty() {
        Some((ipl::read_ide(Path::new(from_ide)).0, ipl::read_ide(Path::new(to_ide)).1))
    } else {
        return Err("ipl convert needs --from-ide and --to-ide together".into());
    };
    if let Some((from, to)) = &ides {
        if from.is_empty() || to.is_empty() {
            return Err("no object definitions found in the IDE folders".into());
        }
    }
    match iplfile::convert(&data, ides.as_ref().map(|(a, b)| (a, b))) {
        Ok((bytes, warnings)) => {
            for w in &warnings {
                println!("WARNING: {w}");
            }
            write_file(out, &bytes)?;
            println!("wrote {}: {} bytes", out.display(), bytes.len());
            Ok(0)
        }
        Err(e) => {
            println!("CANNOT CONVERT: {e}");
            Ok(1)
        }
    }
}
