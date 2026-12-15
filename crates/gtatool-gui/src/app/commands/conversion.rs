//! Converting the selected DFF between PC and mobile.
use super::*;

impl App {
    pub fn cmd_convert(&mut self, to_mobile: bool) {
        self.convert_entry = None;
        if !self.dff_selected() {
            let m = self.t(T::SelectDffFirst);
            self.show_error(m);
            return;
        }
        let (source, name) = match (self.kind, self.selection(), &self.archive) {
            (Kind::Img, Some(i), Some(archive)) => {
                self.convert_entry = Some(i);
                (img::exact_bytes(&archive.entries[i]), self.rows[i].name.clone())
            }
            _ => (self.file_bytes.clone(), self.document_name()),
        };
        self.converted = Some(if to_mobile { convert::pc_to_wdgl(&source) } else { convert::wdgl_to_pc(&source) });
        self.convert_to_mobile = to_mobile;
        self.convert_name = name;
        self.modal = ModalKind::Convert;
        self.open_requested = ModalKind::Convert;
    }

    pub fn save_converted(&mut self) {
        let Some(data) = self.converted.as_ref().filter(|c| c.ok).map(|c| c.data.clone()) else { return };
        let filters = [FileFilter::new("DFF model (*.dff)", "*.dff"), self.filter(T::FilterAny, "*.*")];
        let title = self.t(T::SaveConvertedDialog);
        let name = self.convert_name.clone();
        if let Some(p) = self.platform.pick_save(title, &name, &filters, "dff") {
            match write_file(&p, &data) {
                Ok(()) => self.status = format!("{}: {}", self.t(T::StatusSaved), display_name(&p)),
                Err(e) => self.show_error(e),
            }
        }
    }

    pub fn replace_with_converted(&mut self) {
        let Some(data) = self.converted.as_ref().filter(|c| c.ok).map(|c| c.data.clone()) else { return };
        let Some(idx) = self.convert_entry.filter(|&i| self.kind == Kind::Img && i < self.rows.len()) else { return };
        self.replace_entry(idx, data);
    }
}
