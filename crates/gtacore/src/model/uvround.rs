//! `img uv`: the PC's texture positions in the PS3 (mobile) models, rounded instead of cut off (DECISIONS 134).
//!
//! A mobile model holds its texture positions as shorts in steps of 1/512 of the picture, and the shader only divides by 512.
//! They were made by cutting the PC's floats toward zero, so every picture lies up to one step off, always to the same side. The
//! nearest step is at most half a step off and not to one side. Only a value that is exactly the cut one is touched; one that the
//! phone version changed stays. The size of the files does not change.
use super::prelit::{geometries, loose_chunks, mobile_geometries, Counts};
use crate::archive::img::{ArchiveFile, SECTOR};
use crate::{par, Result};
use std::collections::{BTreeMap, HashMap};

fn u32_at(d: &[u8], at: usize) -> Option<u32> {
    d.get(at..at.checked_add(4)?).map(|b| crate::rd32(b, 0))
}

/// The step the PS3 should have; None when `held` is not the cut-off value of `pc`.
fn rounded(held: i16, pc: f32) -> Option<i16> {
    let steps = f64::from(pc) * 512.0;
    if steps.is_nan() || steps.abs() > 32000.0 {
        return None;
    }
    // the float can lie a hair under the number that was cut
    let cut = [steps, steps * (1.0 + 1e-6), steps * (1.0 - 1e-6)].iter().any(|s| s.trunc() as i16 == held);
    (cut && steps.round() as i16 != held).then(|| steps.round() as i16)
}

/// First texture set of each PC geometry: vertex count and where its floats are.
fn pc_sets(d: &[u8]) -> Vec<Option<(usize, usize)>> {
    let one = |g: usize| {
        let (flags, triangles, vertices) = (u32_at(d, g + 24)?, u32_at(d, g + 28)? as usize, u32_at(d, g + 32)? as usize);
        let _ = triangles;
        let sets = match (flags >> 16) & 0xFF {
            0 if flags & 0x84 != 0 => 1,
            n => n,
        };
        let at = g + 40 + if flags & 8 != 0 { 4 * vertices } else { 0 };
        (sets > 0 && at + 8 * vertices <= d.len()).then_some((vertices, at))
    };
    geometries(d).into_iter().map(|(g, _)| one(g)).collect()
}

/// The same of a mobile geometry: vertex count, place and stride of the short pairs. None for floats or none at all.
fn mobile_sets(d: &[u8]) -> Vec<Option<(usize, usize, usize)>> {
    let one = |g: usize| {
        let vertices = u32_at(d, g + 32)? as usize;
        let (_, ext, _) = loose_chunks(d, g + 12).take_while(|c| c.0 != 0x0F).find(|c| c.0 == 0x03)?;
        let (_, native, _) = loose_chunks(d, ext + 12).find(|c| c.0 == 0x510)?;
        let b = native + 12;
        let n = u32_at(d, b)? as usize;
        if n > 16 {
            return None;
        }
        (0..n).find_map(|i| {
            let f = |k: usize| u32_at(d, b + 4 + 24 * i + 4 * k);
            let (id, kind, stride, offset) = (f(0)?, f(1)?, f(4)? as usize, f(5)? as usize);
            let at = b + 4 + 24 * n + offset;
            (id == 1 && kind == 3 && stride > 0 && at + stride * vertices.checked_sub(1)? + 4 <= d.len()).then_some((vertices, at, stride))
        })
    };
    mobile_geometries(d).into_iter().map(|(g, _)| one(g)).collect()
}

/// (place, new value) of the shorts of one model.
fn changes(d: &[u8], pc: &[u8]) -> Vec<(usize, i16)> {
    let (ours, theirs) = (mobile_sets(d), pc_sets(pc));
    if ours.len() != theirs.len() {
        return Vec::new();
    }
    let mut out = Vec::new();
    for (&(n, at, stride), &(m, from)) in ours.iter().zip(&theirs).filter_map(|(a, b)| Some((a.as_ref()?, b.as_ref()?))) {
        if n != m {
            continue;
        }
        for v in 0..n {
            for c in 0..2 {
                let place = at + v * stride + 2 * c;
                let held = i16::from_le_bytes([d[place], d[place + 1]]);
                let pc = f32::from_bits(crate::rd32(pc, from + 8 * v + 4 * c));
                out.extend(rounded(held, pc).map(|new| (place, new)));
            }
        }
    }
    out
}

/// `image`: a PS3 .img. `pc`: the PC's archive with the same models.
pub fn round_positions(image: &mut [u8], pc: &ArchiveFile) -> Result<Counts> {
    if image.len() < 8 || &image[..4] != b"VER2" {
        return Err("not a VER2 .img archive".into());
    }
    let mut entries: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    for i in 0..crate::rd32(image, 4) as usize {
        let e = image.get(8 + 32 * i..40 + 32 * i).ok_or("the archive's directory is cut short")?;
        let name = String::from_utf8_lossy(e[8..].split(|&b| b == 0).next().unwrap_or_default()).to_lowercase();
        let sectors = [4, 6].map(|k| usize::from(u16::from_le_bytes([e[k], e[k + 1]])));
        if name.ends_with(".dff") {
            entries.insert(name, (crate::rd32(e, 0) as usize * SECTOR, if sectors[0] > 0 { sectors[0] } else { sectors[1] } * SECTOR));
        }
    }
    let twins: HashMap<String, usize> = pc.names().enumerate().map(|(i, n)| (n.to_lowercase(), i)).collect();
    let models: Vec<_> = entries.into_iter().filter_map(|(n, p)| Some((p, *twins.get(&n)?))).collect();
    let whole: &[u8] = image;
    let done = par::map(&models, |((at, size), twin)| -> Result<Vec<(usize, i16)>> {
        let Some(d) = whole.get(*at..(at + size).min(whole.len())) else { return Ok(Vec::new()) };
        Ok(changes(d, &pc.exact(*twin)?))
    });
    let mut counts = Counts::default();
    for (((at, _), _), list) in models.iter().zip(done) {
        let list = list?;
        counts.add("models with rounded texture positions", usize::from(!list.is_empty()));
        counts.add("texture positions rounded", list.len());
        for (place, new) in list {
            image[at + place..at + place + 2].copy_from_slice(&new.to_le_bytes());
        }
    }
    Ok(counts)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_cut_off_position_is_rounded() {
        // 0.9995 * 512 = 511.7: held as 511, the nearest is 512
        assert_eq!(rounded(511, 0.9995), Some(512));
        assert_eq!(rounded(-511, -0.9995), Some(-512)); // cut toward zero on the other side too
        assert_eq!(rounded(100, 100.3 / 512.0), None); // already the nearest
        assert_eq!(rounded(300, 0.9995), None); // another value: the phone version changed it
        assert_eq!(rounded(512, 1.0), None);
        assert_eq!(rounded(0, f32::NAN), None);
        assert_eq!(rounded(32767, 90.0), None); // more than a short can hold
    }
}
