//! The entry list and its action buttons.
// Derived from MobileTexDBEditor by rod1onov98, https://github.com/rod1onov98/MobileTexDBEditor
// Copyright (c) 2026 rod1onov98, MIT License: see crates/gtatool-gui/LICENSE-MobileTexDBEditor.
use super::check_color;
use crate::app::{human_bytes, App, ColumnId, Kind};
use crate::im;
use crate::text::T;
use gtacore::ops::Check;
use imgui::sys;

impl App {
    pub(crate) fn check_text(&self, check: Check) -> &'static str {
        self.t(match check {
            Check::Ok => T::CheckOk,
            Check::Warning => T::CheckWarning,
            Check::Problem => T::CheckProblem,
        })
    }

    pub(crate) fn draw_list(&mut self, size: [f32; 2]) {
        let flags = sys::ImGuiTableFlags_RowBg
            | sys::ImGuiTableFlags_BordersInnerV
            | sys::ImGuiTableFlags_ScrollY
            | sys::ImGuiTableFlags_Resizable
            | sys::ImGuiTableFlags_Sortable
            | sys::ImGuiTableFlags_SortTristate
            | sys::ImGuiTableFlags_SizingStretchProp;

        let cols = self.columns();
        // One table id per column layout: ImGui keeps column widths and the sort order per table.
        let table_id = match self.kind {
            Kind::Img => "##list_img",
            Kind::Dff => "##list_dff",
            _ => "##list_tex",
        };
        if !im::begin_table(table_id, cols.len(), flags as u32, size) {
            return;
        }
        im::table_setup_scroll_freeze(0, 1);
        for &col in cols {
            let (weight, column_flags) = match col {
                ColumnId::Name => (2.1, sys::ImGuiTableColumnFlags_WidthStretch as u32),
                ColumnId::Size => (0.95, 0),
                ColumnId::Type => (0.65, 0),
                ColumnId::Check => (0.8, 0),
                ColumnId::State => (0.9, 0),
            };
            im::table_setup_column(self.column_name(col), column_flags, weight);
        }
        im::table_headers_row();

        // A click on a header orders the list by that column (again: reverse, third click: document order).
        if let Some(sort) = im::table_sort_change() {
            self.sort_column = sort.map(|s| s.0);
            self.sort_ascending = sort.is_none_or(|s| s.1);
            self.rebuild_visible();
        }

        if self.has_document() {
            // Only the rows on screen are submitted; a database with thousands of rows stays fast.
            let include = if self.scroll_to_selected {
                self.selected.and_then(|s| self.visible.iter().position(|&v| v == s))
            } else {
                None
            };
            let mut clicked = None;
            im::clipped_rows(self.visible.len(), include, |line| {
                let index = self.visible[line];
                im::table_next_row();
                if self.scroll_to_selected && Some(index) == self.selected {
                    im::set_scroll_here_y(0.5);
                    self.scroll_to_selected = false;
                }
                let row = &self.rows[index];
                for (c, &col) in cols.iter().enumerate() {
                    im::table_set_column(c);
                    match col {
                        ColumnId::Name => {
                            im::push_id(index);
                            let span = sys::ImGuiSelectableFlags_SpanAllColumns as u32;
                            if im::selectable(&row.name, self.marked.contains(&index), span) {
                                clicked = Some(index);
                            }
                            im::pop_id();
                        }
                        ColumnId::Size => {
                            if matches!(self.kind, Kind::Img | Kind::Dff | Kind::Col) {
                                im::text(&human_bytes(row.bytes));
                            } else if row.width != 0 {
                                im::text(&format!("{} x {}", row.width, row.height));
                            } else {
                                im::text_disabled("-");
                            }
                        }
                        ColumnId::Type => im::text(if self.kind == Kind::TexDb { &row.alpha } else { &row.kind }),
                        ColumnId::Check => {
                            if row.kind != "DFF" && row.kind != "TXD" {
                                im::text_disabled("-");
                            } else {
                                im::text_colored(check_color(row.check), self.check_text(row.check));
                                if !row.why.is_empty() && im::is_item_hovered() {
                                    im::set_tooltip(&row.why);
                                }
                            }
                        }
                        ColumnId::State => im::text(self.state_text(row.state)),
                    }
                }
            });
            if let Some(index) = clicked {
                let io = im::io();
                self.handle_row_click(index, io.key_ctrl, io.key_shift);
            }
        }
        im::end_table();
    }

    pub(crate) fn draw_actions(&mut self) {
        let has_sel = self.selection().is_some();
        match self.kind {
            Kind::Img => {
                im::begin_disabled(!has_sel);
                if im::button(self.t(T::Replace)) {
                    self.defer(App::cmd_replace);
                }
                im::end_disabled();
                im::same_line();
                if im::button(self.t(T::AddFiles)) {
                    self.defer(App::cmd_add_dialog);
                }
                im::same_line();
                im::begin_disabled(!has_sel);
                if im::button(self.t(T::Extract)) {
                    self.defer(|a| a.cmd_extract(false));
                }
                im::same_line();
                if im::button(self.t(T::Remove)) {
                    self.defer(App::cmd_remove);
                }
                im::end_disabled();
            }
            Kind::Txd | Kind::TexDb => {
                let db = self.kind == Kind::TexDb;
                let buttons: [(T, bool, bool, fn(&mut App)); 5] = [
                    (T::Replace, true, has_sel, App::cmd_replace),
                    (T::AddFiles, true, true, App::cmd_add_dialog),
                    (T::ExportPng, true, has_sel, App::cmd_export_png),
                    (T::Remove, true, has_sel, App::cmd_remove),
                    (T::ImportTxd, db, true, App::cmd_import_txd),
                ];
                // Buttons share a row while they fit and wrap to the next line otherwise (the list panel is narrow).
                let mut first = true;
                for (label, shown, enabled, command) in buttons {
                    if !shown {
                        continue;
                    }
                    let spacing = im::item_spacing()[0];
                    let width = im::calc_text_size(self.t(label))[0] + im::frame_padding()[0] * 2.0;
                    let right = im::window_pos()[0] + im::content_region_max()[0]; // right edge of the panel
                    if !first && im::item_rect_max()[0] + spacing + width <= right {
                        im::same_line();
                    }
                    first = false;
                    im::begin_disabled(!enabled);
                    if im::button(self.t(label)) {
                        self.defer(command);
                    }
                    im::end_disabled();
                }
            }
            _ => {}
        }
    }
}
