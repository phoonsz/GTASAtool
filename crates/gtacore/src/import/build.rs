//! `game build`: the mods folder made from scratch for a list of mods (DECISIONS 106).
//!
//! Every build starts from the game's own files (its .obb archives, never an earlier build), applies the mods of the
//! list in order with `import::ps3` (a later mod wins a clash), and writes only the files that then differ from the
//! game's into a new mods folder, with MINFO.BIN and the limit check. Removing a mod = removing its line and building
//! again: nothing is undone by hand and no .bak or install record is needed.
//!
//! List file, one mod per line, fields split by `|`, `#` starts a comment:
//!   NAME | OPTIONS | PATH | PATH ...
//! OPTIONS: words from `whole-map` (import::ps3 whole_map), `allow-resize`, `with-ipl`, `copy` (the paths are folders
//! of files already in the PS3's form, copied into mods as they are, e.g. grass or a skin), `new-map` (a map mod with
//! models of its own: IDE, text IPL, IMG/DFF/TXD/COL, see `new_map`), or `-` for none. Relative paths are taken from
//! the list file's folder.
use crate::data::minfo::GameFiles;
use crate::Result;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq)]
pub struct ModLine {
    pub name: String,
    pub whole_map: bool,
    pub allow_resize: bool,
    pub with_ipl: bool,
    pub copy: bool,
    pub new_map: bool,
    /// `exact=LIMIT`: pictures DXT changes by more than LIMIT go in without it (DECISIONS 139).
    pub exact: Option<f64>,
    pub paths: Vec<PathBuf>,
}

/// The LIMIT of `--exact` and `exact=`: a mean difference, 0..255.
pub fn read_limit(text: &str) -> Result<f64> {
    text.parse::<f64>().ok().filter(|l| (0.0..=255.0).contains(l)).ok_or_else(|| format!("exact needs a number from 0 to 255, not {text}"))
}

pub fn read_list(text: &str, base: &Path) -> Result<Vec<ModLine>> {
    let mut out = Vec::new();
    for (n, line) in text.lines().enumerate() {
        let line = line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let f: Vec<&str> = line.split('|').map(str::trim).collect();
        if f.len() < 3 {
            return Err(format!("list line {}: NAME | OPTIONS | PATH ... expected", n + 1));
        }
        let mut m = ModLine {
            name: f[0].to_string(),
            whole_map: false,
            allow_resize: false,
            with_ipl: false,
            copy: false,
            new_map: false,
            exact: None,
            paths: f[2..].iter().filter(|p| !p.is_empty()).map(|p| base.join(p)).collect(),
        };
        for o in f[1].split_whitespace() {
            match o {
                "whole-map" => m.whole_map = true,
                "allow-resize" => m.allow_resize = true,
                "with-ipl" => m.with_ipl = true,
                "copy" => m.copy = true,
                "new-map" => m.new_map = true,
                "-" => {}
                _ => match o.strip_prefix("exact=") {
                    Some(limit) => m.exact = Some(read_limit(limit).map_err(|e| format!("list line {}: {e}", n + 1))?),
                    None => return Err(format!("list line {}: unknown option {o}", n + 1)),
                },
            }
        }
        if let Some(p) = m.paths.iter().find(|p| !p.exists()) {
            return Err(format!("list line {} ({}): {} does not exist", n + 1, m.name, p.display()));
        }
        out.push(m);
    }
    Ok(out)
}

/// The game files a build works on: the archives and databases the import changes, and the data text files.
fn staged(name: &str) -> bool {
    let l = name.to_ascii_lowercase();
    l.starts_with("texdb/gta3") || l.starts_with("texdb/gta_int") || l.starts_with("data/") || l == "models/minfo.bin"
}

/// Marks a mods folder as made by `game build`, so a later build may replace it.
pub const MARK: &str = ".gtasatool-build";

fn files_below(dir: &Path, out: &mut Vec<PathBuf>) {
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                files_below(&p, out);
            } else {
                out.push(p);
            }
        }
    }
}

/// A map mod with models of its own (DECISIONS 109), as a PC mod brings it (IMG, IDE, COL, text IPL and gta.dat lines):
/// its models get free ids (none may already be a game model; ids stay under 20000, where TXD slots start), its IDE
/// files are written with those ids to data/maps/<mod>/ and gta.dat gets an IDE line after its last IDE line, spelled
/// like the file in mods (a file in no archive is opened by the name gta.dat gives). The IPL sections are appended to
/// the last map IPL of gta.dat (one with an inst section): the game asks for an IPL by its gta.dat line with the line
/// end turned into a space, which the archive search ignores but a new file's name does not match (DECISIONS 109);
/// at the end, the LOD indices of that IPL's streamed files stay valid. Returns the report text and the files for the import (IMG, DFF, TXD, COL); anything else (a PC
/// plugin, a readme) is listed as not used.
fn new_map(stage: &Path, m: &ModLine) -> Result<(String, Vec<PathBuf>)> {
    use crate::import::mapfiles;
    let mut files = Vec::new();
    for p in &m.paths {
        if p.is_dir() {
            files_below(p, &mut files);
        } else {
            files.push(p.clone());
        }
    }
    files.sort();
    let ext = |f: &Path| f.extension().map(|x| x.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    let read = |f: &Path| std::fs::read(f).map_err(|e| format!("{}: {e}", f.display()));
    let mut source = mapfiles::Numbering::default();
    let mut texts = Vec::new();
    for f in files.iter().filter(|f| ext(f) == "ide" || ext(f) == "ipl") {
        let b = read(f)?;
        if b.starts_with(b"bnry") {
            return Err(format!("{}: a binary IPL; a new map brings text IPL files", f.display()));
        }
        let t = String::from_utf8_lossy(&b).into_owned();
        if ext(f) == "ide" {
            source.add_text(&t);
        }
        texts.push((f.clone(), t));
    }
    if source.by_name.is_empty() {
        return Err(format!("{}: new-map needs an IDE file with the mod's models", m.name));
    }
    let mut game = Vec::new();
    crate::import::ps3::ide_texts(stage, &mut game);
    let mut target = mapfiles::Numbering::default();
    for (_, t) in &game {
        target.add_text(t);
    }
    if let Some(n) = source.by_name.keys().find(|n| target.by_name.contains_key(*n)) {
        return Err(format!("{}: {n} is already a model of the game (import it as a replacement, not with new-map)", m.name));
    }
    let (ids, _) = mapfiles::assign(&source, &target);
    if let Some((n, id)) = ids.iter().find(|(_, &id)| id >= 20000) {
        return Err(format!("{}: no free model id under 20000 for {n} (would be {id})", m.name));
    }
    let dir: String = m.name.to_ascii_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
    let dat = stage.join("data").join("gta.dat");
    let old = read(&dat)?;
    let mut all: Vec<String> = String::from_utf8_lossy(&old).lines().map(str::to_string).collect();
    let has_inst = |t: &str| t.lines().any(|l| l.trim().eq_ignore_ascii_case("inst"));
    let host = all
        .iter()
        .rev()
        .filter_map(|l| {
            let mut w = l.split_whitespace();
            w.next().filter(|k| k.eq_ignore_ascii_case("IPL"))?;
            let rel = w.next()?.replace('\\', "/").to_ascii_lowercase();
            Some(stage.join(&rel))
        })
        .find(|p| std::fs::read(p).is_ok_and(|b| has_inst(&String::from_utf8_lossy(&b))))
        .ok_or_else(|| format!("{}: gta.dat names no map IPL to add the placements to", m.name))?;
    let mut appended = String::new();
    let mut lines = Vec::new();
    let mut report = String::new();
    for (f, t) in &texts {
        let name = f.file_name().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
        let text = if ext(f) == "ide" {
            lines.push(format!("IDE data\\maps\\{dir}\\{name}"));
            mapfiles::ide(t, &source, &ids, &[])
        } else {
            let (text, unknown) = mapfiles::ipl(t, &ids);
            if unknown > 0 {
                report += &format!("{name}: {unknown} placement(s) of models no IDE of the mod defines, kept as they are\n");
            }
            appended += &format!("# {} ({name})\n{text}", m.name);
            continue;
        };
        let dest = stage.join("data").join("maps").join(&dir).join(&name);
        std::fs::create_dir_all(dest.parent().unwrap_or(stage)).map_err(|e| format!("{}: {e}", dest.display()))?;
        std::fs::write(&dest, mapfiles::with_line_ends(&text, b"\r\n")).map_err(|e| format!("{}: {e}", dest.display()))?;
    }
    let is = |l: &String| l.split_whitespace().next().is_some_and(|k| k.eq_ignore_ascii_case("IDE"));
    let at = all.iter().rposition(is).map_or(all.len(), |i| i + 1);
    for (i, l) in lines.iter().enumerate() {
        all.insert(at + i, l.clone());
    }
    let host_name = host.strip_prefix(stage).unwrap_or(&host).to_string_lossy().replace('\\', "/");
    if !appended.is_empty() {
        let before = read(&host)?;
        let mut text = String::from_utf8_lossy(&before).into_owned();
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        text += &appended.replace("\r\n", "\n");
        std::fs::write(&host, mapfiles::with_line_ends(&text.replace("\r\n", "\n"), &before)).map_err(|e| format!("{}: {e}", host.display()))?;
    }
    let text = all.join("\n") + "\n";
    std::fs::write(&dat, mapfiles::with_line_ends(&text, &old)).map_err(|e| format!("{}: {e}", dat.display()))?;
    let first = ids.values().min().copied().unwrap_or(0);
    let last = ids.values().max().copied().unwrap_or(0);
    report += &format!("new map: {} model(s), ids {first}..{last}; gta.dat: {}; placements added to the end of {host_name}\n", ids.len(), lines.join(", "));
    let mut sources = Vec::new();
    for f in &files {
        match ext(f).as_str() {
            "img" | "dff" | "txd" | "col" => sources.push(f.clone()),
            "ide" | "ipl" => {}
            _ => report += &format!("not used on the PS3: {}\n", f.file_name().unwrap_or_default().to_string_lossy()),
        }
    }
    Ok((report, sources))
}

/// Builds `out`/mods for the game in `usrdir` (its .obb archives) and the mods of `list`. `work` is an empty or
/// earlier work folder (replaced). Returns the report text.
pub fn build(usrdir: &Path, list: &[ModLine], out: &Path, work: &Path, mapcache: bool, log: &mut dyn FnMut(&str)) -> Result<String> {
    let game = GameFiles::with_mods(usrdir, &work.join("no-mods"))?;
    if !game.has_archives() {
        return Err(format!("{} has no .obb archives: a build starts from the game's own files", usrdir.display()));
    }
    let mods = out.join("mods");
    if mods.exists() && !mods.join(MARK).exists() {
        return Err(format!("{} exists and was not made by game build: move it away first", mods.display()));
    }
    let fail = |p: &Path, e: std::io::Error| format!("{}: {e}", p.display());
    let stage = work.join("game");
    if work.exists() {
        std::fs::remove_dir_all(work).map_err(|e| fail(work, e))?;
    }
    log("copying the game's files to the work folder");
    for name in game.names().into_iter().filter(|n| staged(n)) {
        let dest = stage.join(&name);
        std::fs::create_dir_all(dest.parent().unwrap_or(&stage)).map_err(|e| fail(&dest, e))?;
        let mut r = game.original(&name.to_ascii_lowercase())?.ok_or_else(|| format!("{name} vanished"))?;
        let mut w = std::fs::File::create(&dest).map_err(|e| fail(&dest, e))?;
        std::io::copy(&mut r, &mut w).map_err(|e| fail(&dest, e))?;
    }
    let mut report = String::new();
    let mut copies: Vec<(PathBuf, PathBuf)> = Vec::new();
    for m in list {
        log(&format!("mod {}", m.name));
        report += &format!("== {}\n", m.name);
        if m.copy {
            for p in &m.paths {
                let mut fs = Vec::new();
                files_below(p, &mut fs);
                for f in fs {
                    copies.push((f.clone(), f.strip_prefix(p).unwrap_or(&f).to_path_buf()));
                }
            }
            report += &format!("{} file(s) copied as they are\n", copies.len());
            continue;
        }
        let mut paths = m.paths.clone();
        if m.new_map {
            let (text, sources) = new_map(&stage, m)?;
            report += &text;
            paths = sources;
        }
        let plan = crate::import::ps3::plan_full(&stage, &paths, m.allow_resize, m.with_ipl, m.whole_map, m.new_map, Default::default(), m.exact)?;
        report += &plan.summary();
        crate::import::ps3::apply_with(&plan, false)?;
        let csv = out.join(format!("build-{}.csv", m.name.replace(|c: char| !c.is_ascii_alphanumeric(), "_")));
        std::fs::create_dir_all(out).map_err(|e| fail(out, e))?;
        std::fs::write(&csv, plan.report()).map_err(|e| fail(&csv, e))?;
    }
    log("writing the mods folder");
    if mods.exists() {
        std::fs::remove_dir_all(&mods).map_err(|e| fail(&mods, e))?;
    }
    std::fs::create_dir_all(&mods).map_err(|e| fail(&mods, e))?;
    std::fs::write(mods.join(MARK), "made by GTASAtool game build; replaced by the next build\n").map_err(|e| fail(&mods, e))?;
    let mut staged_files = Vec::new();
    files_below(&stage, &mut staged_files);
    let mut written = 0;
    for f in staged_files {
        if f.extension().is_some_and(|x| x.eq_ignore_ascii_case("bak")) {
            continue;
        }
        let rel = f.strip_prefix(&stage).unwrap_or(&f).to_string_lossy().replace('\\', "/");
        // Read only when the sizes agree; a changed file moves from the work folder into mods.
        let size = std::fs::metadata(&f).map_err(|e| fail(&f, e))?.len();
        if game.original_size(&rel.to_ascii_lowercase()) == Some(size) {
            let (new, mut old) = (std::fs::read(&f).map_err(|e| fail(&f, e))?, Vec::new());
            if let Some(mut r) = game.original(&rel.to_ascii_lowercase())? {
                std::io::Read::read_to_end(&mut r, &mut old).map_err(|e| fail(&f, e))?;
                if old == new {
                    continue;
                }
            }
        }
        let dest = mods.join(&rel);
        std::fs::create_dir_all(dest.parent().unwrap_or(&mods)).map_err(|e| fail(&dest, e))?;
        if std::fs::rename(&f, &dest).is_err() {
            std::fs::copy(&f, &dest).map_err(|e| fail(&dest, e))?;
        }
        written += 1;
    }
    for (from, rel) in &copies {
        let dest = mods.join(rel);
        std::fs::create_dir_all(dest.parent().unwrap_or(&mods)).map_err(|e| fail(&dest, e))?;
        std::fs::copy(from, &dest).map_err(|e| fail(&dest, e))?;
    }
    report += &format!("== mods folder\n{written} changed game file(s), {} copied file(s)\n", copies.len());
    let (outcome, _) = crate::data::minfo::make_for(GameFiles::with_mods(usrdir, &mods)?, false, true)?;
    report += &format!("MINFO.BIN: {outcome:?}\n");
    let _ = std::fs::remove_file(mods.join("models").join("MINFO.BIN.bak"));
    report += &write_cinfo(usrdir, &mods)?;
    let mut files = GameFiles::with_mods(usrdir, &mods)?;
    let (limits, problems) = crate::data::limits::check(&mut |n: &str| files.open(n), mapcache)?;
    report += "== limits\n";
    for l in &limits {
        report += &format!("{:<4} {:>6} of {:<6} {}\n", if l.over() { "OVER" } else { "" }, l.used, l.room, l.what);
    }
    for p in &problems {
        report += &format!("PROBLEM: {p}\n");
    }
    if limits.iter().any(|l| l.over()) || !problems.is_empty() {
        report += "THE GAME WILL NOT LOAD THIS (see above)\n";
    }
    std::fs::write(out.join("build-report.txt"), &report).map_err(|e| fail(out, e))?;
    Ok(report)
}

/// mods/models/CINFO.BIN computed from the built game files (DECISIONS 110); not written when the game's own fits.
pub fn write_cinfo(usrdir: &Path, mods: &Path) -> Result<String> {
    let mut files = GameFiles::with_mods(usrdir, mods)?;
    let computed = match crate::data::cinfo::compute(&mut |n: &str| files.open(n)) {
        Ok(c) => c,
        Err(e) => return Ok(format!("CINFO.BIN: not made ({e})\n")),
    };
    let bytes = computed.cinfo.to_bytes();
    let mut own = Vec::new();
    if let Some(mut r) = files.original("models/cinfo.bin")? {
        std::io::Read::read_to_end(&mut r, &mut own).map_err(|e| format!("models/CINFO.BIN: {e}"))?;
    }
    let mut text = String::new();
    for n in computed.notes.iter().take(10) {
        text += &format!("CINFO.BIN note: {n}\n");
    }
    if own == bytes {
        return Ok(text + "CINFO.BIN: the game's own fits\n");
    }
    let dest = mods.join("models").join("CINFO.BIN");
    std::fs::create_dir_all(dest.parent().unwrap_or(mods)).map_err(|e| format!("{}: {e}", dest.display()))?;
    std::fs::write(&dest, &bytes).map_err(|e| format!("{}: {e}", dest.display()))?;
    Ok(text + &format!("CINFO.BIN: written ({} collision items, {} IPL items)\n", computed.cinfo.col_items.len(), computed.cinfo.ipl_items.len()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_map_gets_free_ids_its_own_files_and_gta_dat_lines() {
        let root = std::env::temp_dir().join("gtasatool_new_map");
        let _ = std::fs::remove_dir_all(&root);
        let (stage, from) = (root.join("game"), root.join("mod"));
        std::fs::create_dir_all(stage.join("data/maps")).unwrap();
        std::fs::create_dir_all(&from).unwrap();
        std::fs::write(stage.join("data/gta.dat"), "IDE DATA\\MAPS\\a.IDE\r\nIPL DATA\\MAPS\\a.IPL\r\nIPL DATA\\MAPS\\cull.ipl\r\n").unwrap();
        std::fs::write(stage.join("data/maps/a.ide"), "objs\n100, house, house, 299, 0\nend\n").unwrap();
        std::fs::write(stage.join("data/maps/a.ipl"), "inst\r\n100, house, 0, 0, 0, 0, 0, 0, 0, 1, -1\r\nend\r\n").unwrap();
        std::fs::write(stage.join("data/maps/cull.ipl"), "cull\r\nend\r\n").unwrap();
        std::fs::write(from.join("m.ide"), "objs\n100, arena, arena, 299, 0\n101, sky, sky, 299, 0\nend\n").unwrap();
        std::fs::write(from.join("m.ipl"), "inst\n101, sky, 0, 1, 2, 3, 0, 0, 0, 1, -1\nend\n").unwrap();
        std::fs::write(from.join("plugin.asi"), "x").unwrap();
        std::fs::write(from.join("m.col"), "x").unwrap();
        let m = ModLine { name: "My Map".into(), whole_map: false, allow_resize: false, with_ipl: false, copy: false, new_map: true, exact: None, paths: vec![from.clone()] };
        let (report, sources) = new_map(&stage, &m).unwrap();
        assert!(report.contains("not used on the PS3: plugin.asi"), "{report}");
        assert_eq!(sources, vec![from.join("m.col")]);
        let ide = std::fs::read_to_string(stage.join("data/maps/my_map/m.ide")).unwrap();
        assert!(ide.contains("101, arena") && ide.contains("102, sky"), "{ide}");
        // no new IPL file: the placements go at the end of the last map IPL (cull.ipl has no inst), same line ends
        assert!(!stage.join("data/maps/my_map/m.ipl").exists());
        assert_eq!(
            std::fs::read_to_string(stage.join("data/maps/a.ipl")).unwrap(),
            "inst\r\n100, house, 0, 0, 0, 0, 0, 0, 0, 1, -1\r\nend\r\n# My Map (m.ipl)\r\ninst\r\n102, sky, 0, 1, 2, 3, 0, 0, 0, 1, -1\r\nend\r\n"
        );
        let dat = std::fs::read_to_string(stage.join("data/gta.dat")).unwrap();
        assert_eq!(dat, "IDE DATA\\MAPS\\a.IDE\r\nIDE data\\maps\\my_map\\m.ide\r\nIPL DATA\\MAPS\\a.IPL\r\nIPL DATA\\MAPS\\cull.ipl\r\n");
        // a model the game already has is not a new map
        std::fs::write(from.join("m.ide"), "objs\n5, house, house, 299, 0\nend\n").unwrap();
        assert!(new_map(&stage, &m).is_err());
    }

    #[test]
    fn reads_list_lines() {
        let dir = std::env::temp_dir();
        let text = "# my mods\nps2 map | whole-map allow-resize | . | .\n\ngrass | copy | .   # loose files\n";
        let l = read_list(text, &dir).unwrap();
        assert_eq!(l.len(), 2);
        assert!(l[0].whole_map && l[0].allow_resize && !l[0].copy && l[0].paths.len() == 2);
        assert!(l[1].copy && l[1].name == "grass");
        assert_eq!(l[0].exact, None);
        assert_eq!(read_list("x | whole-map exact=4.5 | .", &dir).unwrap()[0].exact, Some(4.5));
        assert!(read_list("x | exact=much | .", &dir).is_err());
        assert!(read_list("x | fast | .", &dir).is_err());
        assert!(read_list("x | - | no/such/folder/here", &dir).is_err());
    }
}
