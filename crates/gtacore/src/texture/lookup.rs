//! Which texture dictionary (TXD) a model uses, and where that TXD is. GTA SA does not name a model's TXD after the
//! model: the IDE files give it. Also the mobile / PS3 texture databases that hold a model's textures.
use super::db::TextureDatabase;
use super::{txd, ImageRGBA};
use crate::archive::img;
use crate::model::mesh;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

fn lower(s: &str) -> String {
    s.to_ascii_lowercase()
}

fn name_of(p: &Path) -> String {
    p.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

fn stem_of(p: &Path) -> String {
    p.file_stem().unwrap_or_default().to_string_lossy().into_owned()
}

fn absolute(p: &Path) -> PathBuf {
    std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf())
}

/// model name -> TXD name, both lower case without extension, from the IDE files that were added.
#[derive(Default, Debug)]
pub struct IdeMap {
    txd: BTreeMap<String, String>,
    /// TXD -> the models whose TXD it is (the reverse of `txd`), in IDE order.
    users: BTreeMap<String, Vec<String>>,
    /// Every line that lists a model: (IDE file, TXD), in the order added.
    listed: BTreeMap<String, Vec<(String, String)>>,
    /// TXD -> parent TXD, from the txdp sections.
    parents: BTreeMap<String, String>,
    /// Models listed in a cars section.
    cars: BTreeSet<String>,
    conflicts: usize,
    warnings: Vec<String>,
}

impl IdeMap {
    /// One IDE file's text. Only the object-like sections are read; each line there is "id, model, txd, ...". The first
    /// entry for a model wins; a later different TXD is counted as a conflict.
    pub fn add_text(&mut self, text: &str, source: &str) {
        // The keyword of the section being read: an object section or txdp.
        let mut section: Option<String> = None;
        let mut malformed = 0usize;
        for raw in text.split('\n') {
            let line = raw.split('#').next().unwrap_or("").trim_matches([' ', '\t', '\r', '\n']);
            if line.is_empty() {
                continue;
            }
            let keyword = lower(line);
            let Some(current) = section.as_deref() else {
                if matches!(keyword.as_str(), "objs" | "tobj" | "weap" | "cars" | "peds" | "anim" | "txdp") {
                    section = Some(keyword);
                }
                continue;
            };
            if keyword == "end" {
                section = None;
                continue;
            }
            if current == "txdp" {
                let mut names = keyword.split(',').map(str::trim);
                if let (Some(child), Some(parent)) = (names.next(), names.next()) {
                    self.parents.entry(child.to_string()).or_insert_with(|| parent.to_string());
                }
                continue;
            }
            let f: Vec<&str> = line.split(',').map(|s| s.trim_matches([' ', '\t', '\r', '\n'])).collect();
            if f.len() < 3 || f[1].is_empty() || f[2].is_empty() {
                malformed += 1;
                continue;
            }
            let value = lower(f[2]);
            if current == "cars" {
                self.cars.insert(lower(f[1]));
            }
            self.listed.entry(lower(f[1])).or_default().push((source.to_string(), value.clone()));
            match self.txd.get(&lower(f[1])) {
                Some(stored) => {
                    if *stored != value {
                        self.conflicts += 1;
                    }
                }
                None => {
                    self.txd.insert(lower(f[1]), value.clone());
                    self.users.entry(value).or_default().push(lower(f[1]));
                }
            }
        }
        if malformed > 0 {
            self.warnings.push(format!("{source}: {malformed} object line(s) without id, model and txd were skipped"));
        }
    }

    /// Lower-case TXD name for a model (without extension, any case). Empty if no IDE lists the model.
    pub fn txd_for(&self, model: &str) -> String {
        self.txd.get(&lower(model)).cloned().unwrap_or_default()
    }
    /// Every (IDE file, TXD) that lists a model, the one txd_for uses first. Empty if none does.
    pub fn listings(&self, model: &str) -> &[(String, String)] {
        self.listed.get(&lower(model)).map_or(&[], Vec::as_slice)
    }
    /// The other dictionaries a model's textures may come from, in the order to search: the parents of its TXD, then
    /// vehicle.txd for a car (DECISIONS 52).
    pub fn fallbacks(&self, model: &str, txd: &str) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        let mut at = lower(txd);
        while let Some(parent) = self.parents.get(&at) {
            if out.contains(parent) || out.len() >= 8 {
                break;
            }
            out.push(parent.clone());
            at = parent.clone();
        }
        if self.cars.contains(&lower(model)) {
            out.push("vehicle".into());
        }
        out
    }
    /// The models (lower case, no extension) whose TXD is `txd` (any case, with or without .txd), in IDE order.
    pub fn models_using(&self, txd: &str) -> &[String] {
        self.users.get(&model_key(txd)).map_or(&[], Vec::as_slice)
    }
    /// The dictionaries whose txdp parent is `txd`: their models also take textures from it.
    pub fn children_of(&self, txd: &str) -> Vec<String> {
        let key = model_key(txd);
        self.parents.iter().filter(|(_, p)| **p == key).map(|(c, _)| c.clone()).collect()
    }
    /// The txdp parent of `txd`, empty when it has none.
    pub fn parent_of(&self, txd: &str) -> String {
        self.parents.get(&model_key(txd)).cloned().unwrap_or_default()
    }
    pub fn models(&self) -> usize {
        self.txd.len()
    }
    pub fn conflicts(&self) -> usize {
        self.conflicts
    }
    pub fn warnings(&self) -> &[String] {
        &self.warnings
    }
}

/// <game>/models for a file under it (any depth).
pub fn game_models_folder_for(file: &Path) -> Option<PathBuf> {
    absolute(file).ancestors().skip(1).find(|p| lower(&name_of(p)) == "models").map(Path::to_path_buf)
}

/// <game>/data for a file under <game>/models/ (PC, PS2) or <game>/texdb/ (Android, PS3), at any depth.
pub fn game_data_folder_for(file: &Path) -> Option<PathBuf> {
    let holder = game_models_folder_for(file).or_else(|| {
        absolute(file).ancestors().skip(1).find(|p| lower(&name_of(p)) == "texdb").map(Path::to_path_buf)
    })?;
    Some(holder.parent()?.join("data"))
}

fn entries(folder: &Path) -> Vec<PathBuf> {
    fs::read_dir(folder).map_or_else(|_| Vec::new(), |d| d.filter_map(|e| e.ok()).map(|e| e.path()).collect())
}

fn has_extension(p: &Path, ext: &str) -> bool {
    p.extension().is_some_and(|e| e.eq_ignore_ascii_case(ext))
}

/// The .img archives directly in a models folder, sorted.
pub fn game_imgs_in(models: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = entries(models).into_iter().filter(|p| p.is_file() && has_extension(p, "img")).collect();
    out.sort();
    out
}

/// Every .ide file under a data folder, recursively, sorted.
pub fn ide_files_in(data: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut folders = vec![(data.to_path_buf(), 0)];
    while let Some((folder, depth)) = folders.pop() {
        for p in entries(&folder) {
            if p.is_dir() && depth < 16 {
                folders.push((p, depth + 1));
            } else if p.is_file() && has_extension(&p, "ide") {
                out.push(p);
            }
        }
    }
    out.sort();
    out
}

/// Lower-case model key of a file name: "CuntyBitX.DFF" -> "cuntybitx".
pub fn model_key(file_name: &str) -> String {
    lower(file_name.rfind('.').map_or(file_name, |dot| &file_name[..dot]))
}

#[derive(Clone, Debug)]
pub struct FoundTxd {
    /// The IMG's file name, or the loose file's name.
    pub source: String,
    /// The dictionary, exactly as stored.
    pub bytes: Vec<u8>,
}

fn loose(folder: &Path, txd: &str) -> Option<FoundTxd> {
    let path = folder.join(format!("{txd}.txd"));
    if !path.is_file() {
        return None;
    }
    Some(FoundTxd { source: name_of(&path), bytes: fs::read(&path).ok()? })
}

/// Looks for <txd>.txd, case-insensitive: in each IMG in turn (only its directory is read, then the one entry), then
/// as a loose file in `folder`. Archives that cannot be read are skipped.
pub fn find_txd(txd: &str, imgs: &[PathBuf], folder: Option<&Path>) -> Option<FoundTxd> {
    let want = format!("{}.txd", lower(txd));
    for path in imgs {
        let Ok(directory) = img::read_directory(path) else { continue };
        if let Some(e) = directory.iter().find(|e| lower(&e.name) == want) {
            if let Ok(bytes) = img::read_entry(path, e) {
                return Some(FoundTxd { source: name_of(path), bytes });
            }
        }
    }
    loose(folder?, txd)
}

/// Where a model's TXD is: the archives the user gave, the game's models/*.img, then loose files in the model's own
/// folder, models/txd and models.
pub fn find_txd_for(txd: &str, model_path: &Path, user_imgs: &[PathBuf]) -> Option<FoundTxd> {
    let mut imgs = user_imgs.to_vec();
    let models = game_models_folder_for(model_path);
    if let Some(m) = &models {
        imgs.extend(game_imgs_in(m));
    }
    if let Some(found) = find_txd(txd, &imgs, None) {
        return Some(found);
    }
    let mut folders = Vec::new();
    if !model_path.as_os_str().is_empty() {
        if let Some(parent) = absolute(model_path).parent() {
            folders.push(parent.to_path_buf());
        }
    }
    if let Some(m) = models {
        folders.push(m.join("txd"));
        folders.push(m.join("generic"));
        folders.push(m);
    }
    // For a model opened outside the game: vehicle.txd is in generic/ beside the game's archives.
    folders.extend(user_imgs.iter().filter_map(|i| i.parent()).map(|p| p.join("generic")));
    folders.iter().find_map(|f| loose(f, txd))
}

/// A texture a model names, and whether the dictionary holds it (names compared case-insensitively).
#[derive(Clone, Debug, Default)]
pub struct TextureUse {
    pub name: String,
    pub found: bool,
    pub width: u32,
    pub height: u32,
    /// Where it came from when not the model's own TXD: a database file (mobile / PS3) or another dictionary.
    pub source: String,
}

pub fn used_textures(model: &mesh::Model, dict: &txd::Dictionary) -> Vec<TextureUse> {
    let mut have: BTreeMap<String, &txd::Texture> = BTreeMap::new();
    for t in &dict.textures {
        have.entry(lower(&t.name)).or_insert(t);
    }
    model
        .texture_names()
        .into_iter()
        .map(|name| {
            let found = have.get(&lower(&name));
            TextureUse {
                found: found.is_some(),
                width: found.map_or(0, |t| t.image.width),
                height: found.map_or(0, |t| t.image.height),
                name,
                source: String::new(),
            }
        })
        .collect()
}

/// Adds to the model's own dictionary the textures it lacks, from the fallback dictionaries. `find` gets a TXD name.
/// Returns, by lower-case texture name, the dictionary each added one came from, and a warning for each fallback that
/// could not be read.
pub fn add_fallback_textures(
    model: &mesh::Model,
    dict: &mut txd::Dictionary,
    fallbacks: &[String],
    mut find: impl FnMut(&str) -> Option<FoundTxd>,
) -> (BTreeMap<String, String>, Vec<String>) {
    let (mut from, mut warnings) = (BTreeMap::new(), Vec::new());
    let mut wanted: Vec<String> = model.texture_names().iter().map(|n| lower(n)).collect();
    wanted.retain(|n| !dict.textures.iter().any(|t| lower(&t.name) == *n));
    for name in fallbacks {
        if wanted.is_empty() {
            break;
        }
        let other = match find(name).map(|f| txd::read(&f.bytes)) {
            Some(Ok(d)) => d,
            Some(Err(e)) => {
                warnings.push(format!("{name}.txd: {e}"));
                continue;
            }
            None => {
                warnings.push(format!("{name}.txd: not found"));
                continue;
            }
        };
        for t in other.textures {
            let key = lower(&t.name);
            if let Some(i) = wanted.iter().position(|n| *n == key) {
                wanted.remove(i);
                from.insert(key, format!("{name}.txd"));
                dict.textures.push(t);
            }
        }
    }
    (from, warnings)
}

/// Database images are stored top row first, but the models' V coordinates count from the bottom (DECISIONS 40).
pub fn flip_rows_vertically(img: &mut ImageRGBA) {
    let row = img.width as usize * 4;
    let height = img.height as usize;
    for top in 0..height / 2 {
        let bottom = height - 1 - top;
        let (a, b) = img.pixels.split_at_mut(bottom * row);
        a[top * row..top * row + row].swap_with_slice(&mut b[..row]);
    }
}

/// Images by lower-case name, as the viewer takes them.
pub fn textures_of(dict: &txd::Dictionary) -> mesh::TextureSet {
    let mut out = mesh::TextureSet::new();
    for t in &dict.textures {
        out.entry(lower(&t.name)).or_insert_with(|| t.image.clone());
    }
    out
}

/// Mobile and PS3 keep textures in <game>/texdb/<name>/<name>.txt. Walks up from a model path to the texdb folder.
pub fn texdb_folder_for(model_path: &Path) -> Option<PathBuf> {
    if model_path.as_os_str().is_empty() {
        return None;
    }
    for p in absolute(model_path).ancestors().skip(1).take(8) {
        if lower(&name_of(p)) == "texdb" && p.is_dir() {
            return Some(p.to_path_buf());
        }
        let child = p.join("texdb");
        if child.is_dir() {
            return Some(child);
        }
    }
    None
}

/// Every database .txt under that texdb folder, in search order: the one named like the model's archive, then
/// txd (the shared dictionaries such as the vehicle textures), then the rest by name (DECISIONS 55).
pub fn texdb_files_for(model_path: &Path) -> Vec<PathBuf> {
    let Some(folder) = texdb_folder_for(model_path) else { return Vec::new() };
    let mut out: Vec<PathBuf> = entries(&folder)
        .into_iter()
        .filter(|p| p.is_dir())
        .map(|p| p.join(format!("{}.txt", name_of(&p))))
        .filter(|p| p.is_file())
        .collect();
    let own = lower(&stem_of(model_path));
    out.sort_by_key(|p| {
        let name = lower(&stem_of(p));
        (name != own, name != "txd", name)
    });
    out
}

#[derive(Default, Debug)]
pub struct DatabaseTextures {
    /// Decoded images, lower-case names.
    pub textures: mesh::TextureSet,
    /// One per texture the model names; `source` is the database that holds it.
    pub uses: Vec<TextureUse>,
    /// Databases that could not be read or textures that could not be decoded.
    pub warnings: Vec<String>,
}

/// Looks each texture the model names up in the databases, in the order given; the first one that holds it wins. The
/// PVR record of a texture is used when the database has one (DECISIONS 41).
pub fn textures_from_databases(model: &mesh::Model, txt_files: &[PathBuf]) -> DatabaseTextures {
    let mut out = DatabaseTextures::default();
    let mut dbs: Vec<(TextureDatabase, String, BTreeMap<String, usize>)> = Vec::new();
    for f in txt_files {
        match TextureDatabase::open(f) {
            Ok(db) => {
                let mut index = BTreeMap::new();
                for (i, e) in db.entries.iter().enumerate().filter(|(_, e)| !e.deleted) {
                    index.entry(lower(&e.name)).or_insert(i); // first non-deleted wins
                }
                dbs.push((db, name_of(f), index));
            }
            Err(e) => out.warnings.push(format!("{}: {e}", name_of(f))),
        }
    }
    for name in model.texture_names() {
        let key = lower(&name);
        let mut used = TextureUse { name: name.clone(), ..Default::default() };
        for (db, source, index) in &dbs {
            let Some(&i) = index.get(&key) else { continue };
            match db.decode_platform(i, "pvr").or_else(|_| db.decode(i)) {
                Ok(image) => {
                    used.width = image.width;
                    used.height = image.height;
                    used.found = true;
                    used.source = source.clone();
                    out.textures.entry(key.clone()).or_insert(image);
                    break;
                }
                Err(e) => out.warnings.push(format!("{name} in {source}: {e}")),
            }
        }
        out.uses.push(used);
    }
    out
}
