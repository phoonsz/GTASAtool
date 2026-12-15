//! PNG export and validation.
use super::*;

impl App {
    pub fn cmd_export_png(&mut self) {
        let Some(selected) = self.selection() else { return };
        if matches!(self.kind, Kind::Txd | Kind::TexDb) && self.marked.len() > 1 {
            let title = self.t(T::ExportFolderDialog);
            let Some(dir) = self.platform.pick_folder(title) else { return };
            if let Err(e) = create_dirs(&dir) {
                self.show_error(e);
                return;
            }
            let (mut done, mut failed) = (0, 0);
            for i in self.marked.clone() {
                let name = &self.rows[i].name;
                let image = if self.kind == Kind::Txd {
                    Ok(self.dictionary[i].image.clone())
                } else {
                    self.db.as_ref().ok_or_else(String::new).and_then(|db| db.decode(i))
                };
                let result = match image {
                    Ok(image) if is_safe_name(name) => self.platform.save_png(&dir.join(format!("{name}.png")), &image),
                    Ok(_) => Err("unsafe name".to_string()),
                    Err(e) => Err(e),
                };
                match result {
                    Ok(()) => done += 1,
                    Err(_) => failed += 1,
                }
            }
            self.status = format!("{}: {done}", self.t(T::StatusExported));
            if failed > 0 {
                self.status += &format!(", {}: {failed}", self.t(T::BatchFailed));
            }
            return;
        }
        if !self.preview_image.valid() {
            return;
        }
        let mut name = self.rows[selected].name.clone();
        if self.kind == Kind::Img {
            if let Some(tex) = self.sel_textures.get(self.sel_texture) {
                name = tex.name.clone();
            }
        }
        let filters = [FileFilter::new("PNG image (*.png)", "*.png"), self.filter(T::FilterAny, "*.*")];
        let title = self.t(T::ExportDialog);
        if let Some(p) = self.platform.pick_save(title, &format!("{name}.png"), &filters, "png") {
            match self.platform.save_png(&p, &self.preview_image) {
                Ok(()) => self.status = format!("{}: {}", self.t(T::StatusExported), display_name(&p)),
                Err(e) => self.show_error(e),
            }
        }
    }

    /// Every texture of the selected TXD entries as FOLDER/<texture>.png. TXDs often share names: an identical image is
    /// written once, a different one under a known name becomes <texture>__<txd>.png (then __2, __3...).
    pub fn cmd_export_txd_pngs(&mut self) {
        let Some(selected) = self.selection() else { return };
        let picked = if self.marked.is_empty() { vec![selected] } else { self.marked.clone().into_iter().collect() };
        let Some(archive) = &self.archive else { return };
        let dicts: Vec<(String, Vec<u8>)> = picked
            .iter()
            .filter_map(|&i| archive.entries.get(i))
            .filter_map(|e| {
                let (name, ext) = e.name.rsplit_once('.')?;
                ext.eq_ignore_ascii_case("txd").then(|| (name.to_string(), gtacore::archive::img::exact_bytes(e)))
            })
            .collect();
        if dicts.is_empty() {
            self.status = self.t(T::NoTxdSelected).to_string();
            return;
        }
        let title = self.t(T::ExportFolderDialog);
        let Some(dir) = self.platform.pick_folder(title) else { return };
        if let Err(e) = create_dirs(&dir) {
            self.show_error(e);
            return;
        }
        let (done, failed) = self.write_txd_pngs(&dicts, &dir);
        self.status = format!("{}: {done}", self.t(T::StatusExported));
        if failed > 0 {
            self.status += &format!(", {}: {failed}", self.t(T::BatchFailed));
        }
    }

    /// Writes the textures of the dictionaries (name, bytes) into `dir` as PNG; returns (written, failed).
    pub fn write_txd_pngs(&mut self, dicts: &[(String, Vec<u8>)], dir: &Path) -> (usize, usize) {
        let (mut done, mut failed) = (0, 0);
        // Lower case file name written in this run -> the image it holds.
        let mut written: std::collections::HashMap<String, (u32, u32, u32)> = Default::default();
        for (name, bytes) in dicts {
            let Ok(dict) = gtacore::texture::txd::read(bytes) else {
                failed += 1;
                continue;
            };
            for t in dict.textures.iter().filter(|t| t.image.valid()) {
                if !is_safe_name(&t.name) || !is_safe_name(name) {
                    failed += 1;
                    continue;
                }
                let image = (t.image.width, t.image.height, gtacore::texture::db::image_hash(&t.image));
                let mut file = t.name.clone();
                let mut n = 1;
                while written.get(&file.to_lowercase()).is_some_and(|&other| other != image) {
                    file = if n == 1 { format!("{}__{name}", t.name) } else { format!("{}__{name}__{n}", t.name) };
                    n += 1;
                }
                if written.contains_key(&file.to_lowercase()) {
                    continue; // the same image is already there
                }
                if self.platform.save_png(&dir.join(format!("{file}.png")), &t.image).is_ok() {
                    written.insert(file.to_lowercase(), image);
                    done += 1;
                } else {
                    failed += 1;
                }
            }
        }
        (done, failed)
    }

    pub fn cmd_validate(&mut self) {
        if !self.has_document() {
            return;
        }
        let title = self.document_name();
        let result = (|| -> Result<ops::Report, String> {
            match (self.kind, &self.archive, &self.db) {
                (Kind::Img, Some(archive), _) => {
                    if self.dirty {
                        let mut r = ops::validate_archive(&archive.build()?);
                        r.lines.insert(0, ops::Line { severity: Severity::Info, text: self.t(T::ValidatedEdited).to_string() });
                        Ok(r)
                    } else {
                        Ok(ops::validate_archive(&read_file(&self.path)?))
                    }
                }
                (Kind::TexDb, _, Some(db)) => {
                    let mut r = ops::Report::default();
                    for line in db.validation_summary().lines() {
                        r.add(Severity::Info, line);
                    }
                    Ok(r)
                }
                (Kind::Dff, ..) => Ok(ops::check_render_ware(&self.file_bytes)),
                _ => Ok(ops::check_render_ware(&read_file(&self.path)?)),
            }
        })();
        let report = result.unwrap_or_else(|e| {
            let mut r = ops::Report::default();
            r.add(Severity::Problem, e);
            r
        });
        self.show_report(title, report);
    }

    /// True when Tools > Convert applies: a DFF file, or a DFF entry of an archive.
    pub fn dff_selected(&self) -> bool {
        self.kind == Kind::Dff
            || (self.kind == Kind::Img && self.selection().is_some_and(|i| lower(&self.rows[i].name).ends_with(".dff")))
    }
}
