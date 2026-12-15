//! Windows shell of the GTASAtool GUI: window, Direct3D 11, common dialogs, drag and drop. Everything the window shows
//! is in the library (the same ImGui code that runs in the headless harness).
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
mod dialogs;
#[cfg(windows)]
mod gpu_model;
#[cfg(windows)]
mod input;
#[cfg(windows)]
mod renderer;
#[cfg(windows)]
mod window;

#[cfg(windows)]
fn main() {
    if let Err(e) = window::run() {
        window::fatal(&e.to_string());
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!("GTASAtoolGui is a Windows program; elsewhere use gtatool_gui_shot or the GTASAtool command line.");
}
