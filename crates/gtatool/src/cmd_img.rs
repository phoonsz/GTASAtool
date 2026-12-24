//! The img commands.
use crate::common::*;
use crate::{Options, TargetOptions};
use gtacore::archive::img::{self, Archive, ArchiveFile};
use gtacore::model::{convert, rw};
use gtacore::{ops, par, Result};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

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
    let lines = par::map(&a.entries, |e| {
        let w = rw::check(&e.data);
        let chunks = if w.errors.is_empty() { w.top_level.len() } else { 0 };
        format!("{:<28} {:>8} {:>10}  {chunks}", e.name, e.data.len() / img::SECTOR, img::exact_bytes(e).len())
    });
    for line in lines {
        println!("{line}");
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
    let a = ArchiveFile::open(archive)?;
    create_dirs(out)?;
    let asked: HashSet<String> = names.iter().map(|n| lower(n)).collect();
    let mut wanted: Vec<usize> = (0..a.len()).filter(|&i| asked.is_empty() || asked.contains(&lower(a.name(i)))).collect();
    // An entry name must not lead outside the output folder: nothing from the first such name on is written.
    let unsafe_at = wanted.iter().position(|&i| !is_safe_name(a.name(i)));
    let refused = unsafe_at.map(|at| wanted.split_off(at)[0]);
    for done in par::map_by(&wanted, |&i| par::file_key(a.name(i)), |&i| write_file(&out.join(a.name(i)), &a.exact(i)?)) {
        done?;
    }
    if let Some(i) = refused {
        return Err(format!("unsafe entry name '{}'", a.name(i)));
    }
    println!("extracted {} file(s) to {}", wanted.len(), out.display());
    Ok(0)
}

/// The PS2 vertex colours put into the models of a PS3 archive (gtacore::model::prelit).
/// `brightened`: a file with one model name a line, for models the PS2 cannot tell about.
pub fn prelit(archive: &Path, out: &Path, ps2: &[String], brightened: Option<&Path>) -> Result<u8> {
    if std::fs::canonicalize(out).is_ok_and(|o| std::fs::canonicalize(archive).is_ok_and(|i| i == o)) {
        return Err("the output must be another file".into());
    }
    let mut image = read_file(archive)?;
    let sources = ps2.iter().map(|p| ArchiveFile::open(Path::new(p))).collect::<Result<Vec<_>>>()?;
    let listed = match brightened {
        Some(p) => String::from_utf8_lossy(&read_file(p)?).lines().map(|l| l.trim().to_lowercase()).filter(|l| !l.is_empty()).collect(),
        None => std::collections::HashSet::new(),
    };
    let counts = gtacore::model::prelit::prelit(&mut image, &sources, &listed)?;
    write_file(out, &image)?;
    for (what, n) in counts.0 {
        println!("{what:<50} {n}");
    }
    Ok(0)
}

/// The building pipeline mark in the PS3 models that the PS2 draws as buildings (gtacore::model::pipes).
pub fn pipes(archive: &Path, out: &Path, ps2: &[String], animated: bool) -> Result<u8> {
    if std::fs::canonicalize(out).is_ok_and(|o| std::fs::canonicalize(archive).is_ok_and(|i| i == o)) {
        return Err("the output must be another file".into());
    }
    let mut ours = Archive::load(archive)?;
    let sources = ps2.iter().map(|p| ArchiveFile::open(Path::new(p))).collect::<Result<Vec<_>>>()?;
    let counts = gtacore::model::pipes::mark_buildings(&mut ours, &sources, animated)?;
    ours.write_to(out)?;
    for (what, n) in counts.0 {
        println!("{what:<50} {n}");
    }
    Ok(0)
}

/// The PC's texture positions, rounded, in the models of a PS3 archive (gtacore::model::uvround).
pub fn uv(archive: &Path, out: &Path, pc: &Path) -> Result<u8> {
    if std::fs::canonicalize(out).is_ok_and(|o| std::fs::canonicalize(archive).is_ok_and(|i| i == o)) {
        return Err("the output must be another file".into());
    }
    let mut image = read_file(archive)?;
    let counts = gtacore::model::uvround::round_positions(&mut image, &ArchiveFile::open(pc)?)?;
    write_file(out, &image)?;
    for (what, n) in counts.0 {
        println!("{what:<50} {n}");
    }
    Ok(0)
}

/// A file made ready for an archive on one of the threads: what to print, then its data, or None when it was refused.
#[derive(Default)]
struct Ready {
    lines: Vec<String>,
    data: Option<Vec<u8>>,
}

impl Ready {
    /// Prints the lines and gives the data.
    fn told(self) -> Option<Vec<u8>> {
        for line in &self.lines {
            println!("{line}");
        }
        self.data
    }
}

// The checks behind img replace / img add (the same ones the GUI runs). True = go on.
fn check_for_archive(name: &str, data: &[u8], force: bool, allow_structure: bool, a: &Archive, existing: Option<usize>, lines: &mut Vec<String>) -> bool {
    let problems = ops::check_for_archive(name, data, allow_structure, a, existing);
    for p in &problems {
        lines.push(format!("{} {name}: {p}", if force { "WARNING" } else { "ERROR" }));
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
    a.write_to(out)?;
    println!("wrote {} ({} entries, directory rewritten to match the data)", out.display(), a.entries.len());
    Ok(0)
}

// Runs a file through prepare_for_target (when --target was given) and says what was done.
fn prepare_file(name: &str, data: &mut Vec<u8>, t: &TargetOptions, lines: &mut Vec<String>) -> bool {
    let Some(target) = t.target else { return true };
    let p = convert::prepare_for_target(name, data, target, t.prepare);
    lines.extend(p.warnings.iter().map(|w| format!("WARNING {name}: {w}")));
    if !p.ok {
        lines.push(format!("ERROR {name}: cannot prepare for {}: {}", platform_name(target), p.error));
        return false;
    }
    if p.action != "copied" {
        lines.push(format!("  {name}: {}", p.action));
    }
    lines.extend(p.textures.iter().map(|tex| format!("  {name} needs texture {tex}")));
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

// A new entry: the file converted (with --target) and checked.
fn ready_to_add(file: &Path, o: &Options, a: &Archive) -> Result<Ready> {
    let name = file_name(file);
    let mut data = read_file(file)?;
    let mut r = Ready::default();
    if prepare_file(&name, &mut data, &o.target, &mut r.lines) && check_for_archive(&name, &data, false, false, a, None, &mut r.lines) {
        r.data = Some(data);
    }
    Ok(r)
}

pub fn create(out: &Path, inputs: &[String], o: &Options) -> Result<u8> {
    let Some(target) = o.target.target else { return Err("img create needs --target pc|mobile".into()) };
    if out.exists() && !o.force {
        return Err(format!("{} already exists (use --force to overwrite it)", out.display()));
    }
    let mut a = Archive::parse(b"VER2\0\0\0\0")?;
    let mut count = 0;
    for files in expand_inputs(inputs)?.chunks(par::BATCH) {
        for (file, ready) in files.iter().zip(par::map(files, |f| ready_to_add(f, o, &a))) {
            let name = file_name(file);
            let Some(data) = ready?.told() else { return Ok(1) };
            if a.find(&name).is_some() {
                return Err(format!("'{name}' is listed twice"));
            }
            let size = data.len();
            a.add(&name, data)?;
            println!("added {name} ({size} bytes)");
            count += 1;
        }
    }
    a.write_to(out)?;
    println!("wrote {}: {count} file(s) for {}", out.display(), platform_name(target));
    Ok(0)
}

// The file for the entry `index`: adapted to it and converted (with --target), and checked.
fn ready_to_replace(input: &Path, index: usize, a: &Archive, o: &Options, ides: &Ides) -> Result<Ready> {
    let name = file_name(input);
    let mut data = read_file(input)?;
    let mut r = Ready::default();
    let renumbered = if let Some((bytes, warnings)) = ides.renumbered_ipl(&name, &data)? {
        r.lines.extend(warnings.iter().map(|w| format!("WARNING {name}: {w}")));
        data = bytes;
        true
    } else {
        false
    };
    if o.target.target.is_some() {
        // COL, IFP and IPL are adapted to the entry they replace.
        let adapted = gtacore::import::adapt::adapt_for_entry(&name, &data, &img::exact_bytes(&a.entries[index]));
        if !adapted.action.is_empty() {
            r.lines.push(format!("  {name}: {}", adapted.action));
        }
        r.lines.extend(adapted.warnings.iter().map(|w| format!("WARNING {name}: {w}")));
        let problems: Vec<&String> = adapted.problems.iter().filter(|p| !(renumbered && p.starts_with("map placement differs"))).collect();
        r.lines.extend(problems.iter().map(|p| format!("{} {name}: {p}", if o.force { "WARNING" } else { "ERROR" })));
        if !problems.is_empty() && !o.force {
            return Ok(r);
        }
        data = adapted.data;
    }
    if prepare_file(&name, &mut data, &o.target, &mut r.lines) && check_for_archive(&name, &data, o.force, o.allow_structure, a, Some(index), &mut r.lines) {
        r.data = Some(data);
    }
    Ok(r)
}

// Lower-case name -> the first entry of that name.
fn index_of_names<'a>(names: impl Iterator<Item = &'a str>) -> HashMap<String, usize> {
    let mut index = HashMap::new();
    for (i, name) in names.enumerate() {
        index.entry(lower(name)).or_insert(i);
    }
    index
}

pub fn replace(archive: &Path, out: &Path, files: &[String], o: &Options) -> Result<u8> {
    let mut a = Archive::load(archive)?;
    let index = index_of_names(a.entries.iter().map(|e| e.name.as_str()));
    let ides = Ides::new(o);
    // A folder replaces the entries it has a file for; files in it that the archive does not hold are skipped. A file
    // named on the command line must already be in the archive.
    let mut skipped = 0;
    let mut jobs: Vec<(PathBuf, usize)> = Vec::new();
    let mut unknown = None;
    for input in expand_inputs(files)? {
        let name = file_name(&input);
        if let Some(&i) = index.get(&lower(&name)) {
            jobs.push((input, i));
        } else if files.iter().any(|f| Path::new(f).as_os_str() == input.as_os_str()) {
            unknown = Some(name);
            break;
        } else {
            skipped += 1;
        }
    }
    let mut rest = &jobs[..];
    while !rest.is_empty() {
        // A second file for an entry is checked against the first one: it waits for the next round.
        let mut taken = HashSet::new();
        let round = rest.iter().take(par::BATCH).take_while(|j| taken.insert(j.1)).count();
        let (now, later) = rest.split_at(round);
        rest = later;
        for ((input, i), ready) in now.iter().zip(par::map(now, |(input, i)| ready_to_replace(input, *i, &a, o, &ides))) {
            let Some(data) = ready?.told() else { return Ok(1) };
            let size = data.len();
            a.replace(*i, data)?;
            println!("replaced {} ({size} bytes)", file_name(input));
        }
    }
    if let Some(name) = unknown {
        return Err(format!("'{name}' is not in the archive (use 'img add')"));
    }
    if skipped > 0 {
        println!("{skipped} file(s) in the folder are not in the archive and were skipped");
    }
    a.write_to(out)?;
    println!("wrote {}", out.display());
    Ok(0)
}

pub fn add(archive: &Path, out: &Path, files: &[String], o: &Options) -> Result<u8> {
    let mut a = Archive::load(archive)?;
    for file in files {
        let name = file_name(Path::new(file));
        let Some(data) = ready_to_add(Path::new(file), o, &a)?.told() else { return Ok(1) };
        let size = data.len();
        a.add(&name, data)?;
        println!("added {name} ({size} bytes)");
    }
    a.write_to(out)?;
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
    a.write_to(out)?;
    println!("wrote {}", out.display());
    Ok(0)
}

/// `img import-check TARGET.img SOURCE.img|FOLDER`: what the GUI's bulk replace dialog does to every file of SOURCE
/// that the TARGET archive holds (DECISIONS 120): convert for the entry's platform, adapt COL/IFP/IPL to the entry,
/// check for the archive. One line per file: `ok|note|blocked<TAB>name<TAB>reasons`. Nothing is written.
pub fn import_check(target: &Path, source: &Path, o: &Options) -> Result<u8> {
    let archive = Archive::load(target)?;
    let files = Files::open(source, |name| [".dff", ".col", ".ipl", ".ifp"].iter().any(|e| lower(name).ends_with(e)))?;
    let index = index_of_names(archive.entries.iter().map(|e| e.name.as_str()));
    let known: Vec<(&str, usize, usize)> = files.names().enumerate().filter_map(|(n, name)| Some((name, n, *index.get(&lower(name))?))).collect();
    let absent = files.names().count() - known.len();
    let ides = Ides::new(o);
    let check = |&(name, n, index): &(&str, usize, usize)| -> Result<(bool, String)> {
        let l = lower(name);
        let data = files.read(n)?;
        let entry = img::exact_bytes(&archive.entries[index]);
        let (mut data, mut notes, mut problems, mut converted) = (data, Vec::new(), Vec::new(), false);
        let mut renumbered = false;
        match ides.renumbered_ipl(name, &data) {
            Ok(Some((bytes, warnings))) => (data, notes, renumbered) = (bytes, warnings, true),
            Ok(None) => {}
            Err(e) => problems.push(format!("Convert failed: {e}")),
        }
        let adapted = gtacore::import::adapt::adapt_for_entry(name, &data, &entry);
        data = adapted.data;
        notes.extend(adapted.warnings);
        // The count rule exists because the ids of another game are wrong; renumbered by name they are not.
        let adapt_problems: Vec<String> = adapted.problems.into_iter().filter(|p| !(renumbered && p.starts_with("map placement differs"))).collect();
        if l.ends_with(".dff") {
            let target = if convert::classify_dff(&entry) == convert::DffKind::MobileNative { convert::Target::Mobile } else { convert::Target::Pc };
            let conv = ops::convert_dff_for_entry(name, &data, &entry, target, &convert::PrepareOptions::default());
            if conv.ok {
                data = conv.data;
                notes.extend(conv.warnings);
                converted = true;
            } else {
                problems.push(format!("Convert failed: {}", conv.error));
            }
        }
        let mut check = ops::check_for_archive(name, &data, converted, &archive, Some(index));
        problems.append(&mut check);
        problems.extend(adapt_problems);
        let (status, text) = if !problems.is_empty() {
            ("blocked", problems.join("; "))
        } else if !notes.is_empty() {
            ("note", notes.join("; "))
        } else {
            ("ok", String::new())
        };
        Ok((!problems.is_empty(), format!("{status}\t{name}\t{text}")))
    };
    let mut blocked = 0;
    for done in known.chunks(par::BATCH).flat_map(|b| par::map(b, check)) {
        let (stopped, line) = done?;
        println!("{line}");
        blocked += usize::from(stopped);
    }
    println!("# {blocked} blocked, {absent} file(s) not in the target archive");
    Ok(0)
}

/// The model ids of the `--from-ide` and `--to-ide` folders, read once, for the first IPL file.
struct Ides<'a> {
    o: &'a Options,
    ids: OnceLock<(BTreeMap<u32, String>, BTreeMap<String, u32>)>,
}

impl<'a> Ides<'a> {
    fn new(o: &'a Options) -> Self {
        Ides { o, ids: OnceLock::new() }
    }

    /// An IPL file with the model ids of the target game; None without the folders or for other files (DECISIONS 120).
    fn renumbered_ipl(&self, name: &str, data: &[u8]) -> Result<Option<(Vec<u8>, Vec<String>)>> {
        if !lower(name).ends_with(".ipl") || self.o.from_ide.is_empty() || self.o.to_ide.is_empty() {
            return Ok(None);
        }
        let read = |folder: &str| gtacore::import::ipl::read_ide(Path::new(folder));
        let (from, to) = self.ids.get_or_init(|| (read(&self.o.from_ide).0, read(&self.o.to_ide).1));
        gtacore::import::iplfile::convert(data, Some((from, to))).map(Some)
    }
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
