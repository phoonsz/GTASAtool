//! A whole map from another game version (`game import --whole-map`): its text IDE and IPL files, translated to the
//! target's model numbering. Thousands of ids name other models in the PS2 and the PS3 game (DECISIONS 83) and the
//! game's scripts ask for models by id, so the target's ids are kept: every model gets the id its name has in the
//! target; a model only the source has gets a free id; a model only the target has stays defined (DECISIONS 103).
use std::collections::{BTreeMap, BTreeSet};

/// Sections whose lines define a model: id, name, ...
const DEFINES: [&str; 7] = ["objs", "tobj", "anim", "weap", "hier", "cars", "peds"];

fn section(line: &str) -> Option<&'static str> {
    let t = line.trim().to_ascii_lowercase();
    ["objs", "tobj", "anim", "weap", "hier", "cars", "peds", "path", "2dfx", "txdp", "end", "inst", "zone", "cull",
     "pick", "jump", "tcyc", "auzo", "mult", "occl", "grge", "enex"]
        .into_iter()
        .find(|s| *s == t)
}

fn fields(line: &str) -> Vec<String> {
    line.split('#').next().unwrap_or("").split(',').map(|f| f.trim().to_string()).collect()
}

/// The model definitions of some IDE texts: (id -> lower name, lower name -> id, every id in use).
#[derive(Default, Clone)]
pub struct Numbering {
    pub by_id: BTreeMap<u32, String>,
    pub by_name: BTreeMap<String, u32>,
    pub used: BTreeSet<u32>,
}

impl Numbering {
    pub fn add_text(&mut self, text: &str) {
        let mut sec = None;
        for line in text.lines() {
            if let Some(s) = section(line) {
                sec = Some(s);
                continue;
            }
            if !sec.is_some_and(|s| DEFINES.contains(&s)) {
                continue;
            }
            let f = fields(line);
            if let (Some(id), Some(name)) = (f.first().and_then(|i| i.parse::<u32>().ok()), f.get(1)) {
                let name = name.to_ascii_lowercase();
                self.used.insert(id);
                self.by_id.insert(id, name.clone());
                self.by_name.entry(name).or_insert(id);
            }
        }
    }
}

/// The ids the source's models get in the target: the target's id of the same name, else a free id above every id
/// in use. `source` holds the source's map IDE files only; `target` every IDE of the target game.
pub fn assign(source: &Numbering, target: &Numbering) -> (BTreeMap<String, u32>, Vec<String>) {
    let mut ids = BTreeMap::new();
    let mut fresh = Vec::new();
    let mut next = target.used.iter().next_back().copied().unwrap_or(0) + 1;
    for name in source.by_name.keys() {
        match target.by_name.get(name) {
            Some(&id) => {
                ids.insert(name.clone(), id);
            }
            None => {
                ids.insert(name.clone(), next);
                fresh.push(name.clone());
                next += 1;
            }
        }
    }
    (ids, fresh)
}

/// A source IDE text with the target's ids. `kept` = the target file's own definitions of models the source lacks
/// (lines kept as they are, appended in sections of their kind), so nothing the game asks for disappears.
pub fn ide(source: &str, source_ids: &Numbering, ids: &BTreeMap<String, u32>, kept: &[(String, String)]) -> String {
    let mut out = String::new();
    let mut sec = None;
    for line in source.lines() {
        if let Some(s) = section(line) {
            sec = Some(s);
            out += line;
            out += "\n";
            continue;
        }
        let f = fields(line);
        let first = f.first().and_then(|i| i.parse::<u32>().ok());
        let new_id = match (sec, first) {
            (Some(s), Some(_)) if DEFINES.contains(&s) => f.get(1).and_then(|n| ids.get(&n.to_ascii_lowercase())).copied(),
            (Some("2dfx"), Some(id)) => source_ids.by_id.get(&id).and_then(|n| ids.get(n)).copied(),
            _ => None,
        };
        match new_id {
            Some(id) => out += &replace_first(line, &id.to_string()),
            None => out += line,
        }
        out += "\n";
    }
    let mut by_section: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for (sec, line) in kept {
        by_section.entry(sec.as_str()).or_default().push(line);
    }
    for (sec, lines) in by_section {
        out += &format!("{sec}\n");
        for l in lines {
            out += l;
            out += "\n";
        }
        out += "end\n";
    }
    out
}

/// The definitions in a target IDE text of models that `source` does not define: (section, line).
pub fn target_only(target: &str, source: &Numbering) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut sec = None;
    for line in target.lines() {
        if let Some(s) = section(line) {
            sec = Some(s);
            continue;
        }
        let Some(s) = sec.filter(|s| DEFINES.contains(s)) else { continue };
        let f = fields(line);
        if let (Some(_), Some(name)) = (f.first().and_then(|i| i.parse::<u32>().ok()), f.get(1)) {
            if !source.by_name.contains_key(&name.to_ascii_lowercase()) {
                out.push((s.to_string(), line.trim_end().to_string()));
            }
        }
    }
    out
}

/// Whether a mission script (main*.scm or script*.img bytes) may name model `id` as an argument: an int16 (type 5)
/// or int32 (type 1) constant holding it. A byte match, so it may say yes for a number used for something else.
pub fn script_may_use(script: &[u8], id: u32) -> bool {
    let mut a = vec![5u8];
    a.extend_from_slice(&(id as i16).to_le_bytes());
    let mut b = vec![1u8];
    b.extend_from_slice(&id.to_le_bytes());
    id <= i16::MAX as u32 && script.windows(3).any(|w| w == a.as_slice()) || script.windows(5).any(|w| w == b.as_slice())
}

/// The PS3 EBOOT's store of plain map models (CAtomicModelInfo) holds 14000 (0x92cdac..0x9ec430, 56 bytes each); one
/// more and the game crashes while reading the IDE files (DECISIONS 104).
pub const ATOMIC_MODELS: usize = 14000;

/// Plain map models an IDE text defines: objs lines without the damageable flag 0x1000 (those go to another store).
pub fn atomic_models(text: &str) -> usize {
    let mut sec = None;
    let mut n = 0;
    for line in text.lines() {
        if let Some(s) = section(line) {
            sec = Some(s);
            continue;
        }
        if sec != Some("objs") {
            continue;
        }
        let f = fields(line);
        if f.first().and_then(|i| i.parse::<u32>().ok()).is_some() {
            let flags = f.last().and_then(|x| x.trim().parse::<i64>().ok()).unwrap_or(0);
            if flags & 0x1000 == 0 {
                n += 1;
            }
        }
    }
    n
}

/// A text IPL with the target's ids on its placements (inst: id, name, ...). Other sections hold no model ids of the
/// map (cars and pickups use vehicle and weapon ids, the same in both games) and stay as they are. Returns the text and
/// the placements whose model has no id (kept with the source id; none when `ids` comes from `assign`).
pub fn ipl(source: &str, ids: &BTreeMap<String, u32>) -> (String, usize) {
    let mut out = String::new();
    let mut sec = None;
    let mut unknown = 0;
    for line in source.lines() {
        if let Some(s) = section(line) {
            sec = Some(s);
        } else if sec == Some("inst") {
            let f = fields(line);
            if f.first().is_some_and(|i| i.parse::<u32>().is_ok()) {
                match f.get(1).and_then(|n| ids.get(&n.to_ascii_lowercase())) {
                    Some(id) => {
                        out += &replace_first(line, &id.to_string());
                        out += "\n";
                        continue;
                    }
                    None => unknown += 1,
                }
            }
        }
        out += line;
        out += "\n";
    }
    (out, unknown)
}

// The line with its first field (before the first comma) replaced, keeping the spacing around it.
fn replace_first(line: &str, value: &str) -> String {
    let start = line.len() - line.trim_start().len();
    let end = line.find(',').unwrap_or(line.len());
    format!("{}{}{}", &line[..start], value, &line[end..])
}

/// The source's line ends: CR LF when its first line ends so.
pub fn with_line_ends(text: &str, like: &[u8]) -> Vec<u8> {
    if like.windows(2).take(400).any(|w| w == b"\r\n") {
        text.replace('\n', "\r\n").into_bytes()
    } else {
        text.as_bytes().to_vec()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn numbering(t: &str) -> Numbering {
        let mut n = Numbering::default();
        n.add_text(t);
        n
    }

    #[test]
    fn keeps_target_ids_adds_new_ones_and_keeps_target_only_models() {
        let source = "objs\n100, wall, walltxd, 100, 0\n101, lamp, lamptxd, 50, 0\nend\n2dfx\n101, 0,0,0\nend\n";
        let target_text = "objs\n500, wall, walltxd, 120, 0\n900, scriptbox, box, 30, 0\nend\n";
        let (s, t) = (numbering(source), numbering(target_text));
        let (ids, fresh) = assign(&s, &t);
        assert_eq!((ids["wall"], ids["lamp"]), (500, 901));
        assert_eq!(fresh, ["lamp"]);
        let kept = target_only(target_text, &s);
        let out = ide(source, &s, &ids, &kept);
        assert!(out.contains("500, wall, walltxd, 100, 0")); // the source's values with the target's id
        assert!(out.contains("901, lamp"));
        assert!(out.contains("2dfx\n901, 0,0,0"));
        assert!(out.ends_with("objs\n900, scriptbox, box, 30, 0\nend\n"));
        let (placed, unknown) = ipl("inst\n101, lamp, 0, 1, 2, 3\n100, Wall, 0, 4, 5, 6\nend\ncars\n1, 2, 3, 0, 400\nend\n", &ids);
        assert_eq!(unknown, 0);
        assert!(placed.contains("901, lamp, 0, 1, 2, 3\n500, Wall, 0") && placed.contains("1, 2, 3, 0, 400"));
    }

    #[test]
    fn script_ids_and_atomic_count() {
        let script = [0x24u8, 0x02, 0x05, 0x10, 0x27, 0x01, 0xa0, 0x86, 0x01, 0x00];
        assert!(script_may_use(&script, 10000));
        assert!(script_may_use(&script, 100000));
        assert!(!script_may_use(&script, 10001));
        let ide = "objs\n10, a, t, 100, 0\n11, b, t, 100, 4096\nend\ntobj\n12, c, t, 100, 0, 1, 2\nend\n";
        assert_eq!(atomic_models(ide), 1);
    }
}
