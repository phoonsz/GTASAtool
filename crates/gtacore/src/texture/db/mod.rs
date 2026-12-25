//! The mobile texture database (.txt/.dat/.toc/.tmb): opening, querying, editing, decoding and writing.
// Derived from MobileTexDBEditor by rod1onov98, https://github.com/rod1onov98/MobileTexDBEditor
// Copyright (c) 2026 rod1onov98, MIT License: see LICENSE-MobileTexDBEditor in the texture folder.
use super::codec::*;
use super::text::{self, endian_for_tag, Endian};
use super::picture::{dxt_level_size, encode_like, half, Dxt, Picture};
use super::ImageRGBA;
use crate::Result;
use std::sync::Mutex;
use std::collections::HashMap;
use std::fs;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

mod properties;
mod record;
mod lines;
mod write;
mod save;
mod exact;
pub use exact::Exact;
pub use properties::*;
use record::*;
use lines::*;
use write::*;

/// Column a texture list can be ordered by. None = the order of the database itself.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ListSortKey {
    #[default]
    None,
    Name,
    Size,
    Alpha,
    State,
}

/// How a replaced or added texture is stored in the platform .dat files. Auto keeps the default: raw RGBA8888 on the
/// mobile files, DXT on PS3 and Xbox 360 (DECISIONS 38). Dxt1 and Dxt5 need a width and height that are multiples of 4.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StoreAs {
    #[default]
    Auto,
    Rgba8888,
    Rgba4444,
    /// No alpha.
    Rgb565,
    Dxt1,
    Dxt5,
}

#[derive(Clone, Debug, Default)]
pub struct TextureEntry {
    pub name: String,
    pub line: String,
    /// None for a texture added in this session.
    pub original_index: Option<usize>,
    pub deleted: bool,
    pub replacement: Option<ImageRGBA>,
    /// The new picture as the DXT data of its file, which is stored as it is; `replacement` then has only the size.
    pub blocks: Option<Dxt>,
    /// The smaller levels the picture came with.
    pub mips: Vec<ImageRGBA>,
    pub store_as: StoreAs,
    /// The row was not UTF-8 and is held byte-for-byte as Latin-1.
    pub latin1: bool,
}

impl TextureEntry {
    /// The new picture, decoded when it is held as DXT data.
    pub fn new_picture(&self) -> Option<std::borrow::Cow<'_, ImageRGBA>> {
        let r = self.replacement.as_ref()?;
        match &self.blocks {
            None => Some(std::borrow::Cow::Borrowed(r)),
            Some(dxt) => dxt.decode(0, r.width, r.height).map(std::borrow::Cow::Owned),
        }
    }

    fn hold(&mut self, picture: Picture) {
        let Picture { mut image, mips, dxt, .. } = picture;
        if dxt.is_some() {
            image.pixels = Vec::new();
        }
        (self.replacement, self.mips, self.blocks) = (Some(image), mips, dxt);
    }

    pub fn name_bytes(&self) -> Vec<u8> {
        encode(&self.name, self.latin1)
    }
}

fn decode_text(bytes: &[u8]) -> (String, bool) {
    match std::str::from_utf8(bytes) {
        Ok(s) => (s.to_string(), false),
        Err(_) => (bytes.iter().map(|&b| b as char).collect(), true),
    }
}

fn encode(s: &str, latin1: bool) -> Vec<u8> {
    if latin1 {
        s.chars().map(|c| u8::try_from(c).unwrap_or(b'?')).collect()
    } else {
        s.as_bytes().to_vec()
    }
}

#[derive(Clone, Debug, Default)]
pub struct PlatformInfo {
    /// dxt / etc / pvr / ps3 / ...
    pub tag: String,
    pub endian: Endian,
    pub dat_path: PathBuf,
    pub toc_path: PathBuf,
    pub tmb_path: PathBuf,
    pub dat_size: u32,
    pub offsets: Vec<i32>,
}

impl PlatformInfo {
    // Record headers with the PS3 layout: height stored as 2 x height with the mip flag in the low bit, mip chain down
    // to 1x1. The Xbox 360 (".360") uses the same layout, big-endian.
    fn has_ps3_layout(&self) -> bool {
        self.tag.eq_ignore_ascii_case("ps3") || self.tag == "360"
    }
    fn is_xbox360(&self) -> bool {
        self.tag == "360"
    }
}

#[derive(Clone, Debug)]
enum Row {
    Texture(usize),
    Other(Vec<u8>),
}

struct RecordHeader {
    hash: u16,
    encoding: u16,
    width: u16,
    height_mask: u16,
    stored_size: u32,
    rle: u32,
}

pub struct TextureDatabase {
    txt_path: PathBuf,
    source_dir: PathBuf,
    base_name: String,
    rows: Vec<Row>,
    /// The text file's lines end in CR LF (the game's own files use LF); it is saved the same way.
    crlf: bool,
    pub entries: Vec<TextureEntry>,
    // name -> first non-deleted entry with that name; built on first lookup.
    name_index: Mutex<Option<HashMap<String, usize>>>,
    platforms: Vec<PlatformInfo>,
}

/// A new picture for a row, ready to be put into the database it was made for.
pub struct Replacement {
    index: usize,
    line: String,
    picture: Picture,
}

impl Replacement {
    /// Whether the picture's own DXT data is stored.
    pub fn is_copied(&self) -> bool {
        self.picture.dxt.is_some()
    }
}

pub fn hash32(data: &[u8]) -> u32 {
    const fn power(n: u32) -> u32 {
        33u32.wrapping_pow(n)
    }
    const P: [u32; 9] = [power(0), power(1), power(2), power(3), power(4), power(5), power(6), power(7), power(8)];
    let mut h = 0u32;
    let mut eights = data.chunks_exact(8);
    // h = h * 33 + b, eight bytes a step
    for b in &mut eights {
        let sum = (0..8).fold(0u32, |s, i| s.wrapping_add(u32::from(b[i]).wrapping_mul(P[7 - i])));
        h = h.wrapping_mul(P[8]).wrapping_add(sum);
    }
    for &b in eights.remainder() {
        h = h.wrapping_add(h << 5).wrapping_add(u32::from(b));
    }
    h.wrapping_add(h >> 5)
}

pub fn hash16(data: &[u8]) -> u16 {
    (hash32(data) & 0xFFFF) as u16
}

/// img= value of a TXT row: hash32 over the RGBA8 pixel bytes of the source image.
pub fn image_hash(image: &ImageRGBA) -> u32 {
    hash32(&image.pixels)
}

impl TextureDatabase {
    pub fn open(txt_file: &Path) -> Result<TextureDatabase> {
        let txt_path = std::path::absolute(txt_file).unwrap_or_else(|_| txt_file.to_path_buf());
        if !txt_path.exists() {
            return Err("TXT database file does not exist".into());
        }
        let source_dir = txt_path.parent().unwrap_or(Path::new(".")).to_path_buf();
        let base_name = txt_path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let mut db = TextureDatabase {
            txt_path,
            source_dir,
            base_name,
            rows: Vec::new(),
            crlf: false,
            entries: Vec::new(),
            name_index: Mutex::new(None),
            platforms: Vec::new(),
        };

        let bytes = read_text(&db.txt_path)?;
        db.crlf = bytes.windows(2).any(|w| w == b"\r\n");
        for raw in text::split_lines(&bytes) {
            let (line, latin1) = decode_text(raw);
            match text::parse_texture_name(&line).map(str::to_string) {
                Some(name) => {
                    let index = db.entries.len();
                    db.entries.push(TextureEntry { name, line, original_index: Some(index), latin1, ..Default::default() });
                    db.rows.push(Row::Texture(index));
                }
                None => db.rows.push(Row::Other(raw.to_vec())),
            }
        }
        if db.entries.is_empty() {
            return Err("No texture entries found in TXT file".into());
        }

        let prefix = format!("{}.", db.base_name);
        for path in files_in(&db.source_dir)? {
            let name = file_name(&path);
            if !name.starts_with(&prefix) || !name.to_ascii_lowercase().ends_with(".dat") || name.len() <= prefix.len() + 4 {
                continue;
            }
            let tag = name[prefix.len()..name.len() - 4].to_string();
            let toc = db.source_dir.join(format!("{}.{tag}.toc", db.base_name));
            if !toc.exists() {
                continue;
            }
            let tb = read_all(&toc)?;
            if tb.len() < 4 || (tb.len() - 4) % 4 != 0 {
                return Err(format!("Malformed TOC: {}", toc.display()));
            }
            let endian = endian_for_tag(&tag);
            let dat_size = endian.rd32(&tb);
            let count = (tb.len() - 4) / 4;
            if count != db.entries.len() {
                return Err(format!("TOC entry count mismatch for {tag}: TXT={}, TOC={count}", db.entries.len()));
            }
            let mut offsets: Vec<i32> = tb[4..].chunks_exact(4).map(|c| endian.rd32(c) as i32).collect();
            let real_size = fs::metadata(&path).map_err(|e| e.to_string())?.len();
            let real_size = u32::try_from(real_size)
                .map_err(|_| "DAT is larger than 4 GiB and is not supported by this editor")?;
            if dat_size != real_size {
                // The game ignores a TOC whose size does not match the DAT and reads the offsets from the DAT itself.
                offsets = scan_dat_offsets(&path, real_size, &db.entries, endian, &tag)?;
            }
            db.platforms.push(PlatformInfo {
                tmb_path: db.source_dir.join(format!("{}.{tag}.tmb", db.base_name)),
                tag,
                endian,
                dat_path: path,
                toc_path: toc,
                dat_size,
                offsets,
            });
        }
        if db.platforms.is_empty() {
            return Err("No matching <name>.<platform>.dat/.toc pairs were found".into());
        }
        db.platforms.sort_by_key(|p| {
            let rank = match p.tag.to_ascii_lowercase().as_str() {
                "dxt" => 0,
                "etc" => 1,
                "pvr" => 2,
                _ => 3,
            };
            (rank, p.tag.clone())
        });
        Ok(db)
    }

    pub fn source_txt(&self) -> &Path {
        &self.txt_path
    }
    pub fn source_dir(&self) -> &Path {
        &self.source_dir
    }
    pub fn base_name(&self) -> &str {
        &self.base_name
    }
    pub fn platforms(&self) -> &[PlatformInfo] {
        &self.platforms
    }

    pub fn find_by_name(&self, name: &str) -> Option<usize> {
        let mut cache = self.name_index.lock().unwrap_or_else(|e| e.into_inner());
        let index = cache.get_or_insert_with(|| {
            let mut map = HashMap::with_capacity(self.entries.len());
            for (i, e) in self.entries.iter().enumerate().filter(|(_, e)| !e.deleted) {
                map.entry(e.name.clone()).or_insert(i); // first one wins
            }
            map
        });
        index.get(name).copied()
    }

    // Entry whose width/height an entry displays: itself, or for an affiliate the texture it points to.
    fn size_source_index(&self, index: usize) -> usize {
        let mut current = index;
        for _ in 0..16 {
            let e = &self.entries[current];
            if e.replacement.is_some() {
                return current;
            }
            let Some(target) = text::get_property(&e.line, "affiliate") else { return current };
            match self.find_by_name(&target) {
                Some(next) if next != current => current = next,
                _ => return index,
            }
        }
        index
    }

    fn dimension(&self, index: usize, key: &str) -> u32 {
        let e = &self.entries[self.size_source_index(index)];
        match &e.replacement {
            Some(r) if key == "width" => r.width,
            Some(r) => r.height,
            None => text::get_int_property(&e.line, key, 0).max(0) as u32,
        }
    }
    pub fn width_of(&self, index: usize) -> u32 {
        self.dimension(index, "width")
    }
    pub fn height_of(&self, index: usize) -> u32 {
        self.dimension(index, "height")
    }
    pub fn alpha_mode_of(&self, index: usize) -> i32 {
        text::get_int_property(&self.entries[index].line, "alphamode", 0)
    }
    pub fn mip_mode_of(&self, index: usize) -> bool {
        text::get_int_property(&self.entries[index].line, "mipmode", 1) != 0
    }
    // PS3 and Xbox 360 records get a full mip chain; the other layouts are written with the first level only.
    fn writes_mip_chains(&self) -> bool {
        !self.platforms.is_empty() && self.platforms.iter().all(|p| p.has_ps3_layout())
    }

    pub fn set_store_as(&mut self, index: usize, how: StoreAs) {
        self.entries[index].store_as = how;
    }
    pub fn store_as_of(&self, index: usize) -> StoreAs {
        self.entries[index].store_as
    }
    /// Raw text of a row property (None if the row does not have it). Works for any key.
    pub fn property_of(&self, index: usize, key: &str) -> Option<String> {
        text::get_property(&self.entries[index].line, key)
    }
    /// Sets a row property; an empty value removes it. The row keeps its other properties and their order.
    pub fn set_property_of(&mut self, index: usize, key: &str, value: &str) {
        let line = &mut self.entries[index].line;
        *line = if value.is_empty() { text::remove_property(line, key) } else { text::set_property(line, key, value) };
    }
    pub fn is_affiliate(&self, index: usize) -> bool {
        text::get_property(&self.entries[index].line, "affiliate").is_some()
    }
    pub fn is_modified(&self, index: usize) -> bool {
        let e = &self.entries[index];
        e.deleted || e.replacement.is_some() || e.original_index.is_none()
    }
    /// The texture an affiliate points to.
    pub fn affiliate_target_of(&self, index: usize) -> Option<usize> {
        let target = text::get_property(&self.entries[index].line, "affiliate")?;
        self.find_by_name(&target).filter(|&f| f != index)
    }
    /// The texture whose image an affiliate finally uses.
    pub fn affiliate_root_of(&self, index: usize) -> Option<usize> {
        if !self.is_affiliate(index) {
            return None;
        }
        let mut current = index;
        for _ in 0..16 {
            current = self.affiliate_target_of(current)?;
            if !self.is_affiliate(current) {
                return Some(current);
            }
        }
        None // loop
    }
    pub fn affiliate_target_name(&self, index: usize) -> String {
        text::get_property(&self.entries[index].line, "affiliate").unwrap_or_default()
    }
    /// All (not deleted) affiliates that point to the texture `index`.
    pub fn affiliates_of(&self, index: usize) -> Vec<usize> {
        let name = &self.entries[index].name;
        (0..self.entries.len())
            .filter(|&i| i != index && !self.entries[i].deleted)
            .filter(|&i| text::get_property(&self.entries[i].line, "affiliate").as_ref() == Some(name))
            .collect()
    }

    /// Orders a list of entry indices for display only. Name sorting is case-insensitive and numeric-aware; equal keys
    /// keep the database order, in both directions.
    pub fn sort_indices(&self, indices: &mut [usize], key: ListSortKey, ascending: bool) {
        if key == ListSortKey::None {
            indices.sort_unstable();
            return;
        }
        // Same order as the State column shows: new, modified, affiliate, original.
        let state_rank = |i: usize| {
            let e = &self.entries[i];
            if e.original_index.is_none() {
                0
            } else if e.replacement.is_some() {
                1
            } else if self.is_affiliate(i) {
                2
            } else {
                3
            }
        };
        let mut keys: HashMap<usize, [u64; 3]> = HashMap::new();
        if key != ListSortKey::Name {
            for &i in indices.iter() {
                let k = match key {
                    ListSortKey::Size => {
                        let (w, h) = (u64::from(self.width_of(i)), u64::from(self.height_of(i)));
                        [w * h, w, h]
                    }
                    ListSortKey::Alpha => [self.alpha_mode_of(i) as u64, 0, 0],
                    _ => [state_rank(i), 0, 0],
                };
                keys.insert(i, k);
            }
        }
        indices.sort_by(|&a, &b| {
            let order = if key == ListSortKey::Name {
                text::natural_compare(&self.entries[a].name, &self.entries[b].name)
            } else {
                keys[&a].cmp(&keys[&b])
            };
            let order = if ascending { order } else { order.reverse() };
            order.then(a.cmp(&b))
        });
    }

    /// `source_hash` is hash32 of the imported image file's bytes; it is written as png=.
    pub fn replace(&mut self, index: usize, image: ImageRGBA, source_hash: Option<u32>) -> Result<()> {
        self.replace_picture(index, image.into(), source_hash)
    }

    /// The same with a picture as its file holds it: DXT data and smaller levels are stored as they are (DECISIONS 138).
    pub fn replace_picture(&mut self, index: usize, picture: Picture, source_hash: Option<u32>) -> Result<()> {
        let line = with_levels_of(self.replaced_line(index, &picture.image, source_hash)?, &picture, self.writes_mip_chains());
        self.put(Replacement { index, line, picture });
        Ok(())
    }

    // The row's text with the new picture, or why the row cannot have it.
    fn replaced_line(&self, index: usize, image: &ImageRGBA, source_hash: Option<u32>) -> Result<String> {
        if self.is_affiliate(index) {
            // The game crashes when an affiliate gets an image of its own.
            return Err(format!(
                "Affiliate textures cannot be replaced (\"{}\" uses the image of \"{}\")",
                self.entries[index].name,
                self.affiliate_target_name(index)
            ));
        }
        if !image.valid() {
            return Err("Replacement image is invalid".into());
        }
        if image.width > 32767 || image.height > 32767 {
            return Err("Texture dimensions must fit into 15 bits".into());
        }
        let e = &self.entries[index];
        if e.deleted {
            return Err("Cannot replace a deleted texture".into());
        }
        Ok(update_image_line(&e.line, image, source_hash, self.writes_mip_chains()))
    }

    /// `replace_picture` up to the point where the database changes, so that it can be done for many rows at once; `put`
    /// finishes it.
    pub fn replacement(&self, index: usize, picture: Picture) -> Result<Replacement> {
        let line = with_levels_of(self.replaced_line(index, &picture.image, None)?, &picture, self.writes_mip_chains());
        Ok(Replacement { index, line, picture })
    }

    pub fn put(&mut self, r: Replacement) {
        let e = &mut self.entries[r.index];
        e.line = r.line;
        e.hold(r.picture);
    }

    /// The rows were made from these very pictures, but what the database holds of them was compressed worse, some of it twice
    /// (DECISIONS 134), or it has smaller levels that the picture's own game does not have: which ones would gain by being stored again.
    pub fn held_worse(&self, rows: &[(usize, &Picture)]) -> Vec<bool> {
        crate::par::map(rows, |(row, picture)| {
            let same_size = |i: &ImageRGBA| (i.width, i.height) == (picture.image.width, picture.image.height);
            let levels = picture.single && self.mip_mode_of(*row) && self.writes_mip_chains();
            levels || self.decode(*row).is_ok_and(|held| same_size(&held) && picture.better_than(&held))
        })
    }

    pub fn add(&mut self, name: &str, image: ImageRGBA, source_hash: Option<u32>) -> Result<usize> {
        self.add_picture(name, image.into(), source_hash)
    }

    /// As `replace_picture`.
    pub fn add_picture(&mut self, name: &str, picture: Picture, source_hash: Option<u32>) -> Result<usize> {
        let image = &picture.image;
        if name.is_empty() {
            return Err("Texture name is empty".into());
        }
        if name.contains('"') {
            return Err("Texture name cannot contain quotes".into());
        }
        if self.find_by_name(name).is_some() {
            return Err(format!("A texture named \"{name}\" already exists"));
        }
        if !image.valid() {
            return Err("Image is invalid".into());
        }
        if image.width > 32767 || image.height > 32767 {
            return Err("Texture dimensions must fit into 15 bits".into());
        }
        let index = self.entries.len();
        let chain = self.writes_mip_chains();
        let line = with_levels_of(make_image_line(name, image, 2, source_hash, chain), &picture, chain);
        let mut entry = TextureEntry { name: name.to_string(), line, ..Default::default() };
        entry.hold(picture);
        self.entries.push(entry);
        if let Some(map) = self.name_index.get_mut().unwrap_or_else(|e| e.into_inner()) {
            map.insert(name.to_string(), index);
        }
        Ok(index)
    }

    pub fn erase(&mut self, index: usize) {
        self.entries[index].deleted = true;
        self.invalidate_names(); // a later duplicate name may now be the match
    }

    /// Forget the name lookup after entries were edited directly.
    pub fn invalidate_names(&mut self) {
        *self.name_index.get_mut().unwrap_or_else(|e| e.into_inner()) = None;
    }

    /// The texture as stored in one platform's DAT, not the first one that decodes.
    pub fn decode_platform(&self, index: usize, tag: &str) -> Result<ImageRGBA> {
        let e = &self.entries[index];
        let (Some(original), false) = (e.original_index, self.is_affiliate(index)) else {
            return Err(format!("Texture \"{}\" has no record of its own", e.name));
        };
        if let Some(p) = self.platforms.iter().find(|p| p.tag.eq_ignore_ascii_case(tag)) {
            if p.offsets.get(original).is_some_and(|&o| o >= 0) {
                return Ok(decode_record(p, original, &e.name)?.0);
            }
        }
        Err(format!("Texture \"{}\" has no {tag} record", e.name))
    }

    /// The pixel encoding (ENC_*) of the record a platform's DAT holds for a texture, if it has one.
    pub fn encoding_of(&self, index: usize, tag: &str) -> Option<u16> {
        let original = self.entries.get(index)?.original_index?;
        let p = self.platforms.iter().find(|p| p.tag.eq_ignore_ascii_case(tag))?;
        if p.offsets.get(original).is_none_or(|&o| o < 0) {
            return None;
        }
        read_header(&mut open_dat(&p.dat_path).ok()?, p, original).ok().map(|h| h.encoding)
    }

    /// The first mip of a platform's record as stored (RLE undone): (encoding, width, height, bytes).
    pub fn raw_first_mip(&self, index: usize, tag: &str) -> Result<(u16, u32, u32, Vec<u8>)> {
        let e = self.entries.get(index).ok_or("No such texture")?;
        let original = e.original_index.ok_or("New texture has no record")?;
        let p = self.platforms.iter().find(|p| p.tag.eq_ignore_ascii_case(tag)).ok_or("No such platform")?;
        let (h, w, hh, data) = read_first_mip(p, original, &e.name)?;
        Ok((h.encoding, w, hh, data))
    }

    /// The image and a description of where it came from.
    pub fn decode_described(&self, index: usize) -> Result<(ImageRGBA, String)> {
        let e = &self.entries[index];
        if e.deleted {
            return Err("Texture is deleted".into());
        }
        if let Some(r) = e.new_picture() {
            return Ok((r.into_owned(), "edited RGBA8888".into()));
        }
        let original = e.original_index.ok_or("New texture has no image data")?;
        if self.is_affiliate(index) {
            // An affiliate has no record of its own: show the image of the texture it points to.
            let source = self.size_source_index(index);
            if source == index {
                return Err(format!("Affiliate target \"{}\" was not found", self.affiliate_target_name(index)));
            }
            let (img, inner) = self.decode_described(source)?;
            return Ok((img, format!("affiliate of \"{}\" / {inner}", self.entries[source].name)));
        }
        let mut errors = Vec::new();
        for p in &self.platforms {
            if p.offsets.get(original).is_none_or(|&o| o < 0) {
                continue;
            }
            match decode_record(p, original, &e.name) {
                Ok((img, encoding)) => return Ok((img, format!("{} / {}", p.tag, encoding_name(encoding)))),
                Err(x) => errors.push(format!("{}: {x}", p.tag)),
            }
        }
        Err(if errors.is_empty() { "Texture cannot be decoded".into() } else { errors.join("; ") })
    }

    pub fn decode(&self, index: usize) -> Result<ImageRGBA> {
        Ok(self.decode_described(index)?.0)
    }

    pub fn validation_summary(&self) -> String {
        let affiliates = (0..self.entries.len()).filter(|&i| self.is_affiliate(i)).count();
        let mut s = format!(
            "{} textures, {affiliates} affiliates, {} platform DB(s)",
            self.entries.len(),
            self.platforms.len()
        );
        let mut mismatches = 0;
        for p in &self.platforms {
            let mut dat = open_dat(&p.dat_path).ok();
            for (i, &off) in p.offsets.iter().enumerate() {
                if off < 0 {
                    continue;
                }
                let ok = dat.as_mut().and_then(|f| read_header(f, p, i).ok()).is_some_and(|h| h.hash == hash16(&self.entries[i].name_bytes()));
                mismatches += usize::from(!ok);
            }
        }
        if mismatches > 0 {
            s.push_str(&format!(", {mismatches} header/hash warning(s)"));
        } else {
            s.push_str(", headers OK");
        }
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn noise(w: u32, h: u32) -> ImageRGBA {
        let mut img = ImageRGBA::new(w, h);
        let mut x = 0x1234_5678u32;
        for p in &mut img.pixels {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            *p = (x >> 24) as u8;
        }
        img
    }

    #[test]
    fn mip_levels_are_the_picture_shrunk() {
        let sizes = [(64, 64), (128, 16), (4, 256), (1, 8), (1, 1), (48, 20), (100, 64)];
        for ((w, h), opaque) in sizes.into_iter().flat_map(|s| [(s, false), (s, true)]) {
            let mut img = noise(w, h);
            if opaque {
                img.pixels.chunks_exact_mut(4).for_each(|p| p[3] = 255);
            }
            let (mut lw, mut lh) = (w, h);
            for level in mip_chain(&img) {
                (lw, lh) = ((lw / 2).max(1), (lh / 2).max(1));
                assert_eq!(level, shrink_image(&img, lw, lh), "{w}x{h} at {lw}x{lh}");
            }
            assert_eq!((lw, lh), (1, 1));
        }
    }

    /// The plain mean of every box of the whole picture, as opaque pictures have always been shrunk.
    #[test]
    fn opaque_levels_are_plain_averages_of_the_whole_picture() {
        let mut img = noise(16, 8);
        img.pixels.chunks_exact_mut(4).for_each(|p| p[3] = 255);
        let level = &mip_chain(&img)[1]; // 4x2: boxes of 4x4
        for (i, p) in level.pixels.chunks_exact(4).enumerate() {
            let (x, y) = (i % 4 * 4, i / 4 * 4);
            let sum = |c: usize| (0..16).map(|n| u32::from(img.pixels[((y + n / 4) * 16 + x + n % 4) * 4 + c])).sum::<u32>();
            assert_eq!(p, [0, 1, 2, 3].map(|c| ((sum(c) + 8) / 16) as u8));
        }
    }

    #[test]
    fn levels_with_alpha_are_averaged_by_alpha() {
        let picture = |w, pixels: &[[u8; 4]]| ImageRGBA { width: w, height: pixels.len() as u32 / w, pixels: pixels.concat() };
        // the green under the clear pixels does not show, and a cut-out stays solid
        let leaf = picture(2, &[[200, 0, 0, 255], [0, 255, 0, 0], [100, 0, 0, 255], [0, 255, 0, 0]]);
        assert_eq!(shrink_image(&leaf, 1, 1).pixels, [150, 0, 0, 255]);
        // alpha 100 and 200: (100 * 100 + 200 * 200) / 300, the colour by the same weights
        assert_eq!(shrink_image(&picture(2, &[[30, 0, 0, 100], [60, 0, 0, 200]]), 1, 1).pixels, [50, 0, 0, 167]);
        // all clear: the plain colours
        assert_eq!(shrink_image(&picture(2, &[[10, 20, 30, 0], [30, 40, 50, 0]]), 1, 1).pixels, [20, 30, 40, 0]);
        // the second level comes from the first, not from the whole picture: 255 and 100 give 211, and not 255, 100, 0, 0
        let row = picture(4, &[[9, 9, 9, 255], [9, 9, 9, 0], [9, 9, 9, 100], [9, 9, 9, 0]]);
        let alphas: Vec<Vec<u8>> = mip_chain(&row).iter().map(|l| l.pixels.chunks_exact(4).map(|p| p[3]).collect()).collect();
        assert_eq!(alphas, [vec![255, 100], vec![211]]);
    }

    #[test]
    fn hash32_is_the_byte_by_byte_hash() {
        let data = noise(9, 7).pixels;
        for len in 0..data.len() {
            let h = data[..len].iter().fold(0u32, |h, &b| h.wrapping_add(h << 5).wrapping_add(u32::from(b)));
            assert_eq!(hash32(&data[..len]), h.wrapping_add(h >> 5));
        }
    }
}
