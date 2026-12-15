//! 3D view data: models, their textures and collision, the preview image.
use super::*;
use gtacore::data::carcols;
use gtacore::ops::lower;

/// The camera the viewer starts with and "Reset view" returns to.
pub fn start_camera() -> mesh::Camera {
    mesh::Camera { distance: 2.4, ..mesh::Camera::default() }
}

impl App {
    pub fn load_model(&mut self, dff: &[u8]) {
        match mesh::load_dff(dff) {
            Ok(model) => {
                self.part_shown = mesh::default_visible_parts(&model);
                self.unpainted = model.parts.iter().map(|p| p.materials.iter().map(|m| m.colour).collect()).collect();
                self.paints.clear();
                self.paint = None;
                self.model = model;
                self.have_model = true;
                self.model_counter += 1;
                self.model_id = self.model_counter;
                self.camera = start_camera();
            }
            Err(e) => self.model_error = e,
        }
    }

    /// Which TXD the model uses (the IDE files), where that TXD is (the open archive, the TXD archives the user added,
    /// the folder of a loose model) and its textures for the viewer. Shown in the properties panel.
    pub fn resolve_model_textures(&mut self, model_name: &str, model_path: &Path) {
        self.model_textures.clear();
        self.textures_off.clear();
        self.model_uses.clear();
        self.txd_status.clear();
        self.model_doc_name = model_name.to_string();
        self.model_lookup_path = model_path.to_path_buf();
        if let Err(e) = self.try_resolve(model_name, model_path) {
            self.txd_status = format!("WARNING: {e}");
        }
        self.load_paints(model_name, model_path);
        self.model_counter += 1; // the viewer redraws the model with the textures
        self.model_id = self.model_counter;
    }

    /// Reads the IDE files of the game `path` belongs to (plus the ones the user added) once; later calls for the same
    /// game reuse them.
    fn ensure_ide_map(&mut self, path: &Path) -> Result<(), String> {
        let data_folder = lookup::game_data_folder_for(path).unwrap_or_default();
        if self.ide_cache.as_ref().is_none_or(|(folder, _)| *folder != data_folder) {
            let mut map = lookup::IdeMap::default();
            let from_game = if data_folder.as_os_str().is_empty() { Vec::new() } else { lookup::ide_files_in(&data_folder) };
            for f in from_game.iter().chain(&self.ide_files) {
                map.add_text(&String::from_utf8_lossy(&read_file(f)?), &display_name(f));
            }
            self.ide_cache = Some((data_folder, map));
        }
        Ok(())
    }

    /// The selected TXD entry of an IMG: the models the IDE files give it, its child and parent dictionaries, each with
    /// its index in the open archive when it is there. Without IDE files the model of the same name is offered.
    pub(crate) fn find_txd_users(&mut self, txd_name: &str) {
        self.txd_users = TxdUsers::default();
        let path = self.path.clone();
        if let Err(e) = self.ensure_ide_map(&path) {
            self.txd_users.note = format!("WARNING: {e}");
        }
        let Some((_, map)) = &self.ide_cache else { return };
        let in_archive = |name: &str| self.archive.as_ref().and_then(|a| a.find(name));
        let key = lookup::model_key(txd_name);
        let mut users: Vec<String> = map.models_using(&key).to_vec();
        self.txd_users.from_ide = map.models() > 0;
        if !self.txd_users.from_ide {
            users = vec![key.clone()];
        }
        self.txd_users.models = users
            .into_iter()
            .map(|m| format!("{m}.dff"))
            .map(|m| {
                let at = in_archive(&m);
                (m, at)
            })
            .filter(|(_, at)| self.txd_users.from_ide || at.is_some())
            .collect();
        self.txd_users.children = map.children_of(&key).into_iter().map(|c| format!("{c}.txd")).map(|c| {
            let at = in_archive(&c);
            (c, at)
        }).collect();
        let parent = map.parent_of(&key);
        if !parent.is_empty() {
            let name = format!("{parent}.txd");
            let at = in_archive(&name);
            self.txd_users.parent = Some((name, at));
        }
    }

    fn try_resolve(&mut self, model_name: &str, model_path: &Path) -> Result<(), String> {
        self.ensure_ide_map(model_path)?;
        let key = lookup::model_key(model_name);
        let mut txd_name = self.ide_cache.as_ref().map(|(_, m)| m.txd_for(&key)).unwrap_or_default();
        let from_ide = !txd_name.is_empty();
        if !from_ide {
            txd_name = key;
        }

        // Every IDE that lists the model; the first one is the one in use.
        let listings = self.ide_cache.as_ref().map_or_else(Vec::new, |(_, m)| m.listings(&lookup::model_key(model_name)).to_vec());
        let mut ide_line = listings.iter().map(|(file, txd)| format!("IDE: {file} ({txd}.txd)")).collect::<Vec<_>>().join("\n");
        if !from_ide {
            ide_line = format!("IDE: {}", self.t(T::TxdNoIdeEntry));
        }
        if listings.iter().any(|(_, txd)| *txd != txd_name) {
            ide_line = format!("WARNING: {}\n{ide_line}", self.t(T::IdeDisagree));
        }

        if self.model.texture_names().is_empty() {
            // Saying only that the TXD was found would read as if the model used it.
            self.txd_status = format!("{} {txd_name}.txd\n{ide_line}", self.t(T::ModelNoTextures));
            return Ok(());
        }

        let mut found = None;
        if let (Kind::Img, Some(archive)) = (self.kind, &self.archive) {
            // A DFF inside an archive: its TXD is often in the same archive, which is already in memory.
            let want = lower(&format!("{txd_name}.txd"));
            if let Some(e) = archive.entries.iter().find(|e| lower(&e.name) == want) {
                found = Some(lookup::FoundTxd { source: self.document_name(), bytes: img::exact_bytes(e) });
            }
        }
        let found = found.or_else(|| lookup::find_txd_for(&txd_name, model_path, &self.txd_imgs));
        let Some(found) = found else {
            // Mobile and PS3 keep their textures in the texdb databases next to the archive, not in TXD files.
            let from_db = lookup::textures_from_databases(&self.model, &lookup::texdb_files_for(model_path));
            let hits = from_db.uses.iter().filter(|u| u.found).count();
            if hits > 0 {
                self.txd_status = format!("{hits} / {} {}", from_db.uses.len(), self.t(T::TexdbTextures));
                self.model_textures = from_db.textures;
                self.model_uses = from_db.uses;
                self.txd_status += &format!("\n{ide_line}");
                for w in &from_db.warnings {
                    self.txd_status += &format!("\nWARNING: {w}");
                }
            } else {
                self.txd_status = format!("WARNING: {txd_name}.txd: {}\n{ide_line}", self.t(T::TxdNotFound));
                // Nothing to look the names up in: still list every texture the model asks for, as missing.
                self.model_uses = self
                    .model
                    .texture_names()
                    .into_iter()
                    .map(|name| lookup::TextureUse { name, found: false, width: 0, height: 0, source: String::new() })
                    .collect();
            }
            return Ok(());
        };
        let mut dict = txd::read(&found.bytes)?;
        let fallbacks = self.ide_cache.as_ref().map_or_else(Vec::new, |(_, m)| m.fallbacks(&lookup::model_key(model_name), &txd_name));
        let (from, warnings) = lookup::add_fallback_textures(&self.model, &mut dict, &fallbacks, |name| {
            // As for the model's own TXD: the open archive first.
            if let (Kind::Img, Some(archive)) = (self.kind, &self.archive) {
                let want = lower(&format!("{name}.txd"));
                if let Some(e) = archive.entries.iter().find(|e| lower(&e.name) == want) {
                    return Some(lookup::FoundTxd { source: self.document_name(), bytes: img::exact_bytes(e) });
                }
            }
            lookup::find_txd_for(name, model_path, &self.txd_imgs)
        });
        self.model_textures = lookup::textures_of(&dict);
        self.model_uses = lookup::used_textures(&self.model, &dict);
        for u in &mut self.model_uses {
            u.source = from.get(&lower(&u.name)).cloned().unwrap_or_default();
        }
        self.txd_status = format!("{txd_name}.txd {} {}", self.t(T::TxdFoundIn), found.source);
        self.txd_status += &format!("\n{ide_line}");
        for w in &warnings {
            self.txd_status += &format!("\nWARNING: {w}");
        }
        Ok(())
    }

    /// The vehicle's colours from carcols.dat, found in the game's data folder or beside an added IDE file. The first
    /// combination is applied.
    fn load_paints(&mut self, model_name: &str, model_path: &Path) {
        let folders = lookup::game_data_folder_for(model_path)
            .into_iter()
            .chain(self.ide_files.iter().filter_map(|f| f.parent().map(Path::to_path_buf)));
        let text = folders.into_iter().find_map(|f| read_file(&f.join("carcols.dat")).ok());
        let key = lookup::model_key(model_name);
        self.paints = text.map_or_else(Vec::new, |t| carcols::combinations(&String::from_utf8_lossy(&t), &key));
        self.set_paint((!self.paints.is_empty()).then_some(0));
    }

    /// Paints the viewer's model; None shows the file's own placeholder colours. The file is not changed.
    pub fn set_paint(&mut self, choice: Option<usize>) {
        self.paint = choice.filter(|&i| i < self.paints.len());
        let combination = self.paint.map(|i| &self.paints[i]);
        for (part, original) in self.model.parts.iter_mut().zip(&self.unpainted) {
            for (material, &colour) in part.materials.iter_mut().zip(original) {
                material.colour = combination.map_or(colour, |c| carcols::painted(colour, c));
            }
        }
        self.model_counter += 1; // the viewer redraws the model
        self.model_id = self.model_counter;
    }

    /// Draws the model with its day or night vertex colours.
    pub fn set_night(&mut self, on: bool) {
        self.model.show_night(on);
        self.model_counter += 1; // the viewer redraws the model
        self.model_id = self.model_counter;
    }

    /// Draws the model with or without one texture (lower-case name). Without it, its materials show their colour.
    pub fn set_texture_shown(&mut self, key: &str, on: bool) {
        let (from, to) = if on { (&mut self.textures_off, &mut self.model_textures) } else { (&mut self.model_textures, &mut self.textures_off) };
        if let Some(image) = from.remove(key) {
            to.insert(key.to_string(), image);
            self.model_counter += 1; // the viewer redraws the model
            self.model_id = self.model_counter;
        }
    }

    pub fn reresolve_after_sources_changed(&mut self) {
        self.ide_cache = None;
        if self.have_model && !self.model_doc_name.is_empty() {
            let (name, path) = (self.model_doc_name.clone(), self.model_lookup_path.clone());
            self.resolve_model_textures(&name, &path);
        }
    }

    pub fn cmd_add_ide_files(&mut self) {
        let filters = [FileFilter::new(self.t(T::FilterIde), "*.ide"), FileFilter::new(self.t(T::FilterAny), "*.*")];
        let title = self.t(T::AddIdeFiles);
        for f in self.platform.pick_open_many(title, &filters) {
            if !self.ide_files.contains(&f) {
                self.ide_files.push(f);
            }
        }
        self.reresolve_after_sources_changed();
    }

    pub fn cmd_add_txd_archives(&mut self) {
        let filters = [FileFilter::new(self.t(T::FilterImgArchives), "*.img"), FileFilter::new(self.t(T::FilterAny), "*.*")];
        let title = self.t(T::AddTxdArchives);
        for f in self.platform.pick_open_many(title, &filters) {
            if !self.txd_imgs.contains(&f) {
                self.txd_imgs.push(f);
            }
        }
        self.reresolve_after_sources_changed();
    }

    pub fn cmd_forget_texture_sources(&mut self) {
        self.ide_files.clear();
        self.txd_imgs.clear();
        self.reresolve_after_sources_changed();
    }

    pub fn load_collision(&mut self, col: &[u8]) {
        let mut info = colmesh::Info::default();
        match colmesh::load_col_models(col, Some(&mut info)) {
            Ok(models) => {
                self.col_models = models;
                self.col_warnings = info.warnings;
                self.show_collision_model(0);
            }
            Err(e) => {
                self.col_models.clear();
                self.model_error = e;
            }
        }
    }

    /// One collision model at a time: each has its own local frame, so stacking them would draw unrelated objects on
    /// top of each other.
    pub fn show_collision_model(&mut self, index: usize) {
        let Some(e) = self.col_models.get(index) else { return };
        self.col_index = index;
        self.model = e.model.clone();
        self.sel_info = vec![
            format!("model {} of {}: {}", index + 1, self.col_models.len(), e.name),
            format!("{} faces, {} boxes, {} spheres", e.faces, e.boxes, e.spheres),
        ];
        self.sel_info.extend(self.col_warnings.iter().map(|w| format!("WARNING: {w}")));
        self.part_shown.clear();
        self.have_model = true;
        self.model_counter += 1;
        self.model_id = self.model_counter;
        self.camera = start_camera();
    }

    pub fn release_preview(&mut self) {
        if self.view_texture != 0 {
            self.graveyard.push(self.view_texture);
        }
        self.view_texture = 0;
        self.have_model = false;
        self.model_error.clear();
        self.model = mesh::Model::default();
        self.model_textures.clear();
        self.textures_off.clear();
        self.model_uses.clear();
        self.txd_status.clear();
        self.model_doc_name.clear();
        self.model_lookup_path = PathBuf::new();
        if self.preview_texture != 0 {
            self.graveyard.push(self.preview_texture);
        }
        self.preview_texture = 0;
        self.preview_image = ImageRGBA::default();
        self.preview_source.clear();
    }

    pub fn set_preview(&mut self, image: ImageRGBA, source: String) {
        self.release_preview();
        self.preview_source = source;
        if !image.valid() {
            return;
        }
        self.preview_texture = self.platform.create_texture(&image);
        self.preview_image = image;
    }
}
