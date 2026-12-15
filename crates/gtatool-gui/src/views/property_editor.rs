//! The texture row property editor.
//!
//! Row properties of a texture (the key=value pairs of its .txt row) shown as controls: a checkbox for each flag, a
//! select box of the values the game uses for each number. The same popup edits an existing texture (applied at once on
//! OK) and a new texture in an import or add batch (kept in the batch item and written when the batch is applied).
use super::{begin_modal, escape_pressed, flag_is_on, set_or_clear, FITTED_DIALOG_FLAGS};
use crate::app::{App, Kind, ModalKind};
use crate::im;
use crate::text::T;
use gtacore::texture::db::{flag_value_text, texture_properties, PropertyKind, TextureDatabase};
use imgui::sys;
use std::collections::BTreeMap;

fn properties_of(db: &TextureDatabase, index: usize) -> BTreeMap<String, String> {
    texture_properties()
        .iter()
        .filter_map(|spec| db.property_of(index, spec.key).map(|v| (spec.key.to_string(), v)))
        .collect()
}

impl App {
    fn start_properties(&mut self, title: String, lines: Vec<usize>, multi: bool, for_batch: bool) {
        self.props_title = title;
        self.props_lines = lines;
        self.props_multi = multi;
        self.props_touched.clear();
        self.props_for_batch = for_batch;
        self.props_open_pending = true;
    }

    fn selected_title(&self, count: usize) -> String {
        format!("{count} {}", self.t(T::PropSelected))
    }

    pub fn open_properties_for(&mut self, index: usize) {
        let (Kind::TexDb, Some(db)) = (self.kind, &self.db) else { return };
        if index >= db.entries.len() {
            return;
        }
        self.props_values = properties_of(db, index);
        let title = db.entries[index].name.clone();
        self.start_properties(title, vec![index], false, false);
        self.modal = ModalKind::Properties;
    }

    /// Properties button of the texture list: the selection when several textures are selected, otherwise the one.
    pub fn open_properties_for_selection(&mut self) {
        if self.kind != Kind::TexDb || self.db.is_none() {
            return;
        }
        let list = self.targets();
        if list.len() <= 1 {
            if let Some(i) = self.selected {
                self.open_properties_for(i);
            }
            return;
        }
        self.props_values.clear();
        let title = self.selected_title(list.len());
        self.start_properties(title, list, true, false);
        self.modal = ModalKind::Properties;
    }

    pub fn open_batch_properties(&mut self, line: usize) {
        let Some(item) = self.batch.get(line) else { return };
        // A replaced texture starts from the row it already has in the database.
        self.props_values = match (item.existing, &self.db) {
            (Some(i), Some(db)) => properties_of(db, i),
            _ => item.props.clone(),
        };
        let title = item.name.clone();
        self.start_properties(title, vec![line], false, true);
    }

    /// Properties for every new texture of the batch that is selected (ticked and applicable).
    pub fn open_batch_properties_all(&mut self) {
        let lines: Vec<usize> = (0..self.batch.len()).filter(|&i| self.batch[i].include && self.batch[i].selectable).collect();
        if lines.is_empty() {
            return;
        }
        self.props_values.clear();
        let title = self.selected_title(lines.len());
        self.start_properties(title, lines, true, true);
    }

    pub(crate) fn apply_properties_to_selected(&mut self) {
        if self.kind != Kind::TexDb || self.props_lines.is_empty() {
            return;
        }
        let Some(db) = &mut self.db else { return };
        for &index in &self.props_lines {
            if index >= db.entries.len() {
                continue;
            }
            for spec in texture_properties() {
                if self.props_multi && !self.props_touched.contains(spec.key) {
                    continue; // several textures: only the changed keys
                }
                let value = self.props_values.get(spec.key).cloned().unwrap_or_default();
                if db.property_of(index, spec.key).unwrap_or_default() != value {
                    db.set_property_of(index, spec.key, &value);
                }
            }
        }
        let first = self.props_lines[0];
        let name = db.entries.get(first).map(|e| e.name.clone()).unwrap_or_default();
        let what = if self.props_lines.len() == 1 { name } else { self.selected_title(self.props_lines.len()) };
        self.status = format!("{}: {what}", self.t(T::StatusApplied));
        self.after_texture_edit(Some(first));
    }

    /// Some(true) when Apply was pressed, Some(false) for Cancel, None while open.
    pub(crate) fn draw_property_editor(&mut self) -> Option<bool> {
        if !begin_modal("###props", FITTED_DIALOG_FLAGS) {
            return None;
        }
        im::separator_text(self.t(T::Properties));
        im::text_disabled(&self.props_title);
        let table = sys::ImGuiTableFlags_RowBg | sys::ImGuiTableFlags_SizingFixedFit;
        if im::begin_table("##propstable", 2, table as u32, [340.0, 0.0]) {
            let fixed = sys::ImGuiTableColumnFlags_WidthFixed as u32;
            im::table_setup_column("##label", fixed, 150.0);
            im::table_setup_column("##control", fixed, 170.0);
            for spec in texture_properties() {
                let key = spec.key;
                im::table_next_row();
                im::table_set_column(0);
                im::align_text_to_frame_padding();
                im::text(key);
                im::table_set_column(1);
                im::push_id_str(key);
                // Several textures: a control shows "(keep)" until it is changed, and only changed keys are written.
                let touched = self.props_touched.contains(key);
                if spec.kind == PropertyKind::Flag {
                    if self.props_multi {
                        // 0 keep, 1 off, 2 on
                        let current = if !touched { 0 } else { 1 + usize::from(flag_is_on(key, &self.props_values)) };
                        let labels = [self.t(T::PropKeep), self.t(T::PropOff), self.t(T::PropOn)];
                        im::set_next_item_width(-1.0);
                        if im::begin_combo("##flag", labels[current]) {
                            for (i, label) in labels.iter().enumerate() {
                                if !im::selectable(label, current == i, 0) {
                                    continue;
                                }
                                if i == 0 {
                                    self.props_touched.remove(key);
                                } else {
                                    self.props_touched.insert(key.to_string());
                                    set_or_clear(&mut self.props_values, key, flag_value_text(key, i == 2));
                                }
                            }
                            im::end_combo();
                        }
                    } else {
                        let mut on = flag_is_on(key, &self.props_values);
                        if im::checkbox("##on", &mut on) {
                            set_or_clear(&mut self.props_values, key, flag_value_text(key, on));
                        }
                    }
                } else {
                    let value = self.props_values.get(key).filter(|v| !v.is_empty());
                    let has_value = value.is_some();
                    let keep = self.props_multi && !touched;
                    // The leading digits, as the C++ number reader takes them.
                    let current: i32 = value.map_or(0, |v| {
                        let end = v.char_indices().find(|&(i, c)| !(c.is_ascii_digit() || (i == 0 && c == '-'))).map_or(v.len(), |x| x.0);
                        v[..end].parse().unwrap_or(0)
                    });
                    let mut choices = spec.choices.to_vec();
                    if has_value && !choices.contains(&current) {
                        choices.push(current);
                    }
                    let preview = if keep {
                        self.t(T::PropKeep).to_string()
                    } else if has_value {
                        current.to_string()
                    } else {
                        self.t(T::PropNotSet).to_string()
                    };
                    im::set_next_item_width(-1.0);
                    if im::begin_combo("##value", &preview) {
                        if self.props_multi && im::selectable(self.t(T::PropKeep), keep, 0) {
                            self.props_touched.remove(key);
                            self.props_values.remove(key);
                        }
                        if im::selectable(self.t(T::PropNotSet), !keep && !has_value, 0) {
                            self.props_touched.insert(key.to_string());
                            self.props_values.remove(key);
                        }
                        for c in choices {
                            let text = c.to_string();
                            if im::selectable(&text, !keep && has_value && current == c, 0) {
                                self.props_touched.insert(key.to_string());
                                set_or_clear(&mut self.props_values, key, &text);
                            }
                        }
                        im::end_combo();
                    }
                }
                im::pop_id();
            }
            im::end_table();
        }

        im::separator();
        let apply = im::button(self.t(T::BatchApply));
        im::same_line();
        let cancel = im::button(self.t(T::BatchCancel)) || escape_pressed();
        let result = if apply {
            Some(true)
        } else if cancel {
            Some(false)
        } else {
            None
        };
        if result.is_some() {
            im::close_current_popup();
        }
        im::end_popup();
        result
    }
}
