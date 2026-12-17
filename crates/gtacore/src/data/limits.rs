//! The PS3 game's fixed limits on map data (BLUS31584, DECISIONS 105), checked against the files it will load.
//!
//! Every limit was read from the EBOOT (store constructors 0x68ada4.., CPools::Initialise 0x366a40, CColAccel
//! 0x3e3b90) and agrees with the Android source (ModelInfo.h, Pools.cpp, ColStore.h, ColAccel.h, Streaming.h).
//! Passing one does not fail in the loader: the game writes past the end of a table and crashes later.
use crate::data::minfo::Source;
use crate::Result;
use std::collections::{BTreeMap, HashSet};
use std::io::Read;

/// One limit: what is counted, how many the files have, how many the game holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Limit {
    pub what: &'static str,
    pub used: usize,
    pub room: usize,
    pub note: &'static str,
}

impl Limit {
    pub fn over(&self) -> bool {
        self.used > self.room
    }
}

/// Collision models the game records while it reads the map: the ColModel pool's size (10150), or 20000 with the
/// SA_Patcher patch `mapcache` (which also stops the game from using models/CINFO.BIN). Only the streaming loader
/// (FUN_0033bb88) reads COL4 blocks; the first-time loader (FUN_003edb7c, every COL slot at map load) and the by-name
/// loader know COLL, COL2 and COL3 and stop at any other tag (DECISIONS 120).
pub const COL_MODELS: usize = 10150;
pub const COL_MODELS_MAPCACHE: usize = 20000;

const ARCHIVES: [&str; 3] = ["texdb/gta3.img", "texdb/gta_int.img", "texdb/cutscene.img"];

fn read_all(open: &mut Source, name: &str) -> Result<Option<Vec<u8>>> {
    let Some(mut r) = open(name)? else { return Ok(None) };
    let mut b = Vec::new();
    r.read_to_end(&mut b).map_err(|e| format!("{name}: {e}"))?;
    Ok(Some(b))
}

fn game_path(p: &str) -> String {
    p.replace('\\', "/").to_ascii_lowercase()
}

/// (name lower case, offset sectors, size sectors) of a VER2 directory, then the archive read on in offset order
/// for the entries `want` accepts; `each` gets their bytes.
fn scan_archive(
    open: &mut Source,
    name: &str,
    names: &mut Vec<String>,
    want: &dyn Fn(&str) -> bool,
    each: &mut dyn FnMut(&str, &[u8]),
) -> Result<bool> {
    let Some(mut r) = open(name)? else { return Ok(false) };
    let fail = |e: std::io::Error| format!("{name}: {e}");
    let mut head = [0u8; 8];
    r.read_exact(&mut head).map_err(fail)?;
    if &head[..4] != b"VER2" {
        return Err(format!("{name} is not a VER2 archive"));
    }
    let count = u32::from_le_bytes([head[4], head[5], head[6], head[7]]) as usize;
    let mut dir = vec![0u8; count * 32];
    r.read_exact(&mut dir).map_err(fail)?;
    let mut picked = Vec::new();
    for e in dir.chunks(32) {
        let off = u32::from_le_bytes([e[0], e[1], e[2], e[3]]) as u64 * 2048;
        let size = u16::from_le_bytes([e[4], e[5]]) as u64 * 2048;
        let field = &e[8..];
        let n = String::from_utf8_lossy(&field[..field.iter().position(|&b| b == 0).unwrap_or(24)]).to_ascii_lowercase();
        if want(&n) {
            picked.push((off, size, n.clone()));
        }
        names.push(n);
    }
    picked.sort();
    let mut at = 8 + dir.len() as u64;
    for (off, size, n) in picked {
        if off < at {
            continue; // overlapping entries: not a layout the game writes
        }
        std::io::copy(&mut (&mut r).take(off - at), &mut std::io::sink()).map_err(fail)?;
        let mut b = vec![0u8; size as usize];
        let got = r.read(&mut b).map_err(fail)?;
        let mut total = got;
        while total < b.len() {
            let k = r.read(&mut b[total..]).map_err(fail)?;
            if k == 0 {
                break;
            }
            total += k;
        }
        b.truncate(total);
        at = off + total as u64;
        each(&n, &b);
    }
    Ok(true)
}

/// The model names of the collision models in a COL file: COLL/COL2/COL3/COL4 blocks, each "COLx" + size + body,
/// the body starting with the model name (22 bytes).
pub fn col_models(b: &[u8]) -> Vec<String> {
    let mut out = Vec::new();
    let mut p = 0;
    while p + 8 <= b.len() && &b[p..p + 3] == b"COL" {
        let name = &b[(p + 8).min(b.len())..(p + 30).min(b.len())];
        let name = &name[..name.iter().position(|&c| c == 0).unwrap_or(name.len())];
        out.push(String::from_utf8_lossy(name).to_ascii_lowercase());
        p += 8 + u32::from_le_bytes([b[p + 4], b[p + 5], b[p + 6], b[p + 7]]) as usize;
    }
    out
}

/// (model id, LOD index) of each placement of a binary (streamed) IPL.
fn binary_ipl(b: &[u8]) -> Option<Vec<(u32, i32)>> {
    if b.get(..4)? != b"bnry" {
        return None;
    }
    let w = |at: usize| -> Option<u32> { Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?)) };
    let (count, start) = (w(4)? as usize, w(28)? as usize);
    (0..count).map(|i| Some((w(start + 40 * i + 28)?, w(start + 40 * i + 36)? as i32))).collect()
}

/// (model id, LOD index) of each `inst` line of a text IPL.
fn text_ipl(text: &str) -> Vec<(u32, i32)> {
    let mut out = Vec::new();
    let mut inst = false;
    for l in text.lines() {
        let f: Vec<&str> = l.split('#').next().unwrap_or("").split(',').map(str::trim).collect();
        if f.len() == 1 {
            if !f[0].is_empty() {
                inst = f[0].eq_ignore_ascii_case("inst");
            }
            continue;
        }
        if let (true, Ok(id), Some(Ok(lod))) = (inst && f.len() >= 11, f[0].parse::<u32>(), f.last().map(|x| x.parse::<i32>())) {
            out.push((id, lod));
        }
    }
    out
}

/// Placed model ids that will have no collision model when CWorld::Add takes them (CEntity::GetBoundRect reads it).
/// A model has one from a COL block of its name, from CTempColModels for clumps, or, for a LOD, from its only child
/// (LoadScene: a LOD with one child shares that child's collision). `placed`: per text IPL, its own placements and
/// those of its streamed parts, whose LOD index points into the text IPL's list (CIplStore::LoadIpl).
pub fn without_collision(
    ids: &BTreeMap<u32, String>,
    clumps: &HashSet<u32>,
    blocks: &HashSet<String>,
    placed: &[(Vec<(u32, i32)>, Vec<(u32, i32)>)],
) -> Vec<u32> {
    let mut has: HashSet<u32> =
        ids.iter().filter(|(id, n)| clumps.contains(id) || blocks.contains(n.as_str())).map(|(&id, _)| id).collect();
    for (own, streamed) in placed {
        let all: Vec<&(u32, i32)> = own.iter().chain(streamed).collect();
        let mut children: BTreeMap<i32, usize> = BTreeMap::new();
        for (_, lod) in all.iter().filter(|(_, l)| *l >= 0) {
            *children.entry(*lod).or_default() += 1;
        }
        for (id, lod) in &all {
            if *lod >= 0 && children[lod] == 1 && has.contains(id) {
                if let Some(&(parent, _)) = own.get(*lod as usize) {
                    has.insert(parent);
                }
            }
        }
    }
    let mut lost: Vec<u32> = placed.iter().flat_map(|(o, s)| o.iter().chain(s)).map(|&(id, _)| id).filter(|id| !has.contains(id)).collect();
    lost.sort();
    lost.dedup();
    lost
}

/// Counts of the files `open` gives (the game's view: mods first) against the PS3 limits. `mapcache`: the
/// SA_Patcher patch of that name is in the EBOOT. Also returns problems that are not counts (duplicate ids).
pub fn check(open: &mut Source, mapcache: bool) -> Result<(Vec<Limit>, Vec<String>)> {
    let mut lines = Vec::new();
    for list in ["data/default.dat", "data/gta.dat"] {
        let text = read_all(open, list)?.ok_or_else(|| format!("{list} is missing"))?;
        for l in String::from_utf8_lossy(&text).lines() {
            let w: Vec<String> = l.split('#').next().unwrap_or("").split_whitespace().map(str::to_string).collect();
            if !w.is_empty() {
                lines.push(w);
            }
        }
    }
    let kind = |w: &Vec<String>| w[0].to_ascii_uppercase();
    let mut problems = Vec::new();
    let mut sections: BTreeMap<&'static str, usize> = BTreeMap::new();
    let mut ids: BTreeMap<u32, String> = BTreeMap::new();
    let mut defined: HashSet<String> = HashSet::new();
    let mut clumps: HashSet<u32> = HashSet::new();
    let mut txds = HashSet::new();
    let mut max_id = 0;
    for w in lines.iter().filter(|w| kind(w) == "IDE" && w.len() > 1) {
        let file = game_path(&w[1]);
        let Some(text) = read_all(open, &file)? else {
            problems.push(format!("{file} (named in gta.dat) is missing"));
            continue;
        };
        let mut sec = String::new();
        for l in String::from_utf8_lossy(&text).lines() {
            let f: Vec<&str> = l.split('#').next().unwrap_or("").split(',').map(str::trim).collect();
            if f.len() == 1 {
                if f[0].is_empty() {
                    continue; // blank or comment line: the section goes on
                }
                let k = f[0].to_ascii_lowercase();
                sec = if k == "end" { String::new() } else { k };
                continue;
            }
            let Ok(id) = f[0].parse::<u32>() else { continue };
            let key: &'static str = match sec.as_str() {
                "objs" if f.last().and_then(|x| x.parse::<i64>().ok()).unwrap_or(0) & 0x1000 != 0 => "damage",
                "objs" => "objs",
                "tobj" => "tobj",
                "weap" => "weap",
                "anim" | "hier" => "clump",
                "cars" => "cars",
                "peds" => "peds",
                _ => continue,
            };
            *sections.entry(key).or_default() += 1;
            if key == "clump" {
                clumps.insert(id); // CTempColModels::ms_colModelBBox
            }
            max_id = max_id.max(id);
            let name = f.get(1).unwrap_or(&"").to_ascii_lowercase();
            defined.insert(name.clone());
            if let Some(other) = ids.insert(id, name.clone()) {
                if other != name {
                    problems.push(format!("id {id} is both {other} and {name} ({file})"));
                }
            }
            if let Some(t) = f.get(2) {
                txds.insert(t.to_ascii_lowercase());
            }
        }
    }
    let mut dffs = 0;
    let mut col_files = 0;
    let mut cols: Vec<String> = Vec::new();
    let mut stream_ipls = 0;
    let mut streamed: Vec<(String, Vec<(u32, i32)>)> = Vec::new();
    for a in ARCHIVES {
        let mut names = Vec::new();
        let found = scan_archive(open, a, &mut names, &|n| n.ends_with(".col") || n.ends_with(".ipl"), &mut |n, b| {
            if n.ends_with(".col") {
                cols.extend(col_models(b));
            } else if let Some(list) = binary_ipl(b) {
                streamed.push((n.to_string(), list));
            }
        })?;
        if !found {
            problems.push(format!("{a} is missing"));
        }
        for n in &names {
            if n.ends_with(".dff") {
                dffs += 1;
            } else if n.ends_with(".col") {
                col_files += 1;
            } else if n.ends_with(".ipl") {
                stream_ipls += 1;
            } else if let Some(t) = n.strip_suffix(".txd") {
                txds.insert(t.to_string());
            }
        }
    }
    // the game records the collision of the archives' COL files whose model an IDE defines and owns its collision
    // (LoadCollisionFile): 10145 of the original's 10155; the 10 others are timed models sharing collision with their
    // other-time twin. Counted here: every block of a defined model, at most 10 too many.
    let blocks: HashSet<String> = cols.iter().cloned().collect();
    let cols = cols.iter().filter(|n| defined.contains(n.as_str())).count();
    let mut placed = Vec::new();
    for w in lines.iter().filter(|w| kind(w) == "IPL" && w.len() > 1) {
        if let Some(text) = read_all(open, &game_path(&w[1]))? {
            let stem = game_path(&w[1]).rsplit('/').next().unwrap_or("").trim_end_matches(".ipl").to_string();
            let parts: Vec<&Vec<(u32, i32)>> =
                streamed.iter().filter(|(n, _)| n.starts_with(&format!("{stem}_stream"))).map(|(_, l)| l).collect();
            placed.push((text_ipl(&String::from_utf8_lossy(&text)), parts.into_iter().flatten().copied().collect::<Vec<_>>()));
        }
    }
    let lost = without_collision(&ids, &clumps, &blocks, &placed);
    if !lost.is_empty() {
        let names: Vec<&str> = lost.iter().take(8).map(|&id| ids.get(&id).map_or("?", String::as_str)).collect();
        problems.push(format!(
            "{} placed model(s) get no collision model, the game crashes in CWorld::Add while loading (DECISIONS 107): {}",
            lost.len(),
            names.join(", ")
        ));
    }
    let text_ipls = lines.iter().filter(|w| kind(w) == "IPL").count();
    let s = |k| sections.get(k).copied().unwrap_or(0);
    let col_room = if mapcache { COL_MODELS_MAPCACHE } else { COL_MODELS };
    let limits = vec![
        Limit { what: "highest model id", used: max_id as usize, room: 19999, note: "ids from 20000 are texture slots (Streaming.h RESOURCE_ID_TXD)" },
        Limit { what: "map models (objs)", used: s("objs"), room: 14000, note: "CAtomicModelInfo store 0x92cdac" },
        Limit { what: "damageable models (objs flag 0x1000)", used: s("damage"), room: 70, note: "" },
        Limit { what: "timed models (tobj)", used: s("tobj"), room: 169, note: "" },
        Limit { what: "weapon models (weap)", used: s("weap"), room: 51, note: "" },
        Limit { what: "clump models (anim + hier)", used: s("clump"), room: 92, note: "" },
        Limit { what: "vehicles (cars)", used: s("cars"), room: 212, note: "" },
        Limit { what: "peds (peds)", used: s("peds"), room: 278, note: "" },
        Limit { what: "DFF files in gta3, gta_int, cutscene", used: dffs, room: crate::data::minfo::SLOTS, note: "MINFO.BIN slots" },
        Limit { what: "COL files (+1 generic slot)", used: col_files + 1, room: 255, note: "CColStore pool" },
        Limit {
            what: "collision models",
            used: cols,
            room: col_room,
            note: if mapcache { "recorded while loading (patch mapcache); COL4 blocks are not loaded" } else { "only with patch mapcache; the original map counts 10155 here" },
        },
        Limit { what: "streamed IPL files", used: stream_ipls, room: 256, note: "CIplStore pool" },
        Limit { what: "text IPL files (gta.dat)", used: text_ipls, room: 64, note: "CColAccel IPL sections" },
        Limit { what: "TXD names", used: txds.len(), room: 5000, note: "CTxdStore pool (ids 20000-24999)" },
    ];
    Ok((limits, problems))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lod_takes_the_collision_of_its_only_child() {
        let ids: BTreeMap<u32, String> =
            [(1, "house"), (2, "lodhouse"), (3, "shed"), (4, "lodblock"), (5, "lodalone")].map(|(i, n)| (i, n.to_string())).into();
        let blocks: HashSet<String> = ["house", "shed"].map(str::to_string).into();
        // own: lodhouse (0), lodblock (1), lodalone (2); streamed: house -> 0, shed + house -> 1
        let own = vec![(2, -1), (4, -1), (5, -1)];
        let streamed = vec![(1, 0), (3, 1), (1, 1)];
        let lost = without_collision(&ids, &HashSet::new(), &blocks, &[(own, streamed)]);
        assert_eq!(lost, vec![4, 5]); // two children, and none: no collision
    }

    #[test]
    fn counts_col_blocks() {
        let mut b = Vec::new();
        for _ in 0..3 {
            b.extend_from_slice(b"COL3");
            b.extend_from_slice(&24u32.to_le_bytes());
            b.extend_from_slice(b"wall\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0");
        }
        b.extend_from_slice(&[0; 16]); // sector padding
        assert_eq!(col_models(&b).len(), 3);
    }
}
