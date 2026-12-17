//! Mobile (WDGL) DFF <-> PC DFF. Everything platform independent is copied byte for byte; each geometry is rebuilt.
//! Declared chunk sizes inside WDGL files are not trusted (DECISIONS 17, 18): positions are found by walking from
//! the real end of each vertex buffer.
use crate::model::rw;
use crate::Result as CoreResult;
use std::collections::BTreeMap;
use std::ops::Range;

mod native;
mod binmesh;
mod to_pc;
mod to_mobile;
use native::*;
use binmesh::*;
use to_pc::*;
use to_mobile::*;

#[derive(Default, Debug)]
pub struct Result {
    pub ok: bool,
    /// Set when ok is false.
    pub error: String,
    pub data: Vec<u8>,
    /// Things dropped or guessed.
    pub warnings: Vec<String>,
    /// Texture names the materials refer to.
    pub textures: Vec<String>,
    pub geometries: usize,
    pub vertices: usize,
    pub triangles: usize,
}

const LIB: u32 = 0x1803FFFF;

#[derive(Clone, Copy)]
struct In<'a> {
    d: &'a [u8],
}

fn past_end(o: usize) -> String {
    format!("read past the end of the file at byte {o}")
}

impl<'a> In<'a> {
    fn slice(&self, o: usize, n: usize) -> CoreResult<&'a [u8]> {
        o.checked_add(n).and_then(|e| self.d.get(o..e)).ok_or_else(|| past_end(o))
    }
    fn range(&self, r: &Range<usize>) -> CoreResult<&'a [u8]> {
        self.d.get(r.clone()).ok_or_else(|| past_end(r.start))
    }
    fn u8(&self, o: usize) -> CoreResult<u8> {
        Ok(self.slice(o, 1)?[0])
    }
    fn u32(&self, o: usize) -> CoreResult<u32> {
        Ok(crate::rd32(self.slice(o, 4)?, 0))
    }
    fn u16(&self, o: usize) -> CoreResult<u16> {
        Ok(crate::rd16(self.slice(o, 2)?, 0))
    }
    fn f32(&self, o: usize) -> CoreResult<f32> {
        Ok(f32::from_bits(self.u32(o)?))
    }
    fn size(&self, o: usize) -> CoreResult<usize> {
        Ok(self.u32(o)? as usize)
    }
    fn rw_header(&self, o: usize) -> CoreResult<bool> {
        Ok(o + 12 <= self.d.len() && self.u32(o + 8)? & 0xFFFF == 0xFFFF)
    }
}

fn put32(v: &mut Vec<u8>, x: u32) {
    v.extend_from_slice(&x.to_le_bytes());
}
fn put16(v: &mut Vec<u8>, x: u16) {
    v.extend_from_slice(&x.to_le_bytes());
}
fn putf(v: &mut Vec<u8>, f: f32) {
    v.extend_from_slice(&f.to_le_bytes());
}
fn chunk(out: &mut Vec<u8>, kind: u32, body: &[u8]) {
    put32(out, kind);
    put32(out, body.len() as u32);
    put32(out, LIB);
    out.extend_from_slice(body);
}

/// The game's own models declare their sizes as if the night colour attribute (6) were not in the vertex buffer: the
/// native chunk and all its parents are 24 + 4 x vertices short per such geometry. Takes a DFF with exact sizes.
pub fn declare_night_sizes(data: &mut [u8]) {
    let start = clump_start(data);
    if data.len() < start + 12 || crate::rd32(data, start) != rw::CLUMP {
        return;
    }
    // (header position of a chunk size, bytes to take off); found first, so the walk sees the exact sizes.
    let mut cuts: Vec<(usize, u32)> = Vec::new();
    let header = |body: &Range<usize>| body.start - 8;
    let clump = start + 12..start + 12 + crate::rd32(data, start + 4) as usize;
    let mut total = 0;
    let Some((_, list)) = children(data, clump.start, clump.end).into_iter().find(|c| c.0 == 0x1A) else { return };
    for (_, geo) in children(data, list.start, list.end).into_iter().filter(|c| c.0 == 0x0F) {
        let parts = children(data, geo.start, geo.end);
        let (Some((_, st)), Some((_, ext))) = (parts.iter().find(|c| c.0 == 0x01), parts.iter().find(|c| c.0 == 0x03)) else { continue };
        if st.len() < 12 {
            continue;
        }
        let vertices = crate::rd32(data, st.start + 8);
        for (_, native) in children(data, ext.start, ext.end).into_iter().filter(|c| c.0 == 0x510) {
            let attrs = if native.len() < 4 { 0 } else { crate::rd32(data, native.start) as usize };
            let night = (0..attrs.min(8)).any(|i| native.start + 8 + 24 * i <= native.end && crate::rd32(data, native.start + 4 + 24 * i) == 6);
            if night {
                let cut = 24 + 4 * vertices;
                cuts.extend([(header(&native), cut), (header(ext), cut), (header(&geo), cut)]);
                total += cut;
            }
        }
    }
    if total > 0 {
        cuts.extend([(header(&list), total), (header(&clump), total)]);
    }
    for (at, cut) in cuts {
        let size = crate::rd32(data, at).saturating_sub(cut);
        data[at..at + 4].copy_from_slice(&size.to_le_bytes());
    }
}

// Some models put a UV animation dictionary (0x2B) before the clump (DECISIONS 50). Returns where the clump
// starts; 0 when there is nothing of the kind to skip.
fn clump_start(data: &[u8]) -> usize {
    let mut p = 0;
    while data.len() - p >= 12 && crate::rd32(data, p) == 0x2B {
        let next = (p + 12).saturating_add(crate::rd32(data, p + 4) as usize);
        if next > data.len() {
            return 0;
        }
        p = next;
    }
    p
}

// Converts the clump and puts the chunks before it back in front, unchanged.
fn behind_prefix(data: &[u8], convert: fn(&[u8], &mut Result) -> CoreResult<()>) -> Result {
    let start = clump_start(data);
    let mut res = finish(|res| convert(&data[start..], res));
    if res.ok {
        res.data.splice(0..0, data[..start].iter().copied());
    }
    res
}

fn finish(run: impl FnOnce(&mut Result) -> CoreResult<()>) -> Result {
    let mut res = Result::default();
    match run(&mut res) {
        Ok(()) => res.ok = true,
        Err(error) => {
            res.error = error;
            res.data.clear();
        }
    }
    res
}

pub fn wdgl_to_pc(data: &[u8]) -> Result {
    if super::ps2::is_ps2_native(data) {
        return ps2_result(data);
    }
    behind_prefix(data, to_pc)
}

fn ps2_result(data: &[u8]) -> Result {
    finish(|res| {
        let c = super::ps2::ps2_to_pc(data)?;
        (res.geometries, res.vertices, res.triangles) = (c.geometries, c.vertices, c.triangles);
        res.data = c.data;
        Ok(())
    })
}

/// PC (library 0x1803FFFF) to mobile native geometry. Only the first UV set is kept; sizes in the output are exact.
pub fn pc_to_wdgl(data: &[u8]) -> Result {
    let mut res = pc_to_wdgl_exact(data);
    if res.ok {
        declare_night_sizes(&mut res.data);
    }
    res
}

fn pc_to_wdgl_exact(data: &[u8]) -> Result {
    if super::ps2::is_ps2_native(data) {
        let pc = ps2_result(data);
        return if pc.ok { behind_prefix(&pc.data, to_mobile) } else { pc };
    }
    behind_prefix(data, to_mobile)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Target {
    Pc,
    Mobile,
    /// PS2 native geometry (written by `model::ps2_write`).
    Ps2,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DffKind {
    NotADff,
    Pc,
    /// PC style geometry with a skin plugin (player and clothing models are like this on mobile too).
    PcSkinned,
    /// WDGL native geometry (gta_int.img, cutscene.img), skinned or not.
    MobileNative,
    /// PS2 native geometry (read only).
    Ps2Native,
}

// The child chunks of data[body..end] as (type, body range).
fn children(data: &[u8], body: usize, end: usize) -> Vec<(u32, Range<usize>)> {
    let end = end.min(data.len());
    let mut out = Vec::new();
    let mut p = body;
    while p + 12 <= end {
        let (t, size) = (crate::rd32(data, p), crate::rd32(data, p + 4) as usize);
        let e = (p + 12).saturating_add(size).min(end);
        out.push((t, p + 12..e));
        p = e;
    }
    out
}

pub fn classify_dff(data: &[u8]) -> DffKind {
    let data = &data[clump_start(data)..];
    if data.len() < 12 || crate::rd32(data, 0) != rw::CLUMP {
        return DffKind::NotADff;
    }
    if super::ps2::is_ps2_native(data) {
        return DffKind::Ps2Native;
    }
    if !rw::read_wdgl_geometries(data).is_empty() {
        return DffKind::MobileNative;
    }
    // clump -> geometry list -> geometry -> extension -> skin plugin
    let find = |range: &Range<usize>, kind: u32| children(data, range.start, range.end).into_iter().filter(move |c| c.0 == kind).map(|c| c.1);
    let clump = 12..12usize.saturating_add(crate::rd32(data, 4) as usize);
    let skinned = find(&clump, 0x1A)
        .flat_map(|list| find(&list, 0x0F))
        .flat_map(|geo| find(&geo, 0x03))
        .any(|ext| find(&ext, 0x116).next().is_some());
    if skinned {
        DffKind::PcSkinned
    } else {
        DffKind::Pc
    }
}

#[derive(Clone, Copy, Default)]
pub struct PrepareOptions {
    /// Mobile keeps PC style skinned models as they are; set this to turn them into native skinned geometry.
    pub skinned_to_native: bool,
    /// Leave `declare_night_sizes` to the caller, which still edits the chunks.
    pub exact_sizes: bool,
    /// Mobile: keep the second UV set of unskinned geometry in the bone weight attribute (PS3 car env2, DECISIONS 95).
    pub uv2_in_weights: bool,
}

#[derive(Default)]
pub struct Prepared {
    pub ok: bool,
    pub error: String,
    /// What goes into the IMG.
    pub data: Vec<u8>,
    pub action: String,
    pub warnings: Vec<String>,
    pub textures: Vec<String>,
}

/// DFFs are converted when the target needs another form; everything else is copied unchanged.
pub fn prepare_for_target(file_name: &str, data: &[u8], target: Target, options: PrepareOptions) -> Prepared {
    let mut out = Prepared { ok: true, data: data.to_vec(), action: "copied".into(), ..Default::default() };
    let lower = file_name.to_ascii_lowercase();
    if lower.len() > 4 && lower.ends_with(".txd") && target == Target::Mobile {
        out.warnings.push("a TXD was copied as it is; mobile textures live in the texdb (use `texdb import-txd`)".into());
    }
    if !(lower.len() > 4 && lower.ends_with(".dff")) {
        return out;
    }
    let kind = classify_dff(data);
    let to_wdgl = if options.exact_sizes { pc_to_wdgl_exact } else { pc_to_wdgl };
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            UV2_IN_WEIGHTS.with(|c| c.set(false));
        }
    }
    let _reset = Reset;
    UV2_IN_WEIGHTS.with(|c| c.set(options.uv2_in_weights));
    let mut take = |r: Result, what: &str| {
        out.warnings.extend(r.warnings);
        out.textures = r.textures;
        if r.ok {
            out.data = r.data;
            out.action = what.into();
        } else {
            out.ok = false;
            out.error = r.error;
        }
    };
    match (target, kind) {
        (_, DffKind::NotADff) => {
            out.ok = false;
            out.error = "not a model (no clump at the start of the file)".into();
        }
        // To PS2: PC style geometry is written as native PS2 (mobile native goes through PC first); PS2 stays as it is.
        (Target::Ps2, DffKind::Ps2Native) => {}
        (Target::Ps2, _) => {
            let pc = if kind == DffKind::MobileNative { wdgl_to_pc(data) } else { Result { ok: true, data: data.to_vec(), ..Default::default() } };
            if !pc.ok {
                take(pc, "");
            } else {
                match super::ps2_write::pc_to_ps2_noted(&pc.data) {
                    Ok((bytes, notes)) => take(Result { ok: true, data: bytes, warnings: pc.warnings.into_iter().chain(notes).collect(), textures: pc.textures, ..Default::default() }, "converted to PS2"),
                    Err(e) => take(Result { ok: false, error: e, ..Default::default() }, ""),
                }
            }
        }
        (Target::Pc, DffKind::MobileNative) => take(wdgl_to_pc(data), "converted to PC"),
        (Target::Pc, DffKind::Ps2Native) => take(wdgl_to_pc(data), "converted from PS2 to PC"),
        // Skinned models stay PC style on mobile (as below) unless native is asked for.
        (Target::Mobile, DffKind::Ps2Native) => {
            let pc = wdgl_to_pc(data);
            if pc.ok && classify_dff(&pc.data) == DffKind::PcSkinned && !options.skinned_to_native {
                take(pc, "converted from PS2 to PC style (skinned)")
            } else {
                take(to_wdgl(data), "converted from PS2 to mobile (native)")
            }
        }
        (Target::Mobile, DffKind::Pc) => take(to_wdgl(data), "converted to mobile (native)"),
        (Target::Mobile, DffKind::PcSkinned) if options.skinned_to_native => take(to_wdgl(data), "converted to mobile (native, skinned)"),
        (Target::Mobile, DffKind::PcSkinned) => out.action = "kept as PC style (skinned models stay PC style in the mobile player.img)".into(),
        _ => {}
    }
    out
}
