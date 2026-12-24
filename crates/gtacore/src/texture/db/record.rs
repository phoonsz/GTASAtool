//! Reading the .dat records: file helpers, offsets, record headers and decoding.
// Derived from MobileTexDBEditor by rod1onov98, https://github.com/rod1onov98/MobileTexDBEditor
// Copyright (c) 2026 rod1onov98, MIT License: see LICENSE-MobileTexDBEditor in the texture folder.
use super::*;

pub(super) fn read_all(p: &Path) -> Result<Vec<u8>> {
    fs::read(p).map_err(|_| format!("Cannot open file: {}", p.display()))
}

pub(super) fn read_text(p: &Path) -> Result<Vec<u8>> {
    let mut b = read_all(p)?;
    if b.starts_with(&[0xEF, 0xBB, 0xBF]) {
        b.drain(..3);
    }
    Ok(b)
}

pub(super) fn file_name(p: &Path) -> String {
    p.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

/// Regular files directly in `dir`, sorted by name.
pub(super) fn files_in(dir: &Path) -> Result<Vec<PathBuf>> {
    let mut out: Vec<PathBuf> = fs::read_dir(dir)
        .map_err(|e| format!("cannot read folder {}: {e}", dir.display()))?
        .filter_map(|e| e.ok())
        .filter(|e| e.path().is_file())
        .map(|e| e.path())
        .collect();
    out.sort();
    Ok(out)
}

pub(super) fn read_exact_at(f: &mut fs::File, at: u64, buf: &mut [u8]) -> bool {
    f.seek(SeekFrom::Start(at)).is_ok() && f.read_exact(buf).is_ok()
}

pub(super) fn open_dat(path: &Path) -> Result<fs::File> {
    fs::File::open(path).map_err(|_| format!("Cannot open DAT: {}", path.display()))
}

// Rebuilds the offset table by walking the DAT. Records are stored back to back in TXT order; affiliate entries have
// no record. Every record's hash must match its TXT name.
pub(super) fn scan_dat_offsets(path: &Path, dat_size: u32, entries: &[TextureEntry], endian: Endian, tag: &str) -> Result<Vec<i32>> {
    let mut f = open_dat(path)?;
    let mut offsets = Vec::with_capacity(entries.len());
    let mut pos = 0u64;
    for e in entries {
        if text::get_property(&e.line, "affiliate").is_some() {
            offsets.push(-1);
            continue;
        }
        if pos + 16 > u64::from(dat_size) {
            return Err(format!("DAT ends before record for '{}' ({tag})", e.name));
        }
        let mut b = [0u8; 16];
        if !read_exact_at(&mut f, pos, &mut b) {
            return Err(format!("Truncated DAT header while scanning '{}'", e.name));
        }
        if endian.rd16(&b) != hash16(&e.name_bytes()) {
            return Err(format!("DAT record hash mismatch for '{}' at offset {pos} ({tag})", e.name));
        }
        offsets.push(pos as i32);
        // Header is 12 bytes before the stored block, which includes the 4-byte RLE word.
        pos += 12 + u64::from(endian.rd32(&b[8..]));
        if pos > u64::from(dat_size) {
            return Err(format!("DAT record for '{}' runs past end of file ({tag})", e.name));
        }
    }
    Ok(offsets)
}

/// `f`: the platform's DAT, opened by the caller for as many records as it reads.
pub(super) fn read_header(f: &mut fs::File, p: &PlatformInfo, original_index: usize) -> Result<RecordHeader> {
    let off = *p.offsets.get(original_index).ok_or("Invalid original texture index")?;
    if off < 0 {
        return Err("Affiliate texture has no DAT record".into());
    }
    let mut b = [0u8; 16];
    if !read_exact_at(f, off as u64, &mut b) {
        return Err("Truncated DAT header".into());
    }
    let e = p.endian;
    Ok(RecordHeader {
        hash: e.rd16(&b),
        encoding: e.rd16(&b[2..]),
        width: e.rd16(&b[4..]),
        height_mask: e.rd16(&b[6..]),
        stored_size: e.rd32(&b[8..]),
        rle: e.rd32(&b[12..]),
    })
}

pub(super) fn record_span(p: &PlatformInfo, i: usize) -> Result<u64> {
    let off = *p.offsets.get(i).ok_or("Invalid original texture index")?;
    if off < 0 {
        return Ok(0);
    }
    let next = p.offsets[i + 1..].iter().find(|&&o| o >= 0).map_or(u64::from(p.dat_size), |&o| o as u64);
    if next < off as u64 {
        return Err("TOC offsets are not ordered".into());
    }
    Ok(next - off as u64)
}

/// The record's header, size and first-mip payload (RLE undone), before any pixel decoding.
pub(super) fn read_first_mip(p: &PlatformInfo, original_index: usize, name: &str) -> Result<(RecordHeader, u32, u32, Vec<u8>)> {
    let mut f = open_dat(&p.dat_path)?;
    let h = read_header(&mut f, p, original_index)?;
    let off = p.offsets[original_index] as u64;
    let w = u32::from(h.width);
    // PS3 stores 2 * height with the mip flag in the low bit; other platforms store the height with the mip flag in
    // bit 15.
    let ps3 = p.has_ps3_layout();
    let hh = u32::from(if ps3 { (h.height_mask & 0x7FFF) >> 1 } else { h.height_mask & 0x7FFF });
    if w == 0 || hh == 0 {
        return Err("Texture has zero dimensions".into());
    }
    let has_mip_chain = if ps3 { h.height_mask & 1 != 0 } else { h.height_mask & 0x8000 != 0 };
    let unsupported = || format!("Preview decoder does not support encoding {}", encoding_name(h.encoding));
    if total_encoded_size(h.encoding, w, hh, has_mip_chain, ps3) == 0 {
        return Err(unsupported());
    }
    if h.stored_size < 4 {
        return Err("Invalid stored size in DAT record".into());
    }
    if w > 8192 || hh > 8192 {
        return Err(format!("Texture is implausibly large ({w}x{hh}): {name}"));
    }
    let length = f.metadata().map(|m| m.len()).unwrap_or(0);
    let truncated = || format!("Truncated DAT record: {name}");
    if off + 12 + u64::from(h.stored_size) > length {
        return Err(truncated());
    }
    let mut stored = vec![0u8; h.stored_size as usize];
    if !read_exact_at(&mut f, off + 12, &mut stored) {
        return Err(truncated());
    }
    let first_mip = encoded_mip_size(h.encoding, w, hh);
    let mut encoded = if h.rle == 0 {
        stored.split_off(4)
    } else {
        // Only the first mip is decoded, and it is the start of the stream, so the RLE output stops there.
        rle_decompress(&stored, first_mip, rle_pixel_block_size(h.encoding), p.endian)?
    };
    if encoded.len() < first_mip {
        return Err("Texture payload is shorter than the first mip".into());
    }
    encoded.truncate(first_mip);

    Ok((h, w, hh, encoded))
}

/// The picture and its encoding.
pub(super) fn decode_record(p: &PlatformInfo, original_index: usize, name: &str) -> Result<(ImageRGBA, u16)> {
    let (h, w, hh, mut encoded) = read_first_mip(p, original_index, name)?;
    let unsupported = || format!("Preview decoder does not support encoding {}", encoding_name(h.encoding));
    // Xbox 360 texel data is stored with every 16-bit word byte-swapped. RGBA8888 is unverified and not swapped.
    let xbox = p.is_xbox360() && h.encoding != ENC_RGBA8888;
    if xbox {
        swap_texel_words(&mut encoded);
    }
    let texel = if xbox { Endian::Little } else { p.endian };
    let image = match h.encoding {
        ENC_RGBA8888 => Ok(ImageRGBA { width: w, height: hh, pixels: encoded }),
        ENC_RGB565 => decode_565(&encoded, w, hh, texel),
        ENC_RGBA4444 => decode_4444(&encoded, w, hh, texel),
        ENC_RGBA5551 => decode_5551(&encoded, w, hh, texel),
        // DXT endpoints are little-endian in the PS3 data (checked on menu.ps3).
        ENC_DXT1 => decode_dxt1(&encoded, w, hh, Endian::Little),
        ENC_DXT5 => decode_dxt5(&encoded, w, hh, Endian::Little),
        ENC_ETC1 => decode_etc1(&encoded, w, hh),
        ENC_LA8 => Ok(ImageRGBA {
            width: w,
            height: hh,
            pixels: encoded.chunks_exact(2).flat_map(|p| [p[0], p[0], p[0], p[1]]).collect(),
        }),
        ENC_PVRTC4_RGBA => decode_pvrtc(&encoded, w, hh, true),
        ENC_PVRTC2_RGB => decode_pvrtc(&encoded, w, hh, false),
        _ => Err(unsupported()),
    };
    Ok((image?, h.encoding))
}

pub(super) fn swap_texel_words(data: &mut [u8]) {
    data.chunks_exact_mut(2).for_each(|w| w.swap(0, 1));
}
