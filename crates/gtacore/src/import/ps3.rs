//! One import of PC or PS2 files into a PS3 game folder (USRDIR): DFF, COL, IFP and DAT into the IMG entries of the
//! same name, TXD textures into the texture databases. `plan` only reads; `apply` writes, keeping .bak copies.
use crate::archive::img;
use crate::model::{convert, mesh};
use crate::ops::{self, lower};
use crate::texture::db::{image_hash, TextureDatabase};
use crate::texture::{txd, ImageRGBA};
use crate::import::adapt;
use crate::Result;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

// (IMG, texture database its models use)
const IMAGES: [(&str, &str); 4] =
    [("gta3.img", "gta3"), ("gta_int.img", "gta_int"), ("cutscene.img", "cutscene"), ("player.img", "playerhi")];

struct Archive {
    name: &'static str,
    path: PathBuf,
    data: img::Archive,
    changed: usize,
}

struct Database {
    name: &'static str,
    data: TextureDatabase,
    rows: BTreeMap<String, usize>,
    changed: usize,
}

/// What an import would do. Nothing is written until `apply`.
pub struct Plan {
    archives: Vec<Archive>,
    databases: Vec<Database>,
    /// status,where,name,detail
    lines: Vec<[String; 4]>,
}

impl Plan {
    pub fn count(&self, status: &str) -> usize {
        self.lines.iter().filter(|l| l[0] == status).count()
    }

    pub fn changes(&self) -> usize {
        self.archives.iter().map(|a| a.changed).sum::<usize>() + self.databases.iter().map(|d| d.changed).sum::<usize>()
    }

    pub fn summary(&self) -> String {
        let mut s = String::new();
        for a in self.archives.iter().filter(|a| a.changed > 0) {
            s += &format!("{}: {} file(s) replaced\n", a.name, a.changed);
        }
        for d in self.databases.iter().filter(|d| d.changed > 0) {
            s += &format!("texdb {}: {} texture(s) replaced or added\n", d.name, d.changed);
        }
        for (status, text) in [
            ("added texture", "missing texture(s) added from the source"),
            ("missing texture", "texture(s) the models need and nobody has (see the report)"),
            ("identical", "already identical"),
            ("new file", "file(s) not in the game, skipped"),
            ("ipl dropped", "IPL file(s) lost placements of models the game lacks (see the report)"),
            ("ipl", "IPL file(s) not imported (the game keeps its own map; the CLI has --with-ipl)"),
            ("other size", "texture(s) skipped for a different size"),
            ("other picture", "texture(s) kept because the PS2 has another picture under that name (see the report)"),
            ("conflict", "texture(s) skipped because the sources differ"),
            ("failed", "failure(s)"),
        ] {
            let n = self.count(status);
            if n > 0 {
                s += &format!("{n} {text}\n");
            }
        }
        s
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

fn items(sources: &[PathBuf]) -> Result<Vec<Item>> {
    let mut files = Vec::new();
    for s in sources {
        if s.is_dir() {
            for e in std::fs::read_dir(s).map_err(|e| format!("{}: {e}", s.display()))?.flatten() {
                if e.path().is_file() {
                    files.push(e.path());
                }
            }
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

/// `plan` with conversion options (e.g. `uv2_in_weights`, DECISIONS 95).
pub fn plan_with(usrdir: &Path, sources: &[PathBuf], allow_resize: bool, with_ipl: bool, prepare: convert::PrepareOptions) -> Result<Plan> {
    let texdb = usrdir.join("texdb");
    let mut plan = Plan { archives: Vec::new(), databases: Vec::new(), lines: Vec::new() };
    for (name, database) in IMAGES {
        let path = texdb.join(name);
        if path.is_file() {
            plan.archives.push(Archive { name, data: img::Archive::load(&path)?, path, changed: 0 });
        }
        let txt = texdb.join(database).join(format!("{database}.txt"));
        if txt.is_file() {
            let data = TextureDatabase::open(&txt)?;
            let rows = data.entries.iter().enumerate().rev().filter(|(_, e)| !e.deleted).map(|(i, e)| (lower(&e.name), i)).collect();
            plan.databases.push(Database { name: database, data, rows, changed: 0 });
        }
    }
    if plan.archives.is_empty() || plan.databases.is_empty() {
        return Err(format!("{} is not a PS3 game folder (choose USRDIR, the one that holds texdb)", usrdir.display()));
    }

    let all = items(sources)?;
    let mut source_ides: BTreeMap<PathBuf, Option<IdeMaps>> = BTreeMap::new();
    let mut target_ide: Option<IdeMaps> = None;
    // Texture name -> database that should get it if the game has none: what the imported models ask for.
    let mut needed: BTreeMap<String, (String, &'static str)> = BTreeMap::new();
    for item in all.iter().filter(|i| !lower(&i.name).ends_with(".txd")) {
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
        // An archive named like one of the game's goes only into that one.
        let own = IMAGES.iter().any(|(n, _)| *n == item.origin);
        let targets: Vec<(usize, usize)> = plan
            .archives
            .iter()
            .enumerate()
            .filter(|(_, a)| !own || a.name == item.origin)
            .filter_map(|(k, a)| a.data.find(&item.name).map(|i| (k, i)))
            .collect();
        if targets.is_empty() {
            plan.note("new file", &item.origin, &item.name, "");
            continue;
        }
        let source = item.read()?;
        for (k, index) in targets {
            let at = plan.archives[k].name;
            let old = img::exact_bytes(&plan.archives[k].data.entries[index]);
            if same_bytes(&source, &old) {
                plan.note("identical", at, &item.name, "");
                continue;
            }
            let data = if is_ipl {
                // The ids are another game's: translate them by model name with the IDE files of both games.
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
            } else if name.ends_with(".dff") {
                let target = if convert::classify_dff(&old) == convert::DffKind::MobileNative {
                    convert::Target::Mobile
                } else {
                    convert::Target::Pc
                };
                // The model keeps its own texture names: in a bulk import the textures follow it into the database
                // (renaming by position, as a single replace does, can hand a part another part's texture).
                let c = convert::prepare_for_target(&item.name, &source, target, prepare);
                if !c.ok {
                    plan.note("failed", at, &item.name, c.error);
                    continue;
                }
                if at != "player.img" {
                    let database = IMAGES.iter().find(|(n, _)| *n == at).map_or("gta3", |i| i.1);
                    match mesh::load_dff(&c.data) {
                        Ok(m) => {
                            for t in m.texture_names().iter().filter(|t| !t.is_empty()) {
                                needed.entry(lower(t)).or_insert((item.name.clone(), database));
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
            if same_bytes(&data, &old) {
                plan.note("identical", at, &item.name, "after adapting");
                continue;
            }
            let problems = ops::check_for_archive(&item.name, &data, true, &plan.archives[k].data, Some(index));
            if !problems.is_empty() {
                plan.note("failed", at, &item.name, problems.join("; "));
                continue;
            }
            plan.archives[k].data.replace(index, data)?;
            plan.archives[k].changed += 1;
            plan.note("replaced", at, &item.name, "");
        }
    }
    needed.retain(|name, _| !plan.databases.iter().any(|d| d.rows.contains_key(name)));

    // (database, row) -> the image for it (None when two sources disagree) and whether a PS2 TXD gave it.
    let mut rows: BTreeMap<(usize, usize), (Option<ImageRGBA>, bool)> = BTreeMap::new();
    let mut missing: BTreeMap<String, Option<ImageRGBA>> = BTreeMap::new();
    for item in all.iter().filter(|i| lower(&i.name).ends_with(".txd")) {
        let stem = item.name[..item.name.len() - 4].to_string();
        let (is_ps2, dict) = match item.read().and_then(|b| Ok((crate::identify::file_origin(&item.name, &b) == Some("PS2"), txd::read(&b)?))) {
            Ok(found) => found,
            Err(e) => {
                plan.note("failed", &item.origin, &item.name, e);
                continue;
            }
        };
        for t in dict.textures {
            let (short, long) = (lower(&t.name), lower(&format!("{stem}_{}", t.name)));
            if needed.contains_key(&short) {
                let slot = missing.entry(short).or_insert_with(|| Some(t.image.clone()));
                if slot.as_ref().is_some_and(|i| *i != t.image) {
                    *slot = None;
                }
                continue;
            }
            let mut found = false;
            for (k, d) in plan.databases.iter().enumerate() {
                // The player's rows are txd_texture; its plain names would be another model's texture. Textures from
                // an archive named like a game one stay in that archive's database.
                let player = d.name == "playerhi";
                let own = IMAGES.iter().find(|(n, _)| *n == item.origin);
                if own.map_or(player && !d.rows.contains_key(&long), |(_, database)| *database != d.name) {
                    continue;
                }
                let Some(&row) = d.rows.get(&long).or_else(|| d.rows.get(&short)) else { continue };
                found = true;
                if d.data.is_affiliate(row) {
                    continue;
                }
                match rows.get_mut(&(k, row)) {
                    Some((slot, ps2)) => {
                        if slot.as_ref().is_some_and(|i| *i != t.image) {
                            *slot = None;
                        }
                        *ps2 |= is_ps2;
                    }
                    None => {
                        rows.insert((k, row), (Some(t.image.clone()), is_ps2));
                    }
                }
            }
            if !found {
                plan.note("unused texture", &item.name, &t.name, "not in the database and no imported model asks for it");
            }
        }
    }
    for ((k, row), (image, from_ps2)) in rows {
        let (at, name) = (plan.databases[k].name, plan.databases[k].data.entries[row].name.clone());
        let Some(image) = image else {
            plan.note("conflict", at, &name, "");
            continue;
        };
        let d = &mut plan.databases[k];
        if d.data.entries[row].line.contains(&format!("img={:08x}", image_hash(&image))) {
            plan.note("identical", at, &name, "");
        } else if !allow_resize && (d.data.width_of(row), d.data.height_of(row)) != (image.width, image.height) {
            let detail = format!("database {}x{}, source {}x{}", d.data.width_of(row), d.data.height_of(row), image.width, image.height);
            plan.note("other size", at, &name, detail);
        } else if let Some(gap) =
            d.data.decode(row).ok().filter(|_| from_ps2).map(|old| picture_gap(&old, &image)).filter(|&g| g > SAME_PICTURE)
        {
            // The PS2 has other pictures under names the PS3 uses for its own (a plain "yellow" against a helipad "H").
            // Only PS2 dictionaries are judged: a PC or edited TXD with another picture is a retexture and goes in.
            plan.note("other picture", at, &name, format!("differs by {gap:.0} of 255 from the game's texture, kept"));
        } else {
            d.data.replace(row, image, None)?;
            d.changed += 1;
            plan.note("replaced", at, &name, "");
        }
    }
    for (name, (model, database)) in needed {
        let target = plan.databases.iter().position(|d| d.name == database).or_else(|| plan.databases.iter().position(|d| d.name == "gta3"));
        match (missing.remove(&name), target) {
            (Some(Some(image)), Some(k)) => {
                plan.databases[k].data.add(&name, image, None)?;
                plan.databases[k].changed += 1;
                let at = plan.databases[k].name;
                plan.note("added texture", at, &name, format!("needed by {model}"));
            }
            (found, _) => {
                let why = if found.is_some() { "the sources hold different images of it" } else { "not in the sources" };
                plan.note("missing texture", database, &name, format!("needed by {model}; {why}"));
            }
        }
    }
    Ok(plan)
}

/// Writes what the plan holds. The first original of every changed file stays as .bak.
pub fn apply(plan: &Plan) -> Result<()> {
    for d in plan.databases.iter().filter(|d| d.changed > 0) {
        d.data.save_in_place(true)?;
    }
    for a in plan.archives.iter().filter(|a| a.changed > 0) {
        let blob = a.data.build()?;
        let mut backup = a.path.clone().into_os_string();
        backup.push(".bak");
        let fail = |e: std::io::Error| format!("{}: {e}", a.path.display());
        if !Path::new(&backup).exists() {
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
