//! State of the window and the App object. The files in `app/` hold the logic (documents, commands), `views/` the
//! drawing.
mod batch;
mod commands;
mod dat_editor;
mod documents;
mod model;
mod settings;
mod texture_names;

pub use texture_names::RenameState;
pub use dat_editor::{latin1_to_utf8, utf8_to_latin1};
pub use model::start_camera;
pub use settings::Settings;

use crate::platform::{FileFilter, Platform};
use crate::text::{tr, Language, T};
use gtacore::archive::img;
use gtacore::data::dat;
use gtacore::model::{colmesh, convert, mesh};
use gtacore::texture::db::{StoreAs, TextureDatabase};
use gtacore::texture::{lookup, picture::Picture, txd, ImageRGBA};
use gtacore::ops;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

mod util;
pub use util::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Kind {
    #[default]
    None,
    Img,
    Txd,
    Dff,
    TexDb,
    Col,
    Dat,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Default)]
pub enum RowState {
    #[default]
    Original,
    Modified,
    New,
    Affiliate,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ColumnId {
    Name,
    Size,
    Type,
    Check,
    State,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum ModalKind {
    #[default]
    None,
    Error,
    Confirm,
    Report,
    Batch,
    Convert,
    Properties,
    /// Extract with TXD entries selected: files or PNG images.
    ExtractChoice,
    /// Batch DFF conversion: target and output.
    ConvertDffs,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum BatchMode {
    #[default]
    None,
    ImgFiles,
    TxdImport,
    ImageFiles,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Default)]
pub enum BatchState {
    Replace,
    #[default]
    New,
    Blocked,
    Identical,
    Affiliate,
    SizeDiffers,
    Duplicate,
    ViaAffiliate,
}

/// One line of the list. Its index is the index into the open document.
#[derive(Clone, Debug)]
pub struct Row {
    pub name: String,
    /// IMG: DFF, TXD, COL ...  TXD: stored format.
    pub kind: String,
    /// Textures only.
    pub alpha: String,
    /// IMG, DFF: exact size of the data.
    pub bytes: u64,
    pub width: u32,
    pub height: u32,
    pub state: RowState,
    pub check: ops::Check,
    /// Explanation of a Warning / Problem check.
    pub why: String,
    /// Deleted database entries.
    pub hidden: bool,
    /// IMG: which version's format the entry is in (identify::file_origin), empty when it has none.
    pub origin: &'static str,
}

impl Default for Row {
    fn default() -> Self {
        Row {
            name: String::new(),
            kind: String::new(),
            alpha: String::new(),
            bytes: 0,
            width: 0,
            height: 0,
            state: RowState::Original,
            check: ops::Check::Ok,
            why: String::new(),
            hidden: false,
            origin: "",
        }
    }
}

/// A TXD entry of an IMG: which models use it and which dictionaries hang off it. Each name comes with its index in the
/// open archive, None when the archive does not hold it.
#[derive(Clone, Debug, Default)]
pub struct TxdUsers {
    pub models: Vec<(String, Option<usize>)>,
    pub children: Vec<(String, Option<usize>)>,
    pub parent: Option<(String, Option<usize>)>,
    /// False: no IDE file was read, and `models` is only the model of the same name.
    pub from_ide: bool,
    pub note: String,
}

/// What the checkboxes of the bulk dialog act on.
#[derive(Clone, Debug)]
pub struct BatchItem {
    /// Archive entry / texture name.
    pub name: String,
    pub size_text: String,
    /// The size the Size column sorts by: bytes, or width x height in pixels.
    pub sort_size: u64,
    /// What the conversion did to this file (shown under the name), empty when nothing was done.
    pub action: String,
    /// Conversion warnings: shown in the tooltip, they do not block the file.
    pub notes: Vec<String>,
    /// Tooltip on the name.
    pub tip: String,
    pub state: BatchState,
    pub include: bool,
    /// False: cannot be applied (blocked, identical, affiliate ...).
    pub selectable: bool,
    // BatchMode::ImgFiles
    pub path: PathBuf,
    pub data: Vec<u8>,
    /// Checked as the archive wants them.
    pub problems: Vec<String>,
    /// The same, with a changed top-level chunk count allowed.
    pub problems_structure: Vec<String>,
    /// The entry / texture that gets replaced; None = a new one.
    pub existing: Option<usize>,
    // BatchMode::ImageFiles
    /// Texture that gets replaced (differs from name for a file named like an affiliate).
    pub target_name: String,
    pub via_affiliate: bool,
    // BatchMode::TxdImport
    pub image: Picture,
    /// Row properties chosen in the Properties editor (key -> value; an absent key is not set).
    pub props: BTreeMap<String, String>,
    /// Keys the editor changed for this texture. Applied on OK: a key absent from props is removed.
    pub prop_edits: BTreeSet<String>,
    /// Storage format written for this texture (Auto = the platform default).
    pub store_as: StoreAs,
    pub current_width: u32,
    pub current_height: u32,
    pub size_differs: bool,
}

impl Default for BatchItem {
    fn default() -> Self {
        BatchItem {
            name: String::new(),
            size_text: String::new(),
            sort_size: 0,
            action: String::new(),
            notes: Vec::new(),
            tip: String::new(),
            state: BatchState::New,
            include: true,
            selectable: true,
            path: PathBuf::new(),
            data: Vec::new(),
            problems: Vec::new(),
            problems_structure: Vec::new(),
            existing: None,
            target_name: String::new(),
            via_affiliate: false,
            image: Picture::default(),
            props: BTreeMap::new(),
            prop_edits: BTreeSet::new(),
            store_as: StoreAs::Auto,
            current_width: 0,
            current_height: 0,
            size_differs: false,
        }
    }
}

pub type Task = Box<dyn FnOnce(&mut App)>;

pub struct App {
    pub platform: Box<dyn Platform>,
    pub renames: RenameState,
    pub language: Language,
    pub settings: Settings,
    pub status: String,
    pub quit: bool,

    // ---- the open document ----
    pub kind: Kind,
    pub path: PathBuf,
    pub dirty: bool,
    /// Kind::Img
    pub archive: Option<img::Archive>,
    /// Kind::Dff, Kind::Txd, Kind::Col
    pub file_bytes: Vec<u8>,
    /// Kind::Txd
    pub dictionary: Vec<txd::Texture>,
    /// Kind::TexDb
    pub db: Option<TextureDatabase>,
    /// Same indices as the document's entries.
    pub rows: Vec<Row>,
    /// Entry indices in display order.
    pub visible: Vec<usize>,
    /// Selected for actions.
    pub marked: BTreeSet<usize>,
    /// Entry shown in the preview and the properties.
    pub selected: Option<usize>,
    pub anchor: Option<usize>,
    pub search: String,
    /// IMG list: only entries with this extension ("dff", "col", ...); empty shows all.
    /// Kind::Txd: the name being typed for the selected texture.
    pub txd_rename: String,
    pub type_filter: String,
    pub origin_filter: String,
    /// Selected IFP or IPL entry: one line per animation or placed object, and the text that narrows them.
    pub sel_contents: Vec<String>,
    pub contents_search: String,
    /// Index into columns(), None = document order.
    pub sort_column: Option<usize>,
    pub sort_ascending: bool,
    pub scroll_to_selected: bool,

    // ---- what the selected entry shows ----
    /// IMG entry that is a TXD.
    pub sel_textures: Vec<txd::Texture>,
    pub sel_texture_error: String,
    pub sel_texture: usize,
    /// DFF: RenderWare and WDGL findings.
    pub sel_info: Vec<String>,
    /// TexDb
    pub sel_affiliates: Vec<usize>,
    /// IMG entry that is a TXD: the models and dictionaries that use it.
    pub txd_users: TxdUsers,
    pub preview_image: ImageRGBA,
    pub preview_texture: usize,
    pub preview_source: String,
    pub fit_preview: bool,
    pub zoom: f32,

    // 3D view of the selected DFF
    pub model: mesh::Model,
    pub have_model: bool,
    pub model_error: String,
    pub model_id: u64,
    pub model_counter: u64,
    pub camera: mesh::Camera,
    pub model_textures: mesh::TextureSet,
    /// Textures switched off in the viewer, kept here to switch them on again.
    pub textures_off: mesh::TextureSet,
    /// The paint combinations carcols.dat gives the open model, and the one in use (None: the file's own colours).
    pub paints: Vec<gtacore::data::carcols::Combination>,
    pub paint: Option<usize>,
    /// The material colours as the file has them, one list per part.
    pub unpainted: Vec<Vec<[u8; 4]>>,
    /// IDE files the user added, on top of the game's data folder.
    pub ide_files: Vec<PathBuf>,
    /// Archives the user added that may hold TXDs.
    pub txd_imgs: Vec<PathBuf>,
    pub model_uses: Vec<lookup::TextureUse>,
    /// Shown above the texture list; starts with "WARNING: " when the TXD is missing.
    pub txd_status: String,
    /// The open DFF's file name, to resolve again when the sources change.
    pub model_doc_name: String,
    /// The file or IMG the DFF was opened from.
    pub model_lookup_path: PathBuf,
    /// Built from the game data folder and ide_files; reset when they change.
    pub ide_cache: Option<(PathBuf, lookup::IdeMap)>,
    /// Kind::Col: every collision model of the file.
    pub col_models: Vec<colmesh::Entry>,
    pub col_index: usize,
    pub col_warnings: Vec<String>,
    /// Software path only; the GPU path's texture belongs to the platform.
    pub view_texture: usize,
    /// DFF parts list: one flag per model part.
    pub part_shown: Vec<u8>,
    /// DFF viewer: off draws the raw geometry with no texture.
    pub show_textures: bool,
    /// Convert DFFs window: skinned models as native geometry.
    pub batch_native: bool,
    /// Convert DFFs window: mobile (true) or PC.
    pub batch_to_mobile: bool,
    /// Extract window: DFF form (0 as stored, 1 PC, 2 mobile/PS3) and whether TXDs become PNG images.
    pub extract_dff: u8,
    pub extract_png: bool,
    pub extract_all: bool,
    pub extract_has_dff: bool,
    pub extract_has_txd: bool,
    /// Convert DFFs window: into a new IMG (true) or a folder.
    pub batch_into_img: bool,
    /// Convert DFFs window: the DFF files picked; empty converts the open IMG's DFFs.
    pub batch_files: Vec<PathBuf>,
    /// What view_texture shows; it is only redrawn when this changes.
    pub view_options: Option<mesh::RenderOptions>,
    pub view_model_id: u64,
    pub view_textured: bool,
    pub used_gpu: bool,
    /// Textures to destroy at the start of the next frame.
    pub graveyard: Vec<usize>,

    // ---- Kind::Dat: the text .dat editor ----
    pub dat_file: dat::File,
    /// Bytes on disk; dirty = they differ.
    pub dat_saved: Vec<u8>,
    /// Bytes before each edit.
    pub dat_undo: Vec<Vec<u8>>,
    pub dat_line: Option<usize>,
    /// Section filter, empty = all.
    pub dat_section: String,
    pub dat_scroll_to_line: bool,
    /// The cell being typed in: (line, column, text).
    pub dat_typing: Option<(usize, usize, String)>,

    // ---- queued work ----
    pub deferred: Vec<Task>,
    pub pending_open: Vec<PathBuf>,
    pub pending_drops: Vec<Vec<PathBuf>>,

    // ---- modals ----
    pub modal: ModalKind,
    pub open_requested: ModalKind,
    pub modal_title: String,
    pub modal_text: String,
    pub on_yes: Option<Task>,
    pub yes_label: String,
    /// A tick box the question shows under its text (label, value); None for none.
    pub modal_option: Option<(String, bool)>,
    pub report: ops::Report,
    pub batch_mode: BatchMode,
    pub batch: Vec<BatchItem>,
    pub batch_ignored: usize,
    pub batch_allow_structure: bool,
    pub batch_force: bool,
    pub batch_allow_resize: bool,
    /// (path and entry count, verdict) of the open archive: judging it anew every frame would be slow.
    pub archive_origin: Option<(String, &'static str)>,
    pub batch_source: String,
    pub apply_batch_requested: bool,
    // DFF conversion window
    pub converted: Option<convert::Result>,
    pub convert_to_mobile: bool,
    pub convert_name: String,
    pub convert_entry: Option<usize>,

    // ---- property editor ----
    pub props_values: BTreeMap<String, String>,
    pub props_title: String,
    /// Texture indices, or batch lines when props_for_batch is set.
    pub props_lines: Vec<usize>,
    /// Several targets: only the keys in props_touched are written.
    pub props_multi: bool,
    pub props_touched: BTreeSet<String>,
    pub props_for_batch: bool,
    pub props_open_pending: bool,
}

impl App {
    pub fn new(platform: Box<dyn Platform>) -> App {
        let mut app = App {
            platform,
            language: Language::English,
            settings: Settings::default(),
            status: String::new(),
            quit: false,
            kind: Kind::None,
            path: PathBuf::new(),
            dirty: false,
            renames: RenameState::default(),
            archive: None,
            file_bytes: Vec::new(),
            dictionary: Vec::new(),
            db: None,
            rows: Vec::new(),
            visible: Vec::new(),
            marked: BTreeSet::new(),
            selected: None,
            anchor: None,
            search: String::new(),
            txd_rename: String::new(),
            type_filter: String::new(),
            origin_filter: String::new(),
            sel_contents: Vec::new(),
            contents_search: String::new(),
            sort_column: None,
            sort_ascending: true,
            scroll_to_selected: false,
            sel_textures: Vec::new(),
            sel_texture_error: String::new(),
            sel_texture: 0,
            sel_info: Vec::new(),
            sel_affiliates: Vec::new(),
            txd_users: TxdUsers::default(),
            preview_image: ImageRGBA::default(),
            preview_texture: 0,
            preview_source: String::new(),
            fit_preview: true,
            zoom: 1.0,
            model: mesh::Model::default(),
            have_model: false,
            model_error: String::new(),
            model_id: 0,
            model_counter: 0,
            camera: mesh::Camera::default(),
            model_textures: mesh::TextureSet::new(),
            textures_off: mesh::TextureSet::new(),
            paints: Vec::new(),
            paint: None,
            unpainted: Vec::new(),
            ide_files: Vec::new(),
            txd_imgs: Vec::new(),
            model_uses: Vec::new(),
            txd_status: String::new(),
            model_doc_name: String::new(),
            model_lookup_path: PathBuf::new(),
            ide_cache: None,
            col_models: Vec::new(),
            col_index: 0,
            col_warnings: Vec::new(),
            view_texture: 0,
            part_shown: Vec::new(),
            show_textures: true,
            batch_native: false,
            batch_to_mobile: true,
            extract_dff: 0,
            extract_png: false,
            extract_all: false,
            extract_has_dff: false,
            extract_has_txd: false,
            batch_into_img: false,
            batch_files: Vec::new(),
            view_options: None,
            view_model_id: 0,
            view_textured: true,
            used_gpu: false,
            graveyard: Vec::new(),
            dat_file: dat::File::default(),
            dat_saved: Vec::new(),
            dat_undo: Vec::new(),
            dat_line: None,
            dat_section: String::new(),
            dat_scroll_to_line: false,
            dat_typing: None,
            deferred: Vec::new(),
            pending_open: Vec::new(),
            pending_drops: Vec::new(),
            modal: ModalKind::None,
            open_requested: ModalKind::None,
            modal_title: String::new(),
            modal_text: String::new(),
            on_yes: None,
            yes_label: String::new(),
            modal_option: None,
            report: ops::Report::default(),
            batch_mode: BatchMode::None,
            batch: Vec::new(),
            batch_ignored: 0,
            batch_allow_structure: false,
            batch_force: false,
            batch_allow_resize: false,
            archive_origin: None,
            batch_source: String::new(),
            apply_batch_requested: false,
            converted: None,
            convert_to_mobile: false,
            convert_name: String::new(),
            convert_entry: None,
            props_values: BTreeMap::new(),
            props_title: String::new(),
            props_lines: Vec::new(),
            props_multi: false,
            props_touched: BTreeSet::new(),
            props_for_batch: false,
            props_open_pending: false,
        };
        app.status = app.t(T::StatusOpenHint).to_string();
        app
    }

    /// One frame of UI. Call between NewFrame and Render.
    pub fn frame(&mut self) {
        self.flush_queues();
        self.handle_shortcuts();
        self.draw_main();
        self.draw_modals();
    }

    // These three can be called from window messages: they only queue work for the next frame().
    pub fn open(&mut self, file: PathBuf) {
        self.pending_open.push(file);
    }
    pub fn drop_files(&mut self, files: Vec<PathBuf>) {
        self.pending_drops.push(files);
    }
    pub fn request_close(&mut self) {
        self.guard_dirty(|app| app.quit = true);
    }

    pub fn window_title(&self) -> String {
        let mut title = String::from("GTASAtool");
        if self.has_document() {
            title += &format!(" - {}{}", self.document_name(), if self.dirty { " *" } else { "" });
        }
        title
    }

    /// Releases the textures. Call before the graphics device goes away.
    pub fn shutdown(&mut self) {
        self.release_preview();
        for id in std::mem::take(&mut self.graveyard) {
            self.platform.destroy_texture(id);
        }
    }

    pub fn t(&self, id: T) -> &'static str {
        tr(self.language, id)
    }

    pub fn defer(&mut self, f: impl FnOnce(&mut App) + 'static) {
        self.deferred.push(Box::new(f));
    }

    fn flush_queues(&mut self) {
        for id in std::mem::take(&mut self.graveyard) {
            self.platform.destroy_texture(id);
        }
        if std::mem::take(&mut self.apply_batch_requested) {
            self.apply_batch();
        }
        for p in std::mem::take(&mut self.pending_open) {
            self.open_path(&p);
        }
        for d in std::mem::take(&mut self.pending_drops) {
            self.handle_drops(&d);
        }
        for f in std::mem::take(&mut self.deferred) {
            f(self);
        }
    }

    pub fn show_error(&mut self, message: impl Into<String>) {
        self.modal_title = self.t(T::ErrorTitle).to_string();
        self.modal_text = message.into();
        self.on_yes = None;
        self.modal = ModalKind::Error;
        self.open_requested = ModalKind::Error;
    }

    pub fn show_confirm(&mut self, title: &str, text: impl Into<String>, yes: &str, on_yes: impl FnOnce(&mut App) + 'static) {
        self.modal_title = title.to_string();
        self.modal_text = text.into();
        self.yes_label = yes.to_string();
        self.on_yes = Some(Box::new(on_yes));
        self.modal_option = None;
        self.modal = ModalKind::Confirm;
        self.open_requested = ModalKind::Confirm;
    }

    pub fn show_report(&mut self, title: String, report: ops::Report) {
        self.modal_title = title;
        self.report = report;
        self.modal = ModalKind::Report;
        self.open_requested = ModalKind::Report;
    }

    pub fn has_document(&self) -> bool {
        self.kind != Kind::None
    }

    pub fn document_name(&self) -> String {
        display_name(&self.path)
    }

    /// The selected row, when there is one.
    pub fn selection(&self) -> Option<usize> {
        self.selected.filter(|&i| self.has_document() && i < self.rows.len())
    }

    pub fn targets(&self) -> Vec<usize> {
        if self.marked.len() > 1 {
            return self.marked.iter().copied().collect();
        }
        match self.selected {
            Some(i) if i < self.rows.len() => vec![i],
            _ => Vec::new(),
        }
    }

    pub fn columns(&self) -> &'static [ColumnId] {
        use ColumnId::*;
        match self.kind {
            Kind::Img => &[Name, Size, Type, Check, State],
            Kind::Dff | Kind::Col => &[Name, Size, Check],
            _ => &[Name, Size, Type, State],
        }
    }

    pub fn column_name(&self, column: ColumnId) -> &'static str {
        match column {
            ColumnId::Name => self.t(T::ColName),
            ColumnId::Size => self.t(T::ColSize),
            ColumnId::Type => self.t(match self.kind {
                Kind::Img => T::ColType,
                Kind::Txd => T::ColFormat,
                _ => T::ColAlpha,
            }),
            ColumnId::Check => self.t(T::ColCheck),
            ColumnId::State => self.t(T::ColState),
        }
    }
}
