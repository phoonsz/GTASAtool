//! The img commands.
use crate::common::*;
use crate::{Options, TargetOptions};
use gtacore::archive::img::{self, Archive};
use gtacore::model::{convert, rw};
use gtacore::{ops, Result};
use std::path::{Path, PathBuf};

fn platform_name(t: convert::Target) -> &'static str {
    match t {
        convert::Target::Pc => "PC",
        convert::Target::Mobile => "mobile",
        convert::Target::Ps2 => "PS2",
    }
}

pub fn list(archive: &Path) -> Result<u8> {
    let a = Archive::load(archive)?;
    println!("{:<28} {:>8} {:>10}  top-level RW chunks", "name", "sectors", "bytes");
    for e in &a.entries {
        let exact = img::exact_bytes(e);
        let w = rw::check(&e.data);
        let chunks = if w.errors.is_empty() { w.top_level.len() } else { 0 };
        println!("{:<28} {:>8} {:>10}  {chunks}", e.name, e.data.len() / img::SECTOR, exact.len());
    }
    for w in &a.warnings {
        println!("WARNING: {w}");
    }
    println!("{} entries{}", a.entries.len(), if a.layout_recovered { " (layout recovered from the data)" } else { "" });
    Ok(0)
}

/// Which version of the game the archive is made for, from a sample of its files.
pub fn info(archive: &Path) -> Result<u8> {
    let a = Archive::load(archive)?;
    let origin = gtacore::identify::archive_origin(a.entries.iter().map(|e| (e.name.as_str(), e.data.as_slice())));
    println!("{} entries", a.entries.len());
    println!("origin: {}", origin.verdict);
    for line in &origin.evidence {
        println!("  {line}");
    }
    Ok(0)
}

pub fn validate(archive: &Path) -> Result<u8> {
    let r = ops::validate_archive(&read_file(archive)?);
    print_report(&r);
    Ok(u8::from(r.problems > 0))
}

pub fn extract(archive: &Path, out: &Path, names: &[String]) -> Result<u8> {
    let a = Archive::load(archive)?;
    create_dirs(out)?;
    let mut n = 0;
    for e in &a.entries {
        if !names.is_empty() && !names.iter().any(|w| w.eq_ignore_ascii_case(&e.name)) {
            continue;
        }
        // An entry name must not lead outside the output folder.
        if e.name.contains(['/', '\\', ':']) || e.name.is_empty() || e.name == ".." || e.name == "." {
            return Err(format!("unsafe entry name '{}'", e.name));
        }
        write_file(&out.join(&e.name), &img::exact_bytes(e))?;
        n += 1;
    }
    println!("extracted {n} file(s) to {}", out.display());
    Ok(0)
}

// The checks behind img replace / img add (the same ones the GUI runs). True = go on.
fn check_for_archive(name: &str, data: &[u8], force: bool, allow_structure: bool, a: &Archive, existing: Option<usize>) -> bool {
    let problems = ops::check_for_archive(name, data, allow_structure, a, existing);
    for p in &problems {
        println!("{} {name}: {p}", if force { "WARNING" } else { "ERROR" });
    }
    problems.is_empty() || force
}

pub fn rebuild(archive: &Path, out: &Path, force: bool) -> Result<u8> {
    let a = Archive::load(archive)?;
    for w in &a.warnings {
        println!("WARNING: {w}");
    }
    if a.unlisted_sectors > 0 && !force {
        println!("REFUSED: {} unlisted sector(s) would be lost; rerun with --force to rebuild anyway", a.unlisted_sectors);
        return Ok(1);
    }
    write_file(out, &a.build()?)?;
    println!("wrote {} ({} entries, directory rewritten to match the data)", out.display(), a.entries.len());
    Ok(0)
}

// Runs a file through prepare_for_target (when --target was given) and prints what was done.
fn prepare_file(name: &str, data: &mut Vec<u8>, t: &TargetOptions) -> bool {
    let Some(target) = t.target else { return true };
    let p = convert::prepare_for_target(name, data, target, t.prepare);
    for w in &p.warnings {
        println!("WARNING {name}: {w}");
    }
    if !p.ok {
        println!("ERROR {name}: cannot prepare for {}: {}", platform_name(target), p.error);
        return false;
    }
    if p.action != "copied" {
        println!("  {name}: {}", p.action);
    }
    for tex in &p.textures {
        println!("  {name} needs texture {tex}");
    }
    *data = p.data;
    true
}

// Files named on the command line; a folder stands for the files directly inside it.
fn expand_inputs(inputs: &[String]) -> Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    for input in inputs {
        if Path::new(input).is_dir() {
            files.extend(files_in(Path::new(input), false)?);
        } else {
            files.push(PathBuf::from(input));
        }
    }
    Ok(files)
}

pub fn create(out: &Path, inputs: &[String], o: &Options) -> Result<u8> {
    let Some(target) = o.target.target else { return Err("img create needs --target pc|mobile".into()) };
    if out.exists() && !o.force {
        return Err(format!("{} already exists (use --force to overwrite it)", out.display()));
    }
    let mut a = Archive::parse(b"VER2\0\0\0\0")?;
    let mut count = 0;
    for file in expand_inputs(inputs)? {
        let name = file_name(&file);
        let mut data = read_file(&file)?;
        if !prepare_file(&name, &mut data, &o.target) || !check_for_archive(&name, &data, false, false, &a, None) {
            return Ok(1);
        }
        if a.find(&name).is_some() {
            return Err(format!("'{name}' is listed twice"));
        }
        let size = data.len();
        a.add(&name, data)?;
        println!("added {name} ({size} bytes)");
        count += 1;
    }
    write_file(out, &a.build()?)?;
    println!("wrote {}: {count} file(s) for {}", out.display(), platform_name(target));
    Ok(0)
}

pub fn replace(archive: &Path, out: &Path, files: &[String], o: &Options) -> Result<u8> {
    let mut a = Archive::load(archive)?;
    // A folder replaces the entries it has a file for; files in it that the archive does not hold are skipped. A file
    // named on the command line must already be in the archive.
    let mut skipped = 0;
    for input in expand_inputs(files)? {
        let from_folder = !files.iter().any(|f| Path::new(f).as_os_str() == input.as_os_str());
        let name = file_name(&input);
        let Some(index) = a.find(&name) else {
            if from_folder {
                skipped += 1;
                continue;
            }
            return Err(format!("'{name}' is not in the archive (use 'img add')"));
        };
        let mut data = read_file(&input)?;
        if o.target.target.is_some() {
            // COL, IFP and IPL are adapted to the entry they replace.
            let adapted = gtacore::import::adapt::adapt_for_entry(&name, &data, &img::exact_bytes(&a.entries[index]));
            if !adapted.action.is_empty() {
                println!("  {name}: {}", adapted.action);
            }
            for w in &adapted.warnings {
                println!("WARNING {name}: {w}");
            }
            for p in &adapted.problems {
                println!("{} {name}: {p}", if o.force { "WARNING" } else { "ERROR" });
            }
            if !adapted.problems.is_empty() && !o.force {
                return Ok(1);
            }
            data = adapted.data;
        }
        if !prepare_file(&name, &mut data, &o.target) || !check_for_archive(&name, &data, o.force, o.allow_structure, &a, Some(index)) {
            return Ok(1);
        }
        let size = data.len();
        a.replace(index, data)?;
        println!("replaced {name} ({size} bytes)");
    }
    if skipped > 0 {
        println!("{skipped} file(s) in the folder are not in the archive and were skipped");
    }
    write_file(out, &a.build()?)?;
    println!("wrote {}", out.display());
    Ok(0)
}

pub fn add(archive: &Path, out: &Path, files: &[String], o: &Options) -> Result<u8> {
    let mut a = Archive::load(archive)?;
    for file in files {
        let name = file_name(Path::new(file));
        let mut data = read_file(Path::new(file))?;
        if !prepare_file(&name, &mut data, &o.target) || !check_for_archive(&name, &data, false, false, &a, None) {
            return Ok(1);
        }
        let size = data.len();
        a.add(&name, data)?;
        println!("added {name} ({size} bytes)");
    }
    write_file(out, &a.build()?)?;
    println!("wrote {}", out.display());
    Ok(0)
}

pub fn remove(archive: &Path, out: &Path, names: &[String]) -> Result<u8> {
    let mut a = Archive::load(archive)?;
    for name in names {
        let index = a.find(name).ok_or_else(|| format!("not in the archive: {name}"))?;
        a.erase(index);
        println!("removed {name}");
    }
    write_file(out, &a.build()?)?;
    println!("wrote {}", out.display());
    Ok(0)
}
