//! The bulk add / replace / import dialog logic.
use super::*;
use gtacore::ops::lower;
use gtacore::texture::db::image_hash;

/// Mobile when the DFF is WDGL native geometry, PC otherwise (the same test the converter uses).
fn platform_of_entry(dff: &[u8]) -> convert::Target {
    if convert::classify_dff(dff) == convert::DffKind::MobileNative {
        convert::Target::Mobile
    } else {
        convert::Target::Pc
    }
}

fn stem(p: &Path) -> String {
    p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
}

/// Writes the row properties the editor changed for one batch texture. A key the editor cleared is removed.
fn write_row_props(db: &mut TextureDatabase, index: usize, item: &BatchItem) {
    for key in &item.prop_edits {
        db.set_property_of(index, key, item.props.get(key).map_or("", String::as_str));
    }
}

impl App {
    fn open_batch(&mut self) {
        self.modal = ModalKind::Batch;
        self.open_requested = ModalKind::Batch;
    }

    pub fn begin_img_batch(&mut self, files: &[PathBuf]) {
        let Some(archive) = &self.archive else { return };
        self.batch.clear();
        self.batch_mode = BatchMode::ImgFiles;
        self.batch_ignored = 0;
        self.batch_allow_structure = false;
        self.batch_force = false;
        self.batch_source.clear();
        // Platform for new entries: the one most of the archive's DFFs use (a sample of up to 200 of them).
        let mut archive_platform = None;
        let mut batch = Vec::new();
        for f in files {
            let data = if f.is_file() { read_file(f).ok() } else { None };
            let Some(data) = data else {
                self.batch_ignored += 1;
                continue;
            };
            let name = display_name(f);
            let mut item = BatchItem { existing: archive.find(&name), path: f.clone(), data, name, ..BatchItem::default() };
            let mut convert_problems = Vec::new();
            let mut converted = false;
            let mut adapt_problems = Vec::new();
            if let Some(i) = item.existing {
                let a = gtacore::import::adapt::adapt_for_entry(&item.name, &item.data, &img::exact_bytes(&archive.entries[i]));
                item.data = a.data;
                item.action = a.action;
                item.notes = a.warnings;
                adapt_problems = a.problems;
            }
            if lower(&item.name).ends_with(".dff") {
                // A DFF goes into the archive in the platform of the entry it replaces (a new entry: the archive's own
                // platform). The model's texture names are changed to the ones that entry uses.
                let entry_bytes = item.existing.map(|i| img::exact_bytes(&archive.entries[i])).unwrap_or_default();
                let target = match item.existing {
                    Some(_) => platform_of_entry(&entry_bytes),
                    None => *archive_platform.get_or_insert_with(|| {
                        let (mut mobile, mut pc) = (0, 0);
                        for e in archive.entries.iter().filter(|e| lower(&e.name).ends_with(".dff")).take(200) {
                            if platform_of_entry(&img::exact_bytes(e)) == convert::Target::Mobile {
                                mobile += 1;
                            } else {
                                pc += 1;
                            }
                        }
                        if mobile > pc {
                            convert::Target::Mobile
                        } else {
                            convert::Target::Pc
                        }
                    }),
                };
                let prepare = convert::PrepareOptions { skinned_to_native: self.batch_native, ..Default::default() };
                let conv = ops::convert_dff_for_entry(&item.name, &item.data, &entry_bytes, target, &prepare);
                if !conv.ok {
                    convert_problems.push(format!("{}: {}", self.t(T::ConvertFailed), conv.error));
                } else {
                    item.data = conv.data;
                    item.action = conv.action;
                    converted = true;
                    item.notes = conv.warnings;
                    let needs = self.t(T::ImgBuildNeedsTextures);
                    item.notes.extend(conv.textures.iter().map(|w| format!("{needs}: {w}")));
                }
            }
            item.size_text = human_bytes(item.data.len() as u64);
            item.sort_size = item.data.len() as u64;
            item.problems = ops::check_for_archive(&item.name, &item.data, false, archive, item.existing);
            item.problems_structure = ops::check_for_archive(&item.name, &item.data, true, archive, item.existing);
            // A converted model is one clump, so its top-level chunk count differs from the entry's on purpose: the
            // change in structure is not a reason to block it (the other checks still apply).
            if converted {
                item.problems = item.problems_structure.clone();
            }
            convert_problems.extend(adapt_problems);
            item.problems.splice(0..0, convert_problems.iter().cloned());
            item.problems_structure.splice(0..0, convert_problems);
            batch.push(item);
        }
        self.batch = batch;
        if self.batch.is_empty() {
            self.batch_mode = BatchMode::None;
            let m = self.t(T::NoFilesToAdd);
            self.show_error(m);
            return;
        }
        self.refresh_batch();
        self.open_batch();
    }

    pub fn begin_txd_import(&mut self, sources: &[PathBuf]) {
        if self.kind != Kind::TexDb || self.db.is_none() {
            return;
        }
        // (txd stem, bytes) of every dictionary in the sources
        let dicts = (|| -> Result<Vec<(String, Vec<u8>)>, String> {
            let mut dicts = Vec::new();
            for s in sources {
                if extension(s) == ".txd" {
                    dicts.push((stem(s), read_file(s)?));
                    continue;
                }
                for e in &img::Archive::load(s)?.entries {
                    if let Some((name, ext)) = e.name.rsplit_once('.') {
                        if ext.eq_ignore_ascii_case("txd") {
                            dicts.push((name.to_string(), img::exact_bytes(e)));
                        }
                    }
                }
            }
            Ok(dicts)
        })();
        let dicts = match dicts {
            Ok(d) => d,
            Err(e) => {
                self.show_error(e);
                return;
            }
        };

        self.batch.clear();
        self.batch_mode = BatchMode::TxdImport;
        self.batch_ignored = 0;
        self.batch_allow_resize = false;
        self.batch_force = false;
        self.batch_allow_structure = false;
        self.batch_source = match sources {
            [one] => display_name(one),
            _ => format!("{} {}", sources.len(), self.t(T::FilesWord)),
        };

        let Some(db) = &self.db else { return };
        let mut batch = Vec::new();
        let mut failed = 0;
        for (stem, bytes) in dicts {
            let Ok(dict) = txd::read(&bytes) else {
                failed += 1;
                continue;
            };
            for tex in &dict.textures {
                let mut item = BatchItem {
                    name: format!("{stem}_{}", tex.name),
                    size_text: format!("{} x {}", tex.image.width, tex.image.height),
                    sort_size: u64::from(tex.image.width) * u64::from(tex.image.height),
                    ..BatchItem::default()
                };
                let want = lower(&item.name);
                item.existing = db.entries.iter().position(|e| !e.deleted && lower(&e.name) == want);
                match item.existing {
                    None => item.state = BatchState::New,
                    Some(i) if db.is_affiliate(i) => {
                        item.state = BatchState::Affiliate;
                        item.include = false;
                    }
                    Some(i) => {
                        if db.entries[i].line.contains(&format!("img={:08x}", image_hash(&tex.image))) {
                            item.state = BatchState::Identical;
                            item.include = false;
                        } else {
                            item.current_width = db.width_of(i);
                            item.current_height = db.height_of(i);
                            item.size_differs = item.current_width != tex.image.width || item.current_height != tex.image.height;
                            item.state = BatchState::Replace;
                            if item.size_differs {
                                item.include = false;
                            }
                        }
                    }
                }
                item.image = txd::picture(&bytes, tex);
                batch.push(item);
            }
        }
        self.batch_ignored = failed;
        batch.sort_by_key(|i| match i.state {
            BatchState::Replace if !i.size_differs => 0,
            BatchState::New => 1,
            BatchState::Replace => 2,
            _ => 3,
        });
        self.batch = batch;
        self.refresh_batch();
        if self.batch.is_empty() {
            self.batch_mode = BatchMode::None;
            let m = self.t(T::NoTexturesFound);
            self.show_error(m);
            return;
        }
        self.open_batch();
    }

    /// Image files dropped on / picked for a texture database: a file named like a texture replaces it, any other file
    /// is added. A file named like an affiliate replaces the texture the affiliate uses (an affiliate itself is never
    /// replaced). Nothing changes until the user confirms the list.
    pub fn begin_image_batch(&mut self, files: &[PathBuf]) {
        if self.kind != Kind::TexDb || self.db.is_none() {
            return;
        }
        let mut by_name = BTreeMap::new(); // one file per texture name; the last one wins
        let mut ignored = 0;
        for f in files {
            if !ops::is_image_file(f) {
                ignored += 1;
                continue;
            }
            by_name.insert(stem(f), f.clone());
        }
        if by_name.is_empty() {
            self.status = self.t(T::NoImageFiles).to_string();
            return;
        }
        self.batch.clear();
        self.batch_mode = BatchMode::ImageFiles;
        self.batch_ignored = ignored;
        self.batch_allow_resize = false;
        self.batch_force = false;
        self.batch_allow_structure = false;
        self.batch_source.clear();
        let mut batch: Vec<BatchItem> = Vec::new();
        for (name, file) in by_name {
            let size = self.platform.image_size(&file);
            let Some(db) = &self.db else { return };
            let mut item =
                BatchItem { name: name.clone(), target_name: name.clone(), path: file.clone(), ..BatchItem::default() };
            let mut existing = db.find_by_name(&name);
            let mut dangling = false;
            if let Some(i) = existing.filter(|&i| db.is_affiliate(i)) {
                match db.affiliate_root_of(i) {
                    Some(root) => {
                        item.via_affiliate = true;
                        item.target_name = db.entries[root].name.clone();
                        existing = Some(root);
                    }
                    None => {
                        dangling = true;
                        item.target_name = db.affiliate_target_name(i);
                        existing = None;
                    }
                }
            }
            item.existing = existing;
            if let Some(i) = existing {
                item.current_width = db.width_of(i);
                item.current_height = db.height_of(i);
            }
            if let Some((w, h)) = size {
                item.size_text = format!("{w} x {h}");
                item.sort_size = u64::from(w) * u64::from(h);
                item.size_differs = existing.is_some() && (w != item.current_width || h != item.current_height);
            }
            item.tip = file.display().to_string();
            if dangling {
                item.state = BatchState::Blocked;
                item.selectable = false;
                item.include = false;
                item.tip = format!("{} {}", self.t(T::DanglingAffiliateHint), item.target_name);
            } else if item.via_affiliate {
                item.state = BatchState::ViaAffiliate;
                item.tip = format!("{} {}\n{}", self.t(T::ViaAffiliateTip), item.target_name, file.display());
            } else {
                item.state = if existing.is_some() { BatchState::Replace } else { BatchState::New };
            }
            batch.push(item);
        }
        // Two files must not replace the same texture (say "smoke" and its affiliate "smokeII_3"): the file named
        // exactly like the texture wins, otherwise the first one by name.
        let mut winner: BTreeMap<String, usize> = BTreeMap::new();
        for (i, item) in batch.iter().enumerate() {
            if item.existing.is_none() {
                continue;
            }
            match winner.get(&item.target_name) {
                Some(&w) if !(batch[w].via_affiliate && !item.via_affiliate) => {}
                _ => {
                    winner.insert(item.target_name.clone(), i);
                }
            }
        }
        let duplicate_tip = self.t(T::DuplicateTargetHint);
        for (i, item) in batch.iter_mut().enumerate() {
            if item.existing.is_none() || winner.get(&item.target_name) == Some(&i) {
                continue;
            }
            item.state = BatchState::Duplicate;
            item.selectable = false;
            item.include = false;
            item.tip = duplicate_tip.to_string();
        }
        // replaced textures first, then new ones, blocked files last
        batch.sort_by_key(|i| if !i.selectable { 2 } else { usize::from(i.existing.is_none()) });
        self.batch = batch;
        self.open_batch();
    }

    pub fn refresh_batch(&mut self) {
        let language = self.language;
        if self.batch_mode == BatchMode::ImgFiles {
            let mut seen = BTreeSet::new();
            for item in &mut self.batch {
                let duplicate = !seen.insert(lower(&item.name));
                let problems = if self.batch_allow_structure { &item.problems_structure } else { &item.problems };
                if duplicate {
                    item.state = BatchState::Duplicate;
                    item.selectable = false;
                    item.tip = tr(language, T::DuplicateHint).to_string();
                } else if !self.batch_force && !problems.is_empty() {
                    item.state = BatchState::Blocked;
                    item.selectable = false;
                    item.tip = problems.join("\n");
                } else {
                    item.state = if item.existing.is_some() { BatchState::Replace } else { BatchState::New };
                    item.selectable = true;
                    item.tip = item.path.display().to_string();
                    if !problems.is_empty() {
                        item.tip = format!("{}\n{}", item.tip, problems.join("\n"));
                    }
                }
            }
        } else if self.batch_mode == BatchMode::TxdImport {
            for item in &mut self.batch {
                if item.state == BatchState::Affiliate {
                    item.selectable = false;
                    item.tip = tr(language, T::AffiliateHint).to_string();
                } else if item.state == BatchState::Identical {
                    item.selectable = false;
                    item.tip = tr(language, T::IdenticalHint).to_string();
                } else if item.existing.is_some() && item.size_differs {
                    item.state = if self.batch_allow_resize { BatchState::Replace } else { BatchState::SizeDiffers };
                    item.selectable = self.batch_allow_resize;
                    item.tip = format!("{} {} x {}", tr(language, T::SizeDiffersHint), item.current_width, item.current_height);
                } else {
                    item.selectable = true;
                    item.tip.clear();
                }
            }
        }
    }

    pub fn cancel_batch(&mut self) {
        self.batch.clear();
        self.batch_mode = BatchMode::None;
        self.apply_batch_requested = false;
    }

    pub fn apply_batch(&mut self) {
        let (mut replaced, mut added, mut failed, mut via) = (0usize, 0usize, 0usize, 0usize);
        let mut first_error = String::new();
        let mode = self.batch_mode;
        let batch = std::mem::take(&mut self.batch);
        for item in batch.into_iter().filter(|i| i.include && i.selectable) {
            let name = item.name.clone();
            let existing = item.existing;
            let via_affiliate = item.via_affiliate;
            let result = match mode {
                BatchMode::ImgFiles if self.kind == Kind::Img => self.apply_file(item),
                BatchMode::TxdImport | BatchMode::ImageFiles if self.kind == Kind::TexDb => self.apply_texture(mode, item),
                _ => continue,
            };
            match result {
                Ok(()) if existing.is_some() => {
                    replaced += 1;
                    via += usize::from(via_affiliate);
                }
                Ok(()) => added += 1,
                Err(e) => {
                    failed += 1;
                    if first_error.is_empty() {
                        first_error = format!("{name}: {e}");
                    }
                }
            }
        }
        if self.kind == Kind::TexDb && replaced + added > 0 {
            self.rebuild_rows();
        }
        let selected_name = self.selected.and_then(|i| self.rows.get(i)).map(|r| r.name.clone());
        if replaced + added > 0 {
            self.dirty = true;
        }
        self.cancel_batch();
        self.rebuild_visible();
        self.selected = None;
        if let Some(i) = selected_name.and_then(|n| self.rows.iter().position(|r| r.name == n)) {
            self.select_entry(i);
        }
        if self.selected.is_none() {
            if let Some(&first) = self.visible.first() {
                self.select_only(first);
            }
        }
        self.status = format!(
            "{}: {replaced} {}, {added} {}",
            self.t(T::StatusApplied),
            self.t(T::ReplacedWord),
            self.t(T::AddedWord)
        );
        if via > 0 {
            self.status += &format!(" ({via} {})", self.t(T::ViaAffiliateWord));
        }
        if failed > 0 {
            self.status += &format!(", {}: {failed}", self.t(T::BatchFailed));
        }
        if !first_error.is_empty() {
            self.show_error(first_error);
        }
    }

    fn apply_file(&mut self, item: BatchItem) -> Result<(), String> {
        let archive = self.archive.as_mut().ok_or("no archive")?;
        match item.existing {
            Some(idx) => {
                archive.replace(idx, item.data)?;
                self.refresh_entry_row(idx);
                if self.rows[idx].state == RowState::Original {
                    self.rows[idx].state = RowState::Modified;
                }
            }
            None => {
                archive.add(&item.name, item.data)?;
                self.rows.push(Row::default());
                let last = self.rows.len() - 1;
                self.refresh_entry_row(last);
                self.rows[last].state = RowState::New;
            }
        }
        Ok(())
    }

    fn apply_texture(&mut self, mode: BatchMode, mut item: BatchItem) -> Result<(), String> {
        let mut hash = None;
        let image = if mode == BatchMode::ImageFiles {
            let image = self.platform.load_image(&item.path)?;
            hash = ops::file_hash(&item.path);
            image.into()
        } else {
            std::mem::take(&mut item.image)
        };
        let db = self.db.as_mut().ok_or("no database")?;
        let index = match item.existing {
            Some(i) => {
                db.replace_picture(i, image, hash)?;
                i
            }
            None => db.add_picture(&item.name, image, hash)?,
        };
        write_row_props(db, index, &item);
        db.set_store_as(index, item.store_as);
        Ok(())
    }

    /// PC or PS2 files into a PS3 game folder, after showing what would change. Textures of another size are offered
    /// as a tick box in that window: ticked, the plan is made again with them.
    pub fn cmd_import_ps3(&mut self) {
        if self.dirty {
            self.show_error("Save or reload the open file first: the import changes the game's files on disk.");
            return;
        }
        let filters = [
            FileFilter::new("Game files", "*.img;*.dff;*.txd;*.col;*.ifp;*.ipl;*.dat"),
            FileFilter::new(self.t(T::FilterAny), "*.*"),
        ];
        let title = self.t(T::ImportPs3Sources);
        let sources = self.platform.pick_open_many(title, &filters);
        if sources.is_empty() {
            return;
        }
        let title = self.t(T::ImportPs3Folder);
        let Some(usrdir) = self.platform.pick_folder(title) else { return };
        let plan = match gtacore::import::ps3::plan(&usrdir, &sources, false, false) {
            Ok(p) => p,
            Err(e) => {
                self.show_error(e);
                return;
            }
        };
        // The details go next to the program, not into the game.
        let report = std::env::current_exe().unwrap_or_default().with_file_name("ps3-import-report.csv");
        if let Err(e) = write_file(&report, plan.report().as_bytes()) {
            self.show_error(e);
            return;
        }
        let mut text = format!("{}\nDetails: {}", plan.summary(), report.display());
        let other_size = plan.count("other size");
        if plan.changes() == 0 && other_size == 0 {
            self.show_error(format!("Nothing to change.\n{text}"));
            return;
        }
        text += "\n\nThe originals are kept as .bak. Open the game's files again afterwards.";
        let (title, yes) = (self.t(T::ImportPs3), self.t(T::ImportPs3Yes));
        self.show_confirm(title, text, yes, move |app| {
            let any_size = app.modal_option.take().is_some_and(|o| o.1);
            let plan = if any_size {
                match gtacore::import::ps3::plan(&usrdir, &sources, true, false) {
                    Ok(p) => p,
                    Err(e) => return app.show_error(e),
                }
            } else {
                plan
            };
            match gtacore::import::ps3::apply(&plan) {
                Ok(()) => app.status = format!("PS3 import done: {} change(s)", plan.changes()),
                Err(e) => app.show_error(e),
            }
        });
        if other_size > 0 {
            self.modal_option = Some((format!("{} ({other_size})", self.t(T::ImportPs3AnySize)), false));
        }
    }

    pub fn cmd_import_txd(&mut self) {
        if self.kind != Kind::TexDb {
            return;
        }
        let filters =
            [FileFilter::new(self.t(T::FilterImportSource), "*.img;*.txd"), FileFilter::new(self.t(T::FilterAny), "*.*")];
        let title = self.t(T::ImportDialog);
        let files = self.platform.pick_open_many(title, &filters);
        if !files.is_empty() {
            self.begin_txd_import(&files);
        }
    }
}
