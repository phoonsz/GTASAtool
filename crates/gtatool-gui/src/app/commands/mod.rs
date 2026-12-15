//! Menu commands: open, save, replace, extract, convert, validate.
use super::*;
use gtacore::ops::{lower, Severity};
use gtacore::texture::{txd, txd_edit::Editor};

mod textures;
mod entries;
mod export;
mod conversion;

const IMAGE_PATTERN: &str = "*.png;*.jpg;*.jpeg;*.bmp";

/// Every DFF of an archive as (name, exact bytes).
fn dff_entries(a: &img::Archive) -> Vec<(String, Vec<u8>)> {
    a.entries.iter().filter(|e| lower(&e.name).ends_with(".dff")).map(|e| (e.name.clone(), img::exact_bytes(e))).collect()
}

impl App {
    fn filter(&self, label: T, pattern: &str) -> FileFilter {
        FileFilter::new(self.t(label), pattern)
    }

    fn image_filters(&self) -> [FileFilter; 2] {
        [self.filter(T::FilterImages, IMAGE_PATTERN), self.filter(T::FilterAny, "*.*")]
    }

    fn prepare_options(&self) -> convert::PrepareOptions {
        convert::PrepareOptions { skinned_to_native: self.batch_native, ..Default::default() }
    }

    pub fn cmd_open(&mut self) {
        let filters = [
            self.filter(T::FilterAll, "*.img;*.txt;*.txd;*.dff;*.dat"),
            self.filter(T::FilterDat, "*.dat"),
            self.filter(T::FilterImg, "*.img"),
            self.filter(T::FilterTexDb, "*.txt"),
            self.filter(T::FilterRw, "*.dff;*.txd"),
            self.filter(T::FilterAny, "*.*"),
        ];
        let title = self.t(T::OpenDialog);
        if let Some(p) = self.platform.pick_open(title, &filters) {
            self.open_path(&p);
        }
    }

    pub fn cmd_close(&mut self) {
        self.guard_dirty(|app| {
            app.release_preview();
            app.kind = Kind::None;
            app.path = PathBuf::new();
            app.archive = None;
            app.file_bytes.clear();
            app.dictionary.clear();
            app.db = None;
            app.reset_list_state();
            app.dirty = false;
            app.status = app.t(T::StatusOpenHint).to_string();
        });
    }

    /// Selects the row called `name` again (after the list was rebuilt), or the first one.
    fn reselect(&mut self, name: &str) {
        self.marked.clear();
        self.selected = None;
        self.anchor = None;
        if let Some(i) = self.rows.iter().position(|r| r.name == name) {
            self.select_only(i);
            self.scroll_to_selected = true;
        }
        if self.selected.is_none() {
            if let Some(&first) = self.visible.first() {
                self.select_only(first);
            }
        }
    }

    fn selected_name(&self) -> String {
        self.selected.and_then(|i| self.rows.get(i)).map(|r| r.name.clone()).unwrap_or_default()
    }

    fn write_archive(&mut self, target: PathBuf) {
        let Some(archive) = &self.archive else { return };
        let mut warning = String::new();
        if archive.unlisted_sectors > 0 {
            warning += &format!("{} {}", archive.unlisted_sectors, self.t(T::UnlistedText));
        }
        if archive.layout_recovered {
            if !warning.is_empty() {
                warning += "\n\n";
            }
            warning += self.t(T::RecoveredText);
        }
        if warning.is_empty() {
            self.write_archive_now(&target);
        } else {
            let (title, yes) = (self.t(T::SaveWarningTitle), self.t(T::SaveAnyway));
            self.show_confirm(title, warning, yes, move |app| app.write_archive_now(&target));
        }
    }

    fn write_archive_now(&mut self, target: &Path) {
        let result = (|| -> Result<(), String> {
            let Some(archive) = &self.archive else { return Ok(()) };
            let blob = archive.build()?;
            keep_backup(target)?;
            write_file(target, &blob)?;
            self.dirty = false;
            self.status = format!("{}: {}", self.t(T::StatusSaved), display_name(target));
            if same_file(target, &self.path) {
                // Load it again from disk: states are "original" again.
                let keep = self.selected_name();
                self.archive = Some(img::Archive::load(&self.path)?);
                self.rebuild_rows();
                self.rebuild_visible();
                self.reselect(&keep);
            }
            Ok(())
        })();
        if let Err(e) = result {
            self.show_error(e);
        }
    }

    pub fn cmd_save(&mut self) {
        if !self.has_document() {
            return;
        }
        if !matches!(self.kind, Kind::Dat | Kind::Img | Kind::TexDb | Kind::Txd) {
            return;
        }
        if !self.dirty {
            self.status = self.t(T::NothingToSave).to_string();
            return;
        }
        match self.kind {
            Kind::Dat => self.dat_save(&self.path.clone()),
            Kind::Img => self.write_archive(self.path.clone()),
            Kind::Txd => self.write_txd(&self.path.clone()),
            _ => {
                let Some(db) = &self.db else { return };
                let result = db.save_in_place(true).and_then(|()| TextureDatabase::open(&self.path));
                match result {
                    Ok(fresh) => {
                        let keep = self.selected_name();
                        self.db = Some(fresh);
                        self.dirty = false;
                        self.selected = None;
                        self.marked.clear();
                        self.rebuild_rows();
                        self.rebuild_visible();
                        self.reselect(&keep);
                        self.status = self.t(T::StatusSavedBak).to_string();
                    }
                    Err(e) => self.show_error(e),
                }
            }
        }
    }

    pub fn cmd_save_as(&mut self) {
        let title = self.t(T::SaveAsDialog);
        let name = self.document_name();
        match self.kind {
            Kind::Dat => {
                let filters = [self.filter(T::FilterDat, "*.dat"), self.filter(T::FilterAny, "*.*")];
                if let Some(p) = self.platform.pick_save(title, &name, &filters, "dat") {
                    self.dat_save(&p);
                }
            }
            Kind::Img => {
                let filters = [self.filter(T::FilterImg, "*.img"), self.filter(T::FilterAny, "*.*")];
                if let Some(p) = self.platform.pick_save(title, &name, &filters, "img") {
                    self.write_archive(p);
                }
            }
            Kind::Txd => {
                let filters = [FileFilter::new("*.txd", "*.txd"), self.filter(T::FilterAny, "*.*")];
                if let Some(p) = self.platform.pick_save(title, &name, &filters, "txd") {
                    self.write_txd(&p);
                }
            }
            Kind::TexDb => {
                let folder_title = self.t(T::FolderDialog);
                let Some(dir) = self.platform.pick_folder(folder_title) else { return };
                let Some(db) = &self.db else { return };
                match create_dirs(&dir).and_then(|()| db.save_as(&dir)) {
                    Ok(()) => {
                        self.dirty = false;
                        self.status = format!("{}: {}", self.t(T::StatusSaved), dir.display());
                    }
                    Err(e) => self.show_error(e),
                }
            }
            _ => {}
        }
    }

}
