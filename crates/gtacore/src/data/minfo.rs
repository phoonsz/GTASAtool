//! `models/MINFO.BIN` of the PS3 game: the model id of every DFF entry, so the game need not look each name up while
//! it loads (DECISIONS 64; back in the program for the mods folder, DECISIONS 99).
//!
//! 20550 little-endian u16: one for each DFF entry of texdb/gta3.img, texdb/gta_int.img and texdb/cutscene.img, in
//! that order, holding the id an IDE file gives the name, or 0xFFFF; zeros after them.
//!
//! The files are read as the game sees them with the mods patch: `USRDIR/mods/<name>` first, then the game's own .obb
//! archives (read only: stored zip entries), or the USRDIR itself when it is an unpacked folder without archives.
use crate::Result;
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

pub const SLOTS: usize = 20550;
pub const IMAGES: [&str; 3] = ["texdb/gta3.img", "texdb/gta_int.img", "texdb/cutscene.img"];
const LISTS: [&str; 2] = ["data/default.dat", "data/gta.dat"];
/// Where the mods patch reads it from, below USRDIR.
pub const MODS_PATH: &str = "mods/models/MINFO.BIN";

/// Opens a file by its game path (lower case, `/`). Ok(None): there is no such file.
pub type Source<'a> = dyn FnMut(&str) -> Result<Option<Box<dyn Read>>> + 'a;

fn need(open: &mut Source, name: &str) -> Result<Box<dyn Read>> {
    open(name)?.ok_or_else(|| format!("{name} is missing"))
}

fn text(open: &mut Source, name: &str) -> Result<String> {
    let mut bytes = Vec::new();
    need(open, name)?.read_to_end(&mut bytes).map_err(|e| format!("{name}: {e}"))?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// Lower-case model name -> id, from the IDE files that default.dat and gta.dat name (the first id of a name wins).
fn model_ids(open: &mut Source) -> Result<HashMap<String, u16>> {
    let mut files = Vec::new();
    for list in LISTS {
        for line in text(open, list)?.lines() {
            let mut words = line.split_whitespace();
            if words.next().is_some_and(|w| w.eq_ignore_ascii_case("IDE")) {
                files.extend(words.next().map(|w| w.replace('\\', "/").to_ascii_lowercase()));
            }
        }
    }
    let mut ids = HashMap::new();
    for file in files {
        let mut section = None;
        for line in text(open, &file)?.lines() {
            let line = line.split('#').next().unwrap_or_default();
            let mut words = line.split([',', ' ', '\t', '\r']).filter(|w| !w.is_empty());
            let Some(first) = words.next() else { continue };
            match &section {
                None => section = Some(first.to_ascii_lowercase()),
                Some(_) if first.eq_ignore_ascii_case("end") => section = None,
                Some(s) if ["objs", "tobj", "anim", "peds", "cars", "weap", "hier"].contains(&s.as_str()) => {
                    if let (Ok(id), Some(name)) = (first.parse::<u16>(), words.next()) {
                        ids.entry(name.to_ascii_lowercase()).or_insert(id);
                    }
                }
                Some(_) => {}
            }
        }
    }
    Ok(ids)
}

/// The names of the DFF entries of a VER2 archive, in directory order. Only the directory is read.
fn dff_names(from: &mut dyn Read, name: &str) -> Result<Vec<String>> {
    let fail = |e: std::io::Error| format!("{name}: {e}");
    let mut head = [0u8; 8];
    from.read_exact(&mut head).map_err(fail)?;
    if &head[..4] != b"VER2" {
        return Err(format!("{name} is not a VER2 archive"));
    }
    let count = u32::from_le_bytes([head[4], head[5], head[6], head[7]]);
    let mut out = Vec::new();
    for _ in 0..count {
        let mut entry = [0u8; 32];
        from.read_exact(&mut entry).map_err(fail)?;
        let field = &entry[8..];
        let field = &field[..field.iter().position(|&b| b == 0).unwrap_or(field.len())];
        // the game takes the part before the first dot, at most 20 characters
        if let Some(dot) = field.iter().position(|&b| b == b'.').filter(|&d| d <= 20) {
            if field[dot + 1..].len() >= 3 && field[dot + 1..dot + 4].eq_ignore_ascii_case(b"dff") {
                out.push(String::from_utf8_lossy(&field[..dot]).to_ascii_lowercase());
            }
        }
    }
    Ok(out)
}

/// MINFO.BIN for the files `open` gives.
pub fn build(open: &mut Source) -> Result<Vec<u8>> {
    let ids = model_ids(open)?;
    let mut out = Vec::with_capacity(SLOTS * 2);
    for image in IMAGES {
        for name in dff_names(&mut BufReader::new(need(open, image)?), image)? {
            out.extend(ids.get(&name).copied().unwrap_or(0xFFFF).to_le_bytes());
        }
    }
    if out.len() > SLOTS * 2 {
        return Err(format!("{} DFF files; MINFO.BIN holds {SLOTS}", out.len() / 2));
    }
    out.resize(SLOTS * 2, 0);
    Ok(out)
}

/// The path below `dir` whose parts match `name` (lower case, `/`) whatever their case.
pub fn find_loose(dir: &Path, name: &str) -> Option<PathBuf> {
    let mut path = dir.to_path_buf();
    for part in name.split('/') {
        let entries = fs::read_dir(&path).ok()?;
        path = entries.flatten().find(|e| e.file_name().to_string_lossy().eq_ignore_ascii_case(part))?.path();
    }
    path.is_file().then_some(path)
}

/// One stored entry of an .obb archive.
struct Stored {
    archive: PathBuf,
    name: String,
    offset: u64,
    size: u64,
}

/// The entries of the PS3 game's archives (.obb and .zip in USRDIR), by lower-case name. Only stored entries can be
/// opened; the game's archives have no other kind.
fn read_archives(usrdir: &Path) -> Result<HashMap<String, Stored>> {
    let mut found: Vec<PathBuf> = fs::read_dir(usrdir)
        .map_err(|e| format!("{}: {e}", usrdir.display()))?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            let ext = p.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
            p.is_file() && (ext == "obb" || ext == "zip")
        })
        .collect();
    found.sort();
    let mut all = HashMap::new();
    for archive in found {
        for entry in zip_directory(&archive)? {
            all.entry(entry.name.to_ascii_lowercase()).or_insert(entry);
        }
    }
    Ok(all)
}

fn zip_directory(path: &Path) -> Result<Vec<Stored>> {
    let fail = |e: std::io::Error| format!("{}: {e}", path.display());
    let bad = |what: &str| format!("{}: not a readable zip archive ({what})", path.display());
    let mut f = File::open(path).map_err(fail)?;
    let len = f.metadata().map_err(fail)?.len();
    let tail_len = len.min(65_557);
    f.seek(SeekFrom::Start(len - tail_len)).map_err(fail)?;
    let mut tail = vec![0u8; tail_len as usize];
    f.read_exact(&mut tail).map_err(fail)?;
    let end = (0..tail.len().saturating_sub(21)).rev().find(|&i| tail[i..i + 4] == [0x50, 0x4B, 0x05, 0x06]).ok_or_else(|| bad("no end record"))?;
    let u16at = |b: &[u8], i: usize| u16::from_le_bytes([b[i], b[i + 1]]) as u64;
    let u32at = |b: &[u8], i: usize| u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]) as u64;
    let count = u16at(&tail, end + 10);
    let (dir_size, dir_at) = (u32at(&tail, end + 12), u32at(&tail, end + 16));
    f.seek(SeekFrom::Start(dir_at)).map_err(fail)?;
    let mut dir = vec![0u8; dir_size as usize];
    f.read_exact(&mut dir).map_err(fail)?;
    let mut out = Vec::new();
    let mut i = 0usize;
    for _ in 0..count {
        if dir.len() < i + 46 || dir[i..i + 4] != [0x50, 0x4B, 0x01, 0x02] {
            return Err(bad("directory"));
        }
        let method = u16at(&dir, i + 10);
        let size = u32at(&dir, i + 24);
        let (n, x, c) = (u16at(&dir, i + 28) as usize, u16at(&dir, i + 30) as usize, u16at(&dir, i + 32) as usize);
        let local = u32at(&dir, i + 42);
        let name = String::from_utf8_lossy(dir.get(i + 46..i + 46 + n).ok_or_else(|| bad("name"))?).replace('\\', "/");
        i += 46 + n + x + c;
        if method != 0 || name.ends_with('/') {
            continue;
        }
        let mut head = [0u8; 30];
        f.seek(SeekFrom::Start(local)).map_err(fail)?;
        f.read_exact(&mut head).map_err(fail)?;
        if head[..4] != [0x50, 0x4B, 0x03, 0x04] {
            return Err(bad("local header"));
        }
        let offset = local + 30 + u16at(&head, 26) + u16at(&head, 28);
        out.push(Stored { archive: path.to_path_buf(), name, offset, size });
    }
    Ok(out)
}

/// The game's files as a PS3 USRDIR with the mods patch gives them.
pub struct GameFiles {
    usrdir: PathBuf,
    /// The mods folder read before the archives: USRDIR/mods unless `with_mods` named another.
    mods: PathBuf,
    archives: HashMap<String, Stored>,
    /// Files taken from mods whose case differs from the game's own name: the game does not load those.
    pub wrong_case: Vec<String>,
    /// Files taken from mods.
    pub from_mods: Vec<String>,
}

impl GameFiles {
    pub fn new(usrdir: &Path) -> Result<Self> {
        Self::with_mods(usrdir, &usrdir.join("mods"))
    }

    /// The game of `usrdir` with the mods folder `mods` (e.g. a build's output, not yet in the game folder).
    pub fn with_mods(usrdir: &Path, mods: &Path) -> Result<Self> {
        Ok(Self { usrdir: usrdir.to_path_buf(), mods: mods.to_path_buf(), archives: read_archives(usrdir)?, wrong_case: Vec::new(), from_mods: Vec::new() })
    }

    /// The names of the game's own files (as the archives spell them), sorted.
    pub fn names(&self) -> Vec<String> {
        let mut v: Vec<String> = self.archives.values().map(|s| s.name.clone()).collect();
        v.sort();
        v
    }

    /// The size of the game's own file in its archives.
    pub fn original_size(&self, name: &str) -> Option<u64> {
        self.archives.get(name).map(|s| s.size)
    }

    /// The game's own file (archives, or the loose USRDIR without archives), ignoring mods.
    pub fn original(&self, name: &str) -> Result<Option<Box<dyn Read>>> {
        if let Some(s) = self.archives.get(name) {
            let mut f = File::open(&s.archive).map_err(|e| format!("{}: {e}", s.archive.display()))?;
            f.seek(SeekFrom::Start(s.offset)).map_err(|e| format!("{}: {e}", s.archive.display()))?;
            return Ok(Some(Box::new(BufReader::new(f).take(s.size))));
        }
        if self.archives.is_empty() {
            if let Some(p) = find_loose(&self.usrdir, name).filter(|p| !p.starts_with(self.usrdir.join("mods"))) {
                return Ok(Some(Box::new(File::open(&p).map_err(|e| format!("{}: {e}", p.display()))?)));
            }
        }
        Ok(None)
    }

    /// The file the game loads: mods first.
    /// `mods/mods.img` is the MODS.IMG of the mods folder (patch modsimg, DECISIONS 121); it has no game copy.
    pub fn open(&mut self, name: &str) -> Result<Option<Box<dyn Read>>> {
        let mods = self.mods.clone();
        if name == "mods/mods.img" {
            let Some(p) = find_loose(&mods, "mods.img") else { return Ok(None) };
            let rel = p.strip_prefix(&mods).unwrap_or(&p).to_string_lossy().replace('\\', "/");
            if rel != "MODS.IMG" {
                self.wrong_case.push(format!("mods/{rel} (the patch opens mods/MODS.IMG)"));
            }
            self.from_mods.push(rel);
            return Ok(Some(Box::new(File::open(&p).map_err(|e| format!("{}: {e}", p.display()))?)));
        }
        if let Some(p) = find_loose(&mods, name) {
            let rel = p.strip_prefix(&mods).unwrap_or(&p).to_string_lossy().replace('\\', "/");
            if let Some(own) = self.archives.get(name) {
                if own.name != rel {
                    self.wrong_case.push(format!("mods/{rel} (the game asks for {})", own.name));
                }
            }
            self.from_mods.push(rel);
            return Ok(Some(Box::new(File::open(&p).map_err(|e| format!("{}: {e}", p.display()))?)));
        }
        self.original(name)
    }

    pub fn has_archives(&self) -> bool {
        !self.archives.is_empty()
    }
}

/// What `make_for_mods` did.
#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    /// mods/models/MINFO.BIN was written (an older one is kept as .bak).
    Written,
    /// mods/models/MINFO.BIN was already right.
    Unchanged,
    /// The game's own MINFO.BIN already fits the files and there is no mods copy: nothing to write.
    NotNeeded,
}

/// Makes USRDIR/mods/models/MINFO.BIN for the files the game loads with the mods folder. dry_run: write nothing.
pub fn make_for_mods(usrdir: &Path, dry_run: bool) -> Result<(Outcome, GameFiles)> {
    make_for_mods_with(usrdir, dry_run, false)
}

/// `make_for_mods`; with `always`, the mods copy is written even when the game's own list fits (DECISIONS 100).
pub fn make_for_mods_with(usrdir: &Path, dry_run: bool, always: bool) -> Result<(Outcome, GameFiles)> {
    make_for(GameFiles::new(usrdir)?, dry_run, always)
}

/// `make_for_mods_with` for the mods folder `files` reads (written into that folder).
pub fn make_for(mut files: GameFiles, dry_run: bool, always: bool) -> Result<(Outcome, GameFiles)> {
    let usrdir = files.usrdir.clone();
    let usrdir = usrdir.as_path();
    let bytes = build(&mut |name: &str| files.open(name))?;
    let target = files.mods.join("models").join("MINFO.BIN");
    let existing = find_loose(&files.mods, "models/minfo.bin");
    if let Some(path) = &existing {
        if fs::read(path).map_err(|e| format!("{}: {e}", path.display()))? == bytes {
            return Ok((Outcome::Unchanged, files));
        }
    } else {
        let mut own = Vec::new();
        if let Some(mut r) = files.original("models/minfo.bin")? {
            r.read_to_end(&mut own).map_err(|e| format!("models/MINFO.BIN: {e}"))?;
        }
        if own == bytes && !always {
            return Ok((Outcome::NotNeeded, files));
        }
    }
    if !dry_run {
        let path = existing.unwrap_or(target);
        let fail = |e: std::io::Error| format!("{}: {e}", path.display());
        if path.exists() {
            let mut backup = path.clone().into_os_string();
            backup.push(".bak");
            fs::copy(&path, &backup).map_err(fail)?;
        }
        fs::create_dir_all(path.parent().unwrap_or(usrdir)).map_err(fail)?;
        fs::write(&path, &bytes).map_err(fail)?;
    }
    Ok((Outcome::Written, files))
}
