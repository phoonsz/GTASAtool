//! Binary IPL (map placement) from another game version. Model ids are not the same in the PS2 and the PS3 game
//! (thousands of ids name other models), so each placement is given the id its model name has in the target's IDE
//! files; placements of models the target lacks are dropped (DECISIONS 83).
use std::collections::BTreeMap;
use std::path::Path;

fn word(d: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(d.get(at..at + 4)?.try_into().ok()?))
}

fn read_ide_files(dir: &Path, found: &mut Vec<Vec<String>>) {
    let Ok(read) = std::fs::read_dir(dir) else { return };
    for e in read.flatten() {
        let p = e.path();
        if p.is_dir() {
            read_ide_files(&p, found);
        } else if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("ide")) {
            if let Ok(bytes) = std::fs::read(&p) {
                found.push(String::from_utf8_lossy(&bytes).lines().map(str::to_string).collect());
            }
        }
    }
}

/// (id -> lower-case model name, lower-case model name -> id) of every object definition (objs, tobj, anim) under `dir`.
pub fn read_ide(dir: &Path) -> (BTreeMap<u32, String>, BTreeMap<String, u32>) {
    let mut files = Vec::new();
    read_ide_files(dir, &mut files);
    let (mut by_id, mut by_name) = (BTreeMap::new(), BTreeMap::new());
    for lines in files {
        let mut inside = false;
        for line in lines {
            let t = line.trim();
            match t {
                "objs" | "tobj" | "anim" => inside = true,
                "end" => inside = false,
                _ if inside => {
                    let mut f = t.split(',').map(str::trim);
                    if let (Some(id), Some(name)) = (f.next().and_then(|i| i.parse::<u32>().ok()), f.next()) {
                        let name = name.to_ascii_lowercase();
                        by_id.insert(id, name.clone());
                        by_name.entry(name).or_insert(id);
                    }
                }
                _ => {}
            }
        }
    }
    (by_id, by_name)
}

/// What a remapped IPL holds.
pub struct Remapped {
    pub data: Vec<u8>,
    pub kept: usize,
    pub dropped: usize,
}

/// The IPL with every placement renamed to the target's ids. None when the file is not a plain binary IPL
/// (instances at 76 and nothing else but parked cars after them).
pub fn remap(data: &[u8], from: &BTreeMap<u32, String>, to: &BTreeMap<String, u32>) -> Option<Remapped> {
    if data.get(..4)? != b"bnry" {
        return None;
    }
    let (count, start) = (word(data, 4)? as usize, word(data, 28)? as usize);
    let end = start.checked_add(count.checked_mul(40)?)?;
    let list = data.get(start..end)?;
    if start != 76 || [8, 12, 16, 24, 32, 36, 40, 44, 48, 52, 56].iter().any(|&at| word(data, at) != Some(0)) {
        return None;
    }
    let mut new_index = vec![-1i32; count];
    let mut kept: Vec<Vec<u8>> = Vec::new();
    for (i, inst) in list.chunks_exact(40).enumerate() {
        let id = word(inst, 28)?;
        let Some(&target) = from.get(&id).and_then(|n| to.get(n)) else { continue };
        let mut inst = inst.to_vec();
        inst[28..32].copy_from_slice(&target.to_le_bytes());
        new_index[i] = kept.len() as i32;
        kept.push(inst);
    }
    for inst in &mut kept {
        let lod = i32::from_le_bytes(inst[36..40].try_into().ok()?);
        let lod = usize::try_from(lod).ok().map_or(-1, |l| new_index.get(l).copied().unwrap_or(-1));
        inst[36..40].copy_from_slice(&lod.to_le_bytes());
    }
    let dropped = count - kept.len();
    let mut out = data[..start].to_vec();
    kept.iter().for_each(|k| out.extend_from_slice(k));
    out.extend_from_slice(&data[end..]);
    out[4..8].copy_from_slice(&(kept.len() as u32).to_le_bytes());
    if let Some(cars) = word(data, 60).filter(|&c| c != 0) {
        out[60..64].copy_from_slice(&(cars - 40 * dropped as u32).to_le_bytes());
    }
    Some(Remapped { kept: kept.len(), dropped, data: out })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inst(id: u32, lod: i32) -> Vec<u8> {
        let mut v = vec![0u8; 28];
        v.extend(id.to_le_bytes());
        v.extend(0u32.to_le_bytes());
        v.extend(lod.to_le_bytes());
        v
    }

    #[test]
    fn renames_ids_drops_unknown_models_and_fixes_lod_and_cars() {
        let mut d = b"bnry".to_vec();
        d.resize(76, 0);
        d[4..8].copy_from_slice(&3u32.to_le_bytes());
        d[28..32].copy_from_slice(&76u32.to_le_bytes());
        d[60..64].copy_from_slice(&196u32.to_le_bytes());
        for i in [inst(5, 2), inst(6, -1), inst(7, -1)] {
            d.extend(i);
        }
        d.extend([9u8; 48]); // a parked car
        let from: BTreeMap<u32, String> = [(5, "a".to_string()), (6, "gone".to_string()), (7, "b".to_string())].into();
        let to: BTreeMap<String, u32> = [("a".to_string(), 50), ("b".to_string(), 70)].into();
        let r = remap(&d, &from, &to).unwrap();
        assert_eq!((r.kept, r.dropped), (2, 1));
        assert_eq!(word(&r.data, 4), Some(2));
        assert_eq!(word(&r.data, 60), Some(156));
        assert_eq!(word(&r.data, 76 + 28), Some(50));
        assert_eq!(word(&r.data, 116 + 28), Some(70));
        assert_eq!(i32::from_le_bytes(r.data[76 + 36..76 + 40].try_into().unwrap()), 1); // lod -> new index of b
        assert_eq!(&r.data[156..], &[9u8; 48][..]);
    }
}
