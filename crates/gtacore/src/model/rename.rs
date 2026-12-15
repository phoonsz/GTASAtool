//! Changing the texture names a DFF asks for (DECISIONS 62).
use super::mesh;
use crate::{rd32, Result};

const CLUMP: u32 = 0x10;
const GEOMETRY_LIST: u32 = 0x1A;
const GEOMETRY: u32 = 0x0F;
const MATERIAL_LIST: u32 = 0x08;
const MATERIAL: u32 = 0x07;
const TEXTURE: u32 = 0x06;
const STRING: u32 = 0x02;
/// RenderWare keeps 32 bytes, the last one zero.
const LONGEST: usize = 31;

/// A name to replace: where its string chunk is and the chunks around it.
struct Found {
    string: usize,
    size: usize,
    parents: Vec<usize>,
    new: String,
}

fn walk(d: &[u8], begin: usize, end: usize, parents: &mut Vec<usize>, renames: &[(String, String)], out: &mut Vec<Found>) {
    let mut p = begin;
    while p + 12 <= end.min(d.len()) {
        let (kind, size) = (rd32(d, p), rd32(d, p + 4) as usize);
        let inner_end = (p + 12).saturating_add(size).min(end).min(d.len());
        if matches!(kind, CLUMP | GEOMETRY_LIST | GEOMETRY | MATERIAL_LIST | MATERIAL | TEXTURE) {
            parents.push(p);
            if kind == TEXTURE {
                // the first string is the texture, the second the mask
                let mut c = p + 12;
                while c + 12 <= inner_end {
                    let (k, s) = (rd32(d, c), rd32(d, c + 4) as usize);
                    if k == STRING && c + 12 + s <= d.len() {
                        let name: Vec<u8> = d[c + 12..c + 12 + s].iter().copied().take_while(|&b| b != 0).collect();
                        if let Some((_, new)) = renames.iter().find(|(old, _)| old.as_bytes().eq_ignore_ascii_case(&name)) {
                            out.push(Found { string: c, size: s, parents: parents.clone(), new: new.clone() });
                        }
                        break;
                    }
                    c += 12 + s;
                }
            } else {
                walk(d, p + 12, inner_end, parents, renames, out);
            }
            parents.pop();
        }
        p = inner_end;
    }
}

/// A copy of the model with the texture names replaced: (old, new), old matched ignoring case. Sizes of the surrounding
/// chunks change by the same amount, so sizes that mobile files state wrongly stay wrong by the same amount.
pub fn rename_textures(dff: &[u8], renames: &[(String, String)]) -> Result<Vec<u8>> {
    let before = mesh::load_dff(dff)?;
    let names = before.texture_names();
    for (old, new) in renames {
        if new.is_empty() || new.len() > LONGEST || !new.bytes().all(|b| b.is_ascii_graphic()) {
            return Err(format!("\"{new}\" is not a texture name (1 to {LONGEST} characters, no spaces)"));
        }
        if !names.iter().any(|n| n.eq_ignore_ascii_case(old)) {
            return Err(format!("the model asks for no texture called {old}"));
        }
    }
    let mut found = Vec::new();
    walk(dff, 0, dff.len(), &mut Vec::new(), renames, &mut found);

    let mut out = dff.to_vec();
    // from the back, so earlier positions stay valid
    for f in found.iter().rev() {
        let size = (f.new.len() / 4 + 1) * 4;
        let delta = size as i64 - f.size as i64;
        for &at in f.parents.iter().chain([&f.string]) {
            let old = rd32(&out, at + 4) as i64;
            out[at + 4..at + 8].copy_from_slice(&((old + delta).max(0) as u32).to_le_bytes());
        }
        let mut body = f.new.clone().into_bytes();
        body.resize(size, 0);
        out.splice(f.string + 12..f.string + 12 + f.size, body);
    }

    let mut expected: Vec<String> = Vec::new();
    for n in &names {
        let new = renames.iter().find(|(o, _)| o.eq_ignore_ascii_case(n)).map_or(n.clone(), |(_, v)| v.to_ascii_lowercase());
        if !expected.contains(&new) {
            expected.push(new);
        }
    }
    let after = mesh::load_dff(&out)?;
    let (mut got, mut want) = (after.texture_names(), expected);
    got.sort();
    want.sort();
    if got != want || after.triangles != before.triangles || after.vertices != before.vertices {
        return Err("this model's layout is not one the renaming understands; nothing was changed".into());
    }
    Ok(out)
}
