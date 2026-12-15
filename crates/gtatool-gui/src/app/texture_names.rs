//! Renaming the textures a model asks for.
use super::*;
use gtacore::model::rename::rename_textures;

#[derive(Default)]
pub struct RenameState {
    /// The texture names of the model shown, being edited: (model id, [(old, new)]).
    pub names: (u64, Vec<(String, String)>),
}

impl App {
    /// Applies the edited names to the DFF: an entry of the open archive, or a new file for a loose model.
    pub fn apply_texture_renames(&mut self) {
        let renames: Vec<(String, String)> =
            self.renames.names.1.iter().filter(|(old, new)| !old.eq_ignore_ascii_case(new)).cloned().collect();
        if renames.is_empty() {
            self.status = "No texture name was changed.".into();
            return;
        }
        match (self.kind, self.selection()) {
            (Kind::Img, Some(i)) => {
                let Some(a) = &self.archive else { return };
                match rename_textures(&img::exact_bytes(&a.entries[i]), &renames) {
                    Ok(data) => self.replace_entry(i, data),
                    Err(e) => self.show_error(e),
                }
            }
            (Kind::Dff, _) => match rename_textures(&self.file_bytes, &renames) {
                Ok(data) => {
                    let filters = [FileFilter::new("DFF model (*.dff)", "*.dff")];
                    let name = self.document_name();
                    let Some(p) = self.platform.pick_save("Save the renamed model", &name, &filters, "dff") else { return };
                    match keep_backup(&p).and_then(|()| write_file(&p, &data)) {
                        Ok(()) => self.open_path(&p),
                        Err(e) => self.show_error(e),
                    }
                }
                Err(e) => self.show_error(e),
            },
            _ => {}
        }
    }
}
