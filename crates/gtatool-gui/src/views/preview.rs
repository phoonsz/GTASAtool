//! The preview panel: images and the 3D model view.
// Derived from MobileTexDBEditor by rod1onov98, https://github.com/rod1onov98/MobileTexDBEditor
// Copyright (c) 2026 rod1onov98, MIT License: see crates/gtatool-gui/LICENSE-MobileTexDBEditor.
use super::{colored_wrapped, draw_checker, bad_color};
use crate::app::{start_camera, App, Kind};
use crate::im;
use crate::text::T;
use gtacore::model::mesh::{self, RenderOptions};
use gtacore::ops::lower;
use imgui::sys;

fn same_view(a: &RenderOptions, b: &RenderOptions) -> bool {
    let (x, y) = (&a.camera, &b.camera);
    a.width == b.width
        && a.height == b.height
        && x.yaw == y.yaw
        && x.pitch == y.pitch
        && x.distance == y.distance
        && x.pan_x == y.pan_x
        && x.pan_y == y.pan_y
        && x.wireframe == y.wireframe
        && x.cull_back == y.cull_back
        && x.textures == y.textures
        && a.part_visible == b.part_visible
        && a.background == b.background
}

impl App {
    fn draw_model_view(&mut self) {
        if im::button(self.t(T::ViewReset)) {
            self.camera = start_camera();
        }
        im::same_line();
        let label = self.t(T::ViewWireframe);
        im::checkbox(label, &mut self.camera.wireframe);
        im::same_line();
        let label = self.t(T::ViewCull);
        im::checkbox(label, &mut self.camera.cull_back);
        let all = self.part_shown.len() != self.model.parts.len();
        let shown: usize = self
            .model
            .parts
            .iter()
            .enumerate()
            .filter(|(i, _)| all || self.part_shown[*i] != 0)
            .map(|(_, p)| p.indices.len() / 3)
            .sum();
        im::text_disabled(&format!(
            "{shown} / {} triangles, {} vertices, {}",
            self.model.triangles,
            self.model.vertices,
            self.t(if self.used_gpu { T::ViewGpu } else { T::ViewCpu })
        ));
        im::push_text_wrap_pos(0.0);
        im::text_disabled(self.t(T::ViewHint));
        im::pop_text_wrap_pos();

        let avail = im::content_region_avail();
        if avail[0] < 16.0 || avail[1] < 16.0 {
            return;
        }
        let origin = im::cursor_screen_pos();
        let buttons = sys::ImGuiButtonFlags_MouseButtonLeft
            | sys::ImGuiButtonFlags_MouseButtonRight
            | sys::ImGuiButtonFlags_MouseButtonMiddle;
        im::invisible_button("##model3d", avail, buttons as u32);
        let io = im::io();
        if im::is_item_active() {
            if im::is_mouse_dragging(sys::ImGuiMouseButton_Left as u32) {
                self.camera.yaw -= io.mouse_delta[0] * 0.01;
                self.camera.pitch = (self.camera.pitch + io.mouse_delta[1] * 0.01).clamp(-1.5, 1.5);
            }
            if im::is_mouse_dragging(sys::ImGuiMouseButton_Right as u32)
                || im::is_mouse_dragging(sys::ImGuiMouseButton_Middle as u32)
            {
                let k = 2.0 * 0.45f32.tan() * self.camera.distance / avail[1];
                self.camera.pan_x += io.mouse_delta[0] * k;
                self.camera.pan_y -= io.mouse_delta[1] * k;
            }
        }
        if im::is_item_hovered() && io.mouse_wheel != 0.0 {
            let factor = if io.mouse_wheel > 0.0 { 0.88 } else { 1.14 };
            self.camera.distance = (self.camera.distance * factor).clamp(0.3, 40.0);
        }

        // The software rasteriser runs on the CPU, so it only draws when something changed. It always draws at panel
        // resolution: a half-size picture stretched while dragging looked blurred.
        let draw_size = [avail[0].min(2048.0), avail[1].min(2048.0)];
        let options = RenderOptions {
            camera: self.camera.clone(),
            part_visible: self.part_shown.clone(),
            width: (draw_size[0] as u32).max(8),
            height: (draw_size[1] as u32).max(8),
            background: super::model_background(),
        };
        let textures = self.show_textures.then_some(&self.model_textures);
        let mut texture = self.platform.render_model(self.model_id, &self.model, &options, textures);
        self.used_gpu = texture != 0;
        if !self.used_gpu {
            let stale = self.view_texture == 0
                || self.view_model_id != self.model_id
                || self.view_textured != self.show_textures
                || self.view_options.as_ref().is_none_or(|o| !same_view(o, &options));
            if stale {
                let image = mesh::render_software(&self.model, &options, textures);
                if self.view_texture != 0 {
                    self.graveyard.push(self.view_texture);
                }
                self.view_texture = self.platform.create_texture(&image);
                self.view_options = Some(options);
                self.view_model_id = self.model_id;
                self.view_textured = self.show_textures;
            }
            texture = self.view_texture;
        }
        if texture != 0 {
            im::draw_image(texture, origin, [origin[0] + draw_size[0], origin[1] + draw_size[1]]);
        }
    }

    pub(crate) fn draw_preview(&mut self) {
        if self.have_model {
            self.draw_model_view();
            return;
        }
        if !self.model_error.is_empty() {
            colored_wrapped(bad_color(), &format!("{}: {}", self.t(T::ModelUnavailable), self.model_error));
            return;
        }
        if !self.preview_image.valid() || self.preview_texture == 0 {
            if !self.has_document() {
                im::text_disabled(self.t(T::OpenHint));
            } else if self.selected.is_none() {
                im::text_disabled(self.t(T::NoSelection));
            } else if self.kind == Kind::TexDb && !self.preview_source.is_empty() {
                im::text_wrapped(&self.preview_source);
            } else if !self.sel_texture_error.is_empty() {
                colored_wrapped(bad_color(), &format!("{}: {}", self.t(T::PreviewUnavailable), self.sel_texture_error));
            } else if self.kind == Kind::Img && self.selection().is_some_and(|i| lower(&self.rows[i].name).ends_with(".txd")) {
                im::text_disabled(self.t(T::TxdEmpty));
            } else {
                im::text_disabled(self.t(T::NoImagePreview));
            }
            return;
        }

        let label = self.t(T::Fit);
        im::checkbox(label, &mut self.fit_preview);
        im::same_line();
        if im::button(self.t(T::ActualSize)) {
            self.fit_preview = false;
            self.zoom = 1.0;
        }
        if !self.fit_preview {
            im::same_line();
            im::set_next_item_width(150.0);
            let label = self.t(T::Zoom);
            im::slider_float(label, &mut self.zoom, 0.1, 8.0, "%.2fx", sys::ImGuiSliderFlags_Logarithmic as u32);
        }

        im::separator();
        im::begin_child("##preview_scroll", [0.0, 0.0], false, sys::ImGuiWindowFlags_HorizontalScrollbar as u32);

        let available = im::content_region_avail();
        let (w, h) = (self.preview_image.width as f32, self.preview_image.height as f32);
        let mut scale = self.zoom;
        if self.fit_preview {
            scale = (available[0] / w).min(available[1] / h);
        }
        scale = scale.max(0.01).min(8.0);
        let size = [w * scale, h * scale];

        if self.fit_preview {
            let mut pos = im::cursor_pos();
            if size[0] < available[0] {
                pos[0] += (available[0] - size[0]) * 0.5;
            }
            if size[1] < available[1] {
                pos[1] += (available[1] - size[1]) * 0.5;
            }
            im::set_cursor_pos(pos);
        }

        draw_checker(im::cursor_screen_pos(), size);
        im::image(self.preview_texture, size);

        let io = im::io();
        if im::is_item_hovered() && !self.fit_preview && io.key_ctrl && io.mouse_wheel != 0.0 {
            let factor = if io.mouse_wheel > 0.0 { 1.12 } else { 0.89 };
            self.zoom = (self.zoom * factor).clamp(0.1, 8.0);
        }
        im::end_child();
    }
}
