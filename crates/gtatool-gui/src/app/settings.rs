//! The Settings menu's choices, kept in gtatool-gui-settings.txt beside the program (one key=value per line).
use super::App;
use crate::text::Language;
use crate::views::{apply_theme, Theme};
use std::path::PathBuf;

/// What the Settings menu holds.
#[derive(Clone, Copy, Debug, Default)]
pub struct Settings {
    pub theme: Theme,
}

fn settings_file() -> Option<PathBuf> {
    Some(std::env::current_exe().ok()?.with_file_name("gtatool-gui-settings.txt"))
}

impl App {
    /// Reads the settings file, when there is one, and applies the theme. Unknown lines are ignored.
    pub fn load_settings(&mut self) {
        if let Some(text) = settings_file().and_then(|f| std::fs::read_to_string(f).ok()) {
            for line in text.lines() {
                let Some((key, value)) = line.split_once('=') else { continue };
                match (key.trim(), value.trim()) {
                    ("theme", v) => self.settings.theme = Theme::from_key(v).unwrap_or_default(),
                    ("language", v) => self.language = if v == "ru" { Language::Russian } else { Language::English },
                    _ => {}
                }
            }
        }
        apply_theme(self.settings.theme);
    }

    /// Writes the settings file; a failure only shows in the status line.
    pub fn save_settings(&mut self) {
        let text = format!(
            "theme={}\nlanguage={}\n",
            self.settings.theme.key(),
            if self.language == Language::Russian { "ru" } else { "en" }
        );
        if let Some(file) = settings_file() {
            if let Err(e) = std::fs::write(&file, text) {
                self.status = format!("settings not saved: {}: {e}", file.display());
            }
        }
    }

    pub fn set_theme(&mut self, theme: Theme) {
        self.settings.theme = theme;
        apply_theme(theme);
        self.save_settings();
    }
}
