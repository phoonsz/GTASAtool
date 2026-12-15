//! Commands on PC TXD textures and texture database entries.
use super::*;

impl App {
    pub(super) fn write_txd(&mut self, target: &Path) {
        match keep_backup(target).and_then(|()| write_file(target, &self.file_bytes)) {
            Ok(()) => {
                self.dirty = false;
                self.status = format!("{}: {}", self.t(T::StatusSaved), display_name(target));
            }
            Err(e) => self.show_error(e),
        }
    }

    /// Changes the open TXD in memory and shows the texture called `select` (the first one if there is none).
    pub(super) fn edit_txd(&mut self, select: &str, edit: impl FnOnce(&mut Editor) -> Result<(), String>) -> bool {
        let result = Editor::open(&self.file_bytes).and_then(|mut editor| {
            edit(&mut editor)?;
            let bytes = editor.write();
            // Only a dictionary that reads back replaces the one in memory.
            let textures = txd::read(&bytes)?.textures;
            Ok((bytes, textures))
        });
        match result {
            Ok((bytes, textures)) => {
                self.file_bytes = bytes;
                self.dictionary = textures;
                self.dirty = true;
                self.release_preview();
                self.rebuild_rows();
                self.rebuild_visible();
                self.reselect(select);
                true
            }
            Err(e) => {
                self.show_error(e);
                false
            }
        }
    }

    pub(super) fn replace_txd_texture(&mut self) {
        let Some(index) = self.selection() else { return };
        let name = self.rows[index].name.clone();
        let filters = self.image_filters();
        let title = format!("{}: {name}", self.t(T::ReplaceImageDialog));
        let Some(file) = self.platform.pick_open(&title, &filters) else { return };
        let image = match self.platform.load_image(&file) {
            Ok(i) => i,
            Err(e) => return self.show_error(e),
        };
        if self.edit_txd(&name, |editor| editor.replace(index, &image)) {
            self.status = format!("{}: {name}", self.t(T::StatusReplaced));
        }
    }

    /// Each image becomes a texture named after the file; the ones that cannot are reported.
    pub(super) fn add_txd_textures(&mut self) {
        let filters = self.image_filters();
        let title = self.t(T::AddImagesDialog);
        let files = self.platform.pick_open_many(title, &filters);
        let (mut added, mut failed) = (Vec::new(), Vec::new());
        for file in &files {
            let name = file.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            let result = self.platform.load_image(file).and_then(|image| {
                let mut editor = Editor::open(&self.file_bytes)?;
                editor.add(&name, &image)?;
                self.file_bytes = editor.write();
                Ok(())
            });
            match result {
                Ok(()) => added.push(name),
                Err(e) => failed.push(format!("{name}: {e}")),
            }
        }
        if let Some(last) = added.last() {
            if self.edit_txd(last, |_| Ok(())) {
                self.status = format!("{}: {}", self.t(T::AddFiles), added.len());
            }
        }
        if !failed.is_empty() {
            self.show_error(failed.join("\n"));
        }
    }

    pub fn rename_txd_texture(&mut self) {
        let Some(index) = self.selection() else { return };
        let name = self.txd_rename.trim().to_string();
        if self.kind == Kind::Txd && self.edit_txd(&name, |editor| editor.rename(index, &name)) {
            self.status = format!("{}: {name}", self.t(T::Rename));
        }
    }

    pub(super) fn remove_txd_textures(&mut self, list: &[usize]) {
        let mut order = list.to_vec();
        order.sort_unstable_by(|a, b| b.cmp(a));
        if self.edit_txd("", |editor| order.iter().try_for_each(|&i| editor.remove(i))) {
            self.status = format!("{}: {}", self.t(T::StatusRemoved), order.len());
        }
    }

    pub(super) fn replace_one_texture(&mut self, index: usize, file: &Path) -> Result<(), String> {
        let image = self.platform.load_image(file)?;
        let hash = ops::file_hash(file);
        let db = self.db.as_mut().ok_or("no database")?;
        db.replace(index, image, hash)
    }

    /// Replaces the selected texture(s) of a texture database with image files: one file through a dialog, several
    /// textures from a folder of files named like them.
    pub fn replace_textures(&mut self) {
        if self.kind != Kind::TexDb || self.db.is_none() {
            return;
        }
        let Some(idx) = self.selection() else { return };
        let list = self.targets();
        if list.len() > 1 {
            let title = self.t(T::ReplaceFolderDialog);
            let Some(folder) = self.platform.pick_folder(title) else { return };
            let (mut replaced, mut missing, mut failed, mut affiliates) = (0, 0, 0, 0);
            let mut last_error = String::new();
            for i in list {
                let Some(db) = &self.db else { return };
                if db.is_affiliate(i) {
                    affiliates += 1; // an affiliate is never replaced
                    continue;
                }
                let Some(file) = ops::find_image_for(&folder, &db.entries[i].name) else {
                    missing += 1;
                    continue;
                };
                match self.replace_one_texture(i, &file) {
                    Ok(()) => replaced += 1,
                    Err(e) => {
                        failed += 1;
                        last_error = e;
                    }
                }
            }
            if replaced > 0 {
                self.after_texture_edit(self.selected);
            }
            self.status = format!(
                "{}: {replaced} {}, {missing} {}",
                self.t(T::StatusApplied),
                self.t(T::ReplacedWord),
                self.t(T::NoMatchWord)
            );
            if affiliates > 0 {
                self.status += &format!(", {affiliates} {}", self.t(T::AffiliatesSkippedWord));
            }
            if failed > 0 {
                self.status += &format!(", {}: {failed}", self.t(T::BatchFailed));
                self.show_error(last_error);
            }
            return;
        }
        let Some(db) = &self.db else { return };
        if db.is_affiliate(idx) {
            let message =
                format!("{}\n\n{}: {}", self.t(T::AffiliateNoReplace), self.t(T::UsesImageOf), db.affiliate_target_name(idx));
            self.show_error(message);
            return;
        }
        let title = format!("{}: {}", self.t(T::ReplaceImageDialog), self.rows[idx].name);
        let filters = self.image_filters();
        let Some(file) = self.platform.pick_open(&title, &filters) else { return };
        match self.replace_one_texture(idx, &file) {
            Ok(()) => {
                self.after_texture_edit(Some(idx));
                self.status = format!("{}: {}", self.t(T::StatusReplaced), self.rows[idx].name);
            }
            Err(e) => self.show_error(e),
        }
    }

    /// After textures of the database changed: rebuild the list and show `select` again (its preview changed).
    pub fn after_texture_edit(&mut self, select: Option<usize>) {
        self.dirty = true;
        self.rebuild_rows();
        self.rebuild_visible();
        if let Some(i) = select.filter(|&i| i < self.rows.len() && !self.rows[i].hidden) {
            self.select_entry(i);
        }
    }
}
