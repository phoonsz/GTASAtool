//! Adapting a COL, IFP or binary IPL to the IMG entry it replaces (DFFs go through `model::convert`).
//! The entry is the reference: nothing it holds is lost because the incoming file (say a PS2 one) lacks it.

/// What to put into the archive. `problems` are reasons to ask before replacing.
#[derive(Clone, Debug, Default)]
pub struct Adapted {
    pub data: Vec<u8>,
    /// Empty when the file goes in as it is.
    pub action: String,
    pub warnings: Vec<String>,
    pub problems: Vec<String>,
}

/// `entry` is empty for a new file. Anything that cannot be read is passed through unchanged.
pub fn adapt_for_entry(name: &str, new: &[u8], entry: &[u8]) -> Adapted {
    let mut out = Adapted { data: new.to_vec(), ..Default::default() };
    if entry.is_empty() {
        return out;
    }
    let lower = name.to_ascii_lowercase();
    if lower.ends_with(".col") {
        col(new, entry, &mut out);
    } else if lower.ends_with(".ifp") {
        ifp(new, entry, &mut out);
    } else if lower.ends_with(".ipl") {
        ipl(new, entry, &mut out);
    }
    out
}

fn word(d: &[u8], at: usize) -> Option<usize> {
    Some(u32::from_le_bytes(d.get(at..at.checked_add(4)?)?.try_into().ok()?) as usize)
}

fn name_at(d: &[u8], at: usize, len: usize) -> Option<String> {
    let s = d.get(at..at + len)?;
    Some(String::from_utf8_lossy(s.split(|&c| c == 0).next()?).to_ascii_lowercase())
}

// COL2/COL3 block: fourcc, size, name[22], model id u16, bounds[40], sphere/box/face counts u16, ...
struct Col<'a> {
    name: String,
    data: &'a [u8],
}

fn col_blocks(d: &[u8]) -> Option<Vec<Col<'_>>> {
    let (mut at, mut blocks) = (0, Vec::new());
    while d.get(at..at + 3) == Some(b"COL") {
        let end = at.checked_add(8)?.checked_add(word(d, at + 4)?)?;
        let data = d.get(at..end).filter(|b| b.len() >= 32)?;
        blocks.push(Col { name: name_at(data, 8, 22)?, data });
        at = end;
    }
    // Only sector padding may follow.
    (!blocks.is_empty() && d[at..].iter().all(|&b| b == 0)).then_some(blocks)
}

fn col(new: &[u8], entry: &[u8], out: &mut Adapted) {
    let (Some(from), Some(base)) = (col_blocks(new), col_blocks(entry)) else {
        out.warnings.push("collision not adapted: the file or the entry could not be read".into());
        return;
    };
    let by_name: std::collections::HashMap<&str, &Col> = from.iter().map(|c| (c.name.as_str(), c)).collect();
    // PS2 style: only version 2 blocks, while the entry has newer ones, other model ids or models the file lacks.
    let adapt = from.iter().all(|c| c.data.starts_with(b"COL2"))
        && base.iter().any(|b| match by_name.get(b.name.as_str()) {
            None => true,
            Some(c) => b.data.starts_with(b"COL3") || c.data[30..32] != b.data[30..32],
        });
    if !adapt {
        return;
    }
    let (mut data, mut taken, mut kept) = (Vec::new(), 0, 0);
    for b in &base {
        // Bounds and sphere, box and face counts: equal means the same shape, so the entry's block (with its shadow
        // mesh) stays.
        match by_name.get(b.name.as_str()).filter(|c| c.data.get(32..78) != b.data.get(32..78)) {
            Some(c) => {
                let at = data.len();
                data.extend_from_slice(c.data);
                data[at + 30..at + 32].copy_from_slice(&b.data[30..32]);
                taken += 1;
            }
            None => {
                data.extend_from_slice(b.data);
                kept += 1;
            }
        }
    }
    // Models only the file has (PS2-only models, LODs with collision of their own) keep their blocks: without one, a
    // placed model has no collision model and the game reads a null one in CWorld::Add (DECISIONS 107). The game
    // skips a block whose model no IDE defines.
    let mut extra = 0;
    for c in from.iter().filter(|c| !base.iter().any(|b| b.name == c.name)) {
        data.extend_from_slice(c.data);
        extra += 1;
    }
    out.action = format!("collision merged: {taken} model(s) from the file, {kept} kept from the entry, {extra} only in the file");
    out.data = data;
}

// ANP3: fourcc, size, package name[24], count; each animation: name[24], objects, frame data bytes, flags, then the
// object headers (36 bytes each) with their frames. Frame sizes differ by type, so the declared total is used.
// Returns (name, start, end) of each animation.
pub(crate) fn animations(d: &[u8]) -> Option<Vec<(String, usize, usize)>> {
    if !d.starts_with(b"ANP3") {
        return None;
    }
    let (mut at, mut list) = (36, Vec::new());
    for _ in 0..word(d, 32)? {
        let start = at;
        let name = name_at(d, at, 24)?;
        let headers = word(d, at + 24)?.checked_mul(36)?;
        at = at.checked_add(36)?.checked_add(headers)?.checked_add(word(d, at + 28)?)?;
        if at > d.len() {
            return None;
        }
        list.push((name, start, at));
    }
    Some(list)
}
fn ifp(new: &[u8], entry: &[u8], out: &mut Adapted) {
    if new.get(..4) != entry.get(..4) {
        out.problems.push("this animation file is in another format than the entry".into());
        return;
    }
    let (Some(from), Some(base)) = (animations(new), animations(entry)) else {
        if new != entry {
            out.warnings.push("animations not checked: the file or the entry could not be read".into());
        }
        return;
    };
    let missing: Vec<_> = base.iter().filter(|b| !from.iter().any(|f| f.0 == b.0)).collect();
    if missing.is_empty() {
        return;
    }
    let mut data = new[..from.last().map_or(36, |a| a.2)].to_vec();
    for a in &missing {
        data.extend_from_slice(&entry[a.1..a.2]);
    }
    let size = (data.len() - 8) as u32;
    data[4..8].copy_from_slice(&size.to_le_bytes());
    data[32..36].copy_from_slice(&((from.len() + missing.len()) as u32).to_le_bytes());
    out.action = format!("{} animation(s) the file lacks were kept from the entry", missing.len());
    out.data = data;
}

// A binary IPL places the map objects of its own game version; it cannot be translated to another one.
fn ipl(new: &[u8], entry: &[u8], out: &mut Adapted) {
    if !new.starts_with(b"bnry") || !entry.starts_with(b"bnry") {
        return;
    }
    let (Some(a), Some(b)) = (word(new, 4), word(entry, 4)) else { return };
    if a != b {
        out.problems.push(format!(
            "map placement differs: {a} object(s) in the file, {b} in the entry. It cannot be adapted and must match \
             the game's IDE and IPL data, so keeping the entry is recommended"
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(version: &[u8; 4], name: &str, id: u16, faces: u16) -> Vec<u8> {
        let mut b = version.to_vec();
        b.extend(80u32.to_le_bytes());
        let mut n = name.as_bytes().to_vec();
        n.resize(22, 0);
        b.extend(n);
        b.extend(id.to_le_bytes());
        b.resize(88, 0);
        b[76..78].copy_from_slice(&faces.to_le_bytes());
        b
    }

    #[test]
    fn merges_collision_keeping_ids_and_missing_models() {
        let entry = [block(b"COL3", "a", 7, 1), block(b"COL3", "b", 8, 1), block(b"COL3", "c", 9, 1)].concat();
        let new = [block(b"COL2", "a", 100, 1), block(b"COL2", "b", 101, 5), block(b"COL2", "lodd", 102, 2)].concat();
        let r = adapt_for_entry("x.col", &new, &entry);
        let got = col_blocks(&r.data).unwrap();
        assert_eq!(got.len(), 4);
        assert_eq!(got[0].data, block(b"COL3", "a", 7, 1));
        assert_eq!(got[1].data, block(b"COL2", "b", 8, 5));
        assert_eq!(got[2].data, block(b"COL3", "c", 9, 1));
        // only in the file (a PS2 LOD with its own collision): kept, DECISIONS 107
        assert_eq!(got[3].data, block(b"COL2", "lodd", 102, 2));
    }

    #[test]
    fn keeps_animations_the_file_lacks() {
        let anim = |name: &str| {
            let mut a = name.as_bytes().to_vec();
            a.resize(36, 0);
            a
        };
        let pack = |names: &[&str]| {
            let mut d = b"ANP3".to_vec();
            d.extend([0; 28]);
            d.extend((names.len() as u32).to_le_bytes());
            names.iter().for_each(|n| d.extend(anim(n)));
            d
        };
        let r = adapt_for_entry("x.ifp", &pack(&["a"]), &pack(&["a", "b"]));
        let names: Vec<_> = animations(&r.data).unwrap().into_iter().map(|a| a.0).collect();
        assert_eq!(names, ["a", "b"]);
    }
}
