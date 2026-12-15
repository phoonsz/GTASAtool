//! The GTASAtool GUI: window contents, state and commands. Dear ImGui only; no Win32 or Direct3D outside `win`, so the
//! same code runs in the Windows shell and in the headless harness. Same look as the C++ GTASAtoolGui.
pub mod app;
pub mod fonts;
pub mod im;
pub mod platform;
pub mod text;
mod views;

pub use app::App;
pub use views::{apply_theme, clear_color, Theme};
