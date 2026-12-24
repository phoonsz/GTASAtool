//! Writing a database: .tmb, save as and save in place.
// Derived from MobileTexDBEditor by rod1onov98, https://github.com/rod1onov98/MobileTexDBEditor
// Copyright (c) 2026 rod1onov98, MIT License: see LICENSE-MobileTexDBEditor in the texture folder.
use super::*;

pub(super) fn is_original_affiliate(p: &PlatformInfo, e: &TextureEntry) -> bool {
    e.original_index.is_some_and(|i| p.offsets.get(i).is_some_and(|&o| o < 0))
}

// Rebuilds a .tmb file so it matches the entries that will be saved. One record per non-affiliate texture, in TXT
// order, each a 16-byte header followed by the smallest mip. Unchanged records are copied byte for byte.
pub(super) fn write_tmb(p: &PlatformInfo, out_path: &Path, all: &[TextureEntry], finals: &[&TextureEntry]) -> Result<()> {
    struct Record {
        pos: usize,
        size: usize,
        hash: u16,
        enc: u16,
        w: u32,
        h: u32, // as stored: 2 x height on PS3 and Xbox 360
    }
    let orig = read_all(&p.tmb_path)?;
    let malformed = |what: &str| format!("Malformed TMB ({what}): {}", p.tmb_path.display());
    let mut records = Vec::new();
    let mut pos = 0;
    while pos < orig.len() {
        if orig.len() - pos < 16 {
            return Err(malformed("truncated record header"));
        }
        let b = &orig[pos..];
        let stored = p.endian.rd32(&b[8..]) as usize;
        if stored < 4 || stored > orig.len() - pos - 12 {
            return Err(malformed("record size"));
        }
        records.push(Record {
            pos,
            size: 12 + stored,
            hash: p.endian.rd16(b),
            enc: p.endian.rd16(&b[2..]),
            w: u32::from(p.endian.rd16(&b[4..])),
            h: u32::from(p.endian.rd16(&b[6..])),
        });
        pos += 12 + stored;
    }

    // Original (non-affiliate) textures map one-to-one, in order, onto the TMB records.
    let mut record_of: Vec<Option<usize>> = vec![None; p.offsets.len()];
    let mut next = 0;
    for (i, &off) in p.offsets.iter().enumerate() {
        if off < 0 {
            continue;
        }
        if next >= records.len() {
            break;
        }
        record_of[i] = Some(next);
        next += 1;
    }
    if next != records.len() {
        return Err(format!("TMB record count mismatch for {}: {}", p.tag, p.tmb_path.display()));
    }
    for (i, r) in record_of.iter().enumerate() {
        if let Some(r) = r {
            if records[*r].hash != hash16(&all[i].name_bytes()) {
                return Err(format!("TMB hash mismatch for '{}' ({})", all[i].name, p.tag));
            }
        }
    }

    // The small pictures of the new textures are made on all threads, then written in the order of the rows.
    let small = crate::par::map(finals, |e| {
        let record = e.original_index.and_then(|i| record_of.get(i).copied().flatten()).map(|r| &records[r]);
        let mut out = Vec::new();
        let picture = e.new_picture();
        let Some(img) = picture.as_deref() else {
            if is_original_affiliate(p, e) {
                return Ok(out); // affiliates have no record
            }
            if e.original_index.is_none() {
                return Err("Internal error: new texture without replacement image".to_string());
            }
            let r = record.ok_or("Internal error: texture without a TMB record")?;
            out.extend_from_slice(&orig[r.pos..r.pos + r.size]);
            return Ok(out);
        };
        // The small mip keeps the size and format of the record it replaces. A DXT record (and a new texture on a DXT
        // platform) gets DXT; an uncompressed record gets RGBA4444; an RGBA8888 record keeps its 1x1 form.
        let orig_enc = record.map_or(0, |r| r.enc);
        let mut w = record.map(|r| r.w).filter(|&w| w != 0).unwrap_or(8);
        let mut h = match record.filter(|r| r.h != 0) {
            Some(r) if p.has_ps3_layout() => r.h / 2,
            Some(r) => r.h,
            None => 8,
        };
        if h == 0 {
            h = 8;
        }
        let mut enc = ENC_RGBA8888;
        let mut payload;
        if record.is_some() && orig_enc == ENC_RGBA8888 {
            w = 1;
            h = 1;
            payload = shrink_image(img, w, h).pixels;
        } else {
            if orig_enc == ENC_DXT1 || orig_enc == ENC_DXT5 || (record.is_none() && p.has_ps3_layout()) {
                let dxt5 = img.has_alpha();
                enc = if dxt5 { ENC_DXT5 } else { ENC_DXT1 };
                payload = encode_dxt_level(&shrink_image(img, w, h), dxt5);
            } else {
                enc = ENC_RGBA4444;
                payload = encode_4444(&shrink_image(img, w, h));
            }
            if p.is_xbox360() || enc == ENC_RGBA4444 && p.endian == Endian::Big {
                swap_texel_words(&mut payload);
            }
        }
        p.endian.wr16(&mut out, hash16(&e.name_bytes()));
        p.endian.wr16(&mut out, enc);
        p.endian.wr16(&mut out, w as u16);
        p.endian.wr16(&mut out, if p.has_ps3_layout() { (h * 2) as u16 } else { h as u16 });
        p.endian.wr32(&mut out, payload.len() as u32 + 4);
        p.endian.wr32(&mut out, 0); // RLE word 0: stored raw
        out.extend_from_slice(&payload);
        Ok(out)
    });
    let mut out = Vec::with_capacity(orig.len());
    for s in small {
        out.extend_from_slice(&s?);
    }
    fs::write(out_path, out).map_err(|_| format!("Cannot create output TMB: {}", out_path.display()))
}

pub(super) fn append_suffix(p: &Path, suffix: &str) -> PathBuf {
    let mut s = p.as_os_str().to_os_string();
    s.push(suffix);
    PathBuf::from(s)
}

/// Records copied unchanged: neighbours in the source are read and written together.
#[derive(Default)]
pub(super) struct Run {
    at: u64,
    len: u64,
    buffer: Vec<u8>,
}

impl Run {
    pub(super) fn add(&mut self, offset: u64, count: u64, input: &mut fs::File, out: &mut impl Write) -> Result<()> {
        if self.len > 0 && self.at + self.len != offset {
            self.write(input, out)?;
        }
        if self.len == 0 {
            self.at = offset;
        }
        self.len += count;
        Ok(())
    }

    pub(super) fn write(&mut self, input: &mut fs::File, out: &mut impl Write) -> Result<()> {
        if self.len == 0 {
            return Ok(());
        }
        input.seek(SeekFrom::Start(self.at)).map_err(|_| "Seek failed while copying DAT record")?;
        self.buffer.resize(4 << 20, 0);
        while self.len > 0 {
            let n = self.len.min(self.buffer.len() as u64) as usize;
            input.read_exact(&mut self.buffer[..n]).map_err(|_| "Unexpected EOF in DAT")?;
            out.write_all(&self.buffer[..n]).map_err(|_| "Write failed while rebuilding DAT")?;
            self.len -= n as u64;
        }
        Ok(())
    }
}
