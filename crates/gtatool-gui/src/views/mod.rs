//! All drawing, one file per panel or dialog: theme and shared helpers here.
mod batch_dialog;
mod dat_table;
mod frame;
mod list;
mod modals;
mod preview;
mod properties;
mod property_editor;
mod texture_names;

use crate::im::{self, Vec4};
use gtacore::ops::{Check, Severity};
use gtacore::texture::db::StoreAs;
use imgui::sys;
use std::collections::BTreeMap;

/// The look of the window, chosen in the Settings menu.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Theme {
    /// The theme of the former MobileTexDBEditor: near black with blue highlights.
    #[default]
    Dark,
    /// Neutral greys, lighter than Dark, with no coloured highlights.
    Grey,
    Light,
}

impl Theme {
    pub const ALL: [Theme; 3] = [Theme::Dark, Theme::Grey, Theme::Light];

    /// The word stored in the settings file.
    pub fn key(self) -> &'static str {
        match self {
            Theme::Dark => "dark",
            Theme::Grey => "grey",
            Theme::Light => "light",
        }
    }

    pub fn from_key(key: &str) -> Option<Theme> {
        Theme::ALL.into_iter().find(|t| t.key() == key)
    }
}

static CURRENT: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

fn current() -> Theme {
    Theme::ALL[CURRENT.load(std::sync::atomic::Ordering::Relaxed) as usize % 3]
}

pub(crate) fn ok_color() -> Vec4 {
    if current() == Theme::Light { [0.05, 0.50, 0.22, 1.0] } else { [0.35, 0.80, 0.50, 1.0] }
}
pub(crate) fn warn_color() -> Vec4 {
    if current() == Theme::Light { [0.68, 0.42, 0.0, 1.0] } else { [0.95, 0.75, 0.30, 1.0] }
}
pub(crate) fn bad_color() -> Vec4 {
    if current() == Theme::Light { [0.78, 0.12, 0.12, 1.0] } else { [0.95, 0.42, 0.42, 1.0] }
}

/// Window clear colour of the theme in use.
pub fn clear_color() -> [f32; 4] {
    match current() {
        Theme::Dark => [0.025, 0.028, 0.034, 1.0],
        Theme::Grey => [0.11, 0.11, 0.11, 1.0],
        Theme::Light => [0.90, 0.90, 0.91, 1.0],
    }
}

/// Background of the 3D view (top and bottom of its gradient) for the theme in use.
pub(crate) fn model_background() -> [[u8; 3]; 2] {
    match current() {
        Theme::Dark => [[34, 34, 40], [56, 56, 62]],
        Theme::Grey => [[54, 54, 54], [78, 78, 78]],
        Theme::Light => [[236, 236, 238], [206, 207, 211]],
    }
}

/// Colours, rounding and padding. Call after the ImGui context exists, and again when the theme changes.
pub fn apply_theme(theme: Theme) {
    CURRENT.store(Theme::ALL.iter().position(|&t| t == theme).unwrap_or(0) as u8, std::sync::atomic::Ordering::Relaxed);
    // Safety: the caller has created the context, and no frame is being built on another thread.
    let style = unsafe { &mut *sys::igGetStyle() };
    unsafe {
        if theme == Theme::Light {
            sys::igStyleColorsLight(style);
        } else {
            sys::igStyleColorsDark(style);
        }
    }
    let v = |x, y| sys::ImVec2 { x, y };
    style.WindowRounding = 0.0;
    style.ChildRounding = 6.0;
    style.FrameRounding = 5.0;
    style.PopupRounding = 5.0;
    style.ScrollbarRounding = 8.0;
    style.GrabRounding = 5.0;
    style.WindowPadding = v(10.0, 10.0);
    style.FramePadding = v(9.0, 6.0);
    style.ItemSpacing = v(8.0, 7.0);
    style.CellPadding = v(7.0, 5.0);
    style.FrameBorderSize = if theme == Theme::Light { 1.0 } else { 0.0 };

    let mut set = |col: u32, r: f32, g: f32, b: f32, a: f32| {
        style.Colors[col as usize] = sys::ImVec4 { x: r, y: g, z: b, w: a };
    };
    match theme {
        Theme::Dark => {
            set(sys::ImGuiCol_WindowBg as u32, 0.035, 0.039, 0.047, 1.0);
            set(sys::ImGuiCol_ChildBg as u32, 0.052, 0.057, 0.068, 1.0);
            set(sys::ImGuiCol_PopupBg as u32, 0.045, 0.050, 0.060, 1.0);
            set(sys::ImGuiCol_Border as u32, 0.15, 0.17, 0.20, 1.0);
            set(sys::ImGuiCol_FrameBg as u32, 0.075, 0.082, 0.096, 1.0);
            set(sys::ImGuiCol_FrameBgHovered as u32, 0.10, 0.12, 0.15, 1.0);
            set(sys::ImGuiCol_FrameBgActive as u32, 0.12, 0.14, 0.18, 1.0);
            set(sys::ImGuiCol_Button as u32, 0.075, 0.082, 0.096, 1.0);
            set(sys::ImGuiCol_ButtonHovered as u32, 0.11, 0.34, 0.58, 1.0);
            set(sys::ImGuiCol_ButtonActive as u32, 0.10, 0.43, 0.76, 1.0);
            set(sys::ImGuiCol_Header as u32, 0.08, 0.20, 0.34, 1.0);
            set(sys::ImGuiCol_HeaderHovered as u32, 0.10, 0.30, 0.52, 1.0);
            set(sys::ImGuiCol_HeaderActive as u32, 0.10, 0.40, 0.70, 1.0);
            set(sys::ImGuiCol_CheckMark as u32, 0.16, 0.57, 1.0, 1.0);
            set(sys::ImGuiCol_SliderGrab as u32, 0.16, 0.57, 1.0, 1.0);
            set(sys::ImGuiCol_SliderGrabActive as u32, 0.28, 0.67, 1.0, 1.0);
            set(sys::ImGuiCol_Separator as u32, 0.14, 0.16, 0.20, 1.0);
            set(sys::ImGuiCol_TableHeaderBg as u32, 0.065, 0.072, 0.085, 1.0);
            set(sys::ImGuiCol_TableRowBgAlt as u32, 1.0, 1.0, 1.0, 0.018);
            set(sys::ImGuiCol_Text as u32, 0.93, 0.94, 0.96, 1.0);
            set(sys::ImGuiCol_TextDisabled as u32, 0.48, 0.51, 0.57, 1.0);
            set(sys::ImGuiCol_ModalWindowDimBg as u32, 0.0, 0.0, 0.0, 0.55);
        }
        Theme::Grey => {
            set(sys::ImGuiCol_WindowBg as u32, 0.13, 0.13, 0.13, 1.0);
            set(sys::ImGuiCol_ChildBg as u32, 0.16, 0.16, 0.16, 1.0);
            set(sys::ImGuiCol_PopupBg as u32, 0.15, 0.15, 0.15, 1.0);
            set(sys::ImGuiCol_MenuBarBg as u32, 0.15, 0.15, 0.15, 1.0);
            set(sys::ImGuiCol_Border as u32, 0.28, 0.28, 0.28, 1.0);
            set(sys::ImGuiCol_FrameBg as u32, 0.21, 0.21, 0.21, 1.0);
            set(sys::ImGuiCol_FrameBgHovered as u32, 0.27, 0.27, 0.27, 1.0);
            set(sys::ImGuiCol_FrameBgActive as u32, 0.32, 0.32, 0.32, 1.0);
            set(sys::ImGuiCol_Button as u32, 0.23, 0.23, 0.23, 1.0);
            set(sys::ImGuiCol_ButtonHovered as u32, 0.33, 0.33, 0.33, 1.0);
            set(sys::ImGuiCol_ButtonActive as u32, 0.41, 0.41, 0.41, 1.0);
            set(sys::ImGuiCol_Header as u32, 0.29, 0.29, 0.29, 1.0);
            set(sys::ImGuiCol_HeaderHovered as u32, 0.35, 0.35, 0.35, 1.0);
            set(sys::ImGuiCol_HeaderActive as u32, 0.42, 0.42, 0.42, 1.0);
            set(sys::ImGuiCol_CheckMark as u32, 0.90, 0.90, 0.90, 1.0);
            set(sys::ImGuiCol_SliderGrab as u32, 0.62, 0.62, 0.62, 1.0);
            set(sys::ImGuiCol_SliderGrabActive as u32, 0.75, 0.75, 0.75, 1.0);
            set(sys::ImGuiCol_Separator as u32, 0.28, 0.28, 0.28, 1.0);
            set(sys::ImGuiCol_SeparatorHovered as u32, 0.45, 0.45, 0.45, 1.0);
            set(sys::ImGuiCol_SeparatorActive as u32, 0.55, 0.55, 0.55, 1.0);
            set(sys::ImGuiCol_ResizeGrip as u32, 0.30, 0.30, 0.30, 1.0);
            set(sys::ImGuiCol_ResizeGripHovered as u32, 0.45, 0.45, 0.45, 1.0);
            set(sys::ImGuiCol_ResizeGripActive as u32, 0.55, 0.55, 0.55, 1.0);
            set(sys::ImGuiCol_ScrollbarBg as u32, 0.14, 0.14, 0.14, 1.0);
            set(sys::ImGuiCol_ScrollbarGrab as u32, 0.32, 0.32, 0.32, 1.0);
            set(sys::ImGuiCol_ScrollbarGrabHovered as u32, 0.40, 0.40, 0.40, 1.0);
            set(sys::ImGuiCol_ScrollbarGrabActive as u32, 0.48, 0.48, 0.48, 1.0);
            set(sys::ImGuiCol_TableHeaderBg as u32, 0.19, 0.19, 0.19, 1.0);
            set(sys::ImGuiCol_TableBorderStrong as u32, 0.30, 0.30, 0.30, 1.0);
            set(sys::ImGuiCol_TableBorderLight as u32, 0.24, 0.24, 0.24, 1.0);
            set(sys::ImGuiCol_TableRowBgAlt as u32, 1.0, 1.0, 1.0, 0.03);
            set(sys::ImGuiCol_TextSelectedBg as u32, 0.55, 0.55, 0.55, 0.45);
            set(sys::ImGuiCol_NavHighlight as u32, 0.80, 0.80, 0.80, 1.0);
            set(sys::ImGuiCol_Text as u32, 0.92, 0.92, 0.92, 1.0);
            set(sys::ImGuiCol_TextDisabled as u32, 0.60, 0.60, 0.60, 1.0);
            set(sys::ImGuiCol_ModalWindowDimBg as u32, 0.0, 0.0, 0.0, 0.45);
        }
        Theme::Light => {
            set(sys::ImGuiCol_WindowBg as u32, 0.93, 0.93, 0.93, 1.0);
            set(sys::ImGuiCol_ChildBg as u32, 0.98, 0.98, 0.98, 1.0);
            set(sys::ImGuiCol_PopupBg as u32, 0.98, 0.98, 0.98, 1.0);
            set(sys::ImGuiCol_MenuBarBg as u32, 0.89, 0.89, 0.89, 1.0);
            set(sys::ImGuiCol_Border as u32, 0.76, 0.76, 0.76, 1.0);
            set(sys::ImGuiCol_FrameBg as u32, 1.0, 1.0, 1.0, 1.0);
            set(sys::ImGuiCol_FrameBgHovered as u32, 0.88, 0.92, 0.98, 1.0);
            set(sys::ImGuiCol_FrameBgActive as u32, 0.80, 0.87, 0.97, 1.0);
            set(sys::ImGuiCol_Button as u32, 0.88, 0.88, 0.88, 1.0);
            set(sys::ImGuiCol_ButtonHovered as u32, 0.72, 0.82, 0.96, 1.0);
            set(sys::ImGuiCol_ButtonActive as u32, 0.58, 0.72, 0.94, 1.0);
            set(sys::ImGuiCol_Header as u32, 0.80, 0.87, 0.97, 1.0);
            set(sys::ImGuiCol_HeaderHovered as u32, 0.72, 0.82, 0.96, 1.0);
            set(sys::ImGuiCol_HeaderActive as u32, 0.60, 0.74, 0.95, 1.0);
            set(sys::ImGuiCol_CheckMark as u32, 0.10, 0.40, 0.85, 1.0);
            set(sys::ImGuiCol_SliderGrab as u32, 0.25, 0.50, 0.90, 1.0);
            set(sys::ImGuiCol_SliderGrabActive as u32, 0.15, 0.42, 0.85, 1.0);
            set(sys::ImGuiCol_Separator as u32, 0.80, 0.80, 0.80, 1.0);
            set(sys::ImGuiCol_TableHeaderBg as u32, 0.90, 0.90, 0.90, 1.0);
            set(sys::ImGuiCol_TableRowBgAlt as u32, 0.0, 0.0, 0.0, 0.03);
            set(sys::ImGuiCol_Text as u32, 0.10, 0.10, 0.10, 1.0);
            set(sys::ImGuiCol_TextDisabled as u32, 0.42, 0.42, 0.42, 1.0);
            set(sys::ImGuiCol_ModalWindowDimBg as u32, 0.2, 0.2, 0.2, 0.35);
        }
    }
}

pub(crate) fn text_color() -> Vec4 {
    im::style_color(sys::ImGuiCol_Text as u32)
}

pub(crate) fn severity_color(s: Severity) -> Vec4 {
    match s {
        Severity::Problem => bad_color(),
        Severity::Warning => warn_color(),
        Severity::Info => text_color(),
    }
}

pub(crate) fn check_color(c: Check) -> Vec4 {
    match c {
        Check::Problem => bad_color(),
        Check::Warning => warn_color(),
        Check::Ok => ok_color(),
    }
}

pub(crate) fn colored_wrapped(colour: Vec4, text: &str) {
    im::push_style_color(sys::ImGuiCol_Text as u32, colour);
    im::text_wrapped(text);
    im::pop_style_color();
}

/// Lines of a finding list: PROBLEM:/WARNING: prefixes get their colour.
pub(crate) fn draw_finding(line: &str) {
    let colour = if line.starts_with("PROBLEM") || line.contains("PROBLEM:") {
        bad_color()
    } else if line.starts_with("WARNING") {
        warn_color()
    } else {
        text_color()
    };
    colored_wrapped(colour, line);
}

pub(crate) fn draw_checker(position: [f32; 2], size: [f32; 2]) {
    const TILE: f32 = 16.0;
    let (first, second) = match current() {
        Theme::Dark => (im::rgba(43, 46, 53, 255), im::rgba(31, 34, 40, 255)),
        Theme::Grey => (im::rgba(70, 70, 70, 255), im::rgba(54, 54, 54, 255)),
        Theme::Light => (im::rgba(225, 225, 225, 255), im::rgba(200, 200, 200, 255)),
    };
    let end = [position[0] + size[0], position[1] + size[1]];
    let columns = (size[0] / TILE).ceil() as i32;
    let rows = (size[1] / TILE).ceil() as i32;
    im::push_clip_rect(position, end);
    for y in 0..rows {
        for x in 0..columns {
            let min = [position[0] + x as f32 * TILE, position[1] + y as f32 * TILE];
            let max = [(min[0] + TILE).min(end[0]), (min[1] + TILE).min(end[1])];
            im::draw_rect_filled(min, max, if (x + y) & 1 != 0 { first } else { second });
        }
    }
    im::pop_clip_rect();
}

/// Starts a centred modal over a dimmed window. Returns whether it is shown; call im::end_popup() when it is.
pub(crate) fn begin_modal(id: &str, flags: u32) -> bool {
    let viewport = im::main_viewport();
    im::set_next_window_pos(viewport.centre, sys::ImGuiCond_Appearing as u32, [0.5, 0.5]);
    im::begin_popup_modal(id, flags)
}

pub(crate) const DIALOG_FLAGS: u32 =
    (sys::ImGuiWindowFlags_NoTitleBar | sys::ImGuiWindowFlags_NoResize | sys::ImGuiWindowFlags_NoSavedSettings) as u32;
pub(crate) const FITTED_DIALOG_FLAGS: u32 = DIALOG_FLAGS | sys::ImGuiWindowFlags_AlwaysAutoResize as u32;

pub(crate) fn escape_pressed() -> bool {
    im::is_key_pressed(sys::ImGuiKey_Escape as u32)
}

/// Choices of the store-format select, in the order they are listed.
pub(crate) const STORE_CHOICES: [StoreAs; 6] =
    [StoreAs::Auto, StoreAs::Rgba8888, StoreAs::Rgba4444, StoreAs::Rgb565, StoreAs::Dxt1, StoreAs::Dxt5];

/// None for Auto: the caller shows the localized text.
pub(crate) fn store_as_label(how: StoreAs) -> Option<&'static str> {
    match how {
        StoreAs::Rgba8888 => Some("RGBA8888"),
        StoreAs::Rgba4444 => Some("RGBA4444"),
        StoreAs::Rgb565 => Some("RGB565"),
        StoreAs::Dxt1 => Some("DXT1"),
        StoreAs::Dxt5 => Some("DXT5"),
        StoreAs::Auto => None,
    }
}

/// Whether a flag reads as on. mipmode is on when the key is absent, because the game's default is 1.
pub(crate) fn flag_is_on(key: &str, values: &BTreeMap<String, String>) -> bool {
    let value = values.get(key).map(String::as_str);
    if key == "mipmode" {
        value != Some("0")
    } else {
        value == Some("1")
    }
}

/// Stores the value, or removes the key when the value is empty ("not set").
pub(crate) fn set_or_clear(values: &mut BTreeMap<String, String>, key: &str, value: &str) {
    if value.is_empty() {
        values.remove(key);
    } else {
        values.insert(key.to_string(), value.to_string());
    }
}
