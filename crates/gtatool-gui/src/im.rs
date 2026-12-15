//! The small part of Dear ImGui (1.89, through imgui-sys) the GUI uses, as safe functions. Every function here may
//! only be called between igNewFrame and igRender on the thread that owns the ImGui context, which is where all the
//! drawing code runs.
#![allow(clippy::too_many_arguments)]

use imgui::sys;
use std::ffi::{c_char, CString};
use std::ptr::{null, null_mut};

pub use sys::{ImGuiCol, ImGuiTableColumnFlags, ImGuiTableFlags, ImGuiWindowFlags};

pub type Vec2 = [f32; 2];
pub type Vec4 = [f32; 4];

fn c(s: &str) -> CString {
    // A NUL ends the text, as it does in C++.
    let end = s.find('\0').unwrap_or(s.len());
    CString::new(&s[..end]).unwrap_or_default()
}

fn v2(v: Vec2) -> sys::ImVec2 {
    sys::ImVec2 { x: v[0], y: v[1] }
}

fn v4(v: Vec4) -> sys::ImVec4 {
    sys::ImVec4 { x: v[0], y: v[1], z: v[2], w: v[3] }
}

fn out2(f: impl FnOnce(*mut sys::ImVec2)) -> Vec2 {
    let mut v = sys::ImVec2 { x: 0.0, y: 0.0 };
    f(&mut v);
    [v.x, v.y]
}

const PERCENT_S: *const c_char = c"%s".as_ptr();

// ---- windows and layout

pub fn begin(name: &str, flags: u32) -> bool {
    unsafe { sys::igBegin(c(name).as_ptr(), null_mut(), flags as _) }
}
pub fn end() {
    unsafe { sys::igEnd() }
}
pub fn begin_child(id: &str, size: Vec2, border: bool, flags: u32) -> bool {
    unsafe { sys::igBeginChild_Str(c(id).as_ptr(), v2(size), border, flags as _) }
}
pub fn end_child() {
    unsafe { sys::igEndChild() }
}
pub fn same_line() {
    unsafe { sys::igSameLine(0.0, -1.0) }
}
pub fn same_line_spaced(spacing: f32) {
    unsafe { sys::igSameLine(0.0, spacing) }
}
pub fn same_line_at(x: f32) {
    unsafe { sys::igSameLine(x, -1.0) }
}
pub fn separator() {
    unsafe { sys::igSeparator() }
}
pub fn spacing() {
    unsafe { sys::igSpacing() }
}
pub fn dummy(size: Vec2) {
    unsafe { sys::igDummy(v2(size)) }
}
pub fn align_text_to_frame_padding() {
    unsafe { sys::igAlignTextToFramePadding() }
}
pub fn set_next_item_width(w: f32) {
    unsafe { sys::igSetNextItemWidth(w) }
}
pub fn push_text_wrap_pos(x: f32) {
    unsafe { sys::igPushTextWrapPos(x) }
}
pub fn pop_text_wrap_pos() {
    unsafe { sys::igPopTextWrapPos() }
}
pub fn content_region_avail() -> Vec2 {
    out2(|p| unsafe { sys::igGetContentRegionAvail(p) })
}
pub fn content_region_max() -> Vec2 {
    out2(|p| unsafe { sys::igGetContentRegionMax(p) })
}
pub fn window_pos() -> Vec2 {
    out2(|p| unsafe { sys::igGetWindowPos(p) })
}
pub fn item_rect_max() -> Vec2 {
    out2(|p| unsafe { sys::igGetItemRectMax(p) })
}
pub fn cursor_pos() -> Vec2 {
    out2(|p| unsafe { sys::igGetCursorPos(p) })
}
pub fn cursor_screen_pos() -> Vec2 {
    out2(|p| unsafe { sys::igGetCursorScreenPos(p) })
}
pub fn set_cursor_pos(p: Vec2) {
    unsafe { sys::igSetCursorPos(v2(p)) }
}
pub fn calc_text_size(text: &str) -> Vec2 {
    let s = c(text);
    out2(|p| unsafe { sys::igCalcTextSize(p, s.as_ptr(), null(), false, -1.0) })
}
pub fn frame_height_with_spacing() -> f32 {
    unsafe { sys::igGetFrameHeightWithSpacing() }
}
pub fn text_line_height() -> f32 {
    unsafe { sys::igGetTextLineHeight() }
}
pub fn text_line_height_with_spacing() -> f32 {
    unsafe { sys::igGetTextLineHeightWithSpacing() }
}

// ---- viewport, style, input

pub struct Viewport {
    pub size: Vec2,
    pub work_pos: Vec2,
    pub work_size: Vec2,
    pub centre: Vec2,
}

pub fn main_viewport() -> Viewport {
    unsafe {
        let v = &*sys::igGetMainViewport();
        Viewport {
            size: [v.Size.x, v.Size.y],
            work_pos: [v.WorkPos.x, v.WorkPos.y],
            work_size: [v.WorkSize.x, v.WorkSize.y],
            centre: [v.Pos.x + v.Size.x * 0.5, v.Pos.y + v.Size.y * 0.5],
        }
    }
}

pub fn set_next_window_pos(pos: Vec2, cond: u32, pivot: Vec2) {
    unsafe { sys::igSetNextWindowPos(v2(pos), cond as _, v2(pivot)) }
}
pub fn set_next_window_size(size: Vec2, cond: u32) {
    unsafe { sys::igSetNextWindowSize(v2(size), cond as _) }
}

pub fn style_color(col: u32) -> Vec4 {
    unsafe {
        let s = &*sys::igGetStyle();
        let v = s.Colors[col as usize];
        [v.x, v.y, v.z, v.w]
    }
}
pub fn frame_padding() -> Vec2 {
    unsafe {
        let s = &*sys::igGetStyle();
        [s.FramePadding.x, s.FramePadding.y]
    }
}
pub fn item_spacing() -> Vec2 {
    unsafe {
        let s = &*sys::igGetStyle();
        [s.ItemSpacing.x, s.ItemSpacing.y]
    }
}

#[derive(Clone, Copy)]
pub struct Io {
    pub key_ctrl: bool,
    pub key_shift: bool,
    pub key_alt: bool,
    pub key_super: bool,
    pub mouse_delta: Vec2,
    pub mouse_wheel: f32,
    pub want_text_input: bool,
}

pub fn io() -> Io {
    unsafe {
        let io = &*sys::igGetIO();
        Io {
            key_ctrl: io.KeyCtrl,
            key_shift: io.KeyShift,
            key_alt: io.KeyAlt,
            key_super: io.KeySuper,
            mouse_delta: [io.MouseDelta.x, io.MouseDelta.y],
            mouse_wheel: io.MouseWheel,
            want_text_input: io.WantTextInput,
        }
    }
}

pub fn is_key_pressed(key: u32) -> bool {
    unsafe { sys::igIsKeyPressed(key as _, true) }
}

/// Ctrl (and Shift when asked) plus a key, with exactly those modifiers held.
pub fn ctrl_chord(shift: bool, key: u32) -> bool {
    let io = io();
    io.key_ctrl && io.key_shift == shift && !io.key_alt && !io.key_super && is_key_pressed(key)
}

/// A key on its own, with no modifier held.
pub fn plain_key(key: u32) -> bool {
    let io = io();
    !io.key_ctrl && !io.key_shift && !io.key_alt && !io.key_super && is_key_pressed(key)
}

pub fn set_clipboard_text(text: &str) {
    unsafe { sys::igSetClipboardText(c(text).as_ptr()) }
}

// ---- ids, style stacks

pub fn push_id(i: usize) {
    unsafe { sys::igPushID_Int(i as i32) }
}
pub fn push_id_str(s: &str) {
    unsafe { sys::igPushID_Str(c(s).as_ptr()) }
}
pub fn pop_id() {
    unsafe { sys::igPopID() }
}
pub fn push_style_color(col: u32, value: Vec4) {
    unsafe { sys::igPushStyleColor_Vec4(col as _, v4(value)) }
}
pub fn pop_style_color() {
    unsafe { sys::igPopStyleColor(1) }
}
pub fn push_style_var_vec2(var: u32, value: Vec2) {
    unsafe { sys::igPushStyleVar_Vec2(var as _, v2(value)) }
}
pub fn pop_style_var() {
    unsafe { sys::igPopStyleVar(1) }
}
pub fn begin_disabled(disabled: bool) {
    unsafe { sys::igBeginDisabled(disabled) }
}
pub fn end_disabled() {
    unsafe { sys::igEndDisabled() }
}

// ---- text and widgets

pub fn text(s: &str) {
    let s = c(s);
    unsafe { sys::igTextUnformatted(s.as_ptr(), null()) }
}
pub fn text_disabled(s: &str) {
    unsafe { sys::igTextDisabled(PERCENT_S, c(s).as_ptr()) }
}
pub fn text_colored(colour: Vec4, s: &str) {
    unsafe { sys::igTextColored(v4(colour), PERCENT_S, c(s).as_ptr()) }
}
pub fn text_wrapped(s: &str) {
    unsafe { sys::igTextWrapped(PERCENT_S, c(s).as_ptr()) }
}
pub fn bullet_text(s: &str) {
    unsafe { sys::igBulletText(PERCENT_S, c(s).as_ptr()) }
}
pub fn set_tooltip(s: &str) {
    unsafe { sys::igSetTooltip(PERCENT_S, c(s).as_ptr()) }
}

/// A section header: a short line, the text, a line to the right edge (the look of ImGui's later SeparatorText).
pub fn separator_text(label: &str) {
    const PADDING: Vec2 = [20.0, 3.0];
    const THICKNESS: f32 = 3.0;
    let shown = label.split("##").next().unwrap_or("");
    let pos = cursor_screen_pos();
    let width = content_region_avail()[0].max(1.0);
    let text = calc_text_size(shown);
    let height = text[1] + PADDING[1] * 2.0;
    dummy([width, height]);
    let mid = (pos[1] + height * 0.5).floor();
    let text_x = pos[0] + PADDING[0];
    let spacing = item_spacing()[0];
    let colour = color_u32(style_color(sys::ImGuiCol_Separator as u32));
    let text_colour = color_u32(style_color(sys::ImGuiCol_Text as u32));
    let top = mid - THICKNESS * 0.5;
    draw_rect_filled([pos[0], top], [text_x - spacing, top + THICKNESS], colour);
    let after = text_x + text[0] + spacing;
    if after < pos[0] + width {
        draw_rect_filled([after, top], [pos[0] + width, top + THICKNESS], colour);
    }
    let s = c(shown);
    unsafe { sys::ImDrawList_AddText_Vec2(sys::igGetWindowDrawList(), v2([text_x, pos[1] + PADDING[1]]), text_colour, s.as_ptr(), null()) }
}

pub fn button(label: &str) -> bool {
    unsafe { sys::igButton(c(label).as_ptr(), v2([0.0, 0.0])) }
}
pub fn small_button(label: &str) -> bool {
    unsafe { sys::igSmallButton(c(label).as_ptr()) }
}
pub fn invisible_button(id: &str, size: Vec2, flags: u32) -> bool {
    unsafe { sys::igInvisibleButton(c(id).as_ptr(), v2(size), flags as _) }
}
pub fn radio_button(label: &str, active: bool) -> bool {
    unsafe { sys::igRadioButton_Bool(c(label).as_ptr(), active) }
}
pub fn checkbox(label: &str, value: &mut bool) -> bool {
    unsafe { sys::igCheckbox(c(label).as_ptr(), value) }
}
pub fn selectable(label: &str, selected: bool, flags: u32) -> bool {
    unsafe { sys::igSelectable_Bool(c(label).as_ptr(), selected, flags as _, v2([0.0, 0.0])) }
}
pub fn slider_float(label: &str, value: &mut f32, min: f32, max: f32, format: &str, flags: u32) -> bool {
    unsafe { sys::igSliderFloat(c(label).as_ptr(), value, min, max, c(format).as_ptr(), flags as _) }
}

/// A one-line text box over a buffer of `capacity` bytes. `hint` shows while it is empty.
pub fn input_text(label: &str, hint: Option<&str>, value: &mut String, capacity: usize, flags: u32) -> bool {
    let mut buffer = value.as_bytes().to_vec();
    buffer.truncate(capacity - 1);
    buffer.resize(capacity, 0);
    let label = c(label);
    let changed = unsafe {
        let p = buffer.as_mut_ptr().cast::<c_char>();
        match hint {
            Some(h) => sys::igInputTextWithHint(label.as_ptr(), c(h).as_ptr(), p, capacity, flags as _, None, null_mut()),
            None => sys::igInputText(label.as_ptr(), p, capacity, flags as _, None, null_mut()),
        }
    };
    if changed {
        let end = buffer.iter().position(|&b| b == 0).unwrap_or(buffer.len());
        *value = String::from_utf8_lossy(&buffer[..end]).into_owned();
    }
    changed
}

pub fn is_item_hovered() -> bool {
    unsafe { sys::igIsItemHovered(0) }
}
pub fn is_item_active() -> bool {
    unsafe { sys::igIsItemActive() }
}
pub fn is_item_activated() -> bool {
    unsafe { sys::igIsItemActivated() }
}
pub fn is_item_deactivated_after_edit() -> bool {
    unsafe { sys::igIsItemDeactivatedAfterEdit() }
}
pub fn is_mouse_dragging(button: u32) -> bool {
    unsafe { sys::igIsMouseDragging(button as _, 0.0) }
}
pub fn set_scroll_here_y(ratio: f32) {
    unsafe { sys::igSetScrollHereY(ratio) }
}

// ---- drawing

pub fn color_u32(colour: Vec4) -> u32 {
    unsafe { sys::igGetColorU32_Vec4(v4(colour)) }
}
pub fn rgba(r: u8, g: u8, b: u8, a: u8) -> u32 {
    u32::from_le_bytes([r, g, b, a])
}
pub fn draw_rect_filled(min: Vec2, max: Vec2, colour: u32) {
    unsafe { sys::ImDrawList_AddRectFilled(sys::igGetWindowDrawList(), v2(min), v2(max), colour, 0.0, 0) }
}
pub fn push_clip_rect(min: Vec2, max: Vec2) {
    unsafe { sys::ImDrawList_PushClipRect(sys::igGetWindowDrawList(), v2(min), v2(max), true) }
}
pub fn pop_clip_rect() {
    unsafe { sys::ImDrawList_PopClipRect(sys::igGetWindowDrawList()) }
}
pub fn draw_image(texture: usize, min: Vec2, max: Vec2) {
    unsafe {
        sys::ImDrawList_AddImage(sys::igGetWindowDrawList(), texture as sys::ImTextureID, v2(min), v2(max), v2([0.0, 0.0]), v2([1.0, 1.0]), u32::MAX)
    }
}
pub fn image(texture: usize, size: Vec2) {
    unsafe {
        sys::igImage(texture as sys::ImTextureID, v2(size), v2([0.0, 0.0]), v2([1.0, 1.0]), v4([1.0; 4]), v4([0.0; 4]))
    }
}

// ---- menus, combos, popups

pub fn begin_menu_bar() -> bool {
    unsafe { sys::igBeginMenuBar() }
}
pub fn end_menu_bar() {
    unsafe { sys::igEndMenuBar() }
}
pub fn begin_menu(label: &str) -> bool {
    unsafe { sys::igBeginMenu(c(label).as_ptr(), true) }
}
pub fn end_menu() {
    unsafe { sys::igEndMenu() }
}
pub fn menu_item(label: &str, shortcut: Option<&str>, selected: bool, enabled: bool) -> bool {
    let shortcut = shortcut.map(c);
    unsafe { sys::igMenuItem_Bool(c(label).as_ptr(), shortcut.as_ref().map_or(null(), |s| s.as_ptr()), selected, enabled) }
}
pub fn begin_combo(label: &str, preview: &str) -> bool {
    unsafe { sys::igBeginCombo(c(label).as_ptr(), c(preview).as_ptr(), 0) }
}
pub fn end_combo() {
    unsafe { sys::igEndCombo() }
}
pub fn open_popup(id: &str) {
    unsafe { sys::igOpenPopup_Str(c(id).as_ptr(), 0) }
}
pub fn begin_popup_modal(id: &str, flags: u32) -> bool {
    unsafe { sys::igBeginPopupModal(c(id).as_ptr(), null_mut(), flags as _) }
}
pub fn end_popup() {
    unsafe { sys::igEndPopup() }
}
pub fn close_current_popup() {
    unsafe { sys::igCloseCurrentPopup() }
}
pub fn any_popup_open() -> bool {
    unsafe { sys::igIsPopupOpen(null(), (sys::ImGuiPopupFlags_AnyPopupId | sys::ImGuiPopupFlags_AnyPopupLevel) as _) }
}

// ---- tables

pub fn begin_table(id: &str, columns: usize, flags: u32, size: Vec2) -> bool {
    unsafe { sys::igBeginTable(c(id).as_ptr(), columns as i32, flags as _, v2(size), 0.0) }
}
pub fn end_table() {
    unsafe { sys::igEndTable() }
}
pub fn table_setup_column(label: &str, flags: u32, width_or_weight: f32) {
    unsafe { sys::igTableSetupColumn(c(label).as_ptr(), flags as _, width_or_weight, 0) }
}
pub fn table_setup_scroll_freeze(columns: i32, rows: i32) {
    unsafe { sys::igTableSetupScrollFreeze(columns, rows) }
}
pub fn table_headers_row() {
    unsafe { sys::igTableHeadersRow() }
}
pub fn table_next_row() {
    unsafe { sys::igTableNextRow(0, 0.0) }
}
pub fn table_set_column(i: usize) -> bool {
    unsafe { sys::igTableSetColumnIndex(i as i32) }
}

/// The new sort order after a click on a header: None when nothing changed, Some(None) for "document order",
/// Some(Some((column, ascending))) otherwise.
pub fn table_sort_change() -> Option<Option<(usize, bool)>> {
    unsafe {
        let specs = sys::igTableGetSortSpecs();
        if specs.is_null() || !(*specs).SpecsDirty {
            return None;
        }
        let result = if (*specs).SpecsCount > 0 {
            let s = &*(*specs).Specs;
            Some((s.ColumnIndex.max(0) as usize, s.SortDirection() != sys::ImGuiSortDirection_Descending as _))
        } else {
            None
        };
        (*specs).SpecsDirty = false;
        Some(result)
    }
}

/// Calls `draw` for the rows of a `count`-row list that are on screen. `include` is submitted too even when it is off
/// screen, so the caller can scroll to it.
pub fn clipped_rows(count: usize, include: Option<usize>, mut draw: impl FnMut(usize)) {
    unsafe {
        let clipper = sys::ImGuiListClipper_ImGuiListClipper();
        sys::ImGuiListClipper_Begin(clipper, count as i32, -1.0);
        if let Some(i) = include {
            sys::ImGuiListClipper_ForceDisplayRangeByIndices(clipper, i as i32, i as i32 + 1);
        }
        while sys::ImGuiListClipper_Step(clipper) {
            let (from, to) = ((*clipper).DisplayStart.max(0) as usize, (*clipper).DisplayEnd.max(0) as usize);
            for i in from..to.min(count) {
                draw(i);
            }
        }
        sys::ImGuiListClipper_destroy(clipper);
    }
}
