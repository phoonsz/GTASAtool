//! IPL files as a whole: a structural check of binary and text files, and the conversion between games' model numbering
//! (DECISIONS 120). The numbering work itself is `ipl::remap` (binary) and `mapfiles::ipl` (text).
use crate::Result;
use std::collections::BTreeMap;

fn word(d: &[u8], at: usize) -> Option<usize> {
    Some(u32::from_le_bytes(d.get(at..at.checked_add(4)?)?.try_into().ok()?) as usize)
}

/// Binary IPL header, 76 bytes (DragonFF / gtamods "Item Placement"): "bnry", instance count (4), 8 unknown counts and
/// offsets, car count (20), instance offset (28), car offset (60). Instances are 40 bytes, parked cars 48.
pub fn check_binary(d: &[u8]) -> Vec<String> {
    let mut problems = Vec::new();
    if d.len() < 76 {
        return vec![format!("binary IPL header cut short ({} bytes)", d.len())];
    }
    let (count, inst_off, cars, car_off) = (word(d, 4).unwrap_or(0), word(d, 28).unwrap_or(0), word(d, 20).unwrap_or(0), word(d, 60).unwrap_or(0));
    if count > 0 {
        if inst_off < 76 {
            problems.push(format!("instances start at byte {inst_off}, inside the header"));
        } else if inst_off.saturating_add(count.saturating_mul(40)) > d.len() {
            problems.push(format!("{count} instance(s) at byte {inst_off} run past the end of the file ({} bytes)", d.len()));
        }
    }
    if cars > 0 && car_off.saturating_add(cars.saturating_mul(48)) > d.len() {
        problems.push(format!("{cars} parked car(s) at byte {car_off} run past the end of the file"));
    }
    if problems.is_empty() {
        for i in 0..count {
            let at = inst_off + 40 * i;
            let f: Vec<f32> = (0..3).map(|k| f32::from_bits(word(d, at + 4 * k).unwrap_or(0) as u32)).collect();
            if f.iter().any(|v| !v.is_finite() || v.abs() > 1.0e6) {
                problems.push(format!("instance {i} has a position {f:?} that is not a map coordinate"));
                break;
            }
        }
    }
    problems
}

/// Text IPL: sections closed by `end`; an `inst` line has an id, a name, an interior, 3 position floats, 4 rotation
/// floats and an LOD index (11 fields).
pub fn check_text(d: &[u8]) -> Vec<String> {
    let text = String::from_utf8_lossy(d);
    let mut problems = Vec::new();
    let mut sec: Option<String> = None;
    for (n, raw) in text.lines().enumerate() {
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        match &sec {
            None => {
                if line.eq_ignore_ascii_case("end") {
                    problems.push(format!("line {}: `end` outside a section", n + 1));
                } else if line.contains(',') || line.contains(' ') {
                    problems.push(format!("line {}: data outside a section", n + 1));
                } else {
                    sec = Some(line.to_ascii_lowercase());
                }
            }
            Some(s) => {
                if line.eq_ignore_ascii_case("end") {
                    sec = None;
                } else if s == "inst" {
                    let f: Vec<&str> = line.split(',').map(str::trim).collect();
                    let ok = f.len() >= 10 && f[0].parse::<u32>().is_ok() && f[3..10].iter().all(|v| v.parse::<f32>().is_ok());
                    if !ok {
                        problems.push(format!("line {}: not an inst line ({} field(s))", n + 1, f.len()));
                    }
                }
            }
        }
    }
    if let Some(s) = sec {
        problems.push(format!("section `{s}` is not closed by `end`"));
    }
    problems
}

pub fn is_binary(d: &[u8]) -> bool {
    d.starts_with(b"bnry")
}

pub fn check(d: &[u8]) -> Vec<String> {
    if is_binary(d) {
        check_binary(d)
    } else {
        check_text(d)
    }
}

/// The IPL with the model ids of the target. `from` = id -> name of the source's IDE files, `to` = name -> id of the
/// target's. Without them (`None`) the file is only checked and copied: PC, PS3 and Android share one numbering.
/// Returns the file and what could not be translated (said, never silent).
pub fn convert(d: &[u8], ides: Option<(&BTreeMap<u32, String>, &BTreeMap<String, u32>)>) -> Result<(Vec<u8>, Vec<String>)> {
    if let Some(p) = check(d).first() {
        return Err(format!("the IPL file does not read: {p}"));
    }
    let Some((from, to)) = ides else { return Ok((d.to_vec(), Vec::new())) };
    if is_binary(d) {
        let r = super::ipl::remap(d, from, to).ok_or_else(|| {
            let conditions = if word(d, 28) != Some(76) { "instances do not start at byte 76" } else { "header words 8..56 are not all zero (extra sections)" };
            format!("not a plain binary IPL ({conditions}); its ids cannot be translated")
        })?;
        let mut warnings = Vec::new();
        if r.dropped > 0 {
            warnings.push(format!("{} placement(s) dropped: the target's IDE files do not define their model", r.dropped));
        }
        Ok((r.data, warnings))
    } else {
        let text = String::from_utf8_lossy(d).into_owned();
        let (out, unknown) = super::mapfiles::ipl(&text, to);
        let mut warnings = Vec::new();
        if unknown > 0 {
            warnings.push(format!("{unknown} placement(s) of models the target's IDE files do not define keep their source id"));
        }
        Ok((super::mapfiles::with_line_ends(&out, d), warnings))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn binary(ids: &[u32]) -> Vec<u8> {
        let mut d = b"bnry".to_vec();
        d.resize(76, 0);
        d[4..8].copy_from_slice(&(ids.len() as u32).to_le_bytes());
        d[28..32].copy_from_slice(&76u32.to_le_bytes());
        for &id in ids {
            let mut i = vec![0u8; 28];
            i[..4].copy_from_slice(&1.5f32.to_le_bytes());
            i.extend(id.to_le_bytes());
            i.extend([0u8; 8]);
            d.extend(i);
        }
        d
    }

    #[test]
    fn checks_binary_and_text_files() {
        assert!(check(&binary(&[1, 2])).is_empty());
        let mut cut = binary(&[1, 2]);
        cut.truncate(100);
        assert!(!check(&cut).is_empty());
        assert!(check(b"inst\n1, a, 0, 1,2,3, 0,0,0,1, -1\nend\n").is_empty());
        assert!(!check(b"inst\n1, a, 0, 1,2\nend\n").is_empty());
        assert!(!check(b"inst\n1, a, 0, 1,2,3, 0,0,0,1, -1\n").is_empty());
    }

    #[test]
    fn text_ipl_gets_the_target_ids_and_unknown_models_are_said() {
        let text = b"inst\n5, wall, 0, 1,2,3, 0,0,0,1, -1\n6, gone, 0, 1,2,3, 0,0,0,1, -1\nend\r\n";
        let to: BTreeMap<String, u32> = [("wall".to_string(), 77)].into();
        let from = BTreeMap::new();
        let (out, w) = convert(text, Some((&from, &to))).unwrap();
        let s = String::from_utf8(out).unwrap();
        assert!(s.contains("77, wall") && s.contains("6, gone"));
        assert_eq!(w.len(), 1);
        // no IDE files: copied
        assert_eq!(convert(text, None).unwrap().0, text);
    }

    #[test]
    fn binary_ipl_is_renumbered_and_drops_are_said() {
        let d = binary(&[5, 6]);
        let from: BTreeMap<u32, String> = [(5, "a".to_string()), (6, "b".to_string())].into();
        let to: BTreeMap<String, u32> = [("a".to_string(), 50)].into();
        let (out, w) = convert(&d, Some((&from, &to))).unwrap();
        assert_eq!(word(&out, 4), Some(1));
        assert_eq!(word(&out, 76 + 28), Some(50));
        assert!(w[0].starts_with("1 placement"));
        let mut odd = d.clone();
        odd[8] = 1;
        assert!(convert(&odd, Some((&from, &to))).unwrap_err().contains("plain binary IPL"));
    }
}
