//! Helpers shared by the commands.
use gtacore::archive::img::ArchiveFile;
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

/// A name that stays inside the folder it is written to.
pub fn is_safe_name(name: &str) -> bool {
    !name.is_empty() && !name.contains(['/', '\\', ':']) && name != "." && name != ".."
}

/// The name of an archive's entry without its extension.
pub fn entry_stem(name: &str) -> &str {
    name.rsplit_once('.').map_or(name, |p| p.0)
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

pub fn is_dictionary(name: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("txd"))
}

/// Files of an IMG archive or a folder, or one file by itself, each read when it is asked for.
pub enum Files {
    Archive(ArchiveFile, Vec<usize>),
    Loose(Vec<(String, PathBuf)>),
}

impl Files {
    /// The files of an archive, or those directly in a folder, whose name is `wanted`.
    pub fn open(source: &Path, wanted: impl Fn(&str) -> bool) -> Result<Files> {
        if source.is_dir() {
            let files = files_in(source, false)?.into_iter().map(|p| (file_name(&p), p));
            return Ok(Files::Loose(files.filter(|(n, _)| wanted(n)).collect()));
        }
        Files::of_archive(source, wanted)
    }

    pub fn of_archive(source: &Path, wanted: impl Fn(&str) -> bool) -> Result<Files> {
        let archive = ArchiveFile::open(source)?;
        let places = (0..archive.len()).filter(|&i| wanted(archive.name(i))).collect();
        Ok(Files::Archive(archive, places))
    }

    /// The texture dictionaries of an archive that are `wanted` (named without ".txd"), or the one .txd file.
    pub fn dictionaries(source: &Path, wanted: impl Fn(&str) -> bool) -> Result<Files> {
        if extension(source) == ".txd" {
            return Ok(Files::Loose(vec![(file_name(source), source.to_path_buf())]));
        }
        Files::of_archive(source, |name| is_dictionary(name) && wanted(entry_stem(name)))
    }

    pub fn len(&self) -> usize {
        match self {
            Files::Archive(_, places) => places.len(),
            Files::Loose(files) => files.len(),
        }
    }

    pub fn name(&self, i: usize) -> &str {
        match self {
            Files::Archive(archive, places) => archive.name(places[i]),
            Files::Loose(files) => &files[i].0,
        }
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        (0..self.len()).map(|i| self.name(i))
    }

    /// What is odd about the archive.
    pub fn warnings(&self) -> Result<Vec<String>> {
        match self {
            Files::Archive(archive, _) => archive.warnings(),
            Files::Loose(_) => Ok(Vec::new()),
        }
    }

    pub fn read(&self, i: usize) -> Result<Vec<u8>> {
        match self {
            Files::Archive(archive, places) => archive.exact(places[i]),
            Files::Loose(files) => read_file(&files[i].1),
        }
    }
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
