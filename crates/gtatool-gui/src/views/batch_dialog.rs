//! The bulk add / replace / import dialog.
use super::*;
use crate::app::{App, BatchItem, BatchMode, BatchState, ModalKind};
use crate::text::T;
use gtacore::ops::lower;
use gtacore::texture::db::texture_properties;

fn is_replace(item: &BatchItem) -> bool {
    matches!(item.state, BatchState::Replace | BatchState::ViaAffiliate)
}

impl App {
    fn batch_is_textures(&self) -> bool {
        matches!(self.batch_mode, BatchMode::TxdImport | BatchMode::ImageFiles)
    }

    /// Same table style as the list: [x] Name / Size / State, header row stays in place.
    fn draw_batch_table(&mut self, size: [f32; 2]) {
        let flags = sys::ImGuiTableFlags_RowBg
            | sys::ImGuiTableFlags_BordersInnerV
            | sys::ImGuiTableFlags_ScrollY
            | sys::ImGuiTableFlags_Resizable
            | sys::ImGuiTableFlags_SizingStretchProp
            | sys::ImGuiTableFlags_Sortable;
        // Texture imports and adds get a Properties column: the row properties of each new texture.
        let with_props = self.batch_is_textures();
        if !im::begin_table("##batchtable", if with_props { 6 } else { 4 }, flags as u32, size) {
            return;
        }
        im::table_setup_scroll_freeze(0, 1);
        let include = sys::ImGuiTableColumnFlags_WidthFixed
            | sys::ImGuiTableColumnFlags_NoHeaderLabel
            | sys::ImGuiTableColumnFlags_NoResize
            | sys::ImGuiTableColumnFlags_NoSort;
        im::table_setup_column("##batchinclude", include as u32, 30.0);
        im::table_setup_column(self.t(T::ColName), sys::ImGuiTableColumnFlags_WidthStretch as u32, 2.1);
        im::table_setup_column(self.t(T::ColSize), 0, 1.6);
        im::table_setup_column(self.t(T::ColState), 0, 0.9);
        // "##" suffixes keep the header and the row buttons from sharing one ImGui ID (their labels are the same text).
        if with_props {
            let no_sort = sys::ImGuiTableColumnFlags_NoSort as u32;
            im::table_setup_column(&format!("{}##batchprops", self.t(T::EditRow)), no_sort, 1.0);
            im::table_setup_column(&format!("{}##batchstore", self.t(T::StoreAs)), no_sort, 1.0);
        }
        im::table_headers_row();

        // A click on a header sorts the whole list (not just the visible rows): by name, size or state.
        if let Some(Some((column, ascending))) = im::table_sort_change() {
            self.batch.sort_by(|a, b| {
                let order = match column {
                    1 => lower(&a.name).cmp(&lower(&b.name)),
                    2 => a.sort_size.cmp(&b.sort_size),
                    3 => a.state.cmp(&b.state),
                    _ => std::cmp::Ordering::Equal,
                };
                if ascending {
                    order
                } else {
                    order.reverse()
                }
            });
        }

        let language = self.language;
        let t = |id| crate::text::tr(language, id);
        let mut edit = None;
        let count = self.batch.len();
        im::clipped_rows(count, None, |line| {
            let item = &mut self.batch[line];
            im::table_next_row();
            im::push_id(line);

            im::table_set_column(0);
            im::begin_disabled(!item.selectable);
            im::checkbox("##batchrow", &mut item.include);
            im::end_disabled();

            im::table_set_column(1);
            im::text(&item.name);
            if !item.tip.is_empty() && im::is_item_hovered() {
                im::set_tooltip(&item.tip);
            }
            // What the conversion did to this file, shown under the name (e.g. "converted to mobile ...").
            if !item.action.is_empty() {
                im::text_disabled(&item.action);
                if im::is_item_hovered() && !item.notes.is_empty() {
                    im::set_tooltip(&(item.notes.join("\n") + "\n"));
                }
            }

            im::table_set_column(2);
            let differs = with_props && item.existing.is_some() && item.size_differs;
            if differs {
                im::text(&format!("{} x {}  >  {} *", item.current_width, item.current_height, item.size_text));
                if im::is_item_hovered() {
                    im::set_tooltip(t(T::BatchSizeDiffers));
                }
            } else {
                im::text(&item.size_text);
            }

            im::table_set_column(3);
            let state = t(match item.state {
                BatchState::Replace => T::BatchReplace,
                BatchState::New => T::BatchNew,
                BatchState::Blocked => T::BatchBlocked,
                BatchState::Identical => T::BatchIdentical,
                BatchState::Affiliate => T::StateAffiliate,
                BatchState::SizeDiffers => T::BatchOtherSize,
                BatchState::Duplicate => T::BatchDuplicate,
                BatchState::ViaAffiliate => T::BatchViaAffiliate,
            });
            if matches!(item.state, BatchState::Blocked | BatchState::Duplicate) {
                im::text_colored(bad_color(), state);
            } else {
                im::text(state);
            }

            if with_props {
                im::table_set_column(4);
                im::begin_disabled(!item.selectable);
                if im::small_button(&format!("{}##batchprop", t(T::EditRow))) {
                    edit = Some(line);
                }
                im::end_disabled();

                im::table_set_column(5);
                im::begin_disabled(!item.selectable);
                im::set_next_item_width(-1.0);
                if im::begin_combo("##store", store_as_label(item.store_as).unwrap_or(t(T::StoreAuto))) {
                    for how in STORE_CHOICES {
                        if im::selectable(store_as_label(how).unwrap_or(t(T::StoreAuto)), item.store_as == how, 0) {
                            item.store_as = how;
                        }
                    }
                    im::end_combo();
                }
                im::end_disabled();
            }
            im::pop_id();
        });
        im::end_table();
        if let Some(line) = edit {
            self.open_batch_properties(line);
        }
    }

    fn set_included(&mut self, want_new: bool, want_replace: bool) {
        for item in self.batch.iter_mut().filter(|i| i.selectable) {
            item.include = if is_replace(item) { want_replace } else { want_new };
        }
    }

    /// Quick selection and the settings for every ticked row at once.
    fn draw_batch_toolbar(&mut self) {
        let selectable_new = self.batch.iter().filter(|i| i.selectable && !is_replace(i)).count();
        let selectable_replace = self.batch.iter().filter(|i| i.selectable && is_replace(i)).count();
        im::align_text_to_frame_padding();
        im::text_disabled(self.t(T::BatchSelect));
        im::same_line();
        if im::button(self.t(T::BatchSelectAll)) {
            self.set_included(true, true);
        }
        im::same_line();
        if im::button(self.t(T::BatchSelectNone)) {
            self.set_included(false, false);
        }
        im::same_line();
        im::begin_disabled(selectable_new == 0);
        if im::button(&format!("{} ({selectable_new})", self.t(T::BatchSelectNew))) {
            self.set_included(true, false);
        }
        im::end_disabled();
        im::same_line();
        im::begin_disabled(selectable_replace == 0);
        if im::button(&format!("{} ({selectable_replace})", self.t(T::BatchSelectReplaced))) {
            self.set_included(false, true);
        }
        im::end_disabled();
        // Properties for every ticked new texture at once (the editor writes only the keys that are changed).
        let ticked = self.batch.iter().filter(|i| i.include && i.selectable).count();
        im::same_line();
        im::begin_disabled(ticked == 0 || !self.batch_is_textures());
        if im::button(&format!("{} ({ticked})##batchall", self.t(T::EditRow))) {
            self.open_batch_properties_all();
        }
        im::end_disabled();

        // Store format for every ticked texture at once (the per-row selects are in the table).
        if self.batch_is_textures() {
            let ticked = self.batch.iter().filter(|i| i.include && i.selectable).count();
            im::same_line();
            im::begin_disabled(ticked == 0);
            im::set_next_item_width(200.0);
            if im::begin_combo("##storeall", &format!("{} ({ticked})", self.t(T::StoreAs))) {
                for how in STORE_CHOICES {
                    if !im::selectable(store_as_label(how).unwrap_or(self.t(T::StoreAuto)), false, 0) {
                        continue;
                    }
                    for item in self.batch.iter_mut().filter(|i| i.include && i.selectable) {
                        item.store_as = how;
                    }
                }
                im::end_combo();
            }
            im::end_disabled();
        }
    }

    /// Takes the property editor's result into the batch rows it was opened for.
    pub(crate) fn apply_properties_to_batch(&mut self) {
        for &line in &self.props_lines {
            let Some(item) = self.batch.get_mut(line) else { continue };
            if !self.props_multi {
                item.props = self.props_values.clone();
                item.prop_edits = texture_properties().iter().map(|s| s.key.to_string()).collect();
                continue;
            }
            for key in &self.props_touched {
                set_or_clear(&mut item.props, key, self.props_values.get(key).map_or("", String::as_str));
                item.prop_edits.insert(key.clone());
            }
        }
    }

    /// Confirmation for a bulk add/replace (IMG) or a TXD import (texture database). Nothing changes until Apply.
    pub(crate) fn draw_batch_modal(&mut self) {
        let viewport = im::main_viewport();
        let size = [780f32.min(viewport.size[0] * 0.92), 560f32.min(viewport.size[1] * 0.88)];
        im::set_next_window_size(size, sys::ImGuiCond_Appearing as u32);
        if !begin_modal("###batch", DIALOG_FLAGS) {
            if !self.apply_batch_requested {
                self.cancel_batch();
            }
            self.modal = ModalKind::None;
            return;
        }

        let (mut replace_count, mut new_count, mut blocked, mut skipped) = (0, 0, 0, 0);
        for item in &self.batch {
            if matches!(item.state, BatchState::Blocked | BatchState::Duplicate | BatchState::SizeDiffers) {
                blocked += 1;
            } else if !item.selectable {
                skipped += 1;
            }
            if !item.selectable || !item.include {
                continue;
            }
            if is_replace(item) {
                replace_count += 1;
            } else {
                new_count += 1;
            }
        }

        let importing = self.batch_mode == BatchMode::TxdImport;
        im::separator_text(self.t(match self.batch_mode {
            BatchMode::TxdImport => T::ImportTitle,
            BatchMode::ImageFiles => T::AddImagesTitle,
            _ => T::AddTitle,
        }));
        let mut summary = format!(
            "{}: {replace_count}  |  {}: {new_count}",
            self.t(T::BatchWillReplace),
            self.t(T::BatchWillAdd)
        );
        if blocked > 0 {
            summary += &format!("  |  {}: {blocked}", self.t(T::BatchBlocked));
        }
        if skipped > 0 {
            summary += &format!("  |  {}: {skipped}", self.t(T::BatchSkipped));
        }
        if self.batch_ignored > 0 {
            let what = if self.batch_mode == BatchMode::ImageFiles { T::BatchIgnoredImages } else { T::BatchIgnored };
            summary += &format!("  |  {} {}", self.batch_ignored, self.t(what));
        }
        if importing && !self.batch_source.is_empty() {
            summary = format!("{}: {}  |  {summary}", self.t(T::SourceWord), self.batch_source);
        }
        im::text_disabled(&summary);

        self.draw_batch_toolbar();

        const BUTTONS_HEIGHT: f32 = 38.0;
        let footer = BUTTONS_HEIGHT + im::frame_height_with_spacing();
        self.draw_batch_table([0.0, im::content_region_avail()[1] - footer]);

        // Options (the --allow-structure-change / --force / --allow-resize switches of the command line tool).
        if importing {
            let label = self.t(T::AllowResize);
            if im::checkbox(label, &mut self.batch_allow_resize) {
                for item in self.batch.iter_mut().filter(|i| i.size_differs) {
                    item.include = self.batch_allow_resize;
                }
                self.refresh_batch();
            }
        } else if self.batch_mode == BatchMode::ImgFiles {
            let label = self.t(T::AllowStructure);
            if im::checkbox(label, &mut self.batch_allow_structure) {
                self.refresh_batch();
            }
            im::same_line();
            let label = self.t(T::ForceCheck);
            if im::checkbox(label, &mut self.batch_force) {
                self.refresh_batch();
            }
        }

        im::begin_disabled(replace_count + new_count == 0);
        let apply = im::button(&format!("{} ({})", self.t(T::BatchApply), replace_count + new_count));
        im::end_disabled();
        im::same_line();
        let cancel = im::button(self.t(T::BatchCancel)) || escape_pressed();
        im::same_line();
        im::text_disabled(self.t(T::BatchRowHint));

        // Properties editor for new textures, opened from the rows above (nested in this dialog).
        if self.props_for_batch {
            if self.props_open_pending {
                im::open_popup("###props");
                self.props_open_pending = false;
            }
            if let Some(ok) = self.draw_property_editor() {
                if ok {
                    self.apply_properties_to_batch();
                }
                self.props_for_batch = false;
            }
        }

        if apply || cancel {
            im::close_current_popup();
            self.modal = ModalKind::None;
        }
        im::end_popup();

        if apply {
            self.apply_batch_requested = true; // applied at the start of the next frame (see flush_queues)
        } else if cancel {
            self.cancel_batch();
        }
    }
}
