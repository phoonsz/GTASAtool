//! The ImGui context and its font, shared by the Windows shell and the headless harness.
use imgui::sys;
use std::ffi::CString;
use std::path::Path;
use std::ptr::null_mut;

/// Creates the context (no .ini file), loads `font` at 17 px with Cyrillic glyphs and applies the theme. A font that
/// cannot be read leaves ImGui's built-in one.
pub fn create_context(font: &Path) {
    let name = CString::new(font.to_string_lossy().as_bytes()).unwrap_or_default();
    // Safety: called once, before any frame, on the GUI thread. The ImGui functions get valid pointers that outlive
    // the calls; the glyph ranges are static data inside ImGui.
    unsafe {
        sys::igCreateContext(null_mut());
        let io = &mut *sys::igGetIO();
        io.IniFilename = std::ptr::null();
        // This ImGui (1.89) draws glyphs between pixels unless advances are snapped, which blurs the text.
        let config = sys::ImFontConfig_ImFontConfig();
        (*config).OversampleH = 1;
        (*config).OversampleV = 1;
        (*config).PixelSnapH = true;
        let ranges = sys::ImFontAtlas_GetGlyphRangesCyrillic(io.Fonts);
        // ImGui asserts on a missing file, so look first.
        let added = font.is_file() && !sys::ImFontAtlas_AddFontFromFileTTF(io.Fonts, name.as_ptr(), 17.0, config, ranges).is_null();
        if !added {
            sys::ImFontAtlas_AddFontDefault(io.Fonts, std::ptr::null());
        }
        sys::ImFontConfig_destroy(config);
    }
    crate::apply_theme(crate::Theme::Dark);
}

/// The font atlas as RGBA8: (pixels, width, height). Valid while the context lives.
pub fn atlas_pixels() -> (&'static [u8], u32, u32) {
    // Safety: the context exists; the atlas owns the pixels until the context is destroyed.
    unsafe {
        let io = &*sys::igGetIO();
        let mut pixels = null_mut();
        let (mut w, mut h, mut bpp) = (0, 0, 0);
        sys::ImFontAtlas_GetTexDataAsRGBA32(io.Fonts, &mut pixels, &mut w, &mut h, &mut bpp);
        (std::slice::from_raw_parts(pixels, (w * h * 4) as usize), w as u32, h as u32)
    }
}

pub fn set_atlas_texture(id: usize) {
    // Safety: the context exists.
    unsafe {
        let io = &*sys::igGetIO();
        sys::ImFontAtlas_SetTexID(io.Fonts, id as sys::ImTextureID);
    }
}
