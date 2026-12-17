//! `models/CINFO.BIN` of the PS3 game: the collision accelerator cache (CColAccel, DECISIONS 110).
//!
//! The game reads it at start (CColAccel::startCache, CFileMgr::ReadEndian, little-endian here) so it need not read
//! every COL file and every streamed IPL while loading the map. The file holds, in this order:
//!
//! ```text
//! i32 n; n x CColAccelItem      48 bytes: CBoundingBox (min, max, centre, radius: 40), i32 model, u8 level,
//!                               u8 has collision volumes, 2 pad
//! i32 n; n x i32                IPL section sizes (cumulative counts of the IPL items below)
//! 256 x IplDef                  52 bytes, always 256
//! i32 n; n x CColDefAccelItem   24 bytes: CRect (left, top, right, bottom), i16 first model, i16 last model,
//!                               u8 in memory always, u8 interior, 2 pad
//! i32 n; n x CIplAccelItem      20 bytes: i32 index, lod index, model, lod model, actions
//! ```
//!
//! `compute` makes the file the way the game makes it when the file is missing (CColAccel STATE_SAVING): it loads
//! every COL file, every IPL and every streamed IPL, and records what it learns. The loading order, the placement
//! maths, the entity pools and the LOD rules are the game's (Android source: ColAccel.cpp, IplStore.cpp,
//! FileLoader.cpp, Entity.cpp, Pool.h); every float is an f32 in the order the game computes it.
use crate::data::minfo::Source;
use crate::Result;
use std::collections::HashMap;
use std::io::Read;

pub const IPL_DEFS: usize = 256;
const PAD: u8 = 0xCD;
const NUM_MODEL_INFOS: usize = 20000;

// ---------------------------------------------------------------------------------------------------------------
// The file

#[derive(Clone, Debug, PartialEq)]
pub struct ColItem {
    /// min x y z, max x y z, centre x y z, radius.
    pub bounds: [f32; 10],
    pub model: i32,
    pub level: u8,
    pub has_volumes: u8,
    pub pad: [u8; 2],
}

#[derive(Clone, Debug, PartialEq)]
pub struct IplDef {
    /// left, top, right, bottom.
    pub bb: [f32; 4],
    pub name: [u8; 18],
    pub first_building: i16,
    pub last_building: i16,
    pub first_dummy: i16,
    pub last_dummy: i16,
    pub static_ipl_index: i16,
    /// interior, loaded, required, ignore, ignore when deleted, large IPL.
    pub flags: [u8; 6],
    pub pad: [u8; 2],
}

#[derive(Clone, Debug, PartialEq)]
pub struct ColDef {
    pub bb: [f32; 4],
    pub first_model: i16,
    pub last_model: i16,
    pub in_memory_always: u8,
    pub interior: u8,
    pub pad: [u8; 2],
}

#[derive(Clone, Debug, PartialEq)]
pub struct IplItem {
    pub index: i32,
    pub lod_index: i32,
    pub model: i32,
    pub lod_model: i32,
    pub actions: i32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Cinfo {
    pub col_items: Vec<ColItem>,
    pub sections: Vec<i32>,
    pub ipl_defs: Vec<IplDef>,
    pub col_defs: Vec<ColDef>,
    pub ipl_items: Vec<IplItem>,
}

impl IplDef {
    /// What `new IplDef[256]` leaves in a slot nobody set: CRect::Init and the debug heap's 0xCD.
    pub fn unset() -> Self {
        Self { bb: [1e6, -1e6, -1e6, 1e6], name: [PAD; 18], first_building: -12851, last_building: -12851, first_dummy: -12851, last_dummy: -12851, static_ipl_index: -12851, flags: [PAD; 6], pad: [PAD; 2] }
    }
    pub fn name_str(&self) -> String {
        let n = &self.name[..self.name.iter().position(|&c| c == 0).unwrap_or(18)];
        String::from_utf8_lossy(n).into_owned()
    }
}

struct Reader<'a> {
    b: &'a [u8],
    p: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let s = self.b.get(self.p..self.p + n).ok_or_else(|| format!("CINFO.BIN ends early at byte {}", self.p))?;
        self.p += n;
        Ok(s)
    }
    fn i32(&mut self) -> Result<i32> {
        Ok(i32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn f32(&mut self) -> Result<f32> {
        Ok(f32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn i16(&mut self) -> Result<i16> {
        Ok(i16::from_le_bytes(self.take(2)?.try_into().unwrap()))
    }
    fn u8(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }
    fn count(&mut self, what: &str, max: usize) -> Result<usize> {
        let n = self.i32()?;
        if n < 0 || n as usize > max {
            return Err(format!("CINFO.BIN: {what} count {n} is not valid"));
        }
        Ok(n as usize)
    }
}

impl Cinfo {
    pub fn parse(b: &[u8]) -> Result<Self> {
        let mut r = Reader { b, p: 0 };
        let n = r.count("collision item", 1 << 20)?;
        let mut col_items = Vec::with_capacity(n);
        for _ in 0..n {
            let mut bounds = [0f32; 10];
            for v in &mut bounds {
                *v = r.f32()?;
            }
            col_items.push(ColItem { bounds, model: r.i32()?, level: r.u8()?, has_volumes: r.u8()?, pad: r.take(2)?.try_into().unwrap() });
        }
        let n = r.count("section", 4096)?;
        let sections = (0..n).map(|_| r.i32()).collect::<Result<Vec<_>>>()?;
        let mut ipl_defs = Vec::with_capacity(IPL_DEFS);
        for _ in 0..IPL_DEFS {
            let bb = [r.f32()?, r.f32()?, r.f32()?, r.f32()?];
            let name: [u8; 18] = r.take(18)?.try_into().unwrap();
            let (a, b2, c, d, e) = (r.i16()?, r.i16()?, r.i16()?, r.i16()?, r.i16()?);
            let flags: [u8; 6] = r.take(6)?.try_into().unwrap();
            ipl_defs.push(IplDef { bb, name, first_building: a, last_building: b2, first_dummy: c, last_dummy: d, static_ipl_index: e, flags, pad: r.take(2)?.try_into().unwrap() });
        }
        let n = r.count("collision file", 4096)?;
        let mut col_defs = Vec::with_capacity(n);
        for _ in 0..n {
            let bb = [r.f32()?, r.f32()?, r.f32()?, r.f32()?];
            col_defs.push(ColDef { bb, first_model: r.i16()?, last_model: r.i16()?, in_memory_always: r.u8()?, interior: r.u8()?, pad: r.take(2)?.try_into().unwrap() });
        }
        let n = r.count("IPL item", 1 << 20)?;
        let ipl_items = (0..n).map(|_| Ok(IplItem { index: r.i32()?, lod_index: r.i32()?, model: r.i32()?, lod_model: r.i32()?, actions: r.i32()? })).collect::<Result<Vec<_>>>()?;
        if r.p != b.len() {
            return Err(format!("CINFO.BIN has {} bytes after its last table", b.len() - r.p));
        }
        Ok(Self { col_items, sections, ipl_defs, col_defs, ipl_items })
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut o = Vec::new();
        let i32s = |o: &mut Vec<u8>, v: i32| o.extend(v.to_le_bytes());
        i32s(&mut o, self.col_items.len() as i32);
        for c in &self.col_items {
            c.bounds.iter().for_each(|v| o.extend(v.to_le_bytes()));
            i32s(&mut o, c.model);
            o.extend([c.level, c.has_volumes]);
            o.extend(c.pad);
        }
        i32s(&mut o, self.sections.len() as i32);
        self.sections.iter().for_each(|&s| i32s(&mut o, s));
        for d in &self.ipl_defs {
            d.bb.iter().for_each(|v| o.extend(v.to_le_bytes()));
            o.extend(d.name);
            for v in [d.first_building, d.last_building, d.first_dummy, d.last_dummy, d.static_ipl_index] {
                o.extend(v.to_le_bytes());
            }
            o.extend(d.flags);
            o.extend(d.pad);
        }
        i32s(&mut o, self.col_defs.len() as i32);
        for c in &self.col_defs {
            c.bb.iter().for_each(|v| o.extend(v.to_le_bytes()));
            o.extend(c.first_model.to_le_bytes());
            o.extend(c.last_model.to_le_bytes());
            o.extend([c.in_memory_always, c.interior]);
            o.extend(c.pad);
        }
        i32s(&mut o, self.ipl_items.len() as i32);
        for i in &self.ipl_items {
            for v in [i.index, i.lod_index, i.model, i.lod_model, i.actions] {
                i32s(&mut o, v);
            }
        }
        o
    }
}

/// One table's comparison: how many records differ and the first one, written out.
#[derive(Debug, Clone)]
pub struct TableDiff {
    pub table: &'static str,
    pub ours: usize,
    pub theirs: usize,
    pub different: usize,
    pub first: Option<String>,
}

impl TableDiff {
    pub fn identical(&self) -> bool {
        self.ours == self.theirs && self.different == 0
    }
}

fn diff_table<T: PartialEq + std::fmt::Debug>(table: &'static str, a: &[T], b: &[T], bytes: &dyn Fn(&T) -> Vec<u8>) -> TableDiff {
    let mut different = 0;
    let mut first = None;
    for (i, (x, y)) in a.iter().zip(b).enumerate() {
        if bytes(x) != bytes(y) {
            different += 1;
            if first.is_none() {
                first = Some(format!("record {i}: computed {x:?}  original {y:?}"));
            }
        }
    }
    different += a.len().abs_diff(b.len());
    if first.is_none() && a.len() != b.len() {
        first = Some(format!("{} records computed, {} in the original", a.len(), b.len()));
    }
    TableDiff { table, ours: a.len(), theirs: b.len(), different, first }
}

/// `ours` against `theirs`, table by table.
pub fn compare(ours: &Cinfo, theirs: &Cinfo) -> Vec<TableDiff> {
    let one = |c: &Cinfo, f: &dyn Fn(&Cinfo) -> Vec<u8>| f(c);
    let _ = one;
    let col = |c: &ColItem| Cinfo { col_items: vec![c.clone()], sections: vec![], ipl_defs: vec![], col_defs: vec![], ipl_items: vec![] }.to_bytes();
    let ipl = |c: &IplDef| {
        let mut o = Vec::new();
        Cinfo { col_items: vec![], sections: vec![], ipl_defs: vec![c.clone()], col_defs: vec![], ipl_items: vec![] }.to_bytes().iter().skip(8).take(52).for_each(|&b| o.push(b));
        o
    };
    let def = |c: &ColDef| Cinfo { col_items: vec![], sections: vec![], ipl_defs: vec![], col_defs: vec![c.clone()], ipl_items: vec![] }.to_bytes();
    let item = |c: &IplItem| Cinfo { col_items: vec![], sections: vec![], ipl_defs: vec![], col_defs: vec![], ipl_items: vec![c.clone()] }.to_bytes();
    vec![
        diff_table("collision items", &ours.col_items, &theirs.col_items, &col),
        diff_table("sections", &ours.sections, &theirs.sections, &|s| s.to_le_bytes().to_vec()),
        diff_table("IPL definitions", &ours.ipl_defs, &theirs.ipl_defs, &ipl),
        diff_table("collision file bounds", &ours.col_defs, &theirs.col_defs, &def),
        diff_table("IPL items", &ours.ipl_items, &theirs.ipl_items, &item),
    ]
}

// ---------------------------------------------------------------------------------------------------------------
// The game's maths

#[derive(Clone, Copy)]
struct Rect {
    l: f32,
    t: f32,
    r: f32,
    b: f32,
}

impl Rect {
    fn init() -> Self {
        Self { l: 1000000.0, t: -1000000.0, r: -1000000.0, b: 1000000.0 }
    }
    fn add(&mut self, x: f32, y: f32) {
        if x < self.l {
            self.l = x;
        }
        if x > self.r {
            self.r = x;
        }
        if y < self.b {
            self.b = y;
        }
        if y > self.t {
            self.t = y;
        }
    }
    fn union(&mut self, o: &Rect) {
        if o.l < self.l {
            self.l = o.l;
        }
        if o.r > self.r {
            self.r = o.r;
        }
        if o.b < self.b {
            self.b = o.b;
        }
        if o.t > self.t {
            self.t = o.t;
        }
    }
    fn grow(&mut self, x: f32, y: f32) {
        self.l -= x;
        self.r += x;
        self.b -= y;
        self.t += y;
    }
    fn invalid(&self) -> bool {
        self.l > self.r || self.b > self.t
    }
    fn arr(&self) -> [f32; 4] {
        [self.l, self.t, self.r, self.b]
    }
}

/// CMatrix: the nine rotation members and the translation, named as the game names them.
#[derive(Clone, Copy, Default)]
struct Mat {
    xx: f32,
    xy: f32,
    xz: f32,
    yx: f32,
    yy: f32,
    yz: f32,
    zx: f32,
    zy: f32,
    zz: f32,
    tx: f32,
    ty: f32,
    tz: f32,
}

impl Mat {
    fn unity() -> Self {
        Self { xx: 1.0, yy: 1.0, zz: 1.0, ..Default::default() }
    }
    /// CMatrix::SetRotate(const CQuaternion &): the rotation members only.
    fn set_rotate(&mut self, q: [f32; 4]) {
        // each statement is evaluated in extended precision and stored as a float (the PC build's x87)
        let d = |v: f32| v as f64;
        let (x, y, z, w) = (q[0], q[1], q[2], q[3]);
        let (x2, y2, z2) = (x + x, y + y, z + z);
        let (xx, xy, xz) = ((d(x) * d(x2)) as f32, (d(x) * d(y2)) as f32, (d(x) * d(z2)) as f32);
        let (yy, yz, zz) = ((d(y) * d(y2)) as f32, (d(y) * d(z2)) as f32, (d(z) * d(z2)) as f32);
        let (wx, wy, wz) = ((d(w) * d(x2)) as f32, (d(w) * d(y2)) as f32, (d(w) * d(z2)) as f32);
        self.xx = (1.0 - (d(yy) + d(zz))) as f32;
        self.yx = (d(xy) + d(wz)) as f32;
        self.zx = (d(xz) - d(wy)) as f32;
        self.xy = (d(xy) - d(wz)) as f32;
        self.yy = (1.0 - (d(xx) + d(zz))) as f32;
        self.zy = (d(yz) + d(wx)) as f32;
        self.xz = (d(xz) + d(wy)) as f32;
        self.yz = (d(yz) - d(wx)) as f32;
        self.zz = (1.0 - (d(xx) + d(yy))) as f32;
    }
    /// `CMatrix * CVector`, x and y only.
    fn point(&self, v: [f32; 3]) -> (f32, f32) {
        let d = |v: f32| v as f64;
        (
            (d(self.xx) * d(v[0]) + d(self.xy) * d(v[1]) + d(self.xz) * d(v[2]) + d(self.tx)) as f32,
            (d(self.yx) * d(v[0]) + d(self.yy) * d(v[1]) + d(self.yz) * d(v[2]) + d(self.ty)) as f32,
        )
    }
}

// sinf, cosf and acosf of the game's PC build: the x87 does them in extended precision and stores a float
fn sin(x: f32) -> f32 {
    (x as f64).sin() as f32
}
fn cos(x: f32) -> f32 {
    (x as f64).cos() as f32
}
fn acos(x: f32) -> f32 {
    (x as f64).acos() as f32
}

/// CPool::New / Delete: the first free slot after the last one given out, wrapping once.
struct Pool {
    used: Vec<bool>,
    free: i32,
}

impl Pool {
    fn new(n: usize) -> Self {
        Self { used: vec![false; n], free: -1 }
    }
    fn new_slot(&mut self) -> Result<usize> {
        let mut wrap = false;
        loop {
            self.free += 1;
            if self.free as usize == self.used.len() {
                self.free = 0;
                if wrap {
                    return Err("an entity pool is full".into());
                }
                wrap = true;
            }
            if !self.used[self.free as usize] {
                break;
            }
        }
        self.used[self.free as usize] = true;
        Ok(self.free as usize)
    }
    fn delete(&mut self, i: usize) {
        self.used[i] = false;
        if (i as i32) < self.free {
            self.free = i as i32;
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Models, collision, entities

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Atomic,
    Clump,
    Animated,
    Weapon,
    Vehicle,
    Ped,
}

#[allow(dead_code)]
struct Model {
    name: String,
    kind: Kind,
    lod_distance: f32,
    is_lod: bool,
    dynamic: bool,
    col: Option<usize>,
    owns_col: bool,
    timed: bool,
    other_time: Option<u32>,
}

struct ColModel {
    /// min, max, centre, radius.
    b: [f32; 10],
    level: u8,
    has_volumes: u8,
}

struct Ent {
    model: u32,
    building: bool,
    slot: usize,
    mat: Option<Mat>,
    pos: [f32; 3],
    heading: f32,
    lod: Option<usize>,
    lod_index: i32,
    children: i32,
    underwater: bool,
    ipl: i32,
    alive: bool,
}

#[allow(dead_code)]
struct ColSlot {
    name: String,
    data: Vec<u8>,
    pos: (usize, u32, u32),
    bb: Rect,
    first: i32,
    last: i32,
    in_memory: bool,
    interior: bool,
}

struct IplSlot {
    name: String,
    data: Vec<u8>,
    pos: (usize, u32, u32),
    def: IplDef,
    bb: Rect,
    entities: Vec<usize>,
}

fn game_path(p: &str) -> String {
    p.replace('\\', "/").to_ascii_lowercase()
}

fn tokens(line: &str) -> Vec<&str> {
    line.split(|c: char| c == ',' || c.is_whitespace()).filter(|t| !t.is_empty()).collect()
}

fn int(t: &str) -> Option<i64> {
    // sscanf %d: an optional sign and the digits at the start
    let end = t.char_indices().find(|&(i, c)| !(c.is_ascii_digit() || (i == 0 && (c == '-' || c == '+')))).map_or(t.len(), |(i, _)| i);
    t[..end].parse().ok()
}

fn float(t: &str) -> Option<f32> {
    t.parse().ok().or_else(|| {
        let end = t.char_indices().find(|&(i, c)| !(c.is_ascii_digit() || c == '.' || c == 'e' || c == 'E' || (i == 0 && (c == '-' || c == '+')))).map_or(t.len(), |(i, _)| i);
        t[..end].parse().ok()
    })
}

struct Inst {
    id: i32,
    pos: [f32; 3],
    quat: [f32; 4],
    area_flags: i32,
    lod: i32,
}

struct Sim {
    models: Vec<Option<Model>>,
    cols: Vec<ColModel>,
    col_slots: Vec<ColSlot>,
    ipl_slots: Vec<IplSlot>,
    ents: Vec<Ent>,
    buildings: Pool,
    dummies: Pool,
    /// CIplStore's entity index arrays: the placements of each text IPL that has any.
    arrays: Vec<Vec<usize>>,
    out_cols: Vec<ColItem>,
    out_items: Vec<IplItem>,
    sections: Vec<i32>,
    ipl_copies: Vec<Option<IplDef>>,
    last_read: (usize, u32, u32),
    notes: Vec<String>,
}

const IPL_NO_FIRST: i16 = 32767;
const IPL_NO_LAST: i16 = -32768;
// m_iActions
const ACT_UNDERWATER: i32 = 1;
const ACT_SHARE_LOD_COL: i32 = 2;
const ACT_LOD_DISTANCE: i32 = 4;
const ACT_IS_LOD: i32 = 8;

impl Sim {
    fn new() -> Self {
        let mut models = Vec::new();
        models.resize_with(NUM_MODEL_INFOS, || None);
        Self {
            models,
            cols: Vec::new(),
            col_slots: Vec::new(),
            ipl_slots: Vec::new(),
            ents: Vec::new(),
            buildings: Pool::new(13000),
            dummies: Pool::new(2802),
            arrays: Vec::new(),
            out_cols: Vec::new(),
            out_items: Vec::new(),
            sections: Vec::new(),
            ipl_copies: vec![None; IPL_DEFS],
            last_read: (0, 0, 0),
            notes: Vec::new(),
        }
    }

    fn by_name(&self, name: &str) -> Option<u32> {
        self.models.iter().position(|m| m.as_ref().is_some_and(|m| m.name.eq_ignore_ascii_case(name))).map(|i| i as u32)
    }

    fn temp_col(&mut self, b: [f32; 10]) -> usize {
        self.cols.push(ColModel { b, level: 0, has_volumes: 0 });
        self.cols.len() - 1
    }

    fn add_model(&mut self, id: i64, name: &str, kind: Kind, lod_distance: f32, timed: bool) -> Option<u32> {
        if !(0..NUM_MODEL_INFOS as i64).contains(&id) {
            return None;
        }
        self.models[id as usize] = Some(Model { name: name.to_ascii_lowercase(), kind, lod_distance, is_lod: false, dynamic: false, col: None, owns_col: true, timed, other_time: None });
        Some(id as u32)
    }

    /// CBaseModelInfo::SetColModel.
    fn set_col(&mut self, model: u32, col: usize, owns: bool) {
        let m = self.models[model as usize].as_mut().unwrap();
        m.col = Some(col);
        m.owns_col = owns;
        if owns {
            if let Some(other) = m.other_time {
                if let Some(o) = self.models[other as usize].as_mut() {
                    o.col = Some(col);
                    o.owns_col = false;
                }
            }
        }
    }

    // ---- IDE

    fn load_ide(&mut self, text: &str) {
        let mut section: Option<String> = None;
        let temp_box = [-2.0, -2.0, -2.0, 2.0, 2.0, 2.0, 0.0, 0.0, 0.0, 2.0];
        for raw in text.lines() {
            let line = raw.split('#').next().unwrap_or("").trim();
            if line.is_empty() {
                continue;
            }
            let t = tokens(line);
            let Some(sec) = section.clone() else {
                let k: String = t[0].chars().take(4).collect::<String>().to_ascii_lowercase();
                if ["objs", "tobj", "weap", "hier", "anim", "cars", "peds"].contains(&k.as_str()) {
                    section = Some(k);
                } else if ["path", "2dfx", "txdp"].contains(&k.as_str()) {
                    section = Some(k);
                }
                continue;
            };
            if t[0].to_ascii_lowercase().starts_with("end") {
                section = None;
                continue;
            }
            match sec.as_str() {
                "objs" | "tobj" => {
                    let timed = sec == "tobj";
                    // "id name txd dist flags [times]" or "id name txd count dist... flags [times]"
                    let tail = if timed { 3 } else { 1 };
                    let (Some(id), true) = (t.first().and_then(|s| int(s)), t.len() >= 4) else { continue };
                    let first_form = t.len() >= 5 + tail - 1 && float(t[3]).is_some() && t.get(4).is_some_and(|f| int(f).is_some()) && (!timed || t.len() >= 7);
                    let dist = match (first_form, float(t[3])) {
                        (true, Some(d)) if d >= 4.0 => d,
                        _ => match t.get(4).and_then(|s| float(s)) {
                            Some(d) => d,
                            None => continue,
                        },
                    };
                    let name = t[1];
                    let Some(m) = self.add_model(id, name, Kind::Atomic, dist, timed) else { continue };
                    if timed {
                        self.link_time_twin(m);
                    }
                }
                "weap" if t.len() >= 3 => {
                    if let Some(m) = t.first().and_then(|s| int(s)).and_then(|id| self.add_model(id, t[1], Kind::Weapon, 2000.0, false)) {
                        let c = self.temp_col([0.0; 10]);
                        self.set_col(m, c, false);
                    }
                }
                "hier" if t.len() >= 3 => {
                    if let Some(m) = t.first().and_then(|s| int(s)).and_then(|id| self.add_model(id, t[1], Kind::Clump, 2000.0, false)) {
                        let c = self.temp_col(temp_box);
                        self.set_col(m, c, false);
                    }
                }
                "anim" if t.len() >= 6 => {
                    if let Some(id) = t.first().and_then(|s| int(s)) {
                        self.add_model(id, t[1], Kind::Animated, float(t[4]).unwrap_or(2000.0), false);
                    }
                }
                "cars" if t.len() >= 3 => {
                    if let Some(id) = t.first().and_then(|s| int(s)) {
                        self.add_model(id, t[1], Kind::Vehicle, 2000.0, false);
                    }
                }
                "peds" if t.len() >= 3 => {
                    if let Some(m) = t.first().and_then(|s| int(s)).and_then(|id| self.add_model(id, t[1], Kind::Ped, 2000.0, false)) {
                        let c = self.temp_col([0.0; 10]);
                        self.set_col(m, c, false);
                    }
                }
                _ => {}
            }
        }
    }

    /// CTimeInfo::FindOtherTimeModel: the model of the same name with "_nt" and "_dy" swapped, if one is defined.
    fn link_time_twin(&mut self, id: u32) {
        let name = self.models[id as usize].as_ref().unwrap().name.clone();
        let other = if let Some(p) = name.find("_nt") {
            format!("{}_dy", &name[..p])
        } else if let Some(p) = name.find("_dy") {
            format!("{}_nt", &name[..p])
        } else {
            return;
        };
        let found = self.models.iter().position(|m| m.as_ref().is_some_and(|m| m.timed && m.name == other));
        if let Some(i) = found {
            self.models[id as usize].as_mut().unwrap().other_time = Some(i as u32);
            self.models[i].as_mut().unwrap().other_time = Some(id);
        }
    }

    // ---- COL

    /// CFileLoader::LoadCollisionFileFirstTime.
    fn load_col_first(&mut self, level: usize, data: &[u8]) {
        let mut p = 0usize;
        let mut size = data.len() as i64;
        let mut current: Option<u32> = None;
        while size > 8 {
            let Some(tag) = data.get(p..p + 8) else { break };
            let kind = match &tag[..4] {
                b"COLL" => 1,
                b"COL2" => 2,
                b"COL3" => 3,
                _ => break,
            };
            let block = u32::from_le_bytes(tag[4..8].try_into().unwrap()) as usize;
            let Some(head) = data.get(p + 8..p + 32) else { break };
            let name = &head[..22];
            let name = String::from_utf8_lossy(&name[..name.iter().position(|&c| c == 0).unwrap_or(22)]).into_owned();
            let index16 = u16::from_le_bytes([head[22], head[23]]) as usize;
            let mut index = index16 as i32;
            p += 32;
            size -= 32;
            if index16 < NUM_MODEL_INFOS {
                current = self.models[index16].as_ref().map(|_| index16 as u32);
            }
            if current.is_none_or(|m| !self.models[m as usize].as_ref().unwrap().name.eq_ignore_ascii_case(&name)) {
                current = self.by_name(&name);
                if let Some(m) = current {
                    index = m as i32;
                }
            }
            let body_len = block.saturating_sub(24);
            let body = data.get(p..(p + body_len).min(data.len())).unwrap_or(&[]);
            if let Some(m) = current {
                let slot = &mut self.col_slots[level - 1];
                slot.first = slot.first.min(index);
                slot.last = slot.last.max(index);
                if self.models[m as usize].as_ref().unwrap().owns_col {
                    let mut col = parse_col(kind, body);
                    col.level = level as u8;
                    let (b, hv) = (col.b, col.has_volumes);
                    self.cols.push(col);
                    let c = self.cols.len() - 1;
                    self.set_col(m, c, true);
                    self.out_cols.push(ColItem { bounds: b, model: index, level: level as u8, has_volumes: hv, pad: [PAD; 2] });
                }
            }
            p += body_len;
            size -= body_len as i64;
        }
    }

    // ---- entities

    fn col_of(&self, model: u32) -> Option<&ColModel> {
        self.models[model as usize].as_ref().and_then(|m| m.col).map(|c| &self.cols[c])
    }

    fn bound_rect(&self, e: usize) -> Option<Rect> {
        let ent = &self.ents[e];
        let col = self.col_of(ent.model)?;
        let mut min = [col.b[0], col.b[1], col.b[2]];
        let mut max = [col.b[3], col.b[4], col.b[5]];
        let tf = |v: [f32; 3]| -> (f32, f32) {
            match &ent.mat {
                Some(m) => m.point(v),
                None => {
                    let (c, s) = (cos(ent.heading), sin(ent.heading));
                    (((c as f64) * (v[0] as f64) - (s as f64) * (v[1] as f64) + ent.pos[0] as f64) as f32, ((s as f64) * (v[0] as f64) + (c as f64) * (v[1] as f64) + ent.pos[1] as f64) as f32)
                }
            }
        };
        let mut rect = Rect::init();
        let p = tf(min);
        rect.add(p.0, p.1);
        let p = tf(max);
        rect.add(p.0, p.1);
        let t = min[0];
        min[0] = max[0];
        max[0] = t;
        let p = tf(min);
        rect.add(p.0, p.1);
        let p = tf(max);
        rect.add(p.0, p.1);
        Some(rect)
    }

    /// CFileLoader::LoadObjectInstance.
    fn load_instance(&mut self, mut i: Inst) -> Result<usize> {
        if self.models.get(i.id as usize).and_then(|m| m.as_ref()).is_none() {
            return Err(format!("a placement names model {}, which no IDE defines (the game crashes there)", i.id));
        }
        // three placements of the map data are moved
        if i.id == 791 && (i.pos[0] - -607.875f32).abs() < 0.01 {
            i.pos[2] -= 2.0;
        } else if i.id == 10442 && (i.pos[0] - -2573.1797f32).abs() < 0.01 {
            i.pos[2] -= 0.2;
        } else if i.id == 17886 && (i.pos[0] - 2264.039f32).abs() < 0.01 {
            i.pos[0] += 2.0;
        }
        let model = self.models[i.id as usize].as_ref().unwrap();
        let building = !model.dynamic;
        let slot = if building { self.buildings.new_slot()? } else { self.dummies.new_slot()? };
        let flags = i.area_flags >> 8;
        let mut ent = Ent { model: i.id as u32, building, slot, mat: None, pos: i.pos, heading: 0.0, lod: None, lod_index: i.lod, children: 0, underwater: false, ipl: -1, alive: true };
        let q = i.quat;
        if q[0].abs() > 0.05 || q[1].abs() > 0.05 || ((flags & 2) != 0 && q[0] != 0.0 && q[1] != 0.0) {
            let mut m = Mat::unity();
            m.set_rotate([-q[0], -q[1], -q[2], q[3]]);
            m.tx = i.pos[0];
            m.ty = i.pos[1];
            m.tz = i.pos[2];
            ent.mat = Some(m);
        } else if q[2] < 0.0 {
            ent.heading = 2.0 * acos(q[3]);
        } else {
            ent.heading = -2.0 * acos(q[3]);
        }
        if flags & 4 != 0 {
            ent.underwater = true;
        }
        self.ents.push(ent);
        let e = self.ents.len() - 1;
        if let Some(cm) = self.col_of(i.id as u32) {
            let (has, level, min_z) = (cm.has_volumes, cm.level, cm.b[2]);
            if has == 0 {
                // SetUsesCollision(false)
            } else if level != 0 {
                if let Some(r) = self.bound_rect(e) {
                    self.col_slots[level as usize - 1].bb.union(&r);
                }
            }
            if self.ents[e].pos[2] + min_z < 0.0 {
                self.ents[e].underwater = true;
            }
        }
        Ok(e)
    }

    fn parse_inst_line(line: &str) -> Option<Inst> {
        let t = tokens(line);
        if t.len() < 11 {
            return None;
        }
        let f = |k: usize| float(t[k]);
        Some(Inst {
            id: int(t[0])? as i32,
            area_flags: int(t[2])? as i32,
            pos: [f(3)?, f(4)?, f(5)?],
            quat: [f(6)?, f(7)?, f(8)?, f(9)?],
            lod: int(t[10])? as i32,
        })
    }

    fn binary_insts(b: &[u8]) -> Option<Vec<Inst>> {
        if b.get(..4)? != b"bnry" {
            return None;
        }
        let w = |at: usize| -> Option<u32> { Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?)) };
        let f = |at: usize| -> Option<f32> { Some(f32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?)) };
        let count = u16::from_le_bytes(b.get(4..6)?.try_into().ok()?) as usize;
        let start = w(28)? as usize;
        (0..count)
            .map(|i| {
                let o = start + 40 * i;
                Some(Inst {
                    pos: [f(o)?, f(o + 4)?, f(o + 8)?],
                    quat: [f(o + 12)?, f(o + 16)?, f(o + 20)?, f(o + 24)?],
                    id: w(o + 28)? as i32,
                    area_flags: w(o + 32)? as i32,
                    lod: w(o + 36)? as i32,
                })
            })
            .collect()
    }

    // ---- IPL slots

    fn include_entity(&mut self, slot: usize, e: usize) {
        let (building, pool) = (self.ents[e].building, self.ents[e].slot as i16);
        let def = &mut self.ipl_slots[slot].def;
        if building {
            def.first_building = def.first_building.min(pool);
            def.last_building = def.last_building.max(pool);
        } else {
            def.first_dummy = def.first_dummy.min(pool);
            def.last_dummy = def.last_dummy.max(pool);
        }
    }

    /// CIplStore::LoadIpl (the first load of a slot, bb still empty): load the placements for their bounds, grow the
    /// bounds and keep a copy of the definition for the cache. `extra`: the placements with a LOD that a related
    /// text IPL asks for (ppEntityArrayToUpdate).
    fn load_ipl(&mut self, slot: usize, mut extra: Option<&mut Vec<usize>>) -> Result<()> {
        if !self.ipl_slots[slot].bb.invalid() {
            return Ok(()); // the game would load the entities for real; the cache only records the first load
        }
        let data = std::mem::take(&mut self.ipl_slots[slot].data);
        let static_index = self.ipl_slots[slot].def.static_ipl_index;
        let array: Option<Vec<usize>> = (static_index >= 0).then(|| self.arrays[static_index as usize].clone());
        let insts: Vec<Inst> = match Self::binary_insts(&data) {
            Some(v) => v,
            None => {
                let mut v = Vec::new();
                let mut inst = false;
                for raw in String::from_utf8_lossy(&data).lines() {
                    let l = raw.trim();
                    if l.is_empty() || l.starts_with('#') {
                        continue;
                    }
                    if !inst {
                        inst = l.starts_with("inst");
                    } else if l.starts_with("end") {
                        inst = false;
                    } else if let Some(i) = Self::parse_inst_line(l) {
                        v.push(i);
                    }
                }
                v
            }
        };
        let mut bb = self.ipl_slots[slot].bb;
        let mut large = self.ipl_slots[slot].def.flags[5] != 0;
        for i in insts {
            let e = self.load_instance(i)?;
            self.ents[e].ipl = slot as i32;
            let li = self.ents[e].lod_index;
            if li != -1 {
                let lod = array.as_ref().and_then(|a| a.get(li as usize).copied()).ok_or_else(|| format!("{}: a placement has LOD index {li} and the IPL has no parent list for it", self.ipl_slots[slot].name))?;
                self.ents[e].lod = Some(lod);
                self.ents[lod].children += 1;
                if let Some(x) = extra.as_mut() {
                    x.push(e);
                }
            }
            if self.models[self.ents[e].model as usize].as_ref().unwrap().lod_distance > 150.0 {
                large = true;
            }
            self.include_entity(slot, e);
            self.ipl_slots[slot].entities.push(e);
            match self.bound_rect(e) {
                Some(r) => bb.union(&r),
                None => self.notes.push(format!("{}: model {} has no collision model for its bounds", self.ipl_slots[slot].name, self.ents[e].model)),
            }
        }
        self.ipl_slots[slot].data = data;
        if large {
            self.ipl_slots[slot].def.flags[5] = 1;
        }
        if large {
            bb.grow(350.0, 350.0);
        } else {
            bb.grow(200.0, 200.0);
        }
        self.ipl_slots[slot].bb = bb;
        self.ipl_slots[slot].def.bb = bb.arr();
        self.ipl_copies[slot + 1] = Some(self.ipl_slots[slot].def.clone());
        Ok(())
    }

    /// CIplStore::RemoveIpl: the slot's placements leave their pools.
    fn remove_ipl(&mut self, slot: usize) {
        for e in std::mem::take(&mut self.ipl_slots[slot].entities) {
            let ent = &mut self.ents[e];
            if ent.alive {
                ent.alive = false;
                if ent.building {
                    self.buildings.delete(ent.slot);
                } else {
                    self.dummies.delete(ent.slot);
                }
            }
        }
    }

    // ---- text IPL

    /// CFileLoader::LoadScene, then what the caller does with the result.
    fn load_scene(&mut self, dat_path: &str, text: &str) -> Result<()> {
        let mut inst = false;
        let mut list: Vec<usize> = Vec::new();
        let mut status_none = true;
        for raw in text.lines() {
            let l = raw.trim();
            if l.is_empty() || l.starts_with('#') {
                continue;
            }
            if status_none {
                if l.starts_with("inst") {
                    inst = true;
                    status_none = false;
                } else if ["mult", "zone", "cull", "occl", "grge", "enex", "pick", "cars", "jump", "tcyc", "auzo"].iter().any(|k| l.starts_with(k)) {
                    status_none = false;
                } else if l.starts_with("path") {
                    break; // LOADING_IGNORE: the next line ends the file
                }
            } else if l.starts_with("end") {
                status_none = true;
                inst = false;
            } else if inst {
                let Some(i) = Self::parse_inst_line(l) else { return Err(format!("{dat_path}: unreadable placement line: {l}")) };
                list.push(self.load_instance(i)?);
            }
        }
        let n = list.len();
        let array_index: i32 = if n > 0 {
            self.arrays.push(list.clone());
            self.arrays.len() as i32 - 1
        } else {
            -1
        };
        let mut extra = Vec::new();
        self.setup_related_ipls(dat_path, array_index, &mut extra)?;
        self.add_buildings(&list, &extra);
        for s in 0..self.ipl_slots.len() {
            if self.ipl_slots[s].def.static_ipl_index as i32 == array_index {
                self.remove_ipl(s);
            }
        }
        Ok(())
    }

    /// CIplStore::SetupRelatedIpls (the cache is being written: the streamed IPLs are loaded).
    fn setup_related_ipls(&mut self, dat_path: &str, index: i32, extra: &mut Vec<usize>) -> Result<()> {
        let Some(bs) = dat_path.rfind('\\') else { return Ok(()) };
        let tail = &dat_path[bs + 1..];
        let Some(dot) = tail.find('.') else { return Ok(()) };
        let stem = &tail[..dot];
        let interior = ["gen_int1", "gen_int2", "gen_int3", "gen_int4", "gen_int5", "gen_intb", "savehous", "stadint", "int_la", "int_sf", "int_veg", "int_cont", "levelmap"].iter().any(|n| n.eq_ignore_ascii_case(stem));
        let prefix = format!("{stem}_stream").to_ascii_lowercase();
        let mut wanted = Vec::new();
        for (i, s) in self.ipl_slots.iter_mut().enumerate() {
            if s.name.to_ascii_lowercase().starts_with(&prefix) {
                s.def.static_ipl_index = index as i16;
                s.def.flags[0] = interior as u8;
                s.def.flags[3] = 0; // EnableDynamicStreaming(true): ignore = false
                wanted.push(i);
            }
        }
        // LoadAllRequestedModels reads the files in the order they lie on the disk, from where the last read ended
        while !wanted.is_empty() {
            let last = self.last_read;
            let pick = |only_after: bool| wanted.iter().copied().filter(|&i| !only_after || self.ipl_slots[i].pos >= last).min_by_key(|&i| self.ipl_slots[i].pos);
            let next = pick(true).or_else(|| pick(false)).unwrap();
            wanted.retain(|&i| i != next);
            let p = self.ipl_slots[next].pos;
            self.last_read = (p.0, p.1 + p.2, 0);
            self.load_ipl(next, Some(extra))?;
        }
        Ok(())
    }

    /// AddBuildingInstancesToWorld with the cache being written.
    fn add_buildings(&mut self, list: &[usize], extra: &[usize]) {
        let n = list.len();
        for &e in list {
            let li = self.ents[e].lod_index;
            if li != -1 {
                let lod = list[li as usize];
                self.ents[e].lod = Some(lod);
                self.ents[lod].children += 1;
            }
        }
        let all: Vec<usize> = list.iter().chain(extra).copied().collect();
        for (i, &e) in all.iter().enumerate() {
            if i >= n {
                self.add_ipl_entity(list, i, e);
            }
            let model = self.ents[e].model as usize;
            if self.ents[e].children > 0 || self.models[model].as_ref().unwrap().lod_distance > 300.0 {
                self.models[model].as_mut().unwrap().is_lod = true; // SetupBigBuilding
            }
            if let Some(lod) = self.ents[e].lod {
                let lod_model = self.ents[lod].model as usize;
                if self.ents[lod].children == 1 {
                    if self.ents[e].underwater {
                        self.ents[lod].underwater = true;
                    }
                    if self.must_share_col(model, lod_model) {
                        let own = &mut self.models[lod_model].as_mut().unwrap();
                        own.col = None; // DeleteCollisionModel
                        let c = self.models[model].as_ref().unwrap().col.unwrap();
                        self.set_col(lod_model as u32, c, false);
                    }
                } else if self.models[model].as_ref().unwrap().is_lod {
                    self.models[model].as_mut().unwrap().lod_distance = 400.0;
                } else {
                    self.ents[lod].children -= 1;
                    self.ents[e].lod = None;
                }
            }
        }
        self.sections.push(self.out_items.len() as i32); // CColAccel::cacheIPLSection
    }

    fn must_share_col(&self, model: usize, lod_model: usize) -> bool {
        let (m, l) = (self.models[model].as_ref().unwrap(), self.models[lod_model].as_ref().unwrap());
        m.col.is_some() && (l.col.is_none() || l.col != m.col)
    }

    /// CColAccel::addIPLEntity.
    fn add_ipl_entity(&mut self, list: &[usize], i: usize, e: usize) {
        let Some(lod) = self.ents[e].lod else {
            self.notes.push(format!("placement {i} has no LOD parent but is in the related list"));
            return;
        };
        let model = self.ents[e].model as usize;
        let lod_model = self.ents[lod].model as usize;
        let mut actions = 0;
        if self.ents[e].children > 0 || self.models[model].as_ref().unwrap().lod_distance > 300.0 {
            actions |= ACT_IS_LOD;
        }
        let lod_index = list.iter().position(|&x| x == lod).map_or(-1, |p| p as i32);
        if self.ents[lod].children == 1 {
            actions |= self.ents[e].underwater as i32 * ACT_UNDERWATER;
            if self.must_share_col(model, lod_model) {
                actions |= ACT_SHARE_LOD_COL;
            }
        } else if self.models[model].as_ref().unwrap().is_lod {
            actions |= ACT_LOD_DISTANCE;
        }
        if actions != 0 {
            self.out_items.push(IplItem { index: i as i32, lod_index, model: model as i32, lod_model: lod_model as i32, actions });
        }
    }
}

/// LoadCollisionModel / Ver2 / Ver3: the bounds and whether the model has collision volumes.
fn parse_col(kind: u8, b: &[u8]) -> ColModel {
    let f = |at: usize| b.get(at..at + 4).map_or(0.0, |s| f32::from_le_bytes(s.try_into().unwrap()));
    let i32at = |at: usize| b.get(at..at + 4).map_or(0, |s| i32::from_le_bytes(s.try_into().unwrap()));
    if kind == 1 {
        // COLL: radius, centre, min, max; spheres, lines, boxes, vertices, faces behind counts
        let bounds = [f(16), f(20), f(24), f(28), f(32), f(36), f(4), f(8), f(12), f(0)];
        let mut at = 40usize;
        let mut counts = [0i32; 3];
        let (spheres, lines, boxes) = (i32at(at), 0, 0);
        let _ = (lines, boxes);
        counts[0] = spheres;
        at += 4 + 20 * spheres.max(0) as usize;
        let nl = i32at(at);
        at += 4 + 24 * nl.max(0) as usize;
        counts[1] = i32at(at);
        at += 4 + 28 * counts[1].max(0) as usize;
        let nv = i32at(at);
        at += 4 + 12 * nv.max(0) as usize;
        counts[2] = i32at(at);
        let has = counts.iter().any(|&c| c != 0) as u8;
        return ColModel { b: bounds, level: 0, has_volumes: has };
    }
    let bounds = [f(0), f(4), f(8), f(12), f(16), f(20), f(24), f(28), f(32), f(36)];
    let has = b.get(48).map_or(0, |v| (v >> 1) & 1);
    ColModel { b: bounds, level: 0, has_volumes: has }
}

// ---------------------------------------------------------------------------------------------------------------
// The files

/// One image's directory (name as written, offset and size in sectors) and the bytes of its COL and IPL entries.
struct Image {
    names: Vec<(String, u32, u32)>,
    data: HashMap<usize, Vec<u8>>,
}

fn read_image(open: &mut Source, name: &str) -> Result<Option<Image>> {
    let Some(mut r) = open(name)? else { return Ok(None) };
    let fail = |e: std::io::Error| format!("{name}: {e}");
    let mut head = [0u8; 8];
    if r.read_exact(&mut head).is_err() || &head[..4] != b"VER2" {
        return Ok(None);
    }
    let count = u32::from_le_bytes(head[4..8].try_into().unwrap()) as usize;
    let mut dir = vec![0u8; count * 32];
    r.read_exact(&mut dir).map_err(fail)?;
    let mut names = Vec::new();
    let mut picked = Vec::new();
    for (i, e) in dir.chunks(32).enumerate() {
        let off = u32::from_le_bytes(e[0..4].try_into().unwrap());
        let size = u16::from_le_bytes([e[4], e[5]]) as u32;
        let field = &e[8..32];
        let n = String::from_utf8_lossy(&field[..field.iter().position(|&b| b == 0).unwrap_or(24)]).into_owned();
        let l = n.to_ascii_lowercase();
        if l.ends_with(".col") || l.ends_with(".ipl") {
            picked.push((off as u64 * 2048, size as u64 * 2048, i));
        }
        names.push((n, off, size));
    }
    picked.sort();
    let mut at = 8 + dir.len() as u64;
    let mut data = HashMap::new();
    for (off, size, i) in picked {
        if off < at {
            continue;
        }
        std::io::copy(&mut (&mut r).take(off - at), &mut std::io::sink()).map_err(fail)?;
        let mut b = Vec::new();
        (&mut r).take(size).read_to_end(&mut b).map_err(fail)?;
        at = off + b.len() as u64;
        data.insert(i, b);
    }
    Ok(Some(Image { names, data }))
}

fn read_text(open: &mut Source, name: &str) -> Result<Option<String>> {
    let Some(mut r) = open(name)? else { return Ok(None) };
    let mut b = Vec::new();
    r.read_to_end(&mut b).map_err(|e| format!("{name}: {e}"))?;
    Ok(Some(String::from_utf8_lossy(&b).into_owned()))
}

/// What `compute` returns: the file, and things the game would not have survived or that the maths could not decide.
pub struct Computed {
    pub cinfo: Cinfo,
    pub notes: Vec<String>,
}

fn name18(n: &str) -> [u8; 18] {
    let mut o = [PAD; 18];
    let b = n.as_bytes();
    let k = b.len().min(17);
    o[..k].copy_from_slice(&b[..k]);
    o[k] = 0;
    o
}

/// CINFO.BIN for the files `open` gives, made the way CGame::Initialise makes it (STATE_SAVING).
pub fn compute(open: &mut Source) -> Result<Computed> {
    let mut sim = Sim::new();
    let mut lines: Vec<(String, Vec<String>)> = Vec::new(); // (file, words) of default.dat then gta.dat
    for dat in ["data/default.dat", "data/gta.dat"] {
        let text = read_text(open, dat)?.ok_or_else(|| format!("{dat} is missing"))?;
        for l in text.lines() {
            let l = l.trim();
            if l.is_empty() || l.starts_with('#') {
                continue;
            }
            if l.starts_with("EXIT") {
                break;
            }
            lines.push((dat.to_string(), l.split_whitespace().map(str::to_string).collect()));
        }
    }
    let mut images: Vec<String> = vec!["texdb/gta3.img".into(), "texdb/gta_int.img".into()];
    let mut started = false;
    for (_, w) in &lines {
        let key = w[0].as_str();
        let arg = w.get(1).cloned().unwrap_or_default();
        if key.starts_with("IMG") {
            let p = game_path(&arg);
            if p != "models/gta_int.img" {
                let p = if let Some(r) = p.strip_prefix("models/") { format!("texdb/{r}") } else { p };
                let p = if p == "data/script/script.img" { "data/script/scriptv1.img".to_string() } else { p };
                images.push(p);
            }
        } else if key.starts_with("IDE") {
            let p = game_path(&arg);
            let text = read_text(open, &p)?.ok_or_else(|| format!("{p} (named in the dat files) is missing"))?;
            sim.load_ide(&text);
        } else if key.starts_with("IPL") {
            if !started {
                started = true;
                start_ipl_phase(&mut sim, open, &images)?;
            }
            let p = game_path(&arg);
            match read_text(open, &p)? {
                Some(text) => sim.load_scene(&arg, &text)?,
                None => sim.notes.push(format!("{p} is missing")),
            }
        }
    }
    if !started {
        return Err("the dat files name no IPL".into());
    }
    // CIplStore::LoadAllRemainingIpls
    for s in 0..sim.ipl_slots.len() {
        if sim.ipl_slots[s].bb.invalid() {
            let p = sim.ipl_slots[s].pos;
            sim.last_read = (p.0, p.1 + p.2, 0);
            sim.load_ipl(s, None)?;
            sim.remove_ipl(s);
        }
    }
    // CColStore::BoundingBoxesPostProcess
    let col_defs = sim
        .col_slots
        .iter_mut()
        .map(|s| {
            s.bb.grow(120.0, 120.0);
            ColDef { bb: s.bb.arr(), first_model: s.first as i16, last_model: s.last as i16, in_memory_always: s.in_memory as u8, interior: s.interior as u8, pad: [PAD; 2] }
        })
        .collect();
    let mut ipl_defs: Vec<IplDef> = (0..IPL_DEFS).map(|_| IplDef::unset()).collect();
    for (i, c) in sim.ipl_copies.iter().enumerate() {
        if let Some(c) = c {
            ipl_defs[i] = c.clone();
        }
    }
    let cinfo = Cinfo { col_items: sim.out_cols, sections: sim.sections, ipl_defs, col_defs, ipl_items: sim.out_items };
    Ok(Computed { cinfo, notes: sim.notes })
}

/// What happens at the first IPL line of the dat files: object.dat, the streaming slots, every collision file.
fn start_ipl_phase(sim: &mut Sim, open: &mut Source, images: &[String]) -> Result<()> {
    // CObjectData::Initialise: the models object.dat names are dynamic (CDummyObject)
    if let Some(text) = read_text(open, "data/object.dat")? {
        for l in text.lines() {
            let l = l.trim();
            if l.is_empty() || l.starts_with(';') {
                continue;
            }
            if l.starts_with('*') {
                break;
            }
            if let Some(name) = tokens(l).first().copied() {
                if let Some(id) = sim.by_name(name) {
                    sim.models[id as usize].as_mut().unwrap().dynamic = true;
                }
            }
        }
    }
    // patch modsimg (DECISIONS 121): an entry named like one of mods/MODS.IMG is read from there; MODS.IMG is
    // opened after the gta.dat images, so its reads sort after theirs
    let mut mods: HashMap<String, (Vec<u8>, u32, u32)> = HashMap::new();
    if let Some(mut m) = read_image(open, "mods/mods.img")? {
        for (i, (name, off, size)) in m.names.iter().enumerate() {
            if *off < crate::archive::modsimg::SECTOR_LIMIT {
                mods.entry(name.to_ascii_lowercase()).or_insert((m.data.remove(&i).unwrap_or_default(), *off, *size));
            }
        }
    }
    // CStreaming::Init: a slot for each COL and IPL entry, in image order
    sim.ipl_slots.clear();
    for (img_no, path) in images.iter().enumerate() {
        let Some(img) = read_image(open, path)? else { continue };
        for (i, (name, off, size)) in img.names.iter().enumerate() {
            let Some(dot) = name.find('.').filter(|&d| d < 21) else { continue };
            let (stem, ext) = (&name[..dot], name[dot + 1..].to_ascii_lowercase());
            let (data, pos) = match mods.get(&name.to_ascii_lowercase()) {
                Some((d, mo, ms)) => (d.clone(), (images.len(), *mo, *ms)),
                None => (img.data.get(&i).cloned().unwrap_or_default(), (img_no, *off, *size)),
            };
            if ext.starts_with("col") {
                let l = stem.to_ascii_lowercase();
                let in_memory = ["procobj", "proc_int", "proc_int2"].contains(&l.as_str());
                let interior = ["int_la", "int_sf", "gen_int1", "gen_int2", "gen_int3", "gen_int4", "gen_int5", "gen_intb", "savehous", "levelmap", "stadint"].iter().any(|p| l.starts_with(p))
                    || l.starts_with("int_veg")
                    || l.starts_with("int_cont")
                    || l == "props"
                    || l == "props2";
                sim.col_slots.push(ColSlot { name: stem.to_string(), data, pos, bb: Rect::init(), first: 32767, last: -32768, in_memory, interior });
            } else if ext.starts_with("ipl") {
                if sim.ipl_slots.iter().any(|s| s.name.eq_ignore_ascii_case(stem)) {
                    continue;
                }
                let mut def = IplDef::unset();
                def.name = name18(stem);
                def.first_building = IPL_NO_FIRST;
                def.last_building = IPL_NO_LAST;
                def.first_dummy = IPL_NO_FIRST;
                def.last_dummy = IPL_NO_LAST;
                def.static_ipl_index = -1;
                def.flags = [0, 0, 0, 1, 0, 0]; // interior, loaded, required, ignore, ignore when deleted, large
                def.pad = [PAD; 2];
                sim.ipl_slots.push(IplSlot { name: stem.to_string(), data, pos, def, bb: Rect::init(), entities: Vec::new() });
            }
        }
    }
    // CColStore::LoadAllBoundingBoxes: every collision file, one at a time, in slot order
    for i in 0..sim.col_slots.len() {
        let data = std::mem::take(&mut sim.col_slots[i].data);
        let p = sim.col_slots[i].pos;
        sim.last_read = (p.0, p.1 + p.2, 0);
        sim.load_col_first(i + 1, &data);
    }
    Ok(())
}
