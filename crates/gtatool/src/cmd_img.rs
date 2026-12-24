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

/// The PS2 vertex colours put into the models of a PS3 archive (gtacore::model::prelit).
pub fn prelit(archive: &Path, out: &Path, ps2: &[String]) -> Result<u8> {
    if std::fs::canonicalize(out).is_ok_and(|o| std::fs::canonicalize(archive).is_ok_and(|i| i == o)) {
        return Err("the output must be another file".into());
    }
    let mut image = read_file(archive)?;
    let sources = ps2.iter().map(|p| Archive::load(Path::new(p))).collect::<Result<Vec<_>>>()?;
    let counts = gtacore::model::prelit::prelit(&mut image, &sources)?;
    write_file(out, &image)?;
    for (what, n) in counts.0 {
        println!("{what:<50} {n}");
    }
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
        let renumbered = if let Some((bytes, warnings)) = renumbered_ipl(&name, &data, o)? {
            warnings.iter().for_each(|w| println!("WARNING {name}: {w}"));
            data = bytes;
            true
        } else {
            false
        };
        if o.target.target.is_some() {
            // COL, IFP and IPL are adapted to the entry they replace.
            let adapted = gtacore::import::adapt::adapt_for_entry(&name, &data, &img::exact_bytes(&a.entries[index]));
            if !adapted.action.is_empty() {
                println!("  {name}: {}", adapted.action);
            }
            for w in &adapted.warnings {
                println!("WARNING {name}: {w}");
            }
            let problems: Vec<&String> = adapted.problems.iter().filter(|p| !(renumbered && p.starts_with("map placement differs"))).collect();
            for p in &problems {
                println!("{} {name}: {p}", if o.force { "WARNING" } else { "ERROR" });
            }
            if !problems.is_empty() && !o.force {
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

/// `img import-check TARGET.img SOURCE.img|FOLDER`: what the GUI's bulk replace dialog does to every file of SOURCE
/// that the TARGET archive holds (DECISIONS 120): convert for the entry's platform, adapt COL/IFP/IPL to the entry,
/// check for the archive. One line per file: `ok|note|blocked<TAB>name<TAB>reasons`. Nothing is written.
pub fn import_check(target: &Path, source: &Path, o: &Options) -> Result<u8> {
    let archive = Archive::load(target)?;
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    if source.is_dir() {
        for f in files_in(source, false)? {
            files.push((file_name(&f), read_file(&f)?));
        }
    } else {
        for e in &Archive::load(source)?.entries {
            files.push((e.name.clone(), img::exact_bytes(e)));
        }
    }
    let (mut blocked, mut absent) = (0, 0);
    for (name, data) in files {
        let l = lower(&name);
        if ![".dff", ".col", ".ipl", ".ifp"].iter().any(|e| l.ends_with(e)) {
            continue;
        }
        let Some(index) = archive.find(&name) else {
            absent += 1;
            continue;
        };
        let entry = img::exact_bytes(&archive.entries[index]);
        let (mut data, mut notes, mut problems, mut converted) = (data, Vec::new(), Vec::new(), false);
        let mut renumbered = false;
        match renumbered_ipl(&name, &data, o) {
            Ok(Some((bytes, warnings))) => (data, notes, renumbered) = (bytes, warnings, true),
            Ok(None) => {}
            Err(e) => problems.push(format!("Convert failed: {e}")),
        }
        let adapted = gtacore::import::adapt::adapt_for_entry(&name, &data, &entry);
        data = adapted.data;
        notes.extend(adapted.warnings);
        // The count rule exists because the ids of another game are wrong; renumbered by name they are not.
        let adapt_problems: Vec<String> = adapted.problems.into_iter().filter(|p| !(renumbered && p.starts_with("map placement differs"))).collect();
        if l.ends_with(".dff") {
            let target = if convert::classify_dff(&entry) == convert::DffKind::MobileNative { convert::Target::Mobile } else { convert::Target::Pc };
            let conv = ops::convert_dff_for_entry(&name, &data, &entry, target, &convert::PrepareOptions::default());
            if conv.ok {
                data = conv.data;
                notes.extend(conv.warnings);
                converted = true;
            } else {
                problems.push(format!("Convert failed: {}", conv.error));
            }
        }
        let mut check = ops::check_for_archive(&name, &data, converted, &archive, Some(index));
        problems.append(&mut check);
        problems.extend(adapt_problems);
        let (status, text) = if !problems.is_empty() {
            blocked += 1;
            ("blocked", problems.join("; "))
        } else if !notes.is_empty() {
            ("note", notes.join("; "))
        } else {
            ("ok", String::new())
        };
        println!("{status}\t{name}\t{text}");
    }
    println!("# {blocked} blocked, {absent} file(s) not in the target archive");
    Ok(0)
}

/// An IPL file with the model ids of the target game's IDE files (`--from-ide` and `--to-ide` folders); None without
/// them or for other files (DECISIONS 120).
fn renumbered_ipl(name: &str, data: &[u8], o: &Options) -> Result<Option<(Vec<u8>, Vec<String>)>> {
    if !lower(name).ends_with(".ipl") || o.from_ide.is_empty() || o.to_ide.is_empty() {
        return Ok(None);
    }
    let from = gtacore::import::ipl::read_ide(Path::new(&o.from_ide)).0;
    let to = gtacore::import::ipl::read_ide(Path::new(&o.to_ide)).1;
    gtacore::import::iplfile::convert(data, Some((&from, &to))).map(Some)
}

/// USRDIR/mods/MODS.IMG for the EBOOT patch modsimg (DECISIONS 121): the files of `folder` (top level), each
/// replacing the entry of the same name in any game archive. With --game USRDIR it says which archives; names no
/// archive has are refused unless --new.
pub fn mods_img(folder: &Path, out: &Path, o: &Options) -> Result<u8> {
    use gtacore::archive::modsimg;
    if out.exists() && !o.force {
        return Err(format!("{} already exists (use --force to overwrite it)", out.display()));
    }
    let mut files = Vec::new();
    for p in files_in(folder, false)? {
        if p.canonicalize().ok() == out.canonicalize().ok() {
            continue;
        }
        files.push((file_name(&p), read_file(&p)?));
    }
    if files.is_empty() {
        return Err(format!("no files in {}", folder.display()));
    }
    files.sort_by_key(|f| f.0.to_ascii_lowercase());
    let mut dirs = Vec::new();
    if o.game.is_empty() {
        if !o.new {
            return Err("img mods-img needs --game USRDIR (to check the names), or --new to skip the check".into());
        }
    } else {
        let mut game = gtacore::data::minfo::GameFiles::new(Path::new(&o.game))?;
        for image in modsimg::GAME_IMAGES {
            match game.open(image)? {
                Some(mut r) => dirs.push((image.to_string(), modsimg::directory_names(&mut r, image)?)),
                None => println!("WARNING: {image} not found in {}", o.game),
            }
        }
    }
    let (bytes, targets) = modsimg::build(&files, &dirs, o.new)?;
    let mut unused = 0;
    for t in &targets {
        match (&t.unused, dirs.is_empty()) {
            (_, true) => println!("{}", t.name),
            (None, false) => println!("{:<24} replaces it in {}", t.name, t.images.join(", ")),
            (Some(why), false) => {
                unused += 1;
                println!("WARNING: {:<24} not used: {why}", t.name)
            }
        }
    }
    write_file(out, &bytes)?;
    println!("wrote {}: {} file(s), {} bytes; put it in USRDIR/{} (needs the modsimg patch)", out.display(), files.len(), bytes.len(), modsimg::PATH);
    Ok(u8::from(unused > 0))
}
