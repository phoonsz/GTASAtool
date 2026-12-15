//! Helpers shared by the commands.
use gtacore::{ops, Result};
use std::path::{Path, PathBuf};

pub fn read_file(p: &Path) -> Result<Vec<u8>> {
    std::fs::read(p).map_err(|_| format!("cannot open {}", p.display()))
}

pub fn write_file(p: &Path, data: &[u8]) -> Result<()> {
    std::fs::write(p, data).map_err(|_| format!("cannot write {}", p.display()))
}

pub fn create_dirs(p: &Path) -> Result<()> {
    std::fs::create_dir_all(p).map_err(|e| format!("cannot create {}: {e}", p.display()))
}

pub fn lower(s: &str) -> String {
    s.to_ascii_lowercase()
}

pub fn file_name(p: &Path) -> String {
    p.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

pub fn stem(p: &Path) -> String {
    p.file_stem().unwrap_or_default().to_string_lossy().into_owned()
}

/// ".png", lower case; "" without one.
pub fn extension(p: &Path) -> String {
    p.extension().map_or_else(String::new, |e| format!(".{}", e.to_string_lossy().to_ascii_lowercase()))
}

/// Files of a folder, sorted; `recursive` goes below the top level.
pub fn files_in(dir: &Path, recursive: bool) -> Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    let mut folders = vec![dir.to_path_buf()];
    while let Some(folder) = folders.pop() {
        let listing = std::fs::read_dir(&folder).map_err(|e| format!("cannot read folder {}: {e}", folder.display()))?;
        for entry in listing {
            let p = entry.map_err(|e| e.to_string())?.path();
            if p.is_file() {
                out.push(p);
            } else if recursive && p.is_dir() && !p.is_symlink() {
                folders.push(p);
            }
        }
    }
    out.sort();
    Ok(out)
}

/// Prints the findings of a check: Problem / Warning / Note lines.
pub fn print_report(r: &ops::Report) {
    for line in &r.lines {
        let prefix = match line.severity {
            ops::Severity::Problem => "PROBLEM: ",
            ops::Severity::Warning => "WARNING: ",
            ops::Severity::Info => "NOTE: ",
        };
        println!("{prefix}{}", line.text);
    }
}
