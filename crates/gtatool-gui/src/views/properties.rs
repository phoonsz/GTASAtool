//! The properties panel on the right.
// Derived from MobileTexDBEditor by rod1onov98, https://github.com/rod1onov98/MobileTexDBEditor
// Copyright (c) 2026 rod1onov98, MIT License: see crates/gtatool-gui/LICENSE-MobileTexDBEditor.
use super::{bad_color, check_color, colored_wrapped, draw_finding, warn_color};
use crate::app::{App, Kind};
use crate::im;
use crate::text::T;
use gtacore::archive::img;
use gtacore::model::mesh::{self, Role};
use gtacore::ops::{self, Check};
use imgui::sys;

fn draw_row(label: &str, value: &str) {
    im::text_disabled(label);
    im::same_line_at(135.0);
    im::text_wrapped(value);
}

/// A material without a texture: a swatch of its colour and the numbers.
fn draw_colour_row(label: &str, rgb: [u8; 3]) {
    im::text_disabled(label);
    im::same_line_at(135.0);
    let [x, y] = im::cursor_screen_pos();
    let side = im::text_line_height();
    let packed = 0xFF00_0000 | u32::from(rgb[2]) << 16 | u32::from(rgb[1]) << 8 | u32::from(rgb[0]);
    im::draw_rect_filled([x, y], [x + side, y + side], packed);
    im::dummy([side, side]);
    im::same_line();
    im::text(&format!("RGB {}, {}, {}", rgb[0], rgb[1], rgb[2]));
}

impl App {
    pub(crate) fn draw_properties(&mut self) {
        if !self.has_document() {
            im::text_disabled(self.t(T::NoSelection));
            return;
        }

        if let Some(selected) = self.selection() {
            self.draw_selection_properties(selected);
        } else {
            im::text_disabled(self.t(T::NoSelection));
        }

        if let (Kind::Img, Some(archive)) = (self.kind, &self.archive) {
            let key = format!("{}|{}", self.path.display(), archive.entries.len());
            if self.archive_origin.as_ref().is_none_or(|(k, _)| *k != key) {
                let entries = archive.entries.iter().map(|e| (e.name.as_str(), e.data.as_slice()));
                self.archive_origin = Some((key, gtacore::identify::archive_origin(entries).verdict));
            }
            im::separator_text(self.t(T::ArchiveSection));
            draw_row(self.t(T::FileWord), &self.document_name());
            draw_row(self.t(T::EntriesLabel), &self.rows.len().to_string());
            if let Some((_, verdict)) = &self.archive_origin {
                draw_row(self.t(T::Origin), verdict);
            }
            let layout = if archive.layout_recovered { T::LayoutRecovered } else { T::LayoutDirectory };
            draw_row(self.t(T::LayoutWord), self.t(layout));
            if archive.unlisted_sectors > 0 {
                draw_row(self.t(T::UnlistedWord), &archive.unlisted_sectors.to_string());
            }
            const MAX_WARNINGS: usize = 6;
            for w in archive.warnings.iter().take(MAX_WARNINGS) {
                draw_finding(&format!("WARNING: {w}"));
            }
            if archive.warnings.len() > MAX_WARNINGS {
                im::text_disabled(&format!("+ {} {}", archive.warnings.len() - MAX_WARNINGS, self.t(T::AndMore)));
            }
        }
    }

    fn draw_selection_properties(&mut self, selected: usize) {
        let row = self.rows[selected].clone();
        draw_row(self.t(T::ColName), &row.name);

        // The archive entry, or the file itself when one is open on its own.
        let origin = match (self.kind, &self.archive) {
            (Kind::Img, Some(a)) => a.entries.get(selected).and_then(|e| ops::file_origin(&row.name, &e.data)),
            (Kind::Dff | Kind::Col | Kind::Txd, _) => ops::file_origin(&self.document_name(), &self.file_bytes),
            _ => None,
        };
        if let Some(origin) = origin {
            draw_row(self.t(T::Origin), origin);
        }

        match self.kind {
            Kind::Img | Kind::Dff | Kind::Col => {
                draw_row(self.t(T::ColType), if row.kind.is_empty() { "-" } else { &row.kind });
                let mut size = format!("{} B", row.bytes);
                if self.kind == Kind::Img {
                    let sectors = self.archive.as_ref().and_then(|a| a.entries.get(selected)).map_or(0, |e| e.data.len() / img::SECTOR);
                    size += &format!("  ({sectors} {})", self.t(T::SectorsWord));
                }
                draw_row(self.t(T::ColSize), &size);
                if self.kind == Kind::Img {
                    draw_row(self.t(T::ColState), self.state_text(row.state));
                }
                if row.kind == "DFF" || row.kind == "TXD" {
                    im::text_disabled(self.t(T::ColCheck));
                    im::same_line_at(135.0);
                    im::text_colored(check_color(row.check), self.check_text(row.check));
                    // A file that checks OK needs no explanation.
                    if !row.why.is_empty() && row.check != Check::Ok {
                        colored_wrapped(check_color(row.check), &row.why);
                    }
                }
            }
            Kind::Txd => {
                if let Some(tex) = self.dictionary.get(selected) {
                    draw_row(self.t(T::Dimensions), &format!("{} x {}", tex.image.width, tex.image.height));
                    draw_row(self.t(T::ColFormat), &row.kind);
                    draw_row(self.t(T::ColAlpha), &row.alpha);
                    if !tex.mask.is_empty() {
                        draw_row(self.t(T::MaskName), &tex.mask);
                    }
                    draw_row(self.t(T::RasterFlags), &format!("0x{:X}", tex.raster_flags));
                    im::set_next_item_width(-1.0);
                    im::input_text("##txdname", None, &mut self.txd_rename, 32, 0);
                    if im::button(self.t(T::Rename)) {
                        self.defer(App::rename_txd_texture);
                    }
                }
            }
            Kind::TexDb => self.draw_database_properties(selected),
            Kind::Dat | Kind::None => {}
        }

        // TXD inside an archive: the textures it holds; a click shows that texture in the preview.
        if self.kind == Kind::Img && (!self.sel_textures.is_empty() || !self.sel_texture_error.is_empty()) {
            im::separator_text(&format!("{} ({})", self.t(T::TexturesTitle), self.sel_textures.len()));
            if !self.sel_texture_error.is_empty() {
                colored_wrapped(bad_color(), &self.sel_texture_error);
            }
            let mut clicked = None;
            for (i, tex) in self.sel_textures.iter().enumerate() {
                im::push_id(i);
                let label = format!("{}   {} x {}", tex.name, tex.image.width, tex.image.height);
                if im::selectable(&label, i == self.sel_texture, 0) {
                    clicked = Some(i);
                }
                im::pop_id();
            }
            if let Some(i) = clicked {
                self.show_texture(i);
            }
            im::begin_disabled(!self.preview_image.valid());
            if im::button(self.t(T::ExportPng)) {
                self.defer(App::cmd_export_png);
            }
            im::end_disabled();
            self.draw_txd_users();
        }

        // IFP and IPL: what the file holds.
        if self.kind == Kind::Img && !self.sel_contents.is_empty() {
            self.draw_contents();
        }

        // COL: every collision model of the file; a click shows that model.
        if !self.col_models.is_empty() {
            im::separator_text(&format!("{} ({})", self.t(T::CollisionModels), self.col_models.len()));
            let height = (im::text_line_height_with_spacing() * self.col_models.len() as f32 + 8.0).min(320.0);
            im::begin_child("##collist", [0.0, height], false, 0);
            let mut clicked = None;
            for (i, e) in self.col_models.iter().enumerate() {
                im::push_id(i);
                let name = if e.name.is_empty() { "(unnamed)" } else { &e.name };
                let label =
                    format!("{}  {name}   {} faces, {} boxes, {} spheres", i + 1, e.faces, e.boxes, e.spheres);
                if im::selectable(&label, i == self.col_index, 0) {
                    clicked = Some(i);
                }
                im::pop_id();
            }
            im::end_child();
            if let Some(i) = clicked {
                self.show_collision_model(i);
            }
        }

        // DFF of a vehicle: which paint the viewer uses.
        if !self.paints.is_empty() && self.have_model && self.col_models.is_empty() {
            self.draw_paints();
        }

        // DFF: the texture names it asks for, editable.
        self.draw_texture_renames();

        // DFF: the textures, above the part list so that long lists do not push them out of sight.
        if !self.txd_status.is_empty() {
            self.draw_model_textures();
        }

        // DFF: every part of the model with a switch for whether it is drawn.
        if self.have_model && self.col_models.is_empty() && self.part_shown.len() == self.model.parts.len() && !self.model.parts.is_empty() {
            self.draw_parts();
        }

        // DFF: what the RenderWare checker and the mobile geometry reader found, and the conversions.
        if !self.sel_info.is_empty() && !self.col_models.is_empty() {
            im::separator_text("Collision");
            for line in &self.sel_info {
                draw_finding(line);
            }
        } else if !self.sel_info.is_empty() {
            im::separator_text("RenderWare");
            for line in &self.sel_info {
                draw_finding(line);
            }
            if im::button(&format!("{}##prop", self.t(T::ConvertToPc))) {
                self.defer(|a| a.cmd_convert(false));
            }
            im::same_line();
            if im::button(&format!("{}##prop", self.t(T::ConvertToMobile))) {
                self.defer(|a| a.cmd_convert(true));
            }
        }
    }

    /// The models that use the selected TXD and its child / parent dictionaries; a click goes to the entry.
    fn draw_txd_users(&mut self) {
        let users = &self.txd_users;
        let mut go = None;
        if !users.note.is_empty() {
            draw_finding(&users.note);
        }
        im::separator_text(&format!("{} ({})", self.t(T::TxdUsedBy), users.models.len()));
        if !users.from_ide {
            colored_wrapped(warn_color(), self.t(T::TxdUsedByGuess));
        } else if users.models.is_empty() {
            im::text_disabled(self.t(T::TxdUsedByNone));
        }
        let not_here = self.t(T::TxdNotInImg);
        let list = |items: &[(String, Option<usize>)], id: &str, go: &mut Option<usize>| {
            let height = (im::text_line_height_with_spacing() * items.len() as f32 + 8.0).min(240.0);
            im::begin_child(id, [0.0, height], false, 0);
            for (i, (name, at)) in items.iter().enumerate() {
                im::push_id(i);
                match at {
                    Some(index) => {
                        if im::selectable(name, false, 0) {
                            *go = Some(*index);
                        }
                    }
                    None => im::text_disabled(&format!("{name}  ({not_here})")),
                }
                im::pop_id();
            }
            im::end_child();
        };
        if !users.models.is_empty() {
            list(&users.models, "##txdusers", &mut go);
        }
        if let Some(parent) = &users.parent {
            im::text_disabled(self.t(T::TxdParent));
            list(std::slice::from_ref(parent), "##txdparent", &mut go);
        }
        if !users.children.is_empty() {
            im::text_disabled(&format!("{} ({})", self.t(T::TxdChildren), users.children.len()));
            list(&users.children, "##txdchildren", &mut go);
        }
        if let Some(index) = go {
            self.defer(move |a| a.go_to(index));
        }
    }

    /// The animations of an IFP or the placed objects of an IPL, narrowed by a text.
    fn draw_contents(&mut self) {
        im::separator_text(&format!("{} ({})", self.t(T::Contents), self.sel_contents.len()));
        im::set_next_item_width(-1.0);
        let hint = self.t(T::Search);
        im::input_text("##contents_search", Some(hint), &mut self.contents_search, 128, 0);
        let needle = self.contents_search.to_lowercase();
        im::begin_child("##contents", [0.0, 320.0], false, 0);
        for line in self.sel_contents.iter().filter(|l| needle.is_empty() || l.to_lowercase().contains(&needle)) {
            im::text(line);
        }
        im::end_child();
    }

    /// The combinations of carcols.dat, each with swatches of its colours, and "none".
    fn draw_paints(&mut self) {
        im::separator_text(&format!("{} ({})", self.t(T::PaintSection), self.paints.len()));
        let mut chosen = None;
        let height = im::text_line_height_with_spacing() * (self.paints.len() + 1).min(6) as f32 + 8.0;
        im::begin_child("##paints", [0.0, height], false, 0);
        if im::selectable(self.t(T::PaintNone), self.paint.is_none(), 0) {
            chosen = Some(None);
        }
        let side = im::text_line_height();
        for (i, paint) in self.paints.iter().enumerate() {
            for rgb in &paint.colours {
                let [x, y] = im::cursor_screen_pos();
                let packed = 0xFF00_0000 | u32::from(rgb[2]) << 16 | u32::from(rgb[1]) << 8 | u32::from(rgb[0]);
                im::draw_rect_filled([x, y], [x + side, y + side], packed);
                im::dummy([side, side]);
                im::same_line();
            }
            let numbers: Vec<String> = paint.indices.iter().map(usize::to_string).collect();
            if im::selectable(&format!("{}##paint{i}", numbers.join(", ")), self.paint == Some(i), 0) {
                chosen = Some(Some(i));
            }
        }
        im::end_child();
        if let Some(choice) = chosen {
            self.set_paint(choice);
        }
    }

    /// The textures the model names, each with a switch for whether the viewer draws it.
    fn draw_model_textures(&mut self) {
        im::separator_text(self.t(T::TexturesSection));
        self.txd_status.lines().for_each(draw_finding);
        let mut changes: Vec<(String, bool)> = Vec::new();
        if !self.model_textures.is_empty() || !self.textures_off.is_empty() {
            if im::small_button(&format!("{}##tex", self.t(T::PartsAll))) {
                changes.extend(self.textures_off.keys().map(|k| (k.clone(), true)));
            }
            im::same_line();
            if im::small_button(&format!("{}##tex", self.t(T::PartsNone))) {
                changes.extend(self.model_textures.keys().map(|k| (k.clone(), false)));
            }
        }
        for (i, u) in self.model_uses.iter().enumerate() {
            let mut value = if u.found { format!("{} x {}", u.width, u.height) } else { self.t(T::TextureMissing).to_string() };
            // The database it came from, or the parent or shared dictionary when not the model's own.
            if !u.source.is_empty() {
                value += &format!(" ({})", u.source);
            }
            let key = u.name.to_ascii_lowercase();
            let mut on = self.model_textures.contains_key(&key);
            if on || self.textures_off.contains_key(&key) {
                im::push_id(1000 + i);
                if im::checkbox("##tex", &mut on) {
                    changes.push((key, on));
                }
                im::same_line();
                im::text_wrapped(&format!("{}   {value}", u.name));
                im::pop_id();
            } else {
                draw_row(&u.name, &value);
            }
        }
        for rgb in self.model.untextured_colours() {
            draw_colour_row(self.t(T::FlatColour), rgb);
        }
        for (key, on) in changes {
            self.set_texture_shown(&key, on);
        }
    }

    fn draw_database_properties(&mut self, selected: usize) {
        let state = self.state_text(self.rows[selected].state);
        let Some(db) = &self.db else { return };
        draw_row(self.t(T::Dimensions), &format!("{} x {}", db.width_of(selected), db.height_of(selected)));
        draw_row(self.t(T::AlphaMode), &db.alpha_mode_of(selected).to_string());
        draw_row(self.t(T::MipMode), if db.mip_mode_of(selected) { "1" } else { "0" });
        let affiliate = db.is_affiliate(selected);
        draw_row(self.t(T::Affiliate), self.t(if affiliate { T::Yes } else { T::No }));
        draw_row(self.t(T::ColState), state);
        let mut go = None;
        if affiliate {
            let target = db.affiliate_target_of(selected);
            draw_row(self.t(T::UsesImageOf), &db.affiliate_target_name(selected));
            if let Some(target) = target {
                im::same_line();
                if im::small_button(&format!("{}##gotoTarget", self.t(T::GoTo))) {
                    go = Some(target);
                }
            }
        } else if !self.sel_affiliates.is_empty() {
            im::text_disabled(&format!("{} ({})", self.t(T::UsedByAffiliates), self.sel_affiliates.len()));
            const MAX_SHOWN: usize = 8;
            for &a in self.sel_affiliates.iter().take(MAX_SHOWN) {
                if self.rows.get(a).is_none_or(|r| r.hidden) {
                    continue;
                }
                im::push_id(a);
                if im::selectable(&self.rows[a].name, false, 0) {
                    go = Some(a);
                }
                im::pop_id();
            }
            if self.sel_affiliates.len() > MAX_SHOWN {
                im::text_disabled(&format!("+ {} {}", self.sel_affiliates.len() - MAX_SHOWN, self.t(T::AndMore)));
            }
        }
        let platforms: Vec<&str> = db.platforms().iter().map(|p| p.tag.as_str()).collect();
        draw_row(self.t(T::Platforms), &platforms.join(", "));
        draw_row(self.t(T::PreviewSource), if self.preview_source.is_empty() { "-" } else { &self.preview_source });
        let properties = im::button(&format!("{}##sidebar", self.t(T::Properties)));
        im::separator_text(self.t(T::TxtRow));
        im::push_text_wrap_pos(0.0);
        im::text(&db.entries[selected].line);
        im::pop_text_wrap_pos();
        if let Some(goal) = go {
            self.defer(move |a| a.go_to(goal));
        }
        if properties {
            self.defer(App::open_properties_for_selection);
        }
    }

    fn draw_parts(&mut self) {
        let label = self.t(T::ViewTextures);
        im::checkbox(label, &mut self.show_textures);
        if self.model.has_night() {
            let mut night = self.model.night_shown;
            let label = self.t(T::ViewNight);
            if im::checkbox(label, &mut night) {
                self.set_night(night);
            }
        }
        im::separator_text(&format!("{} ({})", self.t(T::PartsTitle), self.model.parts.len()));
        if im::small_button(self.t(T::PartsAll)) {
            self.part_shown.fill(1);
        }
        im::same_line();
        if im::small_button(self.t(T::PartsNone)) {
            self.part_shown.fill(0);
        }
        im::same_line();
        if im::small_button(self.t(T::PartsDefault)) {
            self.part_shown = mesh::default_visible_parts(&self.model);
        }
        im::text_disabled(self.t(T::PartsHint));
        let list_rows = self.model.parts.len().min(16) as f32;
        im::begin_child("##partlist", [0.0, im::frame_height_with_spacing() * list_rows + 6.0], false, 0);
        for (i, part) in self.model.parts.iter().enumerate() {
            im::push_id(i);
            let mut on = self.part_shown[i] != 0;
            if im::checkbox("##on", &mut on) {
                if im::io().key_ctrl {
                    self.part_shown.fill(0);
                    self.part_shown[i] = 1;
                } else {
                    self.part_shown[i] = u8::from(on);
                }
            }
            im::same_line();
            let mut label = format!("{}   {} tris", part.name, part.indices.len() / 3);
            if part.role == Role::Damaged {
                label += &format!("  ({})", self.t(T::PartDamaged));
            } else if part.role == Role::LowDetail {
                label += &format!("  ({})", self.t(T::PartLowDetail));
            } else if part.duplicate {
                label += &format!("  ({})", self.t(T::PartOverlap));
            }
            if !on {
                im::push_style_color(sys::ImGuiCol_Text as u32, im::style_color(sys::ImGuiCol_TextDisabled as u32));
            }
            im::text(&label);
            if !on {
                im::pop_style_color();
            }
            im::pop_id();
        }
        im::end_child();
    }
}
