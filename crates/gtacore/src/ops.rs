//! Operations shared by GTASAtool and the GUI. They return their findings as data instead of printing.
use crate::archive::img;
use crate::model::{convert, mesh, rw};
use crate::par;
use crate::texture::db;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Severity {
    #[default]
    Info,
    Warning,
    Problem,
}

#[derive(Clone, Debug, Default)]
pub struct Line {
    pub severity: Severity,
    pub text: String,
}

#[derive(Clone, Debug, Default)]
pub struct Report {
    pub lines: Vec<Line>,
    pub problems: usize,
    pub warnings: usize,
}

impl Report {
    pub fn add(&mut self, severity: Severity, text: impl Into<String>) {
        match severity {
            Severity::Problem => self.problems += 1,
            Severity::Warning => self.warnings += 1,
            Severity::Info => {}
        }
        self.lines.push(Line { severity, text: text.into() });
    }
}

/// Result of checking one DFF/TXD entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Check {
    Ok,
    Warning,
    Problem,
}

pub fn lower(s: &str) -> String {
    s.to_ascii_lowercase()
}

/// "DFF", "TXD", "COL", ... from the file name, or "" if it has no extension.
pub fn kind_of(name: &str) -> String {
    match name.rfind('.') {
        Some(dot) if dot + 1 < name.len() => name[dot + 1..].to_ascii_uppercase(),
        _ => String::new(),
    }
}

fn is_rw_name(name: &str) -> bool {
    let l = lower(name);
    l.ends_with(".dff") || l.ends_with(".txd")
}

// "chunk 0x10 at byte 0 runs past its parent": the way 21 DFFs of the unmodified cutscene.img ship.
fn is_shipped_overrun(w: &rw::Walk) -> bool {
    w.errors.first().is_some_and(|e| e.starts_with("chunk 0x10 at byte 0 runs past its parent"))
}

/// True for a clump that claims more than is stored in exactly the way the game's own mobile files do. Nothing is
/// wrong with such a file, so no check reports it (DECISIONS 53).
pub fn is_explained_overrun(data: &[u8]) -> bool {
    is_shipped_overrun(&rw::check(data)) && rw::explain_clump_overrun(data).explained
}

fn explain(data: &[u8]) -> (Check, String) {
    let x = rw::explain_clump_overrun(data);
    if x.explained {
        // The declared size is exactly what the geometry flags predict: how the game's own files are written. Nothing
        // is wrong, so nothing is said (DECISIONS 53, 58).
        (Check::Ok, String::new())
    } else {
        (Check::Warning, format!("clump claims {} bytes more than stored; NOT explained by the known rule (predicted {})", x.excess, x.predicted))
    }
}

/// Same decision as `GTASAtool img validate`, per entry, with the reason when there is one.
pub fn check_entry(name: &str, data: &[u8]) -> (Check, String) {
    if !is_rw_name(name) {
        return (Check::Ok, String::new());
    }
    let w = rw::check(data);
    if is_shipped_overrun(&w) {
        return explain(data);
    }
    if let Some(e) = w.errors.first() {
        return (Check::Problem, e.clone());
    }
    if let Some(e) = w.warnings.first() {
        return (Check::Warning, format!("{e} (inside a container; layout not fully checked)"));
    }
    (Check::Ok, String::new())
}

fn entry_findings(e: &img::Entry) -> Vec<Line> {
    let mut found = Vec::new();
    let mut add = |severity, text| found.push(Line { severity, text });
    if let Err(x) = img::check_name(&e.name) {
        add(Severity::Problem, x);
    }
    if !is_rw_name(&e.name) {
        return found;
    }
    let w = rw::check(&e.data);
    if is_shipped_overrun(&w) {
        let (check, why) = explain(&e.data);
        if check != Check::Ok {
            add(Severity::Warning, format!("{}: {why}", e.name));
        }
        return found;
    }
    for x in &w.errors {
        add(Severity::Problem, format!("{}: {x}", e.name));
    }
    for x in &w.warnings {
        add(Severity::Warning, format!("{}: {x} (inside a container; layout not fully checked)", e.name));
    }
    found
}

/// `GTASAtool img validate`, as data.
pub fn validate_archive(blob: &[u8]) -> Report {
    let mut r = Report::default();
    let a = match img::Archive::parse(blob) {
        Ok(a) => a,
        Err(e) => {
            r.add(Severity::Problem, e);
            return r;
        }
    };
    for w in &a.warnings {
        r.add(Severity::Warning, w.clone());
    }
    for line in par::map(&a.entries, entry_findings).into_iter().flatten() {
        r.add(line.severity, line.text);
    }
    match a.builds_to(blob) {
        Ok(same) => {
            if !same && !a.layout_recovered {
                r.add(Severity::Info, "rebuilding would change the archive bytes");
            }
        }
        Err(x) => r.add(Severity::Problem, x),
    }
    let summary = format!("{} entries, {} problem(s), {} warning(s)", a.entries.len(), r.problems, r.warnings);
    r.add(Severity::Info, summary);
    r
}

/// `GTASAtool rw check`, as data.
pub fn check_render_ware(data: &[u8]) -> Report {
    let mut r = Report::default();
    let mut w = rw::check(data);
    if is_explained_overrun(data) {
        w.errors.clear();
        w.warnings.clear();
    }
    for e in &w.errors {
        r.add(Severity::Problem, e.clone());
    }
    for e in &w.warnings {
        r.add(Severity::Warning, format!("{e} (inside a container)"));
    }
    r.add(
        Severity::Info,
        format!("{} top-level chunk(s), {} problem(s), {} warning(s)", w.top_level.len(), w.errors.len(), w.warnings.len()),
    );
    r
}

/// A mobile model with night colours declares its sizes short by 24 + 4 x vertices per such geometry (DECISIONS 75),
/// so a walk by sizes ends inside the data and reads it as further chunks.
fn is_night_short(data: &[u8]) -> bool {
    if data.len() < 12 || crate::rd32(data, 0) != rw::CLUMP {
        return false;
    }
    let cut: usize = rw::read_wdgl_geometries(data)
        .iter()
        .filter(|g| g.readable && g.attributes.iter().any(|a| a.id == 6))
        .map(|g| 24 + 4 * g.vertices as usize)
        .sum();
    cut > 0 && crate::rd32(data, 4) as usize + 12 + cut <= data.len()
}

pub use crate::identify::file_origin;

/// What `GTASAtool img replace|add` checks before a file goes into an archive. Empty = fine. `existing` is the index of
/// the entry that gets replaced.
pub fn check_for_archive(name: &str, data: &[u8], allow_structure_change: bool, archive: &img::Archive, existing: Option<usize>) -> Vec<String> {
    let mut problems = Vec::new();
    if let Err(e) = img::check_name(name) {
        problems.push(e);
    }
    let l = lower(name);
    if !is_rw_name(name) {
        return problems;
    }
    let w = rw::check(data);
    if is_explained_overrun(data) || (l.ends_with(".dff") && is_night_short(data)) {
        return problems;
    }
    problems.extend(w.errors.iter().cloned());
    let want = if l.ends_with(".txd") { rw::TXD } else { rw::CLUMP };
    // The first chunk is the clump (or dictionary). A clump may be followed by a top-level extension chunk (0x03).
    // A DFF may start with a UV animation dictionary (0x2B).
    let skip = if want == rw::CLUMP { w.top_level.iter().take_while(|c| c.kind == 0x2B).count() } else { 0 };
    for (i, c) in w.top_level.iter().skip(skip).enumerate() {
        let wrong = if i == 0 { c.kind != want } else { c.kind != want && c.kind != 0x03 };
        if wrong {
            problems.push(format!("top-level chunk type 0x{:X} is not 0x{want:X}", c.kind));
            break;
        }
    }
    if let Some(i) = existing {
        if l.ends_with(".dff") && !allow_structure_change {
            let old = rw::check(&archive.entries[i].data);
            if old.top_level.len() != w.top_level.len() {
                problems.push(format!(
                    "top-level chunk count changes from {} to {} (allow structure change to override)",
                    old.top_level.len(),
                    w.top_level.len()
                ));
            }
        }
    }
    problems
}

/// Lines describing a mobile (WDGL) DFF, like `GTASAtool rw info`. Empty when the file has no WDGL geometry.
pub fn describe_wdgl(dff: &[u8]) -> Vec<String> {
    let mut out = Vec::new();
    for g in rw::read_wdgl_geometries(dff) {
        out.push(format!(
            "geometry at {}: flags 0x{:08X}, {} vertices, {} attribute(s), buffer {} bytes, declared {} bytes",
            g.header_offset,
            g.flags,
            g.vertices,
            g.attributes.len(),
            g.buffer_bytes,
            g.declared_bytes
        ));
        if !g.readable {
            out.push("    PROBLEM: the vertex buffer runs past the end of the file".into());
        } else if g.has_positions {
            out.push(format!(
                "    positions x {:.3}..{:.3}  y {:.3}..{:.3}  z {:.3}..{:.3}",
                g.min_pos[0], g.max_pos[0], g.min_pos[1], g.max_pos[1], g.min_pos[2], g.max_pos[2]
            ));
        }
    }
    out
}

/// png/jpg/jpeg/bmp, by extension.
pub fn is_image_file(file: &Path) -> bool {
    file.extension().is_some_and(|e| ["png", "jpg", "jpeg", "bmp"].iter().any(|x| e.eq_ignore_ascii_case(x)))
}

/// hash32 of the file bytes, written as png= in a texture row.
pub fn file_hash(file: &Path) -> Option<u32> {
    std::fs::read(file).ok().map(|d| db::hash32(&d))
}

/// name.png / name.jpg / name.jpeg / name.bmp inside a folder.
pub fn find_image_for(folder: &Path, name: &str) -> Option<PathBuf> {
    [".png", ".jpg", ".jpeg", ".bmp"].iter().map(|ext| folder.join(format!("{name}{ext}"))).find(|p| p.is_file())
}

/// One DFF of a batch conversion.
#[derive(Clone, Debug, Default)]
pub struct DffBatchItem {
    pub name: String,
    pub ok: bool,
    pub action: String,
    pub error: String,
    pub warnings: Vec<String>,
    pub data: Vec<u8>,
}

pub fn convert_dff(name: &str, bytes: &[u8], target: convert::Target, prepare: &convert::PrepareOptions) -> DffBatchItem {
    let p = convert::prepare_for_target(name, bytes, target, *prepare);
    DffBatchItem { name: name.to_string(), ok: p.ok, action: p.action, error: p.error, warnings: p.warnings, data: p.data }
}

/// Converts every DFF for the target. A failure is reported on its item and does not stop the batch.
pub fn convert_dff_batch(files: &[(String, Vec<u8>)], target: convert::Target, prepare: &convert::PrepareOptions) -> Vec<DffBatchItem> {
    par::map(files, |(name, bytes)| convert_dff(name, bytes, target, prepare))
}

/// One file of an IMG built by build_img_from_files.
#[derive(Clone, Debug, Default)]
pub struct ImgBuildItem {
    pub name: String,
    pub added: bool,
    pub action: String,
    /// Why the file was left out, or the warnings of the checks.
    pub problems: Vec<String>,
    /// Textures the model names.
    pub textures: Vec<String>,
}

#[derive(Clone, Debug, Default)]
pub struct ImgBuildResult {
    pub bytes: Vec<u8>,
    pub items: Vec<ImgBuildItem>,
    pub added: usize,
}

/// A DFF converted for the platform of the entry it replaces, with its texture names changed to the entry's.
#[derive(Clone, Debug, Default)]
pub struct EntryConversion {
    pub ok: bool,
    pub error: String,
    pub data: Vec<u8>,
    pub action: String,
    pub warnings: Vec<String>,
    pub textures: Vec<String>,
}

// Copies the chunks in d[begin, end) to out, changing the first string of each texture (its diffuse name) when it is
// in `rename` (keys lower-case). Container sizes are rewritten. False when the chunks do not parse.
#[allow(clippy::too_many_arguments)]
fn copy_renaming_textures(
    d: &[u8],
    begin: usize,
    end: usize,
    rename: &BTreeMap<String, String>,
    out: &mut Vec<u8>,
    renamed: &mut usize,
    in_texture: bool,
    depth: u32,
) -> bool {
    let mut p = begin;
    let mut string_index = 0;
    while p < end {
        if p + 12 > end {
            // Zero padding after the last chunk is copied as it is.
            if d[p..end].iter().any(|&b| b != 0) {
                return false;
            }
            out.extend_from_slice(&d[p..end]);
            return true;
        }
        let (kind, size, lib) = (crate::rd32(d, p), crate::rd32(d, p + 4) as usize, crate::rd32(d, p + 8));
        let payload = p + 12;
        let Some(payload_end) = payload.checked_add(size).filter(|&e| e <= end) else { return false };
        let head = |out: &mut Vec<u8>, size: u32| {
            for v in [kind, size, lib] {
                out.extend_from_slice(&v.to_le_bytes());
            }
        };
        if kind == 0x02 && in_texture {
            let first = string_index == 0;
            string_index += 1;
            if first {
                let name: String = d[payload..payload_end].iter().take_while(|&&b| b != 0).map(|&b| b as char).collect();
                if let Some(new) = rename.get(&lower(&name)) {
                    let mut text = new.as_bytes().to_vec();
                    text.push(0);
                    while text.len() % 4 != 0 {
                        text.push(0);
                    }
                    head(out, text.len() as u32);
                    out.extend_from_slice(&text);
                    *renamed += 1;
                    p = payload_end;
                    continue;
                }
            }
        }
        if rw::is_container(kind) || kind == 0x06 {
            head(out, 0);
            let content = out.len();
            if depth > 64 || !copy_renaming_textures(d, payload, payload_end, rename, out, renamed, kind == 0x06, depth + 1) {
                return false;
            }
            let written = (out.len() - content) as u32;
            out[content - 8..content - 4].copy_from_slice(&written.to_le_bytes());
        } else {
            head(out, size as u32);
            out.extend_from_slice(&d[payload..payload_end]);
        }
        p = payload_end;
    }
    true
}

/// `entry_dff` is the DFF the file replaces (empty for a new entry: names are then left as they are).
pub fn convert_dff_for_entry(name: &str, new_dff: &[u8], entry_dff: &[u8], target: convert::Target, prepare: &convert::PrepareOptions) -> EntryConversion {
    // Renaming rewrites the chunk sizes, so the mobile night sizes are declared after it.
    let exact = convert::PrepareOptions { exact_sizes: true, ..*prepare };
    let p = convert::prepare_for_target(name, new_dff, target, exact);
    let mut r = EntryConversion { action: p.action, warnings: p.warnings, ..Default::default() };
    if !p.ok {
        r.error = p.error;
        return r;
    }
    r.data = p.data;
    let checked: crate::Result<()> = (|| {
        if !entry_dff.is_empty() {
            let from = mesh::load_dff(&r.data)?.texture_names();
            let to = mesh::load_dff(entry_dff)?.texture_names();
            let rename: BTreeMap<String, String> = from
                .iter()
                .zip(&to)
                .filter(|(f, t)| lower(f) != lower(t))
                .map(|(f, t)| (lower(f), t.clone()))
                .collect();
            if from.len() != to.len() {
                r.warnings.push(format!("texture count differs: the new model has {}, the entry has {}", from.len(), to.len()));
            }
            if !rename.is_empty() {
                let mut out = Vec::new();
                let mut renamed = 0;
                if !copy_renaming_textures(&r.data, 0, r.data.len(), &rename, &mut out, &mut renamed, false, 0) {
                    r.error = "the model's chunks do not parse, so its textures could not be renamed".into();
                    return Ok(());
                }
                r.data = out;
                r.action.push_str(&format!("; textures renamed to the entry's ({renamed})"));
            }
        }
        r.textures = mesh::load_dff(&r.data)?.texture_names();
        Ok(())
    })();
    if target == convert::Target::Mobile && r.data != new_dff {
        convert::declare_night_sizes(&mut r.data);
    }
    if !r.error.is_empty() {
        return r;
    }
    if let Err(e) = checked {
        r.warnings.push(format!("textures not checked: {e}"));
    }
    r.ok = true;
    r
}

/// Builds an IMG from (name, bytes) files, converting each for `target` when one is given. A file that cannot be
/// converted, is listed twice or fails the checks is left out and reported; the others still go in.
pub fn build_img_from_files(files: &[(String, Vec<u8>)], target: Option<convert::Target>, prepare: &convert::PrepareOptions) -> crate::Result<ImgBuildResult> {
    let mut result = ImgBuildResult::default();
    let mut archive = img::Archive::parse(b"VER2\0\0\0\0")?;
    for (name, bytes) in files {
        let mut item = ImgBuildItem { name: name.clone(), ..Default::default() };
        let mut data = bytes.clone();
        if let Some(target) = target {
            let p = convert::prepare_for_target(name, &data, target, *prepare);
            item.action = p.action;
            item.problems = p.warnings;
            item.textures = p.textures;
            if !p.ok {
                item.problems.push(format!("cannot convert: {}", p.error));
                result.items.push(item);
                continue;
            }
            data = p.data;
        }
        if archive.find(name).is_some() {
            item.problems.push("listed twice".into());
        } else {
            let checks = check_for_archive(name, &data, false, &archive, None);
            if checks.is_empty() {
                archive.add(name, data)?;
                item.added = true;
                result.added += 1;
            } else {
                item.problems.extend(checks);
            }
        }
        result.items.push(item);
    }
    result.bytes = archive.build()?;
    Ok(result)
}
