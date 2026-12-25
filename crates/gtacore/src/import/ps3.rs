//! One import of PC or PS2 files into a PS3 game folder (USRDIR): DFF, COL, IFP and DAT into the IMG entries of the
//! same name, TXD textures into the texture databases. `plan` only reads; `apply` writes, keeping .bak copies.
use crate::archive::img;
use crate::model::{convert, mesh};
use crate::ops::{self, lower};
use crate::texture::db::{image_hash, TextureDatabase};
use crate::texture::picture::Picture;
use crate::texture::{difference, txd, ImageRGBA};
use crate::import::adapt;
use crate::{par, Result};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

// (IMG, texture database its models use)
const IMAGES: [(&str, &str); 4] =
    [("gta3.img", "gta3"), ("gta_int.img", "gta_int"), ("cutscene.img", "cutscene"), ("player.img", "playerhi")];

struct Archive {
    name: &'static str,
    path: PathBuf,
    data: img::Archive,
    /// Lower-case name -> its first entry in `data`.
    names: HashMap<String, usize>,
    changed: usize,
}

struct Database {
    name: &'static str,
    data: TextureDatabase,
    rows: BTreeMap<String, usize>,
    /// Names the database holds in more than one spelling (BLOCKlod, BLOCKLOD): all their rows. A model reads the one
    /// spelled as it writes the name (DECISIONS 130).
    spelled: BTreeMap<String, Vec<usize>>,
    changed: usize,
}

/// What an import would do. Nothing is written until `apply`.
pub struct Plan {
    archives: Vec<Archive>,
    databases: Vec<Database>,
    /// Loose game files (text IDE, IPL, path data) and what to write there (`whole_map`).
    files: Vec<(PathBuf, Vec<u8>)>,
    /// status,where,name,detail
    lines: Vec<[String; 4]>,
    /// Per database, when `keep_exact` was asked for.
    exact: Vec<(&'static str, crate::texture::db::Exact)>,
}

impl Plan {
    pub fn count(&self, status: &str) -> usize {
        self.lines.iter().filter(|l| l[0] == status).count()
    }

    pub fn changes(&self) -> usize {
        self.archives.iter().map(|a| a.changed).sum::<usize>()
            + self.databases.iter().map(|d| d.changed).sum::<usize>()
            + self.files.len()
    }

    pub fn summary(&self) -> String {
        let mut s = String::new();
        for a in self.archives.iter().filter(|a| a.changed > 0) {
            s += &format!("{}: {} file(s) replaced\n", a.name, a.changed);
        }
        for d in self.databases.iter().filter(|d| d.changed > 0) {
            s += &format!("texdb {}: {} texture(s) replaced or added\n", d.name, d.changed);
        }
        for (name, e) in &self.exact {
            let mb = |bytes: usize| bytes as f64 / f64::from(1 << 20);
            s += &format!(
                "texdb {name}: {} picture(s) stored without DXT (RGB565 {}, RGBA8888 {}): {:.1} MB more in the file, {:.1} MB more video memory if all were loaded; {} too large for it\n",
                e.rgb565.len() + e.rgba8888.len(),
                e.rgb565.len(),
                e.rgba8888.len(),
                mb(e.file_bytes),
                mb(e.video_bytes),
                e.kept.len()
            );
        }
        if !self.files.is_empty() {
            s += &format!("{} data file(s) written (IDE, IPL, paths)\n", self.files.len());
        }
        for (status, text) in [
            ("added entry", "file(s) the game lacked added to its archives"),
            ("new id", "model(s) only the source has, given a free id"),
            ("kept model", "model(s) only the game has, kept defined (its scripts may use them)"),
            ("dropped model", "model(s) only the game has and its scripts do not use, left out"),
            ("added texture", "missing texture(s) added from the source"),
            ("missing texture", "texture(s) the models need and nobody has (see the report)"),
            ("case variants", "texture name(s) models spell in more than one way; only one spelling is found (see the report)"),
            ("identical", "already identical"),
            ("stored again", "texture(s) the game holds compressed worse, stored again from the source"),
            ("new file", "file(s) not in the game, skipped"),
            ("ipl dropped", "IPL file(s) lost placements of models the game lacks (see the report)"),
            ("ipl", "IPL file(s) not imported (the game keeps its own map; the CLI has --with-ipl)"),
            ("other size", "texture(s) skipped for a different size"),
            ("other picture", "texture(s) kept because the PS2 has another picture under that name (see the report)"),
            ("conflict", "texture(s) skipped because the sources differ"),
            ("txd texture", "texture(s) added for one TXD only (NAME_txd), the others keep NAME"),
            ("failed", "failure(s)"),
        ] {
            let n = self.count(status);
            if n > 0 {
                s += &format!("{n} {text}\n");
            }
        }
        s
    }

    /// Pictures that DXT would change by more than `limit` go in without it (DECISIONS 139).
    fn keep_exact(&mut self, limit: f64) {
        for k in 0..self.databases.len() {
            let d = &mut self.databases[k];
            let done = d.data.keep_exact(limit);
            let (at, name) = (d.name, |d: &Database, i: usize| d.data.entries[i].name.clone());
            let mut notes = Vec::new();
            notes.extend(done.rgb565.iter().map(|&i| ("exact", name(d, i), "stored as RGB565".to_string())));
            notes.extend(done.rgba8888.iter().map(|&i| ("exact", name(d, i), "stored as RGBA8888".to_string())));
            notes.extend(done.kept.iter().map(|&(i, off)| ("not exact", name(d, i), format!("{off:.1} of 255 off, but too large to store without DXT"))));
            for (status, name, detail) in notes {
                self.note(status, at, &name, detail);
            }
            self.exact.push((at, done));
        }
    }

    /// The whole plan as CSV.
    pub fn report(&self) -> String {
        let quote = |v: &str| format!("\"{}\"", v.replace('"', "\"\""));
        let mut s = String::from("status,where,name,detail\n");
        for l in &self.lines {
            s += &format!("{},{},{},{}\n", l[0], quote(&l[1]), quote(&l[2]), quote(&l[3]));
        }
        s
    }

    fn note(&mut self, status: &str, at: &str, name: &str, detail: impl Into<String>) {
        self.lines.push([status.into(), at.into(), name.into(), detail.into()]);
    }
}

// A file of the sources: the IMG it came from (empty for a loose file), its name, and where to read it.
struct Item {
    origin: String,
    name: String,
    file: PathBuf,
    entry: Option<img::DirEntry>,
}

impl Item {
    fn read(&self) -> Result<Vec<u8>> {
        match &self.entry {
            Some(e) => img::read_entry(&self.file, e),
            None => std::fs::read(&self.file).map_err(|e| format!("{}: {e}", self.file.display())),
        }
    }
}

/// What can be worked out for one source file before the others are in: its bytes and the converted model with the
/// texture names it uses (or why they cannot be read). `Plan` takes it over in the order of the files.
struct Ready {
    source: Result<Vec<u8>>,
    /// For a model: archive, entry, whether the entry already holds the source, and what the model is converted for. Not
    /// valid any more when a file before it in the batch replaced the entry.
    entries: Vec<(usize, usize, bool, convert::Target)>,
    converted: Vec<(convert::Target, Converted)>,
}

struct Converted {
    model: convert::Prepared,
    /// Reasons it cannot go into an archive (ops::check_for_archive).
    problems: Vec<String>,
    /// Not read for a model that failed or for one of player.img.
    textures: Option<Result<Vec<String>>>,
}

fn convert_model(name: &str, source: &[u8], target: convert::Target, prepare: convert::PrepareOptions, textures: bool) -> Converted {
    let model = convert::prepare_for_target(name, source, target, prepare);
    let textures = (model.ok && textures).then(|| mesh::load_dff(&model.data).map(|m| m.texture_spellings()));
    let problems = if model.ok { ops::check_for_archive(name, &model.data, true, &img::Archive::default(), None) } else { Vec::new() };
    Converted { model, problems, textures }
}

impl Ready {
    /// The model for `target`: the one made ahead, else made now.
    fn take(&mut self, name: &str, source: &[u8], target: convert::Target, prepare: convert::PrepareOptions, textures: bool) -> Converted {
        match self.converted.iter().position(|(t, c)| *t == target && (c.textures.is_some() || !textures || !c.model.ok)) {
            Some(i) => self.converted.swap_remove(i).1,
            None => convert_model(name, source, target, prepare, textures),
        }
    }
}

fn target_of(old: &[u8]) -> convert::Target {
    if convert::classify_dff(old) == convert::DffKind::MobileNative {
        convert::Target::Mobile
    } else {
        convert::Target::Pc
    }
}

fn walk(dir: &Path, deep: bool, files: &mut Vec<PathBuf>) -> Result<()> {
    for e in std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?.flatten() {
        let p = e.path();
        if p.is_file() {
            files.push(p);
        } else if deep && p.is_dir() {
            walk(&p, deep, files)?;
        }
    }
    Ok(())
}

// `deep`: folders are read with their subfolders (the whole map: DATA/MAPS/LA/...).
fn items(sources: &[PathBuf], deep: bool) -> Result<Vec<Item>> {
    let mut files = Vec::new();
    for s in sources {
        if s.is_dir() {
            walk(s, deep, &mut files)?;
        } else {
            files.push(s.clone());
        }
    }
    files.sort();
    let mut out = Vec::new();
    for file in files {
        let name = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if lower(&name).ends_with(".img") {
            for e in img::read_directory(&file)? {
                out.push(Item { origin: lower(&name), name: e.name.clone(), file: file.clone(), entry: Some(e) });
            }
        } else {
            out.push(Item { origin: String::new(), name, file, entry: None });
        }
    }
    Ok(out)
}

/// Mean difference (0..255, over the four channels) at which two textures count as different pictures. The same
/// picture re-encoded for the PS3 stays under 10; the name clashes found (DECISIONS 84) were all above 17.
const SAME_PICTURE: f32 = 12.0;

// Both images reduced to 16x16 by averaging boxes (fewer cells when a texture is smaller than that, so that every cell
// holds pixels), then the mean absolute difference.
fn picture_gap(a: &ImageRGBA, b: &ImageRGBA) -> f32 {
    let gx = a.width.min(b.width).clamp(1, 16) as usize;
    let gy = a.height.min(b.height).clamp(1, 16) as usize;
    let small = |im: &ImageRGBA| {
        let (w, h) = (im.width as usize, im.height as usize);
        let mut out = vec![[0f32; 4]; gx * gy];
        let mut n = vec![0f32; gx * gy];
        for y in 0..h {
            for x in 0..w {
                let cell = (y * gy / h.max(1)) * gx + x * gx / w.max(1);
                n[cell] += 1.0;
                for c in 0..4 {
                    out[cell][c] += f32::from(im.pixels.get((y * w + x) * 4 + c).copied().unwrap_or(0));
                }
            }
        }
        for (o, n) in out.iter_mut().zip(n) {
            o.iter_mut().for_each(|v| *v /= n.max(1.0));
        }
        out
    };
    let (x, y) = (small(a), small(b));
    x.iter().zip(&y).map(|(p, q)| (0..4).map(|c| (p[c] - q[c]).abs()).sum::<f32>() / 4.0).sum::<f32>() / (gx * gy) as f32
}

type IdeMaps = (BTreeMap<u32, String>, BTreeMap<String, u32>);

// The IDE files of the game a source file comes from: the DATA folder beside (or above) it, found once per file.
fn ide_of(cache: &mut BTreeMap<PathBuf, Option<IdeMaps>>, file: &Path) -> Option<IdeMaps> {
    cache
        .entry(file.to_path_buf())
        .or_insert_with(|| {
            let found = file.ancestors().skip(1).take(3).find_map(|d| {
                let data = std::fs::read_dir(d).ok()?.flatten().find(|e| e.file_name().to_string_lossy().eq_ignore_ascii_case("data"))?;
                Some(crate::import::ipl::read_ide(&data.path())).filter(|m| !m.0.is_empty())
            });
            found
        })
        .clone()
}

fn same_bytes(a: &[u8], b: &[u8]) -> bool {
    let trim = |d: &[u8]| d.len() - d.iter().rev().take_while(|&&c| c == 0).count();
    a[..trim(a)] == b[..trim(b)]
}

/// `allow_resize`: a texture whose size differs from the database's goes in at its own size instead of being skipped.
/// `with_ipl`: map placement (IPL) files of another game are translated and imported too; off, the game keeps its own
/// (the PS3 map is the PC one, which has more placements than the PS2 one).
pub fn plan(usrdir: &Path, sources: &[PathBuf], allow_resize: bool, with_ipl: bool) -> Result<Plan> {
    plan_with(usrdir, sources, allow_resize, with_ipl, Default::default())
}

// The path of a loose source file below its game's DATA folder (["maps", "LA", "LAe.ide"]), if it has one.
fn below_data(file: &Path) -> Option<Vec<String>> {
    let parts: Vec<String> = file.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
    let at = parts.iter().rposition(|p| p.eq_ignore_ascii_case("data"))?;
    (at + 1 < parts.len()).then(|| parts[at + 1..].to_vec())
}

// The game's file for a path below DATA, whatever the case of its folders and name; a missing part keeps the source's
// spelling in lower case.
fn game_data_file(usrdir: &Path, rel: &[String]) -> (PathBuf, bool) {
    let mut here = usrdir.join("data");
    let mut exists = here.is_dir();
    for part in rel {
        let hit = if exists {
            std::fs::read_dir(&here).ok().and_then(|r| r.flatten().find(|e| e.file_name().to_string_lossy().eq_ignore_ascii_case(part)))
        } else {
            None
        };
        match hit {
            Some(e) => here = e.path(),
            None => {
                here = here.join(part.to_ascii_lowercase());
                exists = false;
            }
        }
    }
    (here, exists)
}

/// The IDE files the game loads: the IDE lines of data/default.dat and data/gta.dat, in that order (DECISIONS 105:
/// the PS3 folder also holds IDE files no list names, such as leveldes.ide, whose ids clash with loaded ones).
pub(crate) fn ide_texts(usrdir: &Path, out: &mut Vec<(PathBuf, String)>) {
    for list in ["default.dat", "gta.dat"] {
        let (path, exists) = game_data_file(usrdir, &[list.to_string()]);
        if !exists {
            continue;
        }
        for line in String::from_utf8_lossy(&std::fs::read(&path).unwrap_or_default()).lines() {
            let mut w = line.split('#').next().unwrap_or("").split_whitespace();
            if !w.next().is_some_and(|k| k.eq_ignore_ascii_case("IDE")) {
                continue;
            }
            let Some(file) = w.next() else { continue };
            let mut parts: Vec<String> = file.replace('\\', "/").split('/').map(str::to_string).collect();
            if parts.first().is_some_and(|p| p.eq_ignore_ascii_case("data")) {
                parts.remove(0);
            }
            let (f, exists) = game_data_file(usrdir, &parts);
            if exists && !out.iter().any(|(p, _)| *p == f) {
                if let Ok(b) = std::fs::read(&f) {
                    out.push((f, String::from_utf8_lossy(&b).into_owned()));
                }
            }
        }
    }
}

/// What the IDE files say about the TXDs, all names in lower case but the spellings.
#[derive(Default)]
struct TxdNames {
    /// TXD -> its name as the game stores it.
    spelled: BTreeMap<String, String>,
    /// TXD -> the TXD it borrows textures from (txdp).
    parent: BTreeMap<String, String>,
    /// Model -> its TXD.
    of_model: BTreeMap<String, String>,
}

/// The name the game stores for a TXD is that of the first IDE line that names it (AddTxdSlot copies it as
/// written), `files` being what the import writes over the IDE files. NAME_<txd> is looked up with that
/// spelling, and the lookup is case-sensitive (DECISIONS 130).
fn txd_names(usrdir: &Path, files: &[(PathBuf, Vec<u8>)]) -> TxdNames {
    let mut texts = Vec::new();
    ide_texts(usrdir, &mut texts);
    let mut names = TxdNames::default();
    for (path, old) in &texts {
        let text = files.iter().rev().find(|(p, _)| p == path).map_or(old.clone().into(), |(_, b)| String::from_utf8_lossy(b));
        let mut section = String::new();
        for line in text.lines() {
            let words: Vec<&str> = line.split('#').next().unwrap_or("").split([',', ' ', '\t', '\r']).filter(|w| !w.is_empty()).collect();
            if let [word] = words[..] {
                section = lower(word);
                continue;
            }
            let txds: &[&str] = match section.as_str() {
                "objs" | "tobj" | "anim" | "weap" | "hier" | "cars" | "peds" => {
                    if let [_, model, txd, ..] = words[..] {
                        names.of_model.entry(lower(model)).or_insert_with(|| lower(txd));
                    }
                    words.get(2..3).unwrap_or(&[])
                }
                "txdp" => {
                    if let [txd, parent, ..] = words[..] {
                        names.parent.insert(lower(txd), lower(parent));
                    }
                    words.get(..2).unwrap_or(&[])
                }
                _ => &[],
            };
            for t in txds {
                names.spelled.entry(lower(t)).or_insert_with(|| t.to_string());
            }
        }
    }
    names
}

/// The whole map of the source game (`whole_map`): its text IDE and IPL files and the loose data below its DATA folder
/// are translated to the game's numbering (`import::mapfiles`, DECISIONS 103) and written to the game's files of the
/// same path; archive entries the game lacks are added; binary IPLs take the same numbering; the PS2 pictures replace
/// the game's even where they differ.
struct WholeMap {
    from: BTreeMap<u32, String>,
    ids: BTreeMap<String, u32>,
}

fn whole_map_files(plan: &mut Plan, usrdir: &Path, all: &[Item]) -> Result<WholeMap> {
    let loose: Vec<(&Item, Vec<String>)> = all.iter().filter(|i| i.entry.is_none()).filter_map(|i| below_data(&i.file).map(|r| (i, r))).collect();
    let mut source = crate::import::mapfiles::Numbering::default();
    let mut texts = BTreeMap::new();
    for (item, _) in loose.iter().filter(|(i, _)| lower(&i.name).ends_with(".ide")) {
        let text = String::from_utf8_lossy(&item.read()?).into_owned();
        source.add_text(&text);
        texts.insert(item.file.clone(), text);
    }
    let mut game_ides = Vec::new();
    ide_texts(usrdir, &mut game_ides);
    let mut target = crate::import::mapfiles::Numbering::default();
    for (_, t) in &game_ides {
        target.add_text(t);
    }
    let (ids, fresh) = crate::import::mapfiles::assign(&source, &target);
    // the game's mission scripts: a game-only model stays defined only when they may ask for its id (DECISIONS 104)
    let mut script = Vec::new();
    let mut have_script = false;
    if let Ok(rd) = std::fs::read_dir(game_data_file(usrdir, &["script".to_string()]).0) {
        for e in rd.flatten() {
            let n = lower(&e.file_name().to_string_lossy());
            if n.ends_with(".scm") || (n.starts_with("script") && n.ends_with(".img")) {
                script.extend(std::fs::read(e.path()).unwrap_or_default());
                have_script = true;
            }
        }
    }
    let mut written = BTreeMap::new();
    for name in &fresh {
        plan.note("new id", "data", name, format!("id {}", ids[name]));
    }
    for (item, rel) in &loose {
        let name = lower(&item.name);
        let (path, exists) = game_data_file(usrdir, rel);
        let old = if exists { std::fs::read(&path).unwrap_or_default() } else { Vec::new() };
        let shown = rel.join("/");
        let data = if name.ends_with(".ide") {
            let own = if exists { String::from_utf8_lossy(&old).into_owned() } else { String::new() };
            let mut kept = crate::import::mapfiles::target_only(&own, &source);
            kept.retain(|(_, line)| {
                let model = line.split(',').nth(1).unwrap_or("").trim().to_string();
                let id = line.split(',').next().and_then(|i| i.trim().parse::<u32>().ok()).unwrap_or(0);
                let keep = !have_script || crate::import::mapfiles::script_may_use(&script, id);
                plan.note(if keep { "kept model" } else { "dropped model" }, &shown, &model, if keep { "defined only by the game" } else { "defined only by the game, not in its scripts" });
                keep
            });
            let text = crate::import::mapfiles::ide(&texts[&item.file], &source, &ids, &kept);
            written.insert(lower(&path.to_string_lossy()), crate::import::mapfiles::atomic_models(&text));
            text
        } else if name.ends_with(".ipl") {
            let (text, unknown) = crate::import::mapfiles::ipl(&String::from_utf8_lossy(&item.read()?), &ids);
            if unknown > 0 {
                plan.note("ipl", &shown, &item.name, format!("{unknown} placement(s) of models no IDE defines, kept as they are"));
            }
            text
        } else {
            let data = item.read()?;
            if exists && same_bytes(&data, &old) {
                plan.note("identical", &shown, &item.name, "");
            } else {
                plan.note(if exists { "replaced" } else { "new data file" }, &shown, &item.name, "");
                plan.files.push((path, data));
            }
            continue;
        };
        let bytes = crate::import::mapfiles::with_line_ends(&data, if exists { &old } else { b"" });
        if exists && bytes == old {
            plan.note("identical", &shown, &item.name, "");
        } else {
            plan.note(if exists { "replaced" } else { "new data file" }, &shown, &item.name, "");
            plan.files.push((path, bytes));
        }
    }
    let mut atomics = 0;
    for (path, text) in &game_ides {
        atomics += written.get(&lower(&path.to_string_lossy())).copied().unwrap_or_else(|| crate::import::mapfiles::atomic_models(text));
    }
    if atomics > crate::import::mapfiles::ATOMIC_MODELS {
        return Err(format!("the IDE files would define {atomics} map models; the game has room for {} (DECISIONS 104)", crate::import::mapfiles::ATOMIC_MODELS));
    }
    plan.note("status", "data", "map models", format!("{atomics} of {}", crate::import::mapfiles::ATOMIC_MODELS));
    Ok(WholeMap { from: source.by_id, ids })
}

/// `plan` with conversion options (e.g. `uv2_in_weights`, DECISIONS 95) and `whole_map` (see `WholeMap`).
pub fn plan_with(usrdir: &Path, sources: &[PathBuf], allow_resize: bool, with_ipl: bool, prepare: convert::PrepareOptions) -> Result<Plan> {
    plan_full(usrdir, sources, allow_resize, with_ipl, false, false, prepare, None)
}

/// `exact`: pictures that DXT would change by more than this (mean, 0..255) go in without it (DECISIONS 139).
pub fn plan_full(
    usrdir: &Path,
    sources: &[PathBuf],
    allow_resize: bool,
    with_ipl: bool,
    whole_map: bool,
    add_new: bool,
    prepare: convert::PrepareOptions,
    exact: Option<f64>,
) -> Result<Plan> {
    let with_ipl = with_ipl || whole_map;
    let texdb = usrdir.join("texdb");
    let mut plan = Plan { archives: Vec::new(), databases: Vec::new(), files: Vec::new(), lines: Vec::new(), exact: Vec::new() };
    for (name, database) in IMAGES {
        let path = texdb.join(name);
        if path.is_file() {
            let data = img::Archive::load(&path)?;
            let names = data.entries.iter().enumerate().rev().map(|(i, e)| (lower(&e.name), i)).collect();
            plan.archives.push(Archive { name, data, names, path, changed: 0 });
        }
        let txt = texdb.join(database).join(format!("{database}.txt"));
        if txt.is_file() {
            let data = TextureDatabase::open(&txt)?;
            let rows = data.entries.iter().enumerate().rev().filter(|(_, e)| !e.deleted).map(|(i, e)| (lower(&e.name), i)).collect();
            let mut spelled: BTreeMap<String, Vec<usize>> = BTreeMap::new();
            for (i, e) in data.entries.iter().enumerate().filter(|(_, e)| !e.deleted) {
                spelled.entry(lower(&e.name)).or_default().push(i);
            }
            spelled.retain(|_, r| r.len() > 1);
            plan.databases.push(Database { name: database, data, rows, spelled, changed: 0 });
        }
    }
    if plan.archives.is_empty() || plan.databases.is_empty() {
        return Err(format!("{} is not a PS3 game folder (choose USRDIR, the one that holds texdb)", usrdir.display()));
    }

    let all = items(sources, whole_map)?;
    let map = if whole_map { Some(whole_map_files(&mut plan, usrdir, &all)?) } else { None };
    let mut source_ides: BTreeMap<PathBuf, Option<IdeMaps>> = BTreeMap::new();
    let mut target_ide: Option<IdeMaps> = None;
    // Texture name (lower case) and the database its model reads -> model, and the name as the first model wrote it: the game's lookup is case-sensitive (TextureDatabaseRuntime hash 0x7af44, no lowering),
    // so an added row must carry the model's spelling.
    let mut needed: BTreeMap<(String, &'static str), (String, String)> = BTreeMap::new();
    let mut spellings: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    // (model, texture, database it reads)
    let mut uses: BTreeSet<(String, String, &'static str)> = BTreeSet::new();
    let written_by_map = |item: &Item| map.is_some() && item.entry.is_none() && below_data(&item.file).is_some(); // by whole_map_files
    let models: Vec<&Item> = all.iter().filter(|i| !lower(&i.name).ends_with(".txd") && !written_by_map(i)).collect();
    // Where a source file goes: an archive named like one of the game's goes only into that one.
    let targets_of = |archives: &[Archive], item: &Item| -> Vec<(usize, usize)> {
        let own = IMAGES.iter().any(|(n, _)| *n == item.origin);
        let name = lower(&item.name);
        archives.iter().enumerate().filter(|(_, a)| !own || a.name == item.origin).filter_map(|(k, a)| a.names.get(&name).map(|&i| (k, i))).collect()
    };
    // Reading and converting on all threads, a batch at a time; the loop below puts the results in, in order.
    let ready = |archives: &[Archive], item: &Item| -> Option<Ready> {
        let name = lower(&item.name);
        if name.ends_with(".ipl") && !with_ipl || ![".ipl", ".dff", ".col", ".ifp", ".dat"].iter().any(|e| name.ends_with(e)) {
            return None;
        }
        let targets = targets_of(archives, item);
        let new = map.is_some() && !item.origin.is_empty() || add_new && !name.ends_with(".ipl");
        if targets.is_empty() && !new {
            return None;
        }
        let source = item.read();
        let (mut converted, mut entries) = (Vec::new(), Vec::new());
        if let (true, Ok(source)) = (name.ends_with(".dff"), &source) {
            if targets.is_empty() {
                let into = archives.iter().find(|a| a.name == item.origin).map_or("gta3.img", |a| a.name);
                converted.push((convert::Target::Mobile, convert_model(&item.name, source, convert::Target::Mobile, prepare, into != "player.img")));
            }
            for (k, i) in targets {
                let old = img::exact_bytes(&archives[k].data.entries[i]);
                let (same, target) = (same_bytes(source, &old), target_of(&old));
                entries.push((k, i, same, target));
                if !same {
                    converted.push((target, convert_model(&item.name, source, target, prepare, archives[k].name != "player.img")));
                }
            }
        }
        Some(Ready { source, entries, converted })
    };
    for batch in models.chunks(par::BATCH) {
      let archives = &plan.archives;
      let prepared = par::map(batch, |item| ready(archives, item));
      let mut replaced: BTreeSet<(usize, usize)> = BTreeSet::new();
      for (&item, ready) in batch.iter().zip(prepared) {
        let name = lower(&item.name);
        let is_ipl = name.ends_with(".ipl");
        if is_ipl && !with_ipl {
            plan.note("ipl", &item.origin, &item.name, "not imported (the game keeps its own map)");
            continue;
        }
        if !is_ipl && ![".dff", ".col", ".ifp", ".dat"].iter().any(|e| name.ends_with(e)) {
            plan.note("ignored", &item.origin, &item.name, "type not imported");
            continue;
        }
        let targets = targets_of(&plan.archives, item);
        let mut ready = ready.unwrap_or_else(|| Ready { source: if targets.is_empty() { Ok(Vec::new()) } else { item.read() }, entries: Vec::new(), converted: Vec::new() });
        let source = std::mem::replace(&mut ready.source, Ok(Vec::new()));
        if targets.is_empty() {
            // add_new: a mod that brings models of its own (game build new-map, DECISIONS 109); its loose files too.
            if map.is_some() && !item.origin.is_empty() || add_new && !is_ipl {
                // An entry the game lacks: into the game archive of the same name, else gta3.img.
                let Some(k) = plan.archives.iter().position(|a| a.name == item.origin).or_else(|| plan.archives.iter().position(|a| a.name == "gta3.img"))
                else {
                    plan.note("new file", &item.origin, &item.name, "no archive to add it to");
                    continue;
                };
                let at = plan.archives[k].name;
                let source = source?;
                let data = if let (true, Some(m)) = (is_ipl, &map) {
                    match crate::import::ipl::remap(&source, &m.from, &m.ids) {
                        Some(r) => {
                            if r.dropped > 0 {
                                plan.note("ipl dropped", at, &item.name, format!("{} placement(s) of models the game lacks", r.dropped));
                            }
                            r.data
                        }
                        None => source,
                    }
                } else if name.ends_with(".dff") {
                    let Converted { model: c, textures, .. } = ready.take(&item.name, &source, convert::Target::Mobile, prepare, at != "player.img");
                    if !c.ok {
                        plan.note("failed", at, &item.name, c.error);
                        continue;
                    }
                    if at != "player.img" {
                        let database = IMAGES.iter().find(|(n, _)| *n == at).map_or("gta3", |i| i.1);
                        if let Some(Ok(names)) = textures {
                            for t in names.iter().filter(|t| !t.is_empty()) {
                                needed.entry((lower(t), database)).or_insert((item.name.clone(), t.to_string()));
                                spellings.entry(lower(t)).or_default().insert(t.to_string());
                                uses.insert((lower(item.name.trim_end_matches(|c| c != '.').trim_end_matches('.')), lower(t), database));
                            }
                        }
                    }
                    c.data
                } else {
                    source
                };
                plan.archives[k].data.add(&item.name, data)?;
                let last = plan.archives[k].data.entries.len() - 1;
                plan.archives[k].names.entry(name).or_insert(last);
                plan.archives[k].changed += 1;
                plan.note("added entry", at, &item.name, "");
                continue;
            }
            plan.note("new file", &item.origin, &item.name, "");
            continue;
        }
        let source = source?;
        for (k, index) in targets {
            let at = plan.archives[k].name;
            let ahead = ready.entries.iter().find(|e| (e.0, e.1) == (k, index) && !replaced.contains(&(k, index))).map(|e| (e.2, e.3));
            // The bytes of the entry without its padding; `same_bytes` does not look at padding.
            let old = if ahead.is_some() { Vec::new() } else { img::exact_bytes(&plan.archives[k].data.entries[index]) };
            if ahead.map_or_else(|| same_bytes(&source, &old), |a| a.0) {
                plan.note("identical", at, &item.name, "");
                continue;
            }
            let mut checked = None;
            let data = if is_ipl {
                // The ids are another game's: translate them by model name with the IDE files of both games.
                if let Some(m) = &map {
                    match crate::import::ipl::remap(&source, &m.from, &m.ids) {
                        Some(r) => {
                            if r.dropped > 0 {
                                plan.note("ipl dropped", at, &item.name, format!("{} placement(s) of models the game lacks", r.dropped));
                            }
                            r.data
                        }
                        None => {
                            plan.note("ipl", at, &item.name, "not a plain binary IPL, kept");
                            continue;
                        }
                    }
                } else {
                let Some((from, _)) = ide_of(&mut source_ides, &item.file) else {
                    plan.note("ipl", at, &item.name, "no DATA folder with IDE files next to the source, kept");
                    continue;
                };
                let to = target_ide.get_or_insert_with(|| crate::import::ipl::read_ide(&usrdir.join("data")));
                if to.1.is_empty() {
                    plan.note("ipl", at, &item.name, "the game has no IDE files in data, kept");
                    continue;
                }
                match crate::import::ipl::remap(&source, &from, &to.1) {
                    Some(r) => {
                        if r.dropped > 0 {
                            plan.note("ipl dropped", at, &item.name, format!("{} placement(s) of models the game lacks", r.dropped));
                        }
                        r.data
                    }
                    None => {
                        plan.note("ipl", at, &item.name, "not a plain binary IPL, kept");
                        continue;
                    }
                }
                }
            } else if name.ends_with(".dff") {
                // The model keeps its own texture names: in a bulk import the textures follow it into the database
                // (renaming by position, as a single replace does, can hand a part another part's texture).
                let target = ahead.map_or_else(|| target_of(&old), |a| a.1);
                let Converted { model: c, problems, textures } = ready.take(&item.name, &source, target, prepare, at != "player.img");
                checked = Some(problems);
                if !c.ok {
                    plan.note("failed", at, &item.name, c.error);
                    continue;
                }
                if at != "player.img" {
                    let database = IMAGES.iter().find(|(n, _)| *n == at).map_or("gta3", |i| i.1);
                    match textures.unwrap_or_else(|| Ok(Vec::new())) {
                        Ok(names) => {
                            for t in names.iter().filter(|t| !t.is_empty()) {
                                needed.entry((lower(t), database)).or_insert((item.name.clone(), t.to_string()));
                                spellings.entry(lower(t)).or_default().insert(t.to_string());
                                uses.insert((lower(item.name.trim_end_matches(|c| c != '.').trim_end_matches('.')), lower(t), database));
                            }
                        }
                        Err(e) => plan.note("unchecked", at, &item.name, format!("textures not checked: {e}")),
                    }
                }
                c.data
            } else {
                let a = adapt::adapt_for_entry(&item.name, &source, &old);
                if !a.problems.is_empty() {
                    plan.note("failed", at, &item.name, a.problems.join("; "));
                    continue;
                }
                a.data
            };
            if same_bytes(&data, &plan.archives[k].data.entries[index].data) {
                plan.note("identical", at, &item.name, "after adapting");
                continue;
            }
            let problems = checked.unwrap_or_else(|| ops::check_for_archive(&item.name, &data, true, &plan.archives[k].data, Some(index)));
            if !problems.is_empty() {
                plan.note("failed", at, &item.name, problems.join("; "));
                continue;
            }
            plan.archives[k].data.replace(index, data)?;
            replaced.insert((k, index));
            plan.archives[k].changed += 1;
            plan.note("replaced", at, &item.name, "");
        }
      }
    }
    // A model reads the database of its archive only: the same name in another one does not help it (DECISIONS 130).
    needed.retain(|(name, database), _| !plan.databases.iter().any(|d| d.name == *database && d.rows.contains_key(name)));

    // (database, row holding the picture) -> every source picture that ends there: (TXD name, image, whether a PS2
    // TXD gave it, the row the TXD matched: the picture row itself or an affiliate pointing to it).
    let mut rows: BTreeMap<(usize, usize), Vec<(String, Picture, bool, usize)>> = BTreeMap::new();
    let mut new_txd: Vec<(usize, usize, String, Picture)> = Vec::new();
    // name -> (TXD, picture) of every source that has it
    let mut missing: BTreeMap<(String, &'static str), Vec<(String, Picture)>> = BTreeMap::new();
    let mut to_mark: Vec<(usize, usize)> = Vec::new();
    let txds = txd_names(usrdir, &plan.files);
    // A TXD's own textures, and the pictures of the TXDs others borrow from.
    let mut holds: BTreeSet<(String, String)> = BTreeSet::new();
    let mut lent: BTreeMap<(String, String), (Picture, bool)> = BTreeMap::new();
    let lenders: BTreeSet<&String> = if whole_map { txds.parent.values().collect() } else { BTreeSet::new() };
    let dictionaries: Vec<&Item> = all.iter().filter(|i| lower(&i.name).ends_with(".txd")).collect();
    let read = |item: &&Item| item.read().and_then(|b| Ok((crate::identify::file_origin(&item.name, &b) == Some("PS2"), txd::pictures(&b)?)));
    for (&item, found) in dictionaries.chunks(par::BATCH).flat_map(|batch| batch.iter().zip(par::map(batch, read))) {
        let stem = item.name[..item.name.len() - 4].to_string();
        // The TXD's name as the game writes it into NAME_<txd> (DECISIONS 130).
        let txd = txds.spelled.get(&lower(&stem)).cloned().unwrap_or_else(|| lower(&stem));
        let (is_ps2, dict) = match found {
            Ok(found) => found,
            Err(e) => {
                plan.note("failed", &item.origin, &item.name, e);
                continue;
            }
        };
        for (called, t) in dict {
            let (short, long) = (lower(&called), lower(&format!("{stem}_{}", called)));
            if whole_map {
                holds.insert((lower(&stem), short.clone()));
                if lenders.contains(&lower(&stem)) {
                    lent.insert((lower(&stem), short.clone()), (t.clone(), is_ps2));
                }
            }
            let own = IMAGES.iter().find(|(n, _)| *n == item.origin);
            let mut found = false;
            for database in IMAGES.iter().map(|i| i.1).filter(|d| own.is_none_or(|o| o.1 == *d)) {
                if needed.contains_key(&(short.clone(), database)) {
                    missing.entry((short.clone(), database)).or_default().push((txd.clone(), t.clone()));
                    found = true;
                }
            }
            if found {
                continue;
            }
            let mut broken = Vec::new();
            for (k, d) in plan.databases.iter().enumerate() {
                // The player's rows are txd_texture; its plain names would be another model's texture. Textures from
                // an archive named like a game one stay in that archive's database.
                let player = d.name == "playerhi";
                if own.map_or(player && !d.rows.contains_key(&long), |(_, database)| *database != d.name) {
                    continue;
                }
                let read = rows_read(d, &short, Some(&long), &txd, whole_map);
                if read.is_empty() {
                    continue;
                }
                found = true;
                for (row, mark) in read {
                    to_mark.extend(mark.map(|base| (k, base)));
                    if add_new {
                        // A TXD the mod brings: the game's row stays for the game's TXDs (DECISIONS 109).
                        new_txd.push((k, row, txd.clone(), t.clone()));
                        continue;
                    }
                    // An affiliate has no picture of its own: its TXD's picture goes with the row it points to (DECISIONS 108).
                    let Some(root) = (if d.data.is_affiliate(row) { d.data.affiliate_root_of(row) } else { Some(row) }) else {
                        broken.push((d.name, called.clone()));
                        continue;
                    };
                    rows.entry((k, root)).or_default().push((txd.clone(), t.clone(), is_ps2, row));
                }
            }
            for (at, name) in broken.drain(..) {
                plan.note("failed", at, &name, "the game's row points to a missing row");
            }
            if !found {
                plan.note("unused texture", &item.name, &called, "not in the database and no imported model asks for it");
            }
        }
    }
    // A model whose TXD lacks a texture shows the one of the TXD's parent (txdp) on the PS2; the PS3 knows no parents
    // and reads NAME_<own TXD> or NAME like for its own (DECISIONS 130).
    for (model, name, database) in uses {
        let Some(txd) = txds.of_model.get(&model) else { continue };
        if holds.contains(&(txd.clone(), name.clone())) {
            continue;
        }
        let parents = std::iter::successors(txds.parent.get(txd), |p| txds.parent.get(*p)).take(8);
        let Some((image, is_ps2)) = parents.filter_map(|p| lent.get(&(p.clone(), name.clone()))).next() else { continue };
        let Some(k) = plan.databases.iter().position(|d| d.name == database) else { continue };
        let d = &plan.databases[k];
        let txd = txds.spelled.get(txd).unwrap_or(txd);
        for (row, mark) in rows_read(d, &name, None, txd, whole_map) {
            to_mark.extend(mark.map(|base| (k, base)));
            if let Some(root) = if d.data.is_affiliate(row) { d.data.affiliate_root_of(row) } else { Some(row) } {
                let at = rows.entry((k, root)).or_default();
                if !at.iter().any(|(stem, _, _, own)| stem == txd && *own == row) {
                    at.push((txd.clone(), image.clone(), *is_ps2, row));
                }
            }
        }
    }
    for (k, row) in to_mark {
        plan.databases[k].data.set_property_of(row, "hassibling", "1");
        plan.databases[k].changed += 1;
    }
    for (k, row, stem, image) in new_txd {
        let d = &plan.databases[k];
        let root = if d.data.is_affiliate(row) { d.data.affiliate_root_of(row) } else { Some(row) };
        let same = root.is_some_and(|r| d.data.entries[r].line.contains(&format!("img={:08x}", image_hash(&image.image))));
        let (at, name) = (d.name, d.data.entries[row].name.clone());
        if same {
            plan.note("identical", at, &name, format!("{stem}.txd"));
        } else {
            add_child(&mut plan, k, row, &name, &stem, &image)?;
        }
    }
    let mut made_from_these: Vec<(usize, usize, Picture)> = Vec::new();
    for ((k, row), sources) in rows {
        let (at, name) = (plan.databases[k].name, plan.databases[k].data.entries[row].name.clone());
        // Distinct pictures, the one most TXDs give first (ties: the first read).
        let mut pictures: Vec<(Picture, Vec<(String, usize)>, bool)> = Vec::new();
        for (stem, image, ps2, own) in sources {
            match pictures.iter_mut().find(|p| p.0 == image) {
                Some(p) => {
                    p.1.push((stem, own));
                    p.2 |= ps2;
                }
                None => pictures.push((image, vec![(stem, own)], ps2)),
            }
        }
        // A row NAME_<txd> is first of all that TXD's own: the others that point to it can get rows, it cannot (DECISIONS 130).
        let owns = |p: &(Picture, Vec<(String, usize)>, bool)| p.1.iter().any(|(stem, own)| *own == row && name.ends_with(&format!("_{stem}")));
        pictures.sort_by_key(|p| std::cmp::Reverse((owns(p), p.1.len())));
        // A row already named NAME_<txd> (matched first, above) with no affiliates has nobody to split with.
        let is_child = pictures.iter().all(|p| p.1.iter().all(|(stem, own)| *own == row && lower(&name).ends_with(&format!("_{}", lower(stem)))));
        if pictures.len() > 1 && is_child {
            plan.note("conflict", at, &name, "");
            continue;
        }
        let mut pictures = pictures.into_iter();
        let (image, first_stems, from_ps2) = pictures.next().expect("a row has a source");
        // The rest go to rows of their TXDs (DECISIONS 105): the game asks for NAME_<txd> first when NAME has
        // hassibling=1.
        let mut children: Vec<(Picture, Vec<(String, usize)>)> = pictures.map(|p| (p.0, p.1)).collect();
        let d = &mut plan.databases[k];
        if d.data.entries[row].line.contains(&format!("img={:08x}", image_hash(&image.image))) {
            made_from_these.push((k, row, image));
        } else if !allow_resize && (d.data.width_of(row), d.data.height_of(row)) != (image.image.width, image.image.height) {
            let detail = format!("database {}x{}, source {}x{}", d.data.width_of(row), d.data.height_of(row), image.image.width, image.image.height);
            plan.note("other size", at, &name, detail);
        } else if let Some(gap) =
            (from_ps2 && !whole_map).then(|| d.data.decode(row).ok()).flatten().map(|old| picture_gap(&old, &image.image)).filter(|&g| g > SAME_PICTURE)
        {
            // The PS2 has other pictures under names the PS3 uses for its own (a plain "yellow" against a helipad "H").
            // Only PS2 dictionaries are judged: a PC or edited TXD with another picture is a retexture. The game's
            // picture stays for everyone else; the PS2 TXDs get theirs as NAME_<txd>.
            plan.note("other picture", at, &name, format!("differs by {gap:.0} of 255 from the game's texture, kept for other TXDs"));
            children.insert(0, (image, first_stems));
        } else {
            d.data.replace_picture(row, image, None)?;
            d.changed += 1;
            plan.note("replaced", at, &name, "");
        }
        for (image, stems) in children {
            for (stem, own) in stems {
                // The TXD's own row NAME_<txd> as an affiliate becomes a picture row; a shared row (the base NAME,
                // affiliate or not) stays for the other TXDs and this one gets NAME_<txd> beside it.
                let own_name = plan.databases[k].data.entries[own].name.clone();
                if own != row && own_name.ends_with(&format!("_{stem}")) {
                    own_picture(&mut plan, k, own, &stem, &image)?;
                } else {
                    add_child(&mut plan, k, own, &own_name, &stem, &image)?;
                }
            }
        }
    }
    keep_or_store_again(&mut plan, made_from_these, exact)?;
    for (key, (model, name)) in needed {
        let database = key.1;
        if let Some(other) = spellings.get(&key.0).filter(|v| v.len() > 1) {
            let list = other.iter().cloned().collect::<Vec<_>>().join(", ");
            plan.note("case variants", database, &name, format!("models spell it {list}; the row gets {name}, the others find nothing"));
        }
        let target = plan.databases.iter().position(|d| d.name == database).or_else(|| plan.databases.iter().position(|d| d.name == "gta3"));
        match (missing.remove(&key).unwrap_or_default(), target) {
            (found, Some(k)) if !found.is_empty() => {
                // The picture most TXDs give takes NAME (ties: the first read); a TXD with another picture gets
                // NAME_<txd> (DECISIONS 105, 109).
                let mut pictures: Vec<(Picture, Vec<String>)> = Vec::new();
                for (stem, image) in found {
                    match pictures.iter_mut().find(|p| p.0 == image) {
                        Some(p) => p.1.push(stem),
                        None => pictures.push((image, vec![stem])),
                    }
                }
                pictures.sort_by_key(|p| std::cmp::Reverse(p.1.len()));
                let mut pictures = pictures.into_iter();
                let (image, _) = pictures.next().expect("not empty");
                let row = plan.databases[k].data.add_picture(&name, image, None)?;
                plan.databases[k].changed += 1;
                let at = plan.databases[k].name;
                plan.note("added texture", at, &name, format!("needed by {model}"));
                for (image, stems) in pictures {
                    for stem in stems {
                        add_child(&mut plan, k, row, &name, &stem, &image)?;
                    }
                }
            }
            (found, _) => {
                let why = if found.is_empty() { "not in the sources" } else { "no database to add it to" };
                plan.note("missing texture", database, &name, format!("needed by {model}; {why}"));
            }
        }
    }
    if let Some(limit) = exact {
        plan.keep_exact(limit);
    }
    Ok(plan)
}

/// Rows made from the very pictures of the source: one whose copy in the database is worse than a new one gets the picture again.
fn keep_or_store_again(plan: &mut Plan, rows: Vec<(usize, usize, Picture)>, exact: Option<f64>) -> Result<()> {
    for k in 0..plan.databases.len() {
        let of_this = || rows.iter().filter(|r| r.0 == k).map(|r| (r.1, &r.2));
        let d = &plan.databases[k];
        let worse = d.data.held_worse(&of_this().collect::<Vec<_>>());
        for ((row, picture), worse) in of_this().zip(worse) {
            let d = &mut plan.databases[k];
            let far = |limit| {
                let image = &picture.image;
                d.data.decode(row).is_ok_and(|held| same_size(&held, image) && difference(&image.pixels, &held.pixels, held.width as usize, false, limit) > limit)
            };
            let again = worse || exact.is_some_and(far);
            let (at, name) = (d.name, d.data.entries[row].name.clone());
            if again {
                d.data.replace_picture(row, picture.clone(), None)?;
                d.changed += 1;
            }
            plan.note(if again { "stored again" } else { "identical" }, at, &name, if again { "the game's copy of this picture was compressed worse" } else { "" });
        }
    }
    Ok(())
}

fn same_size(a: &ImageRGBA, b: &ImageRGBA) -> bool {
    (a.width, a.height) == (b.width, b.height)
}

/// The rows the game reads for the texture `short` of the TXD `txd`: NAME_<txd> when NAME, or a row it points to, has
/// hassibling=1 (GetTexture, DECISIONS 105), in the spelling the game asks for (DECISIONS 130); else NAME. A name held
/// in several spellings gives one row each. In a whole map every TXD is a source, so a NAME_<txd> without that mark on
/// NAME is used too; the second value is then the row that needs the mark. `long`: the player's txd_NAME rows.
fn rows_read(d: &Database, short: &str, long: Option<&str>, txd: &str, whole_map: bool) -> Vec<(usize, Option<usize>)> {
    if let Some(&row) = long.and_then(|l| d.rows.get(l)) {
        return vec![(row, None)];
    }
    let bases = d.spelled.get(short).cloned().or_else(|| d.rows.get(short).map(|&r| vec![r])).unwrap_or_default();
    let read = |base: usize| {
        let marked = has_sibling(&d.data, base);
        match d.data.find_by_name(&format!("{}_{txd}", d.data.entries[base].name)).filter(|_| marked || whole_map) {
            Some(own) => (own, (!marked).then_some(base)),
            None => (base, None),
        }
    };
    bases.into_iter().map(read).collect()
}

/// GetEntry (PS3 0x7ecc8) ORs hassibling of every row it passes on the way from NAME to the picture.
fn has_sibling(data: &TextureDatabase, row: usize) -> bool {
    let mut at = Some(row);
    for _ in 0..16 {
        let Some(row) = at else { return false };
        if data.property_of(row, "hassibling").is_some_and(|v| v != "0") {
            return true;
        }
        at = data.affiliate_target_of(row);
    }
    false
}

/// Gives the TXD `stem` its own picture of the texture `name` (row `row` of database `k`): a row NAME_<stem>, and
/// hassibling=1 on NAME, as the game's own databases do (DECISIONS 105). The game looks for NAME_<current TXD> when
/// any row named NAME has hassibling=1 (TextureDatabaseRuntime::GetTexture, PS3 0x81f84).
fn add_child(plan: &mut Plan, k: usize, row: usize, name: &str, stem: &str, image: &Picture) -> Result<()> {
    let child = format!("{name}_{stem}");
    let d = &mut plan.databases[k];
    let at = d.name;
    if !has_sibling(&d.data, row) {
        d.data.set_property_of(row, "hassibling", "1");
    }
    match d.data.find_by_name(&child) {
        Some(i) if d.data.is_affiliate(i) => return own_picture(plan, k, i, stem, image),
        Some(i) => d.data.replace_picture(i, image.clone(), None)?,
        None => {
            d.data.add_picture(&child, image.clone(), None)?;
        }
    }
    d.changed += 1;
    plan.note("txd texture", at, &child, format!("{stem}.txd has another picture of {name}"));
    Ok(())
}

/// The affiliate row `own` (NAME_<stem> pointing to another row) becomes a row with its own picture, same name and
/// flags: the game crashes when an affiliate row also carries a picture, so the row is replaced (DECISIONS 108).
fn own_picture(plan: &mut Plan, k: usize, own: usize, stem: &str, image: &Picture) -> Result<()> {
    let d = &mut plan.databases[k];
    let at = d.name;
    let name = d.data.entries[own].name.clone();
    // Two TXDs of one name (in different archives) reach the same row: the second finds it already turned.
    let Some(own) = d.data.find_by_name(&name).filter(|&i| d.data.is_affiliate(i)) else {
        let i = d.data.find_by_name(&name).ok_or_else(|| format!("{name}: row lost"))?;
        d.data.replace_picture(i, image.clone(), None)?;
        plan.note("txd texture", at, &name, format!("{stem}.txd again: the last one read is kept"));
        return Ok(());
    };
    let sibling = d.data.property_of(own, "hassibling");
    d.data.erase(own);
    let new = d.data.add_picture(&name, image.clone(), None)?;
    if let Some(v) = sibling {
        d.data.set_property_of(new, "hassibling", &v);
    }
    d.changed += 1;
    plan.note("txd texture", at, &name, format!("{stem}.txd has its own picture; the game's row pointed to another"));
    Ok(())
}

/// Writes what the plan holds. The first original of every changed file stays as .bak.
pub fn apply(plan: &Plan) -> Result<()> {
    apply_with(plan, true)
}

/// `keep_backup` false: no .bak copies, for files that are copies themselves (the work folder of `game build`).
pub fn apply_with(plan: &Plan, keep_backup: bool) -> Result<()> {
    for (path, data) in &plan.files {
        let fail = |e: std::io::Error| format!("{}: {e}", path.display());
        if path.is_file() {
            let mut backup = path.clone().into_os_string();
            backup.push(".bak");
            if keep_backup && !Path::new(&backup).exists() {
                std::fs::copy(path, &backup).map_err(fail)?;
            }
        } else if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(fail)?;
        }
        std::fs::write(path, data).map_err(fail)?;
    }
    // The archives are written while the databases encode their pictures.
    let archives = &plan.archives;
    std::thread::scope(|s| {
        let archives = s.spawn(move || apply_archives(archives, keep_backup));
        let databases = plan.databases.iter().filter(|d| d.changed > 0).try_for_each(|d| d.data.save_in_place(keep_backup));
        let archives = archives.join().unwrap_or_else(|e| std::panic::resume_unwind(e));
        databases.and(archives)
    })
}

fn apply_archives(archives: &[Archive], keep_backup: bool) -> Result<()> {
    for a in archives.iter().filter(|a| a.changed > 0) {
        let blob = a.data.build()?;
        let mut backup = a.path.clone().into_os_string();
        backup.push(".bak");
        let fail = |e: std::io::Error| format!("{}: {e}", a.path.display());
        if keep_backup && !Path::new(&backup).exists() {
            std::fs::copy(&a.path, &backup).map_err(fail)?;
        }
        std::fs::write(&a.path, blob).map_err(fail)?;
    }
    Ok(())
}

#[cfg(test)]
mod picture_tests {
    use super::*;

    fn flat(v: u8) -> ImageRGBA {
        ImageRGBA { width: 16, height: 16, pixels: [v, v, v, 255].repeat(256) }
    }

    #[test]
    fn tells_other_pictures_from_the_same_one() {
        assert_eq!(picture_gap(&flat(100), &flat(100)), 0.0);
        assert!(picture_gap(&flat(100), &flat(104)) < SAME_PICTURE);
        assert!(picture_gap(&flat(0), &flat(255)) > SAME_PICTURE);
    }
}
