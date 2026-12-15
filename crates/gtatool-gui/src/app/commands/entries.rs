//! Replacing, adding, extracting and removing archive entries; building IMGs.
use super::*;

impl App {
    /// Puts new data into an entry of the open archive and shows it.
    pub(crate) fn replace_entry(&mut self, index: usize, data: Vec<u8>) {
        let Some(archive) = &mut self.archive else { return };
        if let Err(e) = archive.replace(index, data) {
            self.show_error(e);
            return;
        }
        self.refresh_entry_row(index);
        if self.rows[index].state == RowState::Original {
            self.rows[index].state = RowState::Modified;
        }
        self.dirty = true;
        self.select_entry(index);
        self.status = format!("{}: {}", self.t(T::StatusReplaced), self.rows[index].name);
    }

    pub fn cmd_replace(&mut self) {
        if self.kind == Kind::TexDb {
            self.replace_textures();
            return;
        }
        if self.kind == Kind::Txd {
            return self.replace_txd_texture();
        }
        if self.kind != Kind::Img {
            return;
        }
        let Some(idx) = self.selection() else { return };
        let Some(name) = self.archive.as_ref().and_then(|a| a.entries.get(idx)).map(|e| e.name.clone()) else { return };
        let ext = lower(&ops::kind_of(&name));
        let first = if ext.is_empty() {
            self.filter(T::FilterAny, "*.*")
        } else {
            FileFilter::new(&format!("*.{ext}"), &format!("*.{ext}"))
        };
        let filters = [first, self.filter(T::FilterAny, "*.*")];
        let title = format!("{}: {name}", self.t(T::ReplaceDialog));
        let Some(file) = self.platform.pick_open(&title, &filters) else { return };
        let data = match read_file(&file) {
            Ok(d) => d,
            Err(e) => {
                self.show_error(e);
                return;
            }
        };
        let Some(archive) = &self.archive else { return };
        // COL, IFP and IPL are adapted to the entry they replace.
        let adapted = gtacore::import::adapt::adapt_for_entry(&name, &data, &img::exact_bytes(&archive.entries[idx]));
        let data = adapted.data;
        let mut problems = ops::check_for_archive(&name, &data, false, archive, Some(idx));
        problems.extend(adapted.problems);
        let notes = [vec![adapted.action], adapted.warnings].concat().into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>();
        let apply = move |app: &mut App| {
            app.replace_entry(idx, data);
            for note in notes {
                app.status += &format!("; {note}");
            }
        };
        if problems.is_empty() {
            apply(self);
        } else {
            let (title, yes) = (self.t(T::ReplaceProblemsTitle), self.t(T::ReplaceAnyway));
            self.show_confirm(title, format!("{name}:\n{}", problems.join("\n")), yes, apply);
        }
    }

    pub fn cmd_add_dialog(&mut self) {
        if self.kind == Kind::Txd {
            return self.add_txd_textures();
        }
        if self.kind == Kind::TexDb && self.db.is_some() {
            let filters = self.image_filters();
            let title = self.t(T::AddImagesDialog);
            let files = self.platform.pick_open_many(title, &filters);
            if !files.is_empty() {
                self.begin_image_batch(&files);
            }
            return;
        }
        if self.kind != Kind::Img {
            return;
        }
        let filters =
            [self.filter(T::FilterArchiveFiles, "*.dff;*.txd;*.col;*.ipl;*.ifp;*.ide"), self.filter(T::FilterAny, "*.*")];
        let title = self.t(T::AddDialog);
        let files = self.platform.pick_open_many(title, &filters);
        if !files.is_empty() {
            self.begin_img_batch(&files);
        }
    }

    /// With DFFs or TXDs among the entries, opens the Extract window (DFF form, TXD as files or PNG) first.
    pub fn cmd_extract(&mut self, all: bool) {
        if self.kind != Kind::Img {
            return;
        }
        let list: Vec<usize> = if all { (0..self.rows.len()).collect() } else { self.targets() };
        let is = |i: &usize, ext: &str| self.rows.get(*i).is_some_and(|r| r.name.to_ascii_lowercase().ends_with(ext));
        self.extract_has_dff = list.iter().any(|i| is(i, ".dff"));
        self.extract_has_txd = list.iter().any(|i| is(i, ".txd"));
        if self.extract_has_dff || self.extract_has_txd {
            self.extract_all = all;
            self.modal = ModalKind::ExtractChoice;
            self.open_requested = ModalKind::ExtractChoice;
        } else {
            self.extract_entries(all, 0, false);
        }
    }

    /// The Extract window's OK: one folder; DFFs as stored or converted (`dff_form`: 0 stored, 1 PC, 2 mobile/PS3; a DFF
    /// already in that form is copied unchanged); TXDs as files, or as PNG images when `png`.
    pub fn extract_entries(&mut self, all: bool, dff_form: u8, png: bool) {
        if self.kind != Kind::Img {
            return;
        }
        let list: Vec<usize> = if all { (0..self.rows.len()).collect() } else { self.targets() };
        if list.is_empty() {
            return;
        }
        let title = self.t(T::ExtractDialog);
        let Some(dir) = self.platform.pick_folder(title) else { return };
        let options = self.prepare_options();
        let mut notes: Vec<String> = Vec::new();
        let mut dicts: Vec<(String, Vec<u8>)> = Vec::new();
        let result = (|| -> Result<usize, String> {
            let Some(archive) = &self.archive else { return Ok(0) };
            create_dirs(&dir)?;
            let mut written = 0;
            for &i in &list {
                let e = &archive.entries[i];
                // An entry name must not lead outside the output folder.
                if !is_safe_name(&e.name) {
                    return Err(format!("unsafe entry name '{}'", e.name));
                }
                let lower = e.name.to_ascii_lowercase();
                let mut bytes = img::exact_bytes(e);
                if png && lower.ends_with(".txd") {
                    dicts.push((e.name[..e.name.len() - 4].to_string(), bytes));
                    continue;
                }
                if dff_form != 0 && lower.ends_with(".dff") {
                    let target = match dff_form {
                        1 => convert::Target::Pc,
                        3 => convert::Target::Ps2,
                        _ => convert::Target::Mobile,
                    };
                    let r = convert::prepare_for_target(&e.name, &bytes, target, options);
                    if r.ok {
                        bytes = r.data;
                    } else {
                        notes.push(format!("{}: {}", e.name, r.error));
                        continue;
                    }
                }
                write_file(&dir.join(&e.name), &bytes)?;
                written += 1;
            }
            Ok(written)
        })();
        let pngs = if result.is_ok() { self.write_txd_pngs(&dicts, &dir) } else { (0, 0) };
        match result {
            Ok(n) => {
                self.status = format!("{}: {} -> {}", self.t(T::StatusExtracted), n + pngs.0, dir.display());
                if pngs.1 > 0 {
                    notes.push(format!("{}: {}", self.t(T::BatchFailed), pngs.1));
                }
                if !notes.is_empty() {
                    self.status += &format!("; {}", notes.join("; "));
                }
            }
            Err(e) => self.show_error(e),
        }
    }

    /// Opens the Convert DFFs window: the open IMG's DFFs (or picked files) to PC or mobile, into a folder or a new IMG.
    pub fn cmd_convert_dffs(&mut self) {
        self.batch_files.clear();
        self.modal = ModalKind::ConvertDffs;
        self.open_requested = ModalKind::ConvertDffs;
    }

    /// Convert DFFs window: choose the DFF files to convert instead of the open IMG's.
    pub fn pick_dffs_for_batch(&mut self) {
        let filters = [self.filter(T::FilterDff, "*.dff"), self.filter(T::FilterAny, "*.*")];
        let title = self.t(T::NewImgPickDialog);
        let picked = self.platform.pick_open_many(title, &filters);
        if !picked.is_empty() {
            self.batch_files = picked;
        }
    }

    /// Convert DFFs window, Convert: the files picked, or else every DFF of the open IMG.
    pub fn run_convert_dffs(&mut self) {
        let files: Result<Vec<(String, Vec<u8>)>, String> = if !self.batch_files.is_empty() {
            self.batch_files.iter().map(|p| Ok((display_name(p), read_file(p)?))).collect()
        } else if let (Kind::Img, Some(archive)) = (self.kind, &self.archive) {
            Ok(dff_entries(archive))
        } else {
            Ok(Vec::new())
        };
        let files = match files {
            Ok(f) => f,
            Err(e) => return self.show_error(e),
        };
        if files.is_empty() {
            let m = self.t(T::SelectDffFirst);
            return self.show_error(m);
        }
        let to_mobile = self.batch_to_mobile;
        if self.batch_into_img {
            let (title, suggested) = if self.batch_files.is_empty() { (T::BatchToImgDialog, "converted.img") } else { (T::NewImgDialog, "new.img") };
            self.build_new_img(&files, to_mobile, title, suggested);
            return;
        }
        let title = self.t(T::BatchDialog);
        let Some(dir) = self.platform.pick_folder(title) else { return };
        let target = if to_mobile { convert::Target::Mobile } else { convert::Target::Pc };
        let results = ops::convert_dff_batch(&files, target, &self.prepare_options());
        // Files of the same name already in the folder are only replaced after asking.
        let existing = results.iter().filter(|r| r.ok && dir.join(&r.name).exists()).count();
        if existing > 0 {
            let text = format!("{existing} {}\n{}", self.t(T::OverwriteFiles), dir.display());
            let (title, yes) = (self.t(T::BatchDialog), self.t(T::Overwrite));
            self.show_confirm(title, text, yes, move |app| app.write_converted(&dir, &results));
        } else {
            self.write_converted(&dir, &results);
        }
    }

    /// Writes the converted DFFs into the folder; a report names every file that failed or has warnings.
    fn write_converted(&mut self, dir: &Path, results: &[ops::DffBatchItem]) {
        if let Err(e) = create_dirs(dir) {
            return self.show_error(e);
        }
        let mut report = ops::Report::default();
        let mut written = 0;
        for r in results {
            if !r.ok {
                report.add(Severity::Problem, format!("{}: {}", r.name, r.error));
                continue;
            }
            if !is_safe_name(&r.name) {
                report.add(Severity::Problem, format!("{}: not a usable file name", r.name));
                continue;
            }
            if let Err(e) = write_file(&dir.join(&r.name), &r.data) {
                report.add(Severity::Problem, format!("{}: {e}", r.name));
                continue;
            }
            written += 1;
            for w in &r.warnings {
                report.add(Severity::Warning, format!("{}: {w}", r.name));
            }
        }
        let failed = results.len() - written;
        self.status = format!("{}: {written} ({failed} failed) -> {}", self.t(T::StatusBatch), dir.display());
        if !report.lines.is_empty() {
            self.show_report(format!("{written} / {} -> {}", results.len(), dir.display()), report);
        }
    }

    /// Converts the files for the target and writes them into a new IMG at a path the user picks.
    pub(super) fn build_new_img(&mut self, files: &[(String, Vec<u8>)], to_mobile: bool, title: T, suggested: &str) {
        let filters = [self.filter(T::FilterImgArchives, "*.img")];
        let title = self.t(title);
        let Some(file) = self.platform.pick_save(title, suggested, &filters, "img") else { return };
        let target = if to_mobile { convert::Target::Mobile } else { convert::Target::Pc };
        let result = ops::build_img_from_files(files, Some(target), &self.prepare_options())
            .and_then(|r| write_file(&file, &r.bytes).map(|()| r));
        match result {
            Ok(r) => self.report_img_build(&r, &display_name(&file)),
            Err(e) => self.show_error(e),
        }
    }

    /// Summary of a finished IMG build; the files left out (and why) and the textures each converted model needs.
    pub(super) fn report_img_build(&mut self, result: &ops::ImgBuildResult, file_name: &str) {
        let mut text = format!("{file_name}: {} {} / {}\n", result.added, self.t(T::ImgBuildAdded), result.items.len());
        let listed = result.items.iter().filter(|i| !(i.added && i.textures.is_empty() && i.problems.is_empty()));
        for item in listed.take(12) {
            text += &format!("\n{}", item.name);
            if !item.added {
                text += &format!("  [{}]", self.t(T::ImgBuildLeftOut));
            }
            for p in &item.problems {
                text += &format!("\n  {p}");
            }
            if !item.textures.is_empty() {
                text += &format!("\n  {}:", self.t(T::ImgBuildNeedsTextures));
                for tex in &item.textures {
                    text += &format!(" {tex}");
                }
            }
        }
        self.status = format!("{}: {file_name} ({})", self.t(T::StatusImgBuilt), result.added);
        if result.added < result.items.len() {
            self.show_error(text);
        }
    }

    pub fn cmd_remove(&mut self) {
        let list = self.targets();
        if list.is_empty() {
            return;
        }
        let (one, many) = match self.kind {
            Kind::Txd => (T::DeleteTxdTextureText, T::DeleteTxdTexturesText),
            Kind::TexDb if self.db.is_some() => (T::DeleteTextureText, T::DeleteTexturesText),
            Kind::Img => (T::RemoveOneText, T::RemoveManyText),
            _ => return,
        };
        let text = if list.len() == 1 {
            format!("{}\n\n{}", self.t(one), self.rows[list[0]].name)
        } else {
            format!("{} {}", list.len(), self.t(many))
        };
        let (title, yes) = (self.t(T::RemoveTitle), self.t(T::Remove));
        if self.kind == Kind::Txd {
            self.show_confirm(title, text, yes, move |app| app.remove_txd_textures(&list));
        } else if self.kind == Kind::TexDb {
            self.show_confirm(title, text, yes, move |app| app.remove_textures(&list));
        } else {
            self.show_confirm(title, text, yes, move |app| app.remove_entries(&list));
        }
    }

    pub(super) fn remove_textures(&mut self, list: &[usize]) {
        let Some(db) = &mut self.db else { return };
        for &i in list {
            if i < db.entries.len() {
                db.erase(i);
            }
        }
        self.marked.clear();
        self.selected = None;
        self.anchor = None;
        self.release_preview();
        self.sel_affiliates.clear();
        self.dirty = true;
        self.rebuild_rows();
        self.rebuild_visible();
        if let Some(&first) = self.visible.first() {
            self.select_only(first);
        }
        self.status = format!("{}: {}", self.t(T::StatusRemoved), list.len());
    }

    pub(super) fn remove_entries(&mut self, list: &[usize]) {
        let Some(archive) = &mut self.archive else { return };
        let mut order = list.to_vec();
        order.sort_unstable_by(|a, b| b.cmp(a));
        let keep_near = order.last().copied().unwrap_or(0);
        for &i in &order {
            if i >= archive.entries.len() {
                continue;
            }
            archive.erase(i);
            self.rows.remove(i);
        }
        self.dirty = true;
        self.marked.clear();
        self.selected = None;
        self.anchor = None;
        self.release_preview();
        self.sel_textures.clear();
        self.txd_users = Default::default();
        self.sel_info.clear();
        self.col_models.clear();
        self.rebuild_visible();
        // Select the entry that moved into the first removed slot, or the last one.
        if let Some(&last) = self.visible.last() {
            let pick = self.visible.iter().copied().find(|&v| v >= keep_near).unwrap_or(last);
            self.select_only(pick);
        }
        self.status = format!("{}: {}", self.t(T::StatusRemoved), list.len());
    }
}
