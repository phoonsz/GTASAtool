//! `img pipes`: the building pipeline mark in the PS3 (mobile) models that the PS2 draws as buildings (DECISIONS 135).
//!
//! The PS2 stores in every atomic which pipeline draws it. The mobile game reads its own plugin for that (0x253F2F3), or takes the
//! building pipeline when the model has night colours. The phone version's files lack the plugin on some 600 models without night
//! colours, so the game lights them as loose objects (like peds), on top of the light stored in them: slot machines, shop counters.
use super::prelit::{loose_chunks, mobile_geometries, Counts};
use super::ps2::{self, BUILDING_PIPE, PIPELINE_PLUGIN};
use crate::archive::img::{self, Archive, ArchiveFile};
use crate::{par, Result};
use std::collections::HashMap;

const ATOMIC: u32 = 0x14;
const EXTENSION: u32 = 0x03;
const NIGHT_COLOURS: u32 = 0x253F2F9;
const UV_ANIMATIONS: u32 = 0x2B;
const PRELIT: u32 = 8;

fn u32_at(d: &[u8], at: usize) -> Option<u32> {
    d.get(at..at.checked_add(4)?).map(|b| crate::rd32(b, 0))
}

/// What became of one model.
#[derive(Debug, PartialEq)]
pub enum Outcome {
    Marked(Vec<u8>),
    /// it has UV animations, which the building pipeline does not play without a patch
    Animated,
    /// the PS2 draws it as a building, but the vertex light is not in the PS3's file
    NoLight,
    /// the layout of the file is not one this understands
    Unread,
    /// nothing to do: marked already, has night colours, or is no building on the PS2
    Same,
}

/// `d`: a mobile model. `buildings`: for each atomic of the PS2's model whether a building pipeline draws it.
pub fn mark(d: &[u8], buildings: &[bool], animated: bool) -> Outcome {
    let has = |id: u32| d.windows(4).any(|w| w == id.to_le_bytes());
    if !buildings.contains(&true) || has(NIGHT_COLOURS) || has(PIPELINE_PLUGIN) {
        return Outcome::Same;
    }
    let Some((clump, _)) = loose_chunks(d, 0).find(|c| c.0 == 0x10).map(|c| (c.1, c.2)) else { return Outcome::Same };
    let geometries = mobile_geometries(d);
    let Some(&(last, size)) = geometries.last() else { return Outcome::Unread };
    let is_atomic = |a: usize| u32_at(d, a) == Some(ATOMIC) && u32_at(d, a + 12) == Some(1) && u32_at(d, a + 16) == Some(16);
    // things that break (dyn_post_box, cr_ammobox) hold data after the last geometry that no size counts
    let Some(first) = (last + 12 + size..d.len()).find(|&a| is_atomic(a)) else { return Outcome::Unread };
    let atomics: Vec<(usize, usize)> = loose_chunks(d, first).take_while(|c| c.0 == ATOMIC && is_atomic(c.1)).map(|c| (c.1, c.2)).collect();
    // the clump's struct says how many there must be; without all of them the layout is not understood
    if u32_at(d, clump + 24) != Some(atomics.len() as u32) {
        return Outcome::Unread;
    }
    let all = buildings.iter().all(|&b| b);
    if !all && buildings.len() != atomics.len() {
        return Outcome::Unread;
    }
    let mut places = Vec::new();
    for (i, &(at, size)) in atomics.iter().enumerate() {
        if !all && !buildings[i] {
            continue;
        }
        let geometry = u32_at(d, at + 28).and_then(|g| geometries.get(g as usize));
        if !geometry.and_then(|g| u32_at(d, g.0 + 24)).is_some_and(|flags| flags & PRELIT != 0) {
            return Outcome::NoLight;
        }
        let Some((_, ext, n)) = loose_chunks(d, at + 12).take_while(|c| c.1 < at + 12 + size).find(|c| c.0 == EXTENSION) else { return Outcome::Unread };
        if ext + 12 + n != at + 12 + size {
            return Outcome::Unread;
        }
        places.push((at, ext, ext + 12 + n));
    }
    if !animated && has(UV_ANIMATIONS) && loose_chunks(d, 0).take_while(|c| c.1 <= clump).any(|c| c.0 == UV_ANIMATIONS) {
        return Outcome::Animated;
    }
    let mut out = d.to_vec();
    let stamp = u32_at(d, clump + 8).unwrap_or(0x1803_FFFF);
    let plugin: Vec<u8> = [PIPELINE_PLUGIN, 4, stamp, BUILDING_PIPE].iter().flat_map(|x| x.to_le_bytes()).collect();
    for &(at, ext, end) in places.iter().rev() {
        out.splice(end..end, plugin.iter().copied());
        for p in [clump, at, ext] {
            let grown = crate::rd32(&out, p + 4) + plugin.len() as u32;
            out[p + 4..p + 8].copy_from_slice(&grown.to_le_bytes());
        }
    }
    Outcome::Marked(out)
}

/// `ours`: a PS3 archive. `ps2`: the PS2's archives with the same models. `animated`: also the models with UV animations.
pub fn mark_buildings(ours: &mut Archive, ps2: &[ArchiveFile], animated: bool) -> Result<Counts> {
    let mut twins: HashMap<String, (&ArchiveFile, usize)> = HashMap::new();
    for a in ps2 {
        for (i, name) in a.names().enumerate() {
            twins.entry(name.to_lowercase()).or_insert((a, i));
        }
    }
    let models: Vec<usize> = (0..ours.entries.len()).filter(|&i| ours.entries[i].name.to_lowercase().ends_with(".dff")).collect();
    let done = par::map(&models, |&i| -> Result<Outcome> {
        let e = &ours.entries[i];
        let Some((a, twin)) = twins.get(&e.name.to_lowercase()) else { return Ok(Outcome::Same) };
        Ok(mark(&img::exact_bytes(e), &ps2::building_atomics(&a.stored(*twin)?), animated))
    });
    let mut counts = Counts::default();
    for (i, outcome) in models.into_iter().zip(done) {
        match outcome? {
            Outcome::Marked(data) => {
                counts.add("models marked as buildings", 1);
                ours.replace(i, data)?;
            }
            Outcome::Animated => counts.add("left alone, with moving textures", 1),
            Outcome::NoLight => counts.add("left alone, no light stored in the PS3's model", 1),
            Outcome::Unread => counts.add("left alone, layout not understood", 1),
            Outcome::Same => {}
        }
    }
    Ok(counts)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chunk(t: u32, body: &[u8]) -> Vec<u8> {
        [&t.to_le_bytes(), &(body.len() as u32).to_le_bytes(), &0x1803_FFFFu32.to_le_bytes(), body].concat()
    }
    fn words(w: &[u32]) -> Vec<u8> {
        w.iter().flat_map(|x| x.to_le_bytes()).collect()
    }
    /// a clump with one geometry of these flags for every atomic
    fn clump(flags: &[u32], extension: &[u8]) -> Vec<u8> {
        let geometries: Vec<u8> = flags.iter().flat_map(|&f| chunk(0x0F, &[chunk(1, &words(&[f, 1, 3, 1])), chunk(3, &[0xEE; 8])].concat())).collect();
        let atomics: Vec<u8> = (0..flags.len() as u32).flat_map(|i| chunk(ATOMIC, &[chunk(1, &words(&[0, i, 5, 0])), chunk(3, extension)].concat())).collect();
        let list = chunk(0x1A, &[chunk(1, &words(&[flags.len() as u32])), geometries].concat());
        chunk(0x10, &[chunk(1, &words(&[flags.len() as u32, 0, 0])), chunk(0x0E, &chunk(1, &words(&[0]))), list, atomics, chunk(3, &[])].concat())
    }

    #[test]
    fn a_ps2_building_without_night_colours_is_marked() {
        let mark_of = chunk(PIPELINE_PLUGIN, &words(&[BUILDING_PIPE]));
        // every size around the plugin grows with it, and the other plugins stay
        let other = chunk(0x120, &words(&[1]));
        let marked = clump(&[0x6E], &[other.clone(), mark_of.clone()].concat());
        assert_eq!(mark(&clump(&[0x6E], &other), &[true], false), Outcome::Marked(marked.clone()));
        assert_eq!(mark(&marked, &[true], false), Outcome::Same); // only once
        assert_eq!(mark(&clump(&[0x6E, 0x6E], &[]), &[true, true], false), Outcome::Marked(clump(&[0x6E, 0x6E], &mark_of)));
        assert_eq!(mark(&clump(&[0x6E], &other), &[false], false), Outcome::Same); // no building on the PS2
        assert_eq!(mark(&clump(&[0x66], &other), &[true], false), Outcome::NoLight); // no vertex colours
        assert_eq!(mark(&clump(&[0x6E], &chunk(NIGHT_COLOURS, &[0; 4])), &[true], false), Outcome::Same);
        // data after the last geometry that no size counts
        let (at, size) = *mobile_geometries(&clump(&[0x6E], &other)).last().unwrap();
        let uncounted = |mut d: Vec<u8>| {
            d.splice(at + 12 + size..at + 12 + size, [0xAB; 40]);
            d
        };
        assert_eq!(mark(&uncounted(clump(&[0x6E], &other)), &[true], false), Outcome::Marked(uncounted(marked.clone())));
        let moving = [chunk(UV_ANIMATIONS, &[0; 4]), clump(&[0x6E], &other)].concat();
        assert_eq!(mark(&moving, &[true], false), Outcome::Animated);
        assert_eq!(mark(&moving, &[true], true), Outcome::Marked([chunk(UV_ANIMATIONS, &[0; 4]), marked].concat()));
    }
}
