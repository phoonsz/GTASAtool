//! The text .dat editor: a table of the file's data lines.
use super::*;
use crate::app::{latin1_to_utf8, utf8_to_latin1, App};
use crate::text::T;
use gtacore::data::dat;
use std::collections::BTreeSet;

impl App {
    fn draw_dat_buttons(&mut self) {
        if im::button(self.t(T::Open)) {
            self.defer(App::cmd_open);
        }
        im::same_line();
        if im::button(self.t(T::Save)) {
            self.defer(App::cmd_save);
        }
        im::same_line();
        if im::button(self.t(T::SaveAs)) {
            self.defer(App::cmd_save_as);
        }
        im::same_line_spaced(24.0);
        let line = self.dat_line.filter(|&l| self.dat_file.lines.get(l).is_some_and(|x| !x.cells.is_empty()));
        im::begin_disabled(line.is_none());
        if im::button(self.t(T::DatDuplicate)) {
            if let Some(l) = line {
                self.defer(move |a| {
                    a.dat_edit(|f| dat::duplicate_line(f, l));
                    a.dat_line = Some(l + 1);
                });
            }
        }
        im::same_line();
        if im::button(self.t(T::DatDelete)) {
            if let Some(l) = line {
                self.defer(move |a| {
                    a.dat_edit(|f| dat::delete_line(f, l));
                    a.dat_line = None;
                });
            }
        }
        im::end_disabled();
        im::same_line();
        im::begin_disabled(self.dat_undo.is_empty());
        if im::button(self.t(T::DatUndo)) {
            self.defer(App::dat_undo_last);
        }
        im::end_disabled();
        im::same_line_spaced(24.0);
        if im::button(self.t(T::DatExport)) {
            self.defer(App::dat_export_csv);
        }
        im::same_line();
        if im::button(self.t(T::DatImport)) {
            self.defer(App::dat_import_csv);
        }
    }

    pub(crate) fn draw_dat(&mut self, height: f32) {
        im::begin_child("##dat", [0.0, height], true, 0);
        self.draw_dat_buttons();

        let mut sections = BTreeSet::new();
        let mut columns = 1;
        for line in &self.dat_file.lines {
            columns = columns.max(line.cells.len());
            if !line.section.is_empty() {
                sections.insert(line.section.clone());
            }
        }
        let columns = columns.min(500); // ImGui's table limit is 512

        im::set_next_item_width(320.0);
        let hint = self.t(T::DatSearch);
        im::input_text("##datsearch", Some(hint), &mut self.search, 256, 0);
        if !sections.is_empty() {
            im::same_line();
            im::set_next_item_width(240.0);
            let preview =
                if self.dat_section.is_empty() { self.t(T::DatAllSections).to_string() } else { self.dat_section.clone() };
            if im::begin_combo("##datsection", &preview) {
                if im::selectable(self.t(T::DatAllSections), self.dat_section.is_empty(), 0) {
                    self.dat_section.clear();
                }
                for s in &sections {
                    if im::selectable(s, *s == self.dat_section, 0) {
                        self.dat_section = s.clone();
                    }
                }
                im::end_combo();
            }
        }

        let needle = self.search.to_ascii_lowercase();
        let shown: Vec<usize> = (0..self.dat_file.lines.len())
            .filter(|&i| {
                let line = &self.dat_file.lines[i];
                !line.cells.is_empty()
                    && (self.dat_section.is_empty() || line.section == self.dat_section)
                    && (needle.is_empty() || latin1_to_utf8(&line.text).to_ascii_lowercase().contains(&needle))
            })
            .collect();

        let names = dat::column_names(&self.dat_file.name);
        let flags = sys::ImGuiTableFlags_Borders
            | sys::ImGuiTableFlags_RowBg
            | sys::ImGuiTableFlags_ScrollX
            | sys::ImGuiTableFlags_ScrollY
            | sys::ImGuiTableFlags_Resizable
            | sys::ImGuiTableFlags_SizingFixedFit;
        im::push_style_var_vec2(sys::ImGuiStyleVar_FramePadding as u32, [3.0, 1.0]); // dense rows, unlike the buttons
        if im::begin_table("##dattable", columns + 1, flags as u32, [0.0, 0.0]) {
            // Widths follow the longest value of each column.
            let mut widths = vec![40.0f32; columns];
            for (c, width) in widths.iter_mut().enumerate() {
                if let Some(name) = names.get(c) {
                    *width = width.max(im::calc_text_size(name)[0]);
                }
            }
            for &i in &shown {
                let cells = self.dat_file.lines[i].cells.len().min(columns);
                for (c, width) in widths.iter_mut().enumerate().take(cells) {
                    *width = width.max(im::calc_text_size(&latin1_to_utf8(self.dat_file.value(i, c)))[0]);
                }
            }
            im::table_setup_scroll_freeze(1, 1);
            let fixed = sys::ImGuiTableColumnFlags_WidthFixed as u32;
            im::table_setup_column(self.t(T::DatLineColumn), fixed, 60.0);
            for (c, width) in widths.iter().enumerate() {
                let label = names.get(c).map_or_else(|| format!("c{}", c + 1), |n| n.to_string());
                im::table_setup_column(&label, fixed, width.min(320.0) + 10.0);
            }
            im::table_headers_row();

            let include = if self.dat_scroll_to_line {
                self.dat_line.and_then(|l| shown.iter().position(|&s| s == l))
            } else {
                None
            };
            let mut commit = None;
            im::clipped_rows(shown.len(), include, |row| {
                let i = shown[row];
                im::push_id(i);
                im::table_next_row();
                im::table_set_column(0);
                if im::selectable(&(i + 1).to_string(), self.dat_line == Some(i), 0) {
                    self.dat_line = Some(i);
                }
                if self.dat_scroll_to_line && self.dat_line == Some(i) {
                    im::set_scroll_here_y(0.5);
                    self.dat_scroll_to_line = false;
                }
                // The whole line, comment included, so a row can be recognised.
                if im::is_item_hovered() {
                    im::set_tooltip(&latin1_to_utf8(&self.dat_file.lines[i].text));
                }
                for c in 0..self.dat_file.lines[i].cells.len().min(columns) {
                    if !im::table_set_column(c + 1) {
                        continue;
                    }
                    let value = latin1_to_utf8(self.dat_file.value(i, c));
                    let mut buffer = match &self.dat_typing {
                        Some((line, col, typed)) if *line == i && *col == c => typed.clone(),
                        _ => value.clone(),
                    };
                    im::push_id(c);
                    im::set_next_item_width(-1.0);
                    im::push_style_color(sys::ImGuiCol_FrameBg as u32, [0.0; 4]);
                    let read_only = if value.len() >= 512 { sys::ImGuiInputTextFlags_ReadOnly as u32 } else { 0 };
                    if im::input_text("##v", None, &mut buffer, 512, read_only) {
                        self.dat_typing = Some((i, c, buffer.clone()));
                    }
                    im::pop_style_color();
                    if im::is_item_activated() {
                        self.dat_line = Some(i);
                    }
                    if im::is_item_deactivated_after_edit() {
                        if buffer != value {
                            commit = Some((i, c, buffer));
                        }
                        self.dat_typing = None;
                    }
                    im::pop_id();
                }
                im::pop_id();
            });
            if let Some((line, column, typed)) = commit {
                self.defer(move |a| a.dat_edit(|f| dat::set_value(f, line, column, &utf8_to_latin1(&typed)?)));
            }
            im::end_table();
        }
        im::pop_style_var();
        im::end_child();
    }
}
