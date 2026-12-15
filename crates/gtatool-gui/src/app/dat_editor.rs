//! The text .dat editor's commands. Each edit goes through gtacore::data::dat, so comments, spacing and line endings
//! stay as they are (DECISIONS 46).
use super::*;

/// The files are single-byte; ImGui wants UTF-8. Bytes are shown as Latin-1.
pub fn latin1_to_utf8(s: &[u8]) -> String {
    s.iter().map(|&b| char::from(b)).collect()
}

pub fn utf8_to_latin1(s: &str) -> Result<Vec<u8>, String> {
    s.chars()
        .map(|c| u8::try_from(u32::from(c)).map_err(|_| "this character does not fit the single-byte game file".to_string()))
        .collect()
}

impl App {
    pub(crate) fn dat_adopt(&mut self, file: dat::File) {
        self.dat_file = file;
        self.dat_saved = self.dat_file.bytes();
        self.dat_undo.clear();
        self.dat_line = None;
        self.dat_section.clear();
        self.dat_typing = None;
    }

    pub fn dat_edit(&mut self, change: impl FnOnce(&mut dat::File) -> Result<(), String>) {
        let before = self.dat_file.bytes();
        if let Err(e) = change(&mut self.dat_file) {
            self.show_error(e);
            return;
        }
        if self.dat_file.bytes() == before {
            return;
        }
        self.dat_undo.push(before);
        if self.dat_undo.len() > 100 {
            self.dat_undo.remove(0);
        }
        self.dirty = self.dat_file.bytes() != self.dat_saved;
    }

    pub fn dat_undo_last(&mut self) {
        let Some(bytes) = self.dat_undo.last() else { return };
        match dat::parse(bytes, &self.dat_file.name) {
            Ok(file) => {
                self.dat_file = file;
                self.dat_undo.pop();
                self.dat_line = None;
                self.dirty = self.dat_file.bytes() != self.dat_saved;
            }
            Err(e) => self.show_error(e),
        }
    }

    pub fn dat_save(&mut self, target: &Path) {
        let data = self.dat_file.bytes();
        match keep_backup(target).and_then(|()| write_file(target, &data)) {
            Ok(()) => {
                if same_file(target, &self.path) {
                    self.dat_saved = data;
                    self.dirty = false;
                }
                self.status = format!("{}: {}", self.t(T::StatusSaved), display_name(target));
            }
            Err(e) => self.show_error(e),
        }
    }

    pub fn dat_export_csv(&mut self) {
        let filters = [FileFilter::new(self.t(T::FilterCsv), "*.csv")];
        let name = display_name(&self.path.with_extension("csv"));
        let title = self.t(T::DatExport);
        let Some(p) = self.platform.pick_save(title, &name, &filters, "csv") else { return };
        let result = if same_file(&p, &self.path) {
            Err("the CSV must not overwrite the open file".to_string())
        } else {
            write_file(&p, &dat::export_csv(&self.dat_file))
        };
        match result {
            Ok(()) => self.status = format!("{}: {}", self.t(T::StatusSaved), display_name(&p)),
            Err(e) => self.show_error(e),
        }
    }

    pub fn dat_import_csv(&mut self) {
        let filters = [FileFilter::new(self.t(T::FilterCsv), "*.csv"), FileFilter::new(self.t(T::FilterAny), "*.*")];
        let title = self.t(T::DatImport);
        let Some(p) = self.platform.pick_open(title, &filters) else { return };
        let mut summary = None;
        self.dat_edit(|file| {
            let result = dat::import_csv(file, &read_file(&p)?)?;
            *file = dat::parse(&result.bytes, &file.name)?;
            summary = Some(format!("CSV: {} / +{} / -{}", result.changed, result.added, result.deleted));
            Ok(())
        });
        if let Some(s) = summary {
            self.status = s;
        }
        self.dat_line = None;
    }
}
