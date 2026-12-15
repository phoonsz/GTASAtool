//! Which version of the game a file or a whole IMG archive is made for, as far as the bytes tell (docs/FORMATS.md).
use crate::model::convert::{self, DffKind};
use std::collections::BTreeMap;

fn word(data: &[u8], at: usize) -> Option<u32> {
    data.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

fn extension(name: &str) -> String {
    name.rsplit_once('.').map_or_else(String::new, |(_, e)| e.to_ascii_lowercase())
}

/// The platform number of a TXD's first texture.
fn txd_platform(data: &[u8]) -> Option<u32> {
    // dictionary header, its struct, then the first texture: header, struct header, platform
    let first = word(data, 16).map(|s| 24 + s as usize).filter(|&at| word(data, at) == Some(0x15))?;
    word(data, first + 24)
}

/// Which version's format a file is in. None: not a type this is about.
pub fn file_origin(name: &str, data: &[u8]) -> Option<&'static str> {
    Some(match extension(name).as_str() {
        "dff" => match convert::classify_dff(data) {
            DffKind::Ps2Native => "PS2",
            DffKind::MobileNative => "Mobile / PS3",
            DffKind::Pc => "PC format",
            DffKind::PcSkinned => "PC format, skinned (PS3 player.img uses it too)",
            DffKind::NotADff => "unknown (not a model)",
        },
        "txd" => match txd_platform(data) {
            Some(8 | 9) => "PC",
            Some(0x0032_5350) => "PS2",
            Some(5) => "Xbox",
            _ => "unknown",
        },
        "col" => match data.get(..4) {
            Some(b"COLL") => "cannot tell (COL1)",
            Some(b"COL2") => "COL2 (PS2; a few PC and PS3 files too)",
            Some(b"COL3") => "COL3, shared by PC and PS3",
            _ => "unknown",
        },
        "ifp" | "ipl" => "cannot tell (same format in every version)",
        _ => return None,
    })
}

/// What an IFP (ANP3) or a binary IPL holds, one line each; empty for anything else or an unreadable file.
pub fn contents(name: &str, data: &[u8]) -> Vec<String> {
    match extension(name).as_str() {
        "ifp" => crate::import::adapt::animations(data).map_or_else(Vec::new, |list| list.into_iter().map(|a| a.0).collect()),
        "ipl" => placements(data).unwrap_or_default(),
        _ => Vec::new(),
    }
}

// Binary IPL: "bnry", instance count at 4, instance offset at 28; 40 bytes each: position, rotation, model id,
// interior, LOD.
fn placements(data: &[u8]) -> Option<Vec<String>> {
    if data.get(..4)? != b"bnry" {
        return None;
    }
    let (count, start) = (word(data, 4)? as usize, word(data, 28)? as usize);
    let list = data.get(start..start.checked_add(count.checked_mul(40)?)?)?;
    let line = |i: &[u8]| {
        let float = |at| word(i, at).map_or(0.0, f32::from_bits);
        let int = |at| word(i, at).unwrap_or_default() as i32;
        format!("id {}   {:.1} {:.1} {:.1}   interior {}", int(28), float(0), float(4), float(8), int(32))
    };
    Some(list.chunks_exact(40).map(line).collect())
}

/// Files of each type looked at to judge an archive; spread over the whole of it.
const SAMPLE: usize = 60;

#[derive(Debug, Default, PartialEq, Eq)]
pub struct ArchiveOrigin {
    pub verdict: &'static str,
    /// One line per type: what the sampled files are.
    pub evidence: Vec<String>,
}

/// Judges an archive by its models and texture dictionaries; the other types are only listed as evidence.
pub fn archive_origin<'a>(entries: impl IntoIterator<Item = (&'a str, &'a [u8])>) -> ArchiveOrigin {
    let mut by_type: BTreeMap<String, Vec<(&str, &[u8])>> = BTreeMap::new();
    for (name, data) in entries {
        by_type.entry(extension(name)).or_default().push((name, data));
    }
    let mut out = ArchiveOrigin::default();
    let (mut ps2, mut mobile, mut pc_txd, mut pc_dff) = (0, 0, 0, 0);
    for (kind, files) in &by_type {
        let mut found: BTreeMap<&str, usize> = BTreeMap::new();
        let step = (files.len() / SAMPLE).max(1);
        for (name, data) in files.iter().step_by(step) {
            let Some(origin) = file_origin(name, data) else { continue };
            *found.entry(origin).or_default() += 1;
            match (kind.as_str(), origin) {
                ("dff" | "txd", "PS2") => ps2 += 1,
                ("dff", "Mobile / PS3") => mobile += 1,
                ("dff", o) if o.starts_with("PC format") => pc_dff += 1,
                ("txd", "PC") => pc_txd += 1,
                _ => {}
            }
        }
        if !found.is_empty() {
            let list: Vec<String> = found.iter().map(|(o, n)| format!("{o} x{n}")).collect();
            out.evidence.push(format!(".{kind} ({}): {}", files.len(), list.join(", ")));
        }
    }
    out.verdict = if ps2 > 0 && (mobile > 0 || pc_txd > 0) {
        "mixed (PS2 and other formats)"
    } else if ps2 > 0 {
        "PS2"
    } else if mobile > 0 && pc_txd > 0 {
        "mixed (mobile / PS3 models with PC textures)"
    } else if mobile > 0 {
        "Mobile / PS3"
    } else if pc_txd > 0 {
        "PC"
    } else if pc_dff > 0 {
        "cannot tell (PC format models, no textures: PC or PS3)"
    } else {
        "cannot tell (no models or textures)"
    };
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn txd(platform: u32) -> Vec<u8> {
        let mut d = vec![0u8; 56];
        d[16..20].copy_from_slice(&4u32.to_le_bytes()); // dictionary struct size
        d[28..32].copy_from_slice(&0x15u32.to_le_bytes()); // first texture
        d[52..56].copy_from_slice(&platform.to_le_bytes());
        d
    }

    #[test]
    fn lists_what_a_binary_ipl_places() {
        let mut d = b"bnry".to_vec();
        d.resize(76, 0);
        d[4..8].copy_from_slice(&1u32.to_le_bytes());
        d[28..32].copy_from_slice(&76u32.to_le_bytes());
        for value in [1.0f32, 2.0, 3.0, 0.0, 0.0, 0.0, 1.0] {
            d.extend(value.to_le_bytes());
        }
        for value in [615i32, 0, -1] {
            d.extend(value.to_le_bytes());
        }
        assert_eq!(contents("a.ipl", &d), ["id 615   1.0 2.0 3.0   interior 0"]);
        assert!(contents("a.ipl", &d[..90]).is_empty());
    }

    #[test]
    fn judges_an_archive_by_its_textures_and_models() {
        let (ps2, pc) = (txd(0x0032_5350), txd(9));
        assert_eq!(file_origin("a.TXD", &ps2), Some("PS2"));
        assert_eq!(archive_origin([("a.txd", ps2.as_slice())]).verdict, "PS2");
        assert_eq!(archive_origin([("a.txd", pc.as_slice())]).verdict, "PC");
        assert_eq!(archive_origin([("a.txd", pc.as_slice()), ("b.txd", &ps2)]).verdict, "mixed (PS2 and other formats)");
        let only_col = archive_origin([("a.col", b"COL3".as_slice())]);
        assert_eq!(only_col.verdict, "cannot tell (no models or textures)");
        assert_eq!(only_col.evidence, [".col (1): COL3, shared by PC and PS3 x1"]);
    }
}
