//! Shortcuts, the menu bar, the main window layout and the status line.
// Derived from MobileTexDBEditor by rod1onov98, https://github.com/rod1onov98/MobileTexDBEditor
// Copyright (c) 2026 rod1onov98, MIT License: see crates/gtatool-gui/LICENSE-MobileTexDBEditor.
use crate::app::{App, Kind, ModalKind, RowState};
use crate::views::Theme;
use crate::im;
use crate::text::{Language, T};
use imgui::sys;

impl App {
    pub(crate) fn state_text(&self, s: RowState) -> &'static str {
        self.t(match s {
            RowState::Modified => T::StateModified,
            RowState::New => T::StateNew,
            RowState::Affiliate => T::StateAffiliate,
            RowState::Original => T::StateOriginal,
        })
    }

    pub(crate) fn handle_shortcuts(&mut self) {
        if self.modal != ModalKind::None || im::any_popup_open() {
            return;
        }
        let want_text = im::io().want_text_input;
        let ctrl = |key: u32| im::ctrl_chord(false, key);

        if ctrl(sys::ImGuiKey_O as u32) {
            self.defer(App::cmd_open);
        } else if im::ctrl_chord(true, sys::ImGuiKey_S as u32) {
            self.defer(App::cmd_save_as);
        } else if ctrl(sys::ImGuiKey_S as u32) {
            self.defer(App::cmd_save);
        } else if self.kind == Kind::Dat {
            if !want_text && ctrl(sys::ImGuiKey_Z as u32) {
                self.defer(App::dat_undo_last);
            }
        } else if ctrl(sys::ImGuiKey_R as u32) {
            self.defer(App::cmd_replace);
        } else if ctrl(sys::ImGuiKey_I as u32) {
            self.defer(App::cmd_add_dialog);
        } else if ctrl(sys::ImGuiKey_E as u32) {
            self.defer(|a| if a.kind == Kind::Img { a.cmd_extract(false) } else { a.cmd_export_png() });
        } else if !want_text && ctrl(sys::ImGuiKey_A as u32) {
            self.select_all_visible();
        } else if !want_text && im::plain_key(sys::ImGuiKey_Delete as u32) {
            self.defer(App::cmd_remove);
        }
    }

    /// The origin shown in the IMG list: the ones its entries have, with how many entries each.
    fn draw_origin_filter(&mut self) {
        let mut counts = std::collections::BTreeMap::new();
        // Only the origins the chosen type has; a choice that type lacks would leave an empty list.
        let suffix = if self.type_filter.is_empty() { String::new() } else { format!(".{}", self.type_filter) };
        for row in self.rows.iter().filter(|r| !r.hidden && !r.origin.is_empty() && r.name.to_ascii_lowercase().ends_with(&suffix)) {
            *counts.entry(row.origin).or_insert(0usize) += 1;
        }
        if !self.origin_filter.is_empty() && !counts.contains_key(self.origin_filter.as_str()) {
            self.origin_filter.clear();
            self.rebuild_visible();
        }
        let every = self.t(T::AllOrigins).to_string();
        let preview = counts.iter().find(|(o, _)| **o == self.origin_filter).map_or_else(|| every.clone(), |(o, n)| format!("{o} ({n})"));
        let mut chosen = None;
        im::set_next_item_width(-1.0);
        if im::begin_combo("##origins", &preview) {
            if im::selectable(&every, self.origin_filter.is_empty(), 0) {
                chosen = Some("");
            }
            for (origin, count) in &counts {
                if im::selectable(&format!("{origin} ({count})"), self.origin_filter == *origin, 0) {
                    chosen = Some(*origin);
                }
            }
            im::end_combo();
        }
        if let Some(origin) = chosen {
            self.origin_filter = origin.to_string();
            self.rebuild_visible();
            // Buttons must not act on an entry the filter hides.
            if self.selected.is_some_and(|i| !self.visible.contains(&i)) {
                if let Some(&first) = self.visible.first() {
                    self.select_only(first);
                }
            }
        }
    }

    /// The file type shown in the IMG list, with how many entries each type has.
    fn draw_type_filter(&mut self) {
        const TYPES: [&str; 6] = ["col", "dat", "ipl", "dff", "txd", "ifp"];
        let mut counts = [0usize; 6];
        let mut all = 0;
        for row in self.rows.iter().filter(|r| !r.hidden) {
            all += 1;
            let ext = row.name.rsplit_once('.').map_or("", |p| p.1);
            if let Some(k) = TYPES.iter().position(|t| ext.eq_ignore_ascii_case(t)) {
                counts[k] += 1;
            }
        }
        let every = format!("{} ({all})", self.t(T::AllTypes));
        let preview = match TYPES.iter().position(|&t| t == self.type_filter) {
            Some(k) => format!(".{} ({})", TYPES[k], counts[k]),
            None => every.clone(),
        };
        let mut chosen = None;
        im::set_next_item_width(-1.0);
        if im::begin_combo("##types", &preview) {
            if im::selectable(&every, self.type_filter.is_empty(), 0) {
                chosen = Some("");
            }
            for (ext, count) in TYPES.iter().zip(counts) {
                if im::selectable(&format!(".{ext} ({count})"), self.type_filter == *ext, 0) {
                    chosen = Some(*ext);
                }
            }
            im::end_combo();
        }
        if let Some(ext) = chosen {
            self.type_filter = ext.to_string();
            // An origin the new type lacks is dropped first, so that the selection below sees the final list.
            let suffix = if ext.is_empty() { String::new() } else { format!(".{ext}") };
            let origin = self.origin_filter.as_str();
            if !self.rows.iter().any(|r| !r.hidden && r.origin == origin && r.name.to_ascii_lowercase().ends_with(&suffix)) {
                self.origin_filter.clear();
            }
            self.rebuild_visible();
            // Buttons must not act on an entry the filter hides.
            if self.selected.is_some_and(|i| !self.visible.contains(&i)) {
                if let Some(&first) = self.visible.first() {
                    self.select_only(first);
                    self.select_entry(first);
                } else {
                    self.selected = None;
                    self.marked.clear();
                }
            }
        }
    }

    /// A menu item that runs a command at the start of the next frame.
    fn command(&mut self, label: T, shortcut: Option<&str>, enabled: bool, run: impl FnOnce(&mut App) + 'static) {
        if im::menu_item(self.t(label), shortcut, false, enabled) {
            self.defer(run);
        }
    }

    fn draw_menu_bar(&mut self) {
        if !im::begin_menu_bar() {
            return;
        }
        let doc = self.has_document();
        let is_img = self.kind == Kind::Img;
        let is_tex = matches!(self.kind, Kind::Txd | Kind::TexDb);
        let is_db = self.kind == Kind::TexDb;
        let editable = matches!(self.kind, Kind::Img | Kind::TexDb | Kind::Txd);
        let has_sel = self.selection().is_some();
        let saveable = matches!(self.kind, Kind::Img | Kind::TexDb | Kind::Dat | Kind::Txd);

        if im::begin_menu(self.t(T::MenuFile)) {
            self.command(T::Open, Some("Ctrl+O"), true, App::cmd_open);
            self.command(T::Save, Some("Ctrl+S"), saveable && self.dirty, App::cmd_save);
            self.command(T::SaveAs, Some("Ctrl+Shift+S"), saveable, App::cmd_save_as);
            self.command(T::CloseFile, None, doc, App::cmd_close);
            im::separator();
            self.command(T::Exit, None, true, App::request_close);
            im::end_menu();
        }

        if im::begin_menu(self.t(T::MenuEntry)) {
            self.command(T::Replace, Some("Ctrl+R"), editable && has_sel, App::cmd_replace);
            self.command(T::Properties, None, is_db && has_sel, App::open_properties_for_selection);
            self.command(T::AddFiles, Some("Ctrl+I"), editable, App::cmd_add_dialog);
            // Ctrl+E extracts in an IMG and exports a PNG elsewhere: the shortcut is shown on the one it runs.
            if is_img {
                self.command(T::Extract, Some("Ctrl+E"), has_sel, |a| a.cmd_extract(false));
                self.command(T::ExtractAll, None, true, |a| a.cmd_extract(true));
            } else {
                self.command(T::ExportPng, Some("Ctrl+E"), is_tex && has_sel, App::cmd_export_png);
            }
            self.command(T::Remove, Some("Del"), editable && has_sel, App::cmd_remove);
            im::separator();
            if im::menu_item(self.t(T::SelectAll), Some("Ctrl+A"), false, doc) {
                self.select_all_visible();
            }
            im::end_menu();
        }

        if im::begin_menu(self.t(T::MenuTools)) {
            self.command(T::Validate, None, doc && self.kind != Kind::Dat, App::cmd_validate);
            im::separator();
            let dff = self.dff_selected();
            self.command(T::ConvertToPc, None, dff, |a| a.cmd_convert(false));
            self.command(T::ConvertToMobile, None, dff, |a| a.cmd_convert(true));
            self.command(T::ConvertDffs, None, true, App::cmd_convert_dffs);
            im::separator();
            self.command(T::ImportTxd, None, is_db, App::cmd_import_txd);
            self.command(T::ImportPs3, None, true, App::cmd_import_ps3);
            im::end_menu();
        }

        if im::begin_menu(self.t(T::MenuTextures)) {
            self.command(T::AddIdeFiles, None, true, App::cmd_add_ide_files);
            self.command(T::AddTxdArchives, None, true, App::cmd_add_txd_archives);
            im::separator();
            let any = !self.ide_files.is_empty() || !self.txd_imgs.is_empty();
            self.command(T::ForgetTextureSources, None, any, App::cmd_forget_texture_sources);
            im::end_menu();
        }

        if im::begin_menu(self.t(T::MenuSettings)) {
            im::separator_text(self.t(T::SettingsTheme));
            for (theme, label) in [(Theme::Dark, T::ThemeDark), (Theme::Grey, T::ThemeGrey), (Theme::Light, T::ThemeLight)] {
                if im::menu_item(self.t(label), None, self.settings.theme == theme, true) {
                    self.set_theme(theme);
                }
            }
            im::separator_text(self.t(T::MenuLanguage));
            for (language, label) in [(Language::English, "English"), (Language::Russian, "Русский")] {
                if im::menu_item(label, None, self.language == language, true) {
                    self.language = language;
                    self.save_settings();
                }
            }
            im::end_menu();
        }

        if im::begin_menu("?") {
            if im::menu_item(self.t(T::About), None, false, true) {
                self.modal_title = self.t(T::About).to_string();
                self.modal_text = self.t(T::AboutText).to_string();
                self.on_yes = None;
                self.modal = ModalKind::Error;
                self.open_requested = ModalKind::Error;
            }
            im::end_menu();
        }

        im::end_menu_bar();
    }

    fn draw_status(&mut self) {
        im::separator();
        if self.marked.len() > 1 {
            im::text_disabled(&format!("{} {}  |  {}", self.marked.len(), self.t(T::SelectedCount), self.status));
        } else {
            im::text_disabled(&self.status);
        }
    }

    pub(crate) fn draw_main(&mut self) {
        let viewport = im::main_viewport();
        im::set_next_window_pos(viewport.work_pos, 0, [0.0, 0.0]);
        im::set_next_window_size(viewport.work_size, 0);
        let flags = sys::ImGuiWindowFlags_NoDecoration
            | sys::ImGuiWindowFlags_NoMove
            | sys::ImGuiWindowFlags_NoSavedSettings
            | sys::ImGuiWindowFlags_MenuBar;
        im::begin("##main", flags as u32);
        self.draw_menu_bar();

        const STATUS_HEIGHT: f32 = 28.0;
        let available = im::content_region_avail();
        let body_height = (available[1] - STATUS_HEIGHT - 6.0).max(100.0);

        if self.kind == Kind::Dat {
            // a table needs the whole window
            self.draw_dat(body_height);
            self.draw_status();
            im::end();
            return;
        }

        let left_width = (available[0] * 0.34).clamp(330.0, 520.0);
        let right_width = (available[0] * 0.25).clamp(280.0, 390.0);
        let center_width = (available[0] - left_width - right_width - 16.0).max(260.0);

        im::begin_child("##left", [left_width, body_height], true, 0);
        if im::button(self.t(T::Open)) {
            self.defer(App::cmd_open);
        }
        im::same_line();
        // A model or collision file opened on its own has nothing to save: its changes are saved as new files. Save
        // waits for a change; Save As can always write a copy.
        let saveable = matches!(self.kind, Kind::Img | Kind::TexDb | Kind::Txd);
        im::begin_disabled(!(saveable && self.dirty));
        if im::button(self.t(T::Save)) {
            self.defer(App::cmd_save);
        }
        im::end_disabled();
        im::same_line();
        im::begin_disabled(!saveable);
        if im::button(self.t(T::SaveAs)) {
            self.defer(App::cmd_save_as);
        }
        im::end_disabled();
        if self.has_document() {
            im::same_line();
            if im::button(self.t(T::CloseFile)) {
                self.defer(App::cmd_close);
            }
        }

        im::set_next_item_width(-1.0);
        let hint = self.t(T::Search);
        if im::input_text("##search", Some(hint), &mut self.search, 256, 0) {
            self.rebuild_visible();
        }
        if self.kind == Kind::Img {
            self.draw_type_filter();
            self.draw_origin_filter();
        }

        // The action buttons of a texture database (five of them) wrap onto a second row in the narrow list panel.
        let buttons_height = if matches!(self.kind, Kind::TexDb | Kind::Txd) { 38.0 + im::frame_height_with_spacing() } else { 38.0 };
        self.draw_list([0.0, im::content_region_avail()[1] - buttons_height]);
        self.draw_actions();
        im::end_child();
        im::same_line();

        im::begin_child("##center", [center_width, body_height], true, 0);
        im::separator_text(self.t(T::Preview));
        self.draw_preview();
        im::end_child();
        im::same_line();

        im::begin_child("##right", [0.0, body_height], true, 0);
        im::separator_text(self.t(T::Properties));
        self.draw_properties();
        im::end_child();

        self.draw_status();
        im::end();
    }
}
