//! `USRDIR/mods/MODS.IMG` of the PS3 game with the EBOOT patch `modsimg` (DECISIONS 121): a small VER2 archive whose
//! entries replace the entries of the same name (case ignored, the whole 24-byte name) in the game's own archives.
//!
//! The patch only redirects entries the game already has: names, order and count of the original directories stay
//! the same (so MINFO.BIN stays valid), and a name that no archive has is never read by the game. An entry must
//! start below sector 0x100000 (2 GB); the patch ignores the others.
use crate::archive::img::{self, Archive, ENTRY_SIZE};
use crate::Result;
use std::collections::HashMap;
use std::io::Read;

/// Where the patch opens it, below USRDIR (the console's file system is case sensitive: exactly this spelling).
pub const PATH: &str = "mods/MODS.IMG";
/// The archives whose entries it replaces, as game paths (lower case) of the PS3 USRDIR.
pub const GAME_IMAGES: [&str; 8] = [
    "texdb/gta3.img",
    "texdb/gta_int.img",
    "texdb/cutscene.img",
    "texdb/player.img",
    "anim/anim.img",
    "anim/cuts.img",
    "data/paths/carrec.img",
    "data/script/scriptps3.img",
];
/// The patch reads entries at this sector or later as cutscene positions: they are ignored.
pub const SECTOR_LIMIT: u32 = 0x10_0000;

/// The names of a VER2 directory, in order. Only the directory is read.
pub fn directory_names(from: &mut dyn Read, what: &str) -> Result<Vec<String>> {
    let fail = |e: std::io::Error| format!("{what}: {e}");
    let mut head = [0u8; 8];
    from.read_exact(&mut head).map_err(fail)?;
    if &head[..4] != b"VER2" {
        return Err(format!("{what} is not a VER2 archive"));
    }
    let count = u32::from_le_bytes([head[4], head[5], head[6], head[7]]) as usize;
    let mut dir = vec![0u8; count * ENTRY_SIZE];
    from.read_exact(&mut dir).map_err(fail)?;
    Ok(dir
        .chunks_exact(ENTRY_SIZE)
        .map(|e| {
            let f = &e[8..];
            String::from_utf8_lossy(&f[..f.iter().position(|&b| b == 0).unwrap_or(f.len())]).into_owned()
        })
        .collect())
}

/// What one file of the archive replaces.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub name: String,
    /// The game archives that hold the name (empty: none, the game never reads it).
    pub images: Vec<String>,
    /// Why the game will not read this entry from MODS.IMG, if it will not.
    pub unused: Option<String>,
}

/// Which game archives hold each name. `dirs`: (game path, names in that archive).
pub fn targets(names: &[String], dirs: &[(String, Vec<String>)]) -> Vec<Target> {
    let mut by: HashMap<String, Vec<String>> = HashMap::new();
    for (image, list) in dirs {
        for n in list {
            let v = by.entry(n.to_ascii_lowercase()).or_default();
            if !v.contains(image) {
                v.push(image.clone());
            }
        }
    }
    names
        .iter()
        .map(|n| {
            let images = by.get(&n.to_ascii_lowercase()).cloned().unwrap_or_default();
            let read: Vec<&String> = images.iter().filter(|i| !unread_from(i, n)).collect();
            let unused = if images.is_empty() {
                Some("no game archive has this name".to_string())
            } else if read.is_empty() {
                Some(if n.to_ascii_lowercase().ends_with(".dat") && images.iter().any(|i| i == "anim/cuts.img") {
                    format!("the game reads cutscene .DAT files loose: put it in mods/anim/cuts/{n} instead")
                } else {
                    "the game never reads it from that archive".to_string()
                })
            } else {
                None
            };
            Target { name: n.clone(), images, unused }
        })
        .collect()
}

/// Entries the game never reads from that archive: anim.img (its IFPs come from gta3/gta_int) and the cutscene
/// .DAT files of cuts.img (read loose from anim/cuts/).
fn unread_from(image: &str, name: &str) -> bool {
    image == "anim/anim.img" || (image == "anim/cuts.img" && name.to_ascii_lowercase().ends_with(".dat"))
}

/// The archive for `files` (name, bytes), in the given order. `allow_new`: keep names no game archive has (the
/// game ignores them); otherwise they are refused. Returns the archive and what each file replaces.
pub fn build(files: &[(String, Vec<u8>)], dirs: &[(String, Vec<String>)], allow_new: bool) -> Result<(Vec<u8>, Vec<Target>)> {
    let mut a = Archive::default();
    for (name, data) in files {
        img::check_name(name)?;
        a.add(name, data.clone()).map_err(|e| format!("{name}: {e}"))?;
    }
    let names: Vec<String> = files.iter().map(|f| f.0.clone()).collect();
    let t = targets(&names, dirs);
    if !allow_new {
        let missing: Vec<&str> = t.iter().filter(|t| t.images.is_empty()).map(|t| t.name.as_str()).collect();
        if !missing.is_empty() {
            return Err(format!("not in any game archive (the game would not read them; --new keeps them): {}", missing.join(", ")));
        }
    }
    let out = a.build()?;
    let end = (out.len() / img::SECTOR) as u64;
    if end > u64::from(SECTOR_LIMIT) {
        return Err(format!("{end} sectors: entries must start below sector {SECTOR_LIMIT:#x} (2 GB)"));
    }
    Ok((out, t))
}

/// (name, offset, sectors) of each entry of a MODS.IMG directory.
pub fn entries(from: &mut dyn Read) -> Result<Vec<(String, u32, u32)>> {
    let mut head = [0u8; 8];
    from.read_exact(&mut head).map_err(|e| format!("{PATH}: {e}"))?;
    if &head[..4] != b"VER2" {
        return Err(format!("{PATH} is not a VER2 archive"));
    }
    let count = u32::from_le_bytes([head[4], head[5], head[6], head[7]]) as usize;
    let mut dir = vec![0u8; count * ENTRY_SIZE];
    from.read_exact(&mut dir).map_err(|e| format!("{PATH}: {e}"))?;
    Ok(dir
        .chunks_exact(ENTRY_SIZE)
        .map(|e| {
            let f = &e[8..];
            let n = String::from_utf8_lossy(&f[..f.iter().position(|&b| b == 0).unwrap_or(f.len())]).into_owned();
            (n, u32::from_le_bytes(e[0..4].try_into().unwrap()), u32::from(u16::from_le_bytes([e[4], e[5]])))
        })
        .collect())
}
