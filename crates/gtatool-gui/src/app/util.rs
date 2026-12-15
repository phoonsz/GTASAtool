//! File helpers and small text helpers shared by the app.
use super::*;

/// "812 B", "3.4 KB", "1.20 MB"
pub fn human_bytes(n: u64) -> String {
    if n < 1024 {
        format!("{n} B")
    } else if n < 1024 * 1024 {
        format!("{:.1} KB", n as f64 / 1024.0)
    } else {
        format!("{:.2} MB", n as f64 / (1024.0 * 1024.0))
    }
}

pub(crate) fn display_name(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

/// ".img" (lower case, with the dot), or empty.
pub(crate) fn extension(p: &Path) -> String {
    p.extension().map(|e| format!(".{}", e.to_string_lossy().to_lowercase())).unwrap_or_default()
}

pub(crate) fn read_file(p: &Path) -> Result<Vec<u8>, String> {
    std::fs::read(p).map_err(|e| format!("cannot open {}: {e}", p.display()))
}

pub(crate) fn write_file(p: &Path, data: &[u8]) -> Result<(), String> {
    std::fs::write(p, data).map_err(|e| format!("cannot write {}: {e}", p.display()))
}

pub(crate) fn create_dirs(p: &Path) -> Result<(), String> {
    std::fs::create_dir_all(p).map_err(|e| format!("cannot create {}: {e}", p.display()))
}

/// True when both paths exist and name the same file.
pub(crate) fn same_file(a: &Path, b: &Path) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

/// Copies `target` to `target.bak` unless a backup is there already: the first backup keeps the original.
pub(crate) fn keep_backup(target: &Path) -> Result<(), String> {
    if !target.exists() {
        return Ok(());
    }
    let mut bak = target.as_os_str().to_owned();
    bak.push(".bak");
    let bak = PathBuf::from(bak);
    if !bak.exists() {
        std::fs::copy(target, &bak).map_err(|e| format!("cannot write {}: {e}", bak.display()))?;
    }
    Ok(())
}

/// A name from inside a file that may be used as a file name in an output folder.
pub(crate) fn is_safe_name(name: &str) -> bool {
    !name.is_empty() && !name.contains(['/', '\\', ':']) && name != "." && name != ".."
}

/// How the D3D format of a PC texture is shown: the FourCC for DXT, a name for the plain layouts, hex otherwise.
pub(crate) fn format_name(f: u32) -> String {
    match f {
        21 => "ARGB8888".into(),
        22 => "XRGB8888".into(),
        23 => "RGB565".into(),
        24 => "XRGB1555".into(),
        25 => "ARGB1555".into(),
        26 => "ARGB4444".into(),
        50 => "L8".into(),
        51 => "A8L8".into(),
        _ => {
            let bytes = f.to_le_bytes();
            if bytes.iter().all(|&c| (32..=126).contains(&c)) {
                bytes.iter().map(|&c| char::from(c)).collect()
            } else {
                format!("0x{f:X}")
            }
        }
    }
}

/// RenderWare and WDGL findings for a DFF, one line each. "PROBLEM:" / "WARNING:" prefixes are coloured by the UI.
pub(crate) fn describe_dff(data: &[u8]) -> Vec<String> {
    // The verdict itself (first problem / warning) is already shown in the Check row; this adds the rest.
    if ops::is_explained_overrun(data) {
        return ops::describe_wdgl(data);
    }
    let w = gtacore::model::rw::check(data);
    let mut out = vec![format!("{} top-level chunk(s)", w.top_level.len())];
    let overrun = ops::check_entry("x.dff", data).0 == ops::Check::Warning && !w.errors.is_empty();
    out.extend(w.errors.iter().skip(usize::from(overrun)).map(|e| format!("PROBLEM: {e}")));
    let skip = usize::from(!overrun && !w.warnings.is_empty() && w.errors.is_empty());
    out.extend(w.warnings.iter().skip(skip).map(|e| format!("WARNING: {e}")));
    out.extend(ops::describe_wdgl(data));
    out
}
