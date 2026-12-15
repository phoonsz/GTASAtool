//! Message, report and conversion dialogs.
use super::*;
use crate::app::{App, Kind, ModalKind};
use crate::text::T;

fn dialog_size(width: f32, height: f32) {
    let viewport = im::main_viewport();
    let size = [width.min(viewport.size[0] * 0.92), height.min(viewport.size[1] * 0.88)];
    im::set_next_window_size(size, sys::ImGuiCond_Appearing as u32);
}

impl App {
    pub(crate) fn draw_modals(&mut self) {
        if self.open_requested != ModalKind::None {
            im::open_popup(match self.open_requested {
                ModalKind::Report => "###report",
                ModalKind::Batch => "###batch",
                ModalKind::Convert => "###convert",
                ModalKind::ExtractChoice => "###extract",
                ModalKind::ConvertDffs => "###convertdffs",
                _ => "###msg",
            });
            self.open_requested = ModalKind::None;
        }
        if self.props_open_pending && !self.props_for_batch {
            im::open_popup("###props");
            self.props_open_pending = false;
        }
        match self.modal {
            ModalKind::Error | ModalKind::Confirm => self.draw_message_modal(),
            ModalKind::Report => self.draw_report_modal(),
            ModalKind::Batch => self.draw_batch_modal(),
            ModalKind::Convert => self.draw_convert_modal(),
            ModalKind::ExtractChoice => self.draw_extract_modal(),
            ModalKind::ConvertDffs => self.draw_convert_dffs_modal(),
            ModalKind::Properties => {
                if let Some(apply) = self.draw_property_editor() {
                    if apply {
                        self.apply_properties_to_selected();
                    }
                    self.modal = ModalKind::None;
                }
            }
            ModalKind::None => {}
        }
    }

    /// Error / question / about box: a section header, wrapped text, plain buttons.
    fn draw_message_modal(&mut self) {
        if !begin_modal("###msg", FITTED_DIALOG_FLAGS) {
            self.modal = ModalKind::None;
            return;
        }
        let question = self.modal == ModalKind::Confirm;
        im::separator_text(&self.modal_title);
        im::push_text_wrap_pos(im::cursor_pos()[0] + 520.0);
        im::text(&self.modal_text);
        im::pop_text_wrap_pos();
        if question {
            if let Some((label, value)) = self.modal_option.as_mut() {
                im::checkbox(label, value);
            }
        }
        im::spacing();

        let mut yes = false;
        let close;
        if question {
            yes = im::button(&self.yes_label);
            im::same_line();
            close = im::button(self.t(T::BatchCancel)) || escape_pressed();
        } else {
            close = im::button(self.t(T::Ok)) || escape_pressed() || im::is_key_pressed(sys::ImGuiKey_Enter as u32);
        }
        if yes || close {
            im::close_current_popup();
            self.modal = ModalKind::None;
        }
        im::end_popup();
        if yes {
            if let Some(f) = self.on_yes.take() {
                self.deferred.push(f); // runs at the start of the next frame, after this one has been drawn
            }
        }
    }

    /// A button that stays pressed (highlighted) while `on`; true when clicked.
    fn toggle_button(label: &str, on: bool, enabled: bool) -> bool {
        im::begin_disabled(!enabled);
        if on {
            im::push_style_color(sys::ImGuiCol_Button as u32, [0.10, 0.43, 0.76, 1.0].into());
            im::push_style_color(sys::ImGuiCol_ButtonHovered as u32, [0.14, 0.50, 0.86, 1.0].into());
        }
        let clicked = im::button(label);
        if on {
            im::pop_style_color();
            im::pop_style_color();
        }
        im::end_disabled();
        clicked && enabled
    }

    /// Extract: how DFFs (as stored / PC / mobile-PS3 / PS2) and TXDs (files / PNG) come out, then OK.
    fn draw_extract_modal(&mut self) {
        if !begin_modal("###extract", FITTED_DIALOG_FLAGS) {
            self.modal = ModalKind::None;
            return;
        }
        im::separator_text(self.t(T::ExtractWhat));
        if self.extract_has_dff {
            im::text_disabled(self.t(T::ExtractDffForm));
            for (form, label) in [(0u8, T::ExtractAsStored), (1, T::TargetPc), (2, T::TargetMobile)] {
                if Self::toggle_button(&format!("{}##df{form}", self.t(label)), self.extract_dff == form, true) {
                    self.extract_dff = form;
                }
                im::same_line();
            }
            if Self::toggle_button(&format!("{}##df3", self.t(T::ExtractPs2)), self.extract_dff == 3, true) {
                self.extract_dff = 3;
            }
        }
        if self.extract_has_txd {
            im::text_disabled(self.t(T::ExtractTxdForm));
            if Self::toggle_button(&format!("{}##tf0", self.t(T::ExtractFiles)), !self.extract_png, true) {
                self.extract_png = false;
            }
            im::same_line();
            if Self::toggle_button(&format!("{}##tf1", self.t(T::ExtractPngOnly)), self.extract_png, true) {
                self.extract_png = true;
            }
        }
        im::spacing();
        let ok = im::button(self.t(T::Ok)) || im::is_key_pressed(sys::ImGuiKey_Enter as u32);
        im::same_line();
        let cancel = im::button(self.t(T::BatchCancel)) || escape_pressed();
        if ok || cancel {
            im::close_current_popup();
            self.modal = ModalKind::None;
        }
        im::end_popup();
        if ok {
            let (all, form, png) = (self.extract_all, self.extract_dff, self.extract_png);
            self.defer(move |a| a.extract_entries(all, form, png));
        }
    }

    /// Convert DFFs: which files, to which platform, into a folder or a new IMG.
    fn draw_convert_dffs_modal(&mut self) {
        if !begin_modal("###convertdffs", FITTED_DIALOG_FLAGS) {
            self.modal = ModalKind::None;
            return;
        }
        im::separator_text(self.t(T::ConvertDffs).trim_end_matches('.'));
        let open_dffs = self.archive.as_ref().filter(|_| self.kind == Kind::Img).map_or(0, |a| {
            a.entries.iter().filter(|e| e.name.to_ascii_lowercase().ends_with(".dff")).count()
        });
        im::text_disabled(self.t(T::ConvertSource));
        if im::radio_button(&format!("{} ({open_dffs})", self.t(T::ConvertSourceImg)), self.batch_files.is_empty()) && open_dffs > 0 {
            self.batch_files.clear();
        }
        let picked = format!("{} ({})", self.t(T::ConvertSourceFiles), self.batch_files.len());
        let mut pick = im::radio_button(&picked, !self.batch_files.is_empty());
        im::same_line();
        pick |= im::small_button(self.t(T::ConvertPick));
        im::text_disabled(self.t(T::ConvertTarget));
        if im::radio_button(&format!("{}##tm", self.t(T::TargetMobile)), self.batch_to_mobile) {
            self.batch_to_mobile = true;
        }
        im::same_line();
        if im::radio_button(&format!("{}##tp", self.t(T::TargetPc)), !self.batch_to_mobile) {
            self.batch_to_mobile = false;
        }
        im::begin_disabled(!self.batch_to_mobile);
        let label = self.t(T::BatchNative);
        im::checkbox(label, &mut self.batch_native);
        im::end_disabled();
        im::text_disabled(self.t(T::ConvertOutput));
        if im::radio_button(self.t(T::ConvertIntoFolder), !self.batch_into_img) {
            self.batch_into_img = false;
        }
        im::same_line();
        if im::radio_button(self.t(T::ConvertIntoImg), self.batch_into_img) {
            self.batch_into_img = true;
        }
        im::spacing();
        let ready = open_dffs > 0 || !self.batch_files.is_empty();
        im::begin_disabled(!ready);
        let go = im::button(self.t(T::ConvertGo));
        im::end_disabled();
        im::same_line();
        let cancel = im::button(self.t(T::BatchCancel)) || escape_pressed();
        if go || cancel {
            im::close_current_popup();
            self.modal = ModalKind::None;
        }
        im::end_popup();
        if pick {
            // The file dialog re-enters the window procedure, so it runs between frames.
            self.defer(App::pick_dffs_for_batch);
        }
        if go {
            self.defer(App::run_convert_dffs);
        }
    }

    fn draw_report_modal(&mut self) {
        dialog_size(820.0, 560.0);
        if !begin_modal("###report", DIALOG_FLAGS) {
            self.modal = ModalKind::None;
            return;
        }
        im::separator_text(&format!("{}: {}", self.t(T::ValidateTitle), self.modal_title));
        im::text_disabled(&format!(
            "{} {}  |  {} {}",
            self.report.problems,
            self.t(T::ProblemsWord),
            self.report.warnings,
            self.t(T::WarningsWord)
        ));

        const BUTTONS_HEIGHT: f32 = 38.0;
        let height = im::content_region_avail()[1] - BUTTONS_HEIGHT;
        im::begin_child("##reportlines", [0.0, height], true, sys::ImGuiWindowFlags_HorizontalScrollbar as u32);
        im::clipped_rows(self.report.lines.len(), None, |i| {
            let line = &self.report.lines[i];
            let prefix = match line.severity {
                Severity::Problem => "PROBLEM  ",
                Severity::Warning => "WARNING  ",
                Severity::Info => "",
            };
            im::push_style_color(sys::ImGuiCol_Text as u32, severity_color(line.severity));
            im::text(&format!("{prefix}{}", line.text));
            im::pop_style_color();
        });
        im::end_child();

        if im::button(self.t(T::CopyReport)) {
            let all: String = self
                .report
                .lines
                .iter()
                .map(|line| {
                    let prefix = match line.severity {
                        Severity::Problem => "PROBLEM: ",
                        Severity::Warning => "WARNING: ",
                        Severity::Info => "",
                    };
                    format!("{prefix}{}\n", line.text)
                })
                .collect();
            im::set_clipboard_text(&all);
        }
        im::same_line();
        if im::button(self.t(T::Close)) || escape_pressed() {
            im::close_current_popup();
            self.modal = ModalKind::None;
        }
        im::end_popup();
    }

    fn draw_convert_modal(&mut self) {
        dialog_size(680.0, 460.0);
        if !begin_modal("###convert", DIALOG_FLAGS) {
            self.modal = ModalKind::None;
            return;
        }
        let target = self.t(if self.convert_to_mobile { T::TargetMobile } else { T::TargetPc });
        im::separator_text(&format!("{}  >  {target}", self.convert_name));
        const BUTTONS_HEIGHT: f32 = 38.0;
        let height = im::content_region_avail()[1] - BUTTONS_HEIGHT;
        im::begin_child("##convertbody", [0.0, height], true, 0);
        let mut ok = false;
        if let Some(c) = &self.converted {
            ok = c.ok;
            if !c.ok {
                colored_wrapped(bad_color(), &format!("{}: {}", self.t(T::CannotConvert), c.error));
            } else {
                colored_wrapped(
                    ok_color(),
                    &format!(
                        "{} {}, {} {}, {} {}, {} B",
                        c.geometries,
                        self.t(T::GeometriesWord),
                        c.vertices,
                        self.t(T::VerticesWord),
                        c.triangles,
                        self.t(T::TrianglesWord),
                        c.data.len()
                    ),
                );
            }
            for w in &c.warnings {
                draw_finding(&format!("WARNING: {w}"));
            }
            if !c.textures.is_empty() {
                im::separator_text(self.t(T::TexturesNeeded));
                for tex in &c.textures {
                    im::bullet_text(tex);
                }
            }
        }
        im::end_child();

        im::begin_disabled(!ok);
        if im::button(self.t(T::SaveConverted)) {
            self.defer(App::save_converted);
        }
        if self.convert_entry.is_some() {
            im::same_line();
            if im::button(self.t(T::ReplaceInArchive)) {
                self.defer(App::replace_with_converted);
                im::close_current_popup();
                self.modal = ModalKind::None;
            }
        }
        im::end_disabled();
        im::same_line();
        if im::button(self.t(T::Close)) || escape_pressed() {
            im::close_current_popup();
            self.modal = ModalKind::None;
        }
        im::end_popup();
    }
}
