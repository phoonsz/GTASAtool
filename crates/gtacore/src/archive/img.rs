//! GTA San Andreas VER2 .img archive: "VER2", u32 count, then count x 32-byte entries (u32 offset in 2048-byte
//! sectors, u16 size in sectors, u16 unused, name[24]). Entry data is zero-padded to a whole sector.
use crate::model::rw;
use crate::{rd16, rd32, Result};
use std::collections::HashSet;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

pub const SECTOR: usize = 2048;
pub const ENTRY_SIZE: usize = 32;
pub const NAME_MAX: usize = 23;

#[derive(Clone, Default, Debug)]
pub struct Entry {
    pub name: String,
    /// Sector-padded bytes exactly as stored.
    pub data: Vec<u8>,
    /// Original 24-byte name field, so unchanged entries rebuild byte for byte (empty for new entries).
    pub raw_name: Vec<u8>,
}

#[derive(Default, Debug)]
pub struct Archive {
    pub entries: Vec<Entry>,
    pub warnings: Vec<String>,
    /// The directory did not match the data and the layout was found by scanning.
    pub layout_recovered: bool,
    /// Non-zero sectors no directory entry covers; build() drops them.
    pub unlisted_sectors: usize,
}

fn is_rw_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.ends_with(".dff") || lower.ends_with(".txd")
}

/// Name must be ASCII, 1..23 bytes, no spaces or control characters.
pub fn check_name(name: &str) -> Result<()> {
    if name.is_empty() || name.len() > NAME_MAX {
        return Err(format!("invalid name '{name}': must be 1-23 bytes"));
    }
    if name.bytes().any(|c| !(0x21..=0x7E).contains(&c)) {
        return Err(format!("invalid name '{name}': ASCII letters, digits and punctuation only"));
    }
    Ok(())
}

struct DirRow {
    name: String,
    raw_name: Vec<u8>,
    offset: u32,
    sectors: u16,
}

fn name_from_field(field: &[u8]) -> String {
    let len = field.iter().position(|&b| b == 0).unwrap_or(field.len());
    String::from_utf8_lossy(&field[..len]).into_owned()
}

fn is_rw_top(kind: u32) -> bool {
    kind == rw::CLUMP || kind == rw::TXD
}

fn plausible_rw_start(blob: &[u8], start: usize) -> bool {
    if start + 12 > blob.len() {
        return false;
    }
    let kind = rd32(blob, start);
    kind != 0 && (is_rw_top(kind) || rd32(blob, start + 8) & 0xFFFF == 0xFFFF)
}

// True when the directory describes the file as laid out: entries back to back after the directory.
fn directory_fits(blob: &[u8], rows: &[DirRow]) -> bool {
    let mut cursor = (8 + ENTRY_SIZE * rows.len()).div_ceil(SECTOR);
    for r in rows {
        // A gap before an entry is allowed (DECISIONS 96); going backwards (overlap) is not.
        if r.sectors == 0 || (r.offset as usize) < cursor {
            return false;
        }
        cursor += r.sectors as usize;
        if cursor * SECTOR > blob.len() {
            return false;
        }
        // A self-consistent directory can still point at the wrong bytes (PC player.img).
        if is_rw_name(&r.name) && !plausible_rw_start(blob, r.offset as usize * SECTOR) {
            return false;
        }
    }
    true
}

// Finds the entries by walking top-level RenderWare chunks from the first data sector.
fn scan_entries(blob: &[u8], directory_bytes: usize, warnings: &mut Vec<String>) -> Vec<Vec<u8>> {
    let mut found = Vec::new();
    let mut p = directory_bytes.div_ceil(SECTOR) * SECTOR;
    while p + 12 <= blob.len() {
        let mut q = p;
        while q + 12 <= blob.len() {
            let kind = rd32(blob, q);
            let size = rd32(blob, q + 4) as usize;
            if !is_rw_top(kind) || size == 0 || q + 12 + size > blob.len() {
                break;
            }
            q += 12 + size;
        }
        if q == p {
            if blob[p..(p + SECTOR).min(blob.len())].iter().all(|&b| b == 0) {
                p += SECTOR;
                continue;
            }
            warnings.push(format!("unrecognised data at sector {}; scan stopped", p / SECTOR));
            break;
        }
        let end = q.div_ceil(SECTOR) * SECTOR;
        let mut data = blob[p..end.min(blob.len())].to_vec();
        data.resize(end - p, 0);
        found.push(data);
        p = end;
    }
    found
}

fn data_kind(data: &[u8]) -> &'static str {
    if data.len() < 4 {
        return "unknown";
    }
    match rd32(data, 0) {
        rw::CLUMP => "dff",
        rw::TXD => "txd",
        _ => "unknown",
    }
}

fn pad(mut data: Vec<u8>) -> Vec<u8> {
    data.resize(data.len().div_ceil(SECTOR) * SECTOR, 0);
    data
}

impl Archive {
    /// Fails when the file is not VER2, or neither the directory nor the data can be read.
    pub fn parse(blob: &[u8]) -> Result<Archive> {
        if blob.len() < 8 || &blob[..4] != b"VER2" {
            return Err("not a VER2 .img archive (missing 'VER2' header)".into());
        }
        let count = rd32(blob, 4) as usize;
        if 8 + ENTRY_SIZE as u64 * count as u64 > blob.len() as u64 {
            return Err("directory runs past the end of the file".into());
        }
        let mut second_size_set = 0;
        let rows: Vec<DirRow> = (0..count)
            .map(|i| {
                let base = 8 + ENTRY_SIZE * i;
                if rd16(blob, base + 6) != 0 {
                    second_size_set += 1;
                }
                let field = &blob[base + 8..base + 32];
                DirRow { name: name_from_field(field), raw_name: field.to_vec(), offset: rd32(blob, base), sectors: rd16(blob, base + 4) }
            })
            .collect();

        let mut a = Archive::default();
        if second_size_set > 0 {
            a.warnings.push(format!("{second_size_set} directory entries have a non-zero second size word (u16 after the sector count). This tool treats it as unused and rebuilds with 0; IMG Console reads it as a priority size."));
        }
        if directory_fits(blob, &rows) {
            let mut covered = vec![false; blob.len().div_ceil(SECTOR)];
            let header_sectors = (8 + ENTRY_SIZE * rows.len()).div_ceil(SECTOR);
            covered.iter_mut().take(header_sectors).for_each(|c| *c = true);
            for r in &rows {
                let first = r.offset as usize;
                let start = first * SECTOR;
                let end = start + r.sectors as usize * SECTOR;
                a.entries.push(Entry { name: r.name.clone(), data: blob[start..end].to_vec(), raw_name: r.raw_name.clone() });
                covered.iter_mut().skip(first).take(r.sectors as usize).for_each(|c| *c = true);
            }
            a.unlisted_sectors = blob.chunks(SECTOR).zip(&covered).filter(|(s, &c)| !c && s.iter().any(|&b| b != 0)).count();
            if a.unlisted_sectors > 0 {
                a.warnings.push(format!("{} non-zero sector(s) ({} bytes) are not listed in the directory; rebuilding drops them", a.unlisted_sectors, a.unlisted_sectors * SECTOR));
            }
            return Ok(a);
        }

        a.layout_recovered = true;
        a.warnings.push("directory offsets do not match the data; entries were found by scanning RenderWare chunks".into());
        a.warnings.push("unlisted-data check skipped for a recovered layout".into());
        let found = scan_entries(blob, 8 + ENTRY_SIZE * rows.len(), &mut a.warnings);
        let n = rows.len();
        if found.len() < n {
            return Err(format!("scan found {} entries but the directory lists {n}", found.len()));
        }
        // Names are taken as the directory lists them: row i names data run i (DECISIONS 88). Names are never
        // moved to other data, even when the sector counts suggest they belong elsewhere (PC player.img).
        for (i, data) in found.into_iter().enumerate() {
            let entry = if i < n {
                let row = &rows[i];
                let want = row.name.rsplit_once('.').map_or(String::new(), |(_, e)| e.to_ascii_lowercase());
                let have = data_kind(&data);
                if (want == "dff" || want == "txd") && want != have {
                    a.warnings.push(format!("'{}' is listed in the directory but its data is {have}", row.name));
                }
                Entry { name: row.name.clone(), raw_name: row.raw_name.clone(), data }
            } else {
                let name = format!("unnamed_{i}.{}", if data_kind(&data) == "txd" { "txd" } else { "dff" });
                let mut raw_name = name.clone().into_bytes();
                raw_name.resize(24, 0);
                a.warnings.push(format!("data entry {i} has no directory name; kept as '{name}'"));
                Entry { name, raw_name, data }
            };
            a.entries.push(entry);
        }
        Ok(a)
    }

    pub fn load(file: &Path) -> Result<Archive> {
        let blob = std::fs::read(file).map_err(|_| format!("cannot open {}", file.display()))?;
        Archive::parse(&blob)
    }

    /// Lays entries back to back after the directory.
    pub fn build(&self) -> Result<Vec<u8>> {
        let mut seen = HashSet::new();
        for e in &self.entries {
            check_name(&e.name)?;
            if !seen.insert(e.name.to_ascii_lowercase()) {
                return Err(format!("duplicate name '{}'", e.name));
            }
            if e.data.is_empty() || e.data.len() % SECTOR != 0 || e.data.len() / SECTOR > 0xFFFF {
                return Err(format!("entry '{}' must be a whole number of sectors (1-65535)", e.name));
            }
        }
        let head = (8 + ENTRY_SIZE * self.entries.len()).div_ceil(SECTOR) * SECTOR;
        let mut out = Vec::with_capacity(head + self.entries.iter().map(|e| e.data.len()).sum::<usize>());
        out.extend_from_slice(b"VER2");
        out.extend((self.entries.len() as u32).to_le_bytes());
        let mut cursor = (8 + ENTRY_SIZE * self.entries.len()).div_ceil(SECTOR) as u32;
        for e in &self.entries {
            let sectors = (e.data.len() / SECTOR) as u16;
            out.extend(cursor.to_le_bytes());
            out.extend(sectors.to_le_bytes());
            out.extend(0u16.to_le_bytes());
            let mut field = if e.raw_name.len() == 24 { e.raw_name.clone() } else { e.name.clone().into_bytes() };
            field.resize(24, 0);
            out.extend(field);
            cursor += u32::from(sectors);
        }
        out.resize(head, 0);
        for e in &self.entries {
            out.extend_from_slice(&e.data);
        }
        Ok(out)
    }

    /// Case-insensitive.
    pub fn find(&self, name: &str) -> Option<usize> {
        self.entries.iter().position(|e| e.name.eq_ignore_ascii_case(name))
    }

    pub fn replace(&mut self, index: usize, data: Vec<u8>) -> Result<()> {
        if data.is_empty() {
            return Err("empty file".into());
        }
        self.entries[index].data = pad(data);
        Ok(())
    }

    pub fn add(&mut self, name: &str, data: Vec<u8>) -> Result<()> {
        check_name(name)?;
        if self.find(name).is_some() {
            return Err(format!("'{name}' already exists"));
        }
        if data.is_empty() {
            return Err("empty file".into());
        }
        self.entries.push(Entry { name: name.into(), data: pad(data), raw_name: Vec::new() });
        Ok(())
    }

    pub fn erase(&mut self, index: usize) {
        self.entries.remove(index);
    }
}

/// Exact file bytes: sector padding removed for RenderWare files, otherwise the padded data.
/// Only zeros are ever removed: mobile size fields can end before the data does (DECISIONS 49).
pub fn exact_bytes(e: &Entry) -> Vec<u8> {
    if is_rw_name(&e.name) {
        let w = rw::check(&e.data);
        if w.errors.is_empty() && e.data[w.end..].iter().all(|&b| b == 0) {
            return e.data[..w.end].to_vec();
        }
    }
    e.data.clone()
}

/// One directory entry, read without its data.
#[derive(Clone, Debug)]
pub struct DirEntry {
    pub name: String,
    pub offset_sectors: u32,
    pub sectors: u32,
}

/// Only the directory (small even for the 937 MB gta3.img).
pub fn read_directory(file: &Path) -> Result<Vec<DirEntry>> {
    let mut f = std::fs::File::open(file).map_err(|_| format!("cannot open {}", file.display()))?;
    let mut head = [0u8; 8];
    if f.read_exact(&mut head).is_err() || &head[..4] != b"VER2" {
        return Err(format!("{} is not a VER2 .img archive", file.display()));
    }
    let bytes = ENTRY_SIZE as u64 * u64::from(rd32(&head, 4));
    let mut dir = Vec::new();
    f.take(bytes).read_to_end(&mut dir).map_err(|e| e.to_string())?;
    if dir.len() as u64 != bytes {
        return Err(format!("directory runs past the end of {}", file.display()));
    }
    Ok(dir
        .chunks_exact(ENTRY_SIZE)
        .map(|b| DirEntry { name: name_from_field(&b[8..]), offset_sectors: rd32(b, 0), sectors: u32::from(rd16(b, 4)) })
        .collect())
}

/// The bytes of one entry, read from the file at its sector.
pub fn read_entry(file: &Path, entry: &DirEntry) -> Result<Vec<u8>> {
    let mut f = std::fs::File::open(file).map_err(|_| format!("cannot open {}", file.display()))?;
    let fail = || format!("entry '{}' runs past the end of {}", entry.name, file.display());
    f.seek(SeekFrom::Start(u64::from(entry.offset_sectors) * SECTOR as u64)).map_err(|_| fail())?;
    let mut data = vec![0; entry.sectors as usize * SECTOR];
    f.read_exact(&mut data).map_err(|_| fail())?;
    Ok(exact_bytes(&Entry { name: entry.name.clone(), data, raw_name: Vec::new() }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clump(payload: usize) -> Vec<u8> {
        let mut d = Vec::new();
        d.extend(rw::CLUMP.to_le_bytes());
        d.extend((payload as u32).to_le_bytes());
        d.extend(0x1803FFFFu32.to_le_bytes());
        d.resize(12 + payload, 0);
        d
    }

    #[test]
    fn build_and_parse_round_trip() {
        let mut a = Archive::default();
        a.add("a.dff", clump(40)).unwrap();
        a.add("b.col", vec![7; 3000]).unwrap();
        let blob = a.build().unwrap();
        let b = Archive::parse(&blob).unwrap();
        assert_eq!(b.entries.len(), 2);
        assert!(!b.layout_recovered);
        assert_eq!(b.build().unwrap(), blob);
        assert_eq!(exact_bytes(&b.entries[0]), clump(40));
        assert_eq!(b.find("B.COL"), Some(1));
    }

    #[test]
    fn rejects_bad_input() {
        assert!(Archive::parse(b"nope").unwrap_err().contains("VER2"));
        let mut a = Archive::default();
        assert!(a.add("has space.dff", vec![1]).is_err());
        a.add("x.dat", vec![1]).unwrap();
        assert!(a.add("X.DAT", vec![1]).unwrap_err().contains("already exists"));
    }
}
