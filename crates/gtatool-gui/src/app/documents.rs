//! Opening documents, the entry list, selection and dropped files.
use super::*;
use gtacore::ops::{lower, Check};
use gtacore::texture::text::natural_compare;

/// Everything loaded from a file before the current document is touched.
#[derive(Default)]
struct Loaded {
    kind: Kind,
    archive: Option<img::Archive>,
    db: Option<TextureDatabase>,
    dictionary: Vec<txd::Texture>,
    bytes: Vec<u8>,
    dat: dat::File,
}

fn load(file: &Path) -> Result<Loaded, String> {
    let mut l = Loaded::default();
    match extension(file).as_str() {
        ".img" => {
            l.archive = Some(img::Archive::load(file)?);
            l.kind = Kind::Img;
        }
        ".txt" => {
            l.db = Some(TextureDatabase::open(file)?);
            l.kind = Kind::TexDb;
        }
        ".txd" => {
            l.bytes = read_file(file)?;
            l.dictionary = txd::read(&l.bytes)?.textures;
            l.kind = Kind::Txd;
        }
        ".dat" => {
            l.dat = dat::parse(&read_file(file)?, &display_name(file))?;
            l.kind = Kind::Dat;
        }
        ".col" => {
            l.bytes = read_file(file)?;
            l.kind = Kind::Col;
        }
        _ => {
            l.bytes = read_file(file)?;
            l.kind = Kind::Dff;
        }
    }
    Ok(l)
}

fn entry_row(e: &img::Entry) -> Row {
    let (check, why) = ops::check_entry(&e.name, &e.data);
    Row {
        name: e.name.clone(),
        kind: ops::kind_of(&e.name),
        bytes: img::exact_bytes(e).len() as u64,
        check,
        why,
        origin: gtacore::identify::file_origin(&e.name, &e.data).unwrap_or_default(),
        ..Row::default()
    }
}

impl App {
    pub fn guard_dirty(&mut self, proceed: impl FnOnce(&mut App) + 'static) {
        if !self.dirty {
            proceed(self);
            return;
        }
        let (title, text, yes) = (self.t(T::UnsavedTitle), self.t(T::UnsavedText), self.t(T::Discard));
        self.show_confirm(title, text, yes, proceed);
    }

    fn adopt_document(&mut self) {
        self.rebuild_rows();
        self.rebuild_visible();
        if let Some(&first) = self.visible.first() {
            self.select_only(first);
        }
    }

    pub fn open_path(&mut self, file: &Path) {
        if !matches!(extension(file).as_str(), ".img" | ".txt" | ".txd" | ".dff" | ".col" | ".dat") {
            let message = format!("{}: {}", self.t(T::UnsupportedFile), display_name(file));
            self.show_error(message);
            return;
        }
        let file = file.to_path_buf();
        self.guard_dirty(move |app| {
            if let Err(e) = app.open_now(file.clone()) {
                app.show_error(format!("{}: {e}", display_name(&file)));
            }
        });
    }

    fn open_now(&mut self, file: PathBuf) -> Result<(), String> {
        let l = load(&file)?;
        let mut summary = l.db.as_ref().map(TextureDatabase::validation_summary).unwrap_or_default();

        self.release_preview();
        self.kind = l.kind;
        self.path = file;
        self.dirty = false;
        self.archive = l.archive;
        self.file_bytes = l.bytes;
        self.dictionary = l.dictionary;
        self.db = l.db;
        self.reset_list_state();
        self.dat_adopt(l.dat);

        self.adopt_document();
        match self.kind {
            Kind::Img => {
                let problems = self.rows.iter().filter(|r| r.check == Check::Problem).count();
                let warnings = self.rows.iter().filter(|r| r.check == Check::Warning).count();
                summary = format!(
                    "{} {}, {problems} {}, {warnings} {}",
                    self.rows.len(),
                    self.t(T::Entries),
                    self.t(T::ProblemsWord),
                    self.t(T::WarningsWord)
                );
                if self.archive.as_ref().is_some_and(|a| a.layout_recovered) {
                    summary += &format!("  |  {}", self.t(T::LayoutRecovered));
                }
            }
            Kind::Txd => summary = format!("{} {}", self.rows.len(), self.t(T::TexturesWord)),
            Kind::Dff => {
                summary = match self.rows.first() {
                    Some(r) if r.check != Check::Ok => r.why.clone(),
                    _ => self.t(T::CheckOk).to_string(),
                }
            }
            Kind::Dat => summary = format!("{} {}", self.dat_file.data_lines(), self.t(T::DatRows)),
            Kind::Col => summary = self.sel_info.first().cloned().unwrap_or_default(),
            Kind::TexDb | Kind::None => {}
        }
        self.status = summary;
        Ok(())
    }

    /// Forgets the list, the selection and what the selection showed.
    pub(crate) fn reset_list_state(&mut self) {
        self.rows.clear();
        self.visible.clear();
        self.marked.clear();
        self.selected = None;
        self.anchor = None;
        self.sel_textures.clear();
        self.sel_texture_error.clear();
        self.sel_info.clear();
        self.sel_affiliates.clear();
        self.txd_users = TxdUsers::default();
        self.col_models.clear();
        self.search.clear();
        self.type_filter.clear();
        self.origin_filter.clear();
        self.sel_contents.clear();
        self.contents_search.clear();
        self.sort_column = None;
        self.sort_ascending = true;
    }

    pub fn rebuild_rows(&mut self) {
        let mut rows = Vec::new();
        match self.kind {
            Kind::Img => {
                if let Some(a) = &self.archive {
                    rows = a.entries.iter().map(entry_row).collect();
                }
            }
            Kind::Txd => {
                for tex in &self.dictionary {
                    rows.push(Row {
                        name: tex.name.clone(),
                        kind: format_name(tex.d3d_format),
                        alpha: self.t(if tex.has_alpha { T::Yes } else { T::No }).to_string(),
                        width: tex.image.width,
                        height: tex.image.height,
                        ..Row::default()
                    });
                }
            }
            Kind::Dff | Kind::Col => {
                let name = self.document_name();
                let (check, why) = ops::check_entry(&name, &self.file_bytes);
                rows.push(Row {
                    name,
                    kind: if self.kind == Kind::Col { "COL" } else { "DFF" }.to_string(),
                    bytes: self.file_bytes.len() as u64,
                    check,
                    why,
                    ..Row::default()
                });
            }
            Kind::TexDb => {
                if let Some(db) = &self.db {
                    for (i, e) in db.entries.iter().enumerate() {
                        let mut r = Row { name: e.name.clone(), hidden: e.deleted, ..Row::default() };
                        if !e.deleted {
                            r.width = db.width_of(i);
                            r.height = db.height_of(i);
                            r.alpha = db.alpha_mode_of(i).to_string();
                            if e.original_index.is_none() {
                                r.state = RowState::New;
                            } else if e.replacement.is_some() {
                                r.state = RowState::Modified;
                            } else if db.is_affiliate(i) {
                                r.state = RowState::Affiliate;
                            }
                        }
                        rows.push(r);
                    }
                }
            }
            Kind::Dat | Kind::None => {}
        }
        self.rows = rows;
    }

    pub fn refresh_entry_row(&mut self, index: usize) {
        if self.kind != Kind::Img {
            return;
        }
        let Some(e) = self.archive.as_ref().and_then(|a| a.entries.get(index)) else { return };
        let Some(row) = self.rows.get_mut(index) else { return };
        let state = row.state;
        *row = entry_row(e);
        row.state = state;
    }

    pub fn rebuild_visible(&mut self) {
        let needle = lower(&self.search);
        let suffix = match self.kind {
            Kind::Img if !self.type_filter.is_empty() => format!(".{}", self.type_filter),
            _ => String::new(),
        };
        let mut visible: Vec<usize> = (0..self.rows.len())
            .filter(|&i| !self.rows[i].hidden)
            .filter(|&i| suffix.is_empty() || lower(&self.rows[i].name).ends_with(&suffix))
            .filter(|&i| self.origin_filter.is_empty() || self.rows[i].origin == self.origin_filter)
            .filter(|&i| needle.is_empty() || lower(&self.rows[i].name).contains(&needle))
            .collect();

        // Display order only: entries, selection, batch actions and saved files keep the document order.
        if let Some(&col) = self.sort_column.and_then(|c| self.columns().get(c)) {
            let ascending = self.sort_ascending;
            let pixels = self.kind != Kind::Img;
            let by_type = matches!(self.kind, Kind::Img | Kind::Txd);
            let rows = &self.rows;
            // A stable sort: equal keys keep the document order, in both directions.
            visible.sort_by(|&a, &b| {
                let (ra, rb) = (&rows[a], &rows[b]);
                let order = match col {
                    ColumnId::Name => natural_compare(&ra.name, &rb.name),
                    ColumnId::Size => {
                        let size = |r: &Row| if pixels { u64::from(r.width) * u64::from(r.height) } else { r.bytes };
                        size(ra).cmp(&size(rb))
                    }
                    ColumnId::Type => {
                        let key = |r: &Row| lower(if by_type { &r.kind } else { &r.alpha });
                        natural_compare(&key(ra), &key(rb))
                    }
                    ColumnId::Check => (ra.check as i32).cmp(&(rb.check as i32)),
                    ColumnId::State => ra.state.cmp(&rb.state),
                };
                if ascending {
                    order
                } else {
                    order.reverse()
                }
            });
        }
        let shown: BTreeSet<usize> = visible.iter().copied().collect();
        self.marked.retain(|i| shown.contains(i));
        self.visible = visible;
    }

    pub fn show_texture(&mut self, index: usize) {
        let Some(tex) = self.sel_textures.get(index) else { return };
        self.sel_texture = index;
        let (image, source) = (tex.image.clone(), format!("{}  ({})", tex.name, format_name(tex.d3d_format)));
        self.set_preview(image, source);
    }

    pub fn select_entry(&mut self, index: usize) {
        if index >= self.rows.len() {
            return;
        }
        self.selected = Some(index);
        self.col_models.clear();
        self.col_index = 0;
        self.sel_textures.clear();
        self.sel_texture_error.clear();
        self.sel_texture = 0;
        self.sel_info.clear();
        self.sel_contents.clear();
        self.contents_search.clear();
        self.sel_affiliates.clear();
        self.txd_users = TxdUsers::default();
        self.release_preview();

        match self.kind {
            Kind::Img => {
                let Some(e) = self.archive.as_ref().and_then(|a| a.entries.get(index)) else { return };
                let name = e.name.clone();
                let l = lower(&name);
                let bytes = img::exact_bytes(e);
                if l.ends_with(".txd") {
                    match txd::read(&bytes) {
                        Ok(dict) => self.sel_textures = dict.textures,
                        Err(e) => self.sel_texture_error = e,
                    }
                    if !self.sel_textures.is_empty() {
                        self.show_texture(0);
                    }
                    self.find_txd_users(&name);
                } else if l.ends_with(".col") {
                    self.load_collision(&bytes);
                } else if l.ends_with(".ifp") || l.ends_with(".ipl") {
                    self.sel_contents = gtacore::identify::contents(&name, &bytes);
                } else if l.ends_with(".dff") {
                    self.sel_info = describe_dff(&bytes);
                    self.load_model(&bytes);
                    let path = self.path.clone();
                    self.resolve_model_textures(&name, &path);
                }
            }
            Kind::Txd => {
                let Some(tex) = self.dictionary.get(index) else { return };
                self.txd_rename = tex.name.clone();
                let (image, source) = (tex.image.clone(), format!("{}  ({})", tex.name, format_name(tex.d3d_format)));
                self.set_preview(image, source);
            }
            Kind::Col => {
                let bytes = std::mem::take(&mut self.file_bytes);
                self.load_collision(&bytes);
                self.file_bytes = bytes;
            }
            Kind::Dff => {
                let bytes = std::mem::take(&mut self.file_bytes);
                self.sel_info = describe_dff(&bytes);
                self.load_model(&bytes);
                self.file_bytes = bytes;
                let (name, path) = (self.document_name(), self.path.clone());
                self.resolve_model_textures(&name, &path);
            }
            Kind::TexDb => {
                let Some(db) = &self.db else { return };
                self.sel_affiliates = db.affiliates_of(index);
                match db.decode_described(index) {
                    Ok((image, source)) => self.set_preview(image, source),
                    Err(e) => self.preview_source = format!("{}: {e}", self.t(T::PreviewUnavailable)),
                }
            }
            Kind::Dat | Kind::None => {}
        }
    }

    pub fn select_only(&mut self, index: usize) {
        self.marked.clear();
        self.marked.insert(index);
        self.anchor = Some(index);
        self.select_entry(index);
    }

    pub fn select_all_visible(&mut self) {
        let Some(&first) = self.visible.first() else { return };
        self.marked = self.visible.iter().copied().collect();
        self.anchor = Some(first);
        if self.selected.is_none_or(|s| !self.marked.contains(&s)) {
            self.select_entry(first);
        }
    }

    /// Plain click = only this row, Ctrl = toggle, Shift = range from the anchor.
    pub fn handle_row_click(&mut self, index: usize, ctrl: bool, shift: bool) {
        if let (true, Some(anchor)) = (shift, self.anchor) {
            let a = self.visible.iter().position(|&v| v == anchor);
            let b = self.visible.iter().position(|&v| v == index);
            if let (Some(a), Some(b)) = (a, b) {
                if !ctrl {
                    self.marked.clear();
                }
                self.marked.extend(self.visible[a.min(b)..=a.max(b)].iter().copied());
                self.select_entry(index);
                return;
            }
        }
        if ctrl {
            if !self.marked.remove(&index) {
                self.marked.insert(index);
            }
            self.anchor = Some(index);
            self.select_entry(index);
            return;
        }
        self.select_only(index);
    }

    pub fn go_to(&mut self, index: usize) {
        if index >= self.rows.len() {
            return;
        }
        if !self.visible.contains(&index) {
            self.search.clear();
            self.type_filter.clear();
            self.origin_filter.clear();
            self.rebuild_visible();
        }
        self.select_only(index);
        self.scroll_to_selected = true;
    }

    pub(crate) fn handle_drops(&mut self, files: &[PathBuf]) {
        if files.is_empty() || self.modal != ModalKind::None {
            return;
        }
        for f in files {
            let e = extension(f);
            if e == ".img" || e == ".txt" || (e == ".dat" && self.kind != Kind::Img) {
                self.open_path(f);
                return;
            }
        }
        if self.kind == Kind::Img {
            self.begin_img_batch(files);
            return;
        }
        if self.kind == Kind::TexDb {
            let txds: Vec<PathBuf> = files.iter().filter(|f| extension(f) == ".txd").cloned().collect();
            if !txds.is_empty() {
                self.begin_txd_import(&txds);
            } else if files.iter().any(|f| ops::is_image_file(f)) {
                self.begin_image_batch(files);
            } else {
                self.status = self.t(T::NoImageFiles).to_string();
            }
            return;
        }
        for f in files {
            if matches!(extension(f).as_str(), ".dff" | ".txd" | ".col") {
                self.open_path(f);
                return;
            }
        }
        let message = self.t(T::UnsupportedFile);
        self.show_error(message);
    }
}
