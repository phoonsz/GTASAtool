//! The Windows common dialogs.
use gtatool_gui::platform::FileFilter;
use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;
use windows::core::{HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_INPROC_SERVER};
use windows::Win32::UI::Controls::Dialogs::*;
use windows::Win32::UI::Shell::{FileOpenDialog, IFileOpenDialog, FOS_FORCEFILESYSTEM, FOS_PATHMUSTEXIST, FOS_PICKFOLDERS, SIGDN_FILESYSPATH};

pub fn path_from_wide(wide: &[u16]) -> PathBuf {
    PathBuf::from(OsString::from_wide(wide))
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// "label\0pattern\0label\0pattern\0\0"
fn filter_list(filters: &[FileFilter]) -> Vec<u16> {
    let mut out: Vec<u16> = filters.iter().flat_map(|f| wide(&f.label).into_iter().chain(wide(&f.pattern))).collect();
    out.push(0);
    out
}

/// Runs an open or save dialog over `buffer`, which holds the suggested name going in and the choice coming out.
fn file_dialog(
    hwnd: HWND,
    title: &str,
    filters: &[FileFilter],
    default_ext: &str,
    buffer: &mut [u16],
    flags: OPEN_FILENAME_FLAGS,
    save: bool,
) -> bool {
    let filter = filter_list(filters);
    let title = wide(title);
    let extension = wide(default_ext);
    let mut dialog = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: hwnd,
        lpstrTitle: PCWSTR(title.as_ptr()),
        lpstrFilter: PCWSTR(filter.as_ptr()),
        lpstrFile: PWSTR(buffer.as_mut_ptr()),
        nMaxFile: buffer.len() as u32,
        lpstrDefExt: if default_ext.is_empty() { PCWSTR::null() } else { PCWSTR(extension.as_ptr()) },
        // The dialog must not move the working folder: relative paths keep their meaning.
        Flags: flags | OFN_EXPLORER | OFN_NOCHANGEDIR,
        ..Default::default()
    };
    // Safety: every string and the buffer outlive the call.
    unsafe {
        if save {
            GetSaveFileNameW(&mut dialog).as_bool()
        } else {
            GetOpenFileNameW(&mut dialog).as_bool()
        }
    }
}

fn first_string(buffer: &[u16]) -> &[u16] {
    &buffer[..buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len())]
}

pub fn pick_open(hwnd: HWND, title: &str, filters: &[FileFilter]) -> Option<PathBuf> {
    let mut buffer = vec![0u16; 32768];
    file_dialog(hwnd, title, filters, "", &mut buffer, OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST, false)
        .then(|| path_from_wide(first_string(&buffer)))
}

/// One selected file comes back as a full path; several as "folder\0file1\0file2\0\0".
pub fn pick_open_many(hwnd: HWND, title: &str, filters: &[FileFilter]) -> Vec<PathBuf> {
    let mut buffer = vec![0u16; 262144];
    let flags = OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_ALLOWMULTISELECT;
    if !file_dialog(hwnd, title, filters, "", &mut buffer, flags, false) {
        return Vec::new();
    }
    let mut parts = buffer.split(|&c| c == 0).take_while(|p| !p.is_empty()).map(path_from_wide);
    let Some(first) = parts.next() else { return Vec::new() };
    let rest: Vec<PathBuf> = parts.map(|name| first.join(name)).collect();
    if rest.is_empty() {
        vec![first]
    } else {
        rest
    }
}

pub fn pick_save(hwnd: HWND, title: &str, suggested: &str, filters: &[FileFilter], default_ext: &str) -> Option<PathBuf> {
    let mut buffer = vec![0u16; 32768];
    for (slot, c) in buffer.iter_mut().zip(suggested.encode_utf16().take(32767)) {
        *slot = c;
    }
    file_dialog(hwnd, title, filters, default_ext, &mut buffer, OFN_OVERWRITEPROMPT | OFN_PATHMUSTEXIST, true)
        .then(|| path_from_wide(first_string(&buffer)))
}

pub fn pick_folder(hwnd: HWND, title: &str) -> Option<PathBuf> {
    // Safety: COM is initialised on this thread; the returned string is freed with CoTaskMemFree.
    unsafe {
        let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let options = dialog.GetOptions().ok()?;
        dialog.SetOptions(options | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST).ok()?;
        dialog.SetTitle(&HSTRING::from(title)).ok()?;
        dialog.Show(Some(hwnd)).ok()?;
        let raw = dialog.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path = path_from_wide(raw.as_wide());
        CoTaskMemFree(Some(raw.0.cast_const().cast()));
        Some(path)
    }
}
