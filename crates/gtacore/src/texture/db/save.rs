//! TextureDatabase::save_as and save_in_place.
// Derived from MobileTexDBEditor by rod1onov98, https://github.com/rod1onov98/MobileTexDBEditor
// Copyright (c) 2026 rod1onov98, MIT License: see LICENSE-MobileTexDBEditor in the texture folder.
use super::*;

fn encode_as(how: StoreAs, level: &ImageRGBA) -> (u16, Vec<u8>) {
    match how {
        StoreAs::Rgba4444 => (ENC_RGBA4444, encode_4444(level)),
        StoreAs::Rgb565 => (ENC_RGB565, encode_565(level)),
        StoreAs::Dxt1 => (ENC_DXT1, encode_dxt_level(level, false)),
        StoreAs::Dxt5 => (ENC_DXT5, encode_dxt_level(level, true)),
        StoreAs::Rgba8888 | StoreAs::Auto => (ENC_RGBA8888, level.pixels.clone()),
    }
}

/// The DAT record of a new picture: header, first level and (as the row says) the mip chain. None for a texture without one.
fn encoded_record(p: &PlatformInfo, e: &TextureEntry) -> Option<Result<Vec<u8>>> {
    let img = &*e.new_picture()?;
    if img.width > 0xFFFF || img.height > 0x3FFF {
        return Some(Err(format!("Texture is too large for the DAT header: {}", e.name)));
    }
    // Auto: DXT on PS3 and Xbox 360, raw RGBA8888 on the mobile files.
    let mut how = e.store_as;
    if how == StoreAs::Auto {
        how = match (p.has_ps3_layout(), img.has_alpha()) {
            (true, true) => StoreAs::Dxt5,
            (true, false) => StoreAs::Dxt1,
            _ => StoreAs::Rgba8888,
        };
    }
    // DXT needs multiples of 4: other sizes are stored as raw RGBA8888 instead of failing.
    if matches!(how, StoreAs::Dxt1 | StoreAs::Dxt5) && (img.width % 4 != 0 || img.height % 4 != 0) {
        how = StoreAs::Rgba8888;
    }
    // The picture's own DXT data is stored as it is, unless another format was asked for.
    let own = e.blocks.as_ref().filter(|b| e.store_as == StoreAs::Auto || e.store_as == if b.dxt5 { StoreAs::Dxt5 } else { StoreAs::Dxt1 });
    // Only the platforms that show DXT get it.
    let own = own.filter(|_| p.has_ps3_layout() || p.tag.eq_ignore_ascii_case("dxt")).and_then(|b| Some((b, b.levels.first()?)));
    let (encoding, mut payload) = match own {
        Some((b, data)) => (if b.dxt5 { ENC_DXT5 } else { ENC_DXT1 }, data.clone()),
        None => encode_as(how, img),
    };
    // The row decides: no mipmode (or 1) means the game expects the chain down to 1x1.
    let chain = p.has_ps3_layout() && text::get_int_property(&e.line, "mipmode", 1) != 0;
    if chain {
        // The levels the picture came with; the others are made from its first one, never from a compressed copy.
        let made = std::cell::OnceCell::new();
        let made = |n: usize| &made.get_or_init(|| mip_chain(img))[n - 1];
        let mut size = (img.width, img.height);
        for n in 1.. {
            if size == (1, 1) {
                break;
            }
            size = half(size);
            match own {
                Some((b, _)) => match b.levels.get(n).filter(|l| l.len() == dxt_level_size(b.dxt5, size)) {
                    Some(level) => payload.extend_from_slice(level),
                    None => payload.extend(encode_like(b, img.has_alpha(), made(n))),
                },
                None => payload.extend(encode_as(how, e.mips.get(n - 1).filter(|m| (m.width, m.height) == size).unwrap_or_else(|| made(n))).1),
            }
        }
    }
    // The 16 bit encoders write little-endian words and PS3 reads them big-endian; DXT stays little-endian on PS3.
    let big_words = own.is_none() && matches!(how, StoreAs::Rgba4444 | StoreAs::Rgb565) && p.endian == Endian::Big;
    if (own.is_some() || how != StoreAs::Rgba8888) && p.is_xbox360() || big_words && !p.is_xbox360() {
        swap_texel_words(&mut payload);
    }
    // PS3 stores 2 * height (mip bit 0 = no mip chain); the others store the plain height.
    let height = if p.has_ps3_layout() { (img.height * 2) as u16 | u16::from(chain) } else { img.height as u16 };
    let mut record = Vec::with_capacity(16 + payload.len());
    p.endian.wr16(&mut record, hash16(&e.name_bytes()));
    p.endian.wr16(&mut record, encoding);
    p.endian.wr16(&mut record, img.width as u16);
    p.endian.wr16(&mut record, height);
    p.endian.wr32(&mut record, payload.len() as u32 + 4);
    p.endian.wr32(&mut record, 0); // RLE word 0: stored raw
    record.extend_from_slice(&payload);
    Some(Ok(record))
}

impl TextureDatabase {
    pub fn save_as(&self, output_dir: &Path) -> Result<()> {
        if self.platforms.is_empty() {
            return Err("Database has no platform files".into());
        }
        let out = std::path::absolute(output_dir).map_err(|e| e.to_string())?;
        fs::create_dir_all(&out).map_err(|e| format!("cannot create {}: {e}", out.display()))?;
        if let (Ok(a), Ok(b)) = (out.canonicalize(), self.source_dir.canonicalize()) {
            if a == b {
                return Err("Refusing to overwrite the source database. Choose another output folder.".into());
            }
        }

        let mut finals: Vec<&TextureEntry> = Vec::with_capacity(self.entries.len());
        for row in &self.rows {
            if let Row::Texture(i) = row {
                if !self.entries[*i].deleted {
                    finals.push(&self.entries[*i]);
                }
            }
        }
        finals.extend(self.entries.iter().filter(|e| e.original_index.is_none() && !e.deleted));

        for p in &self.platforms {
            let out_file = |ext: &str| out.join(format!("{}.{}.{ext}", self.base_name, p.tag));
            let (out_dat, out_toc, out_sz) = (out_file("dat"), out_file("toc"), out_file("sz"));
            let tmp_dat = append_suffix(&out_dat, ".tmp");

            let mut input = fs::File::open(&p.dat_path)
                .map_err(|_| format!("Cannot open source DAT: {}", p.dat_path.display()))?;
            let create = || format!("Cannot create output DAT: {}", out_dat.display());
            let mut dat = std::io::BufWriter::new(fs::File::create(&tmp_dat).map_err(|_| create())?);
            let mut position = 0u64;
            let mut offsets: Vec<i32> = Vec::with_capacity(finals.len());
            let mut sizes: Vec<u32> = Vec::with_capacity(finals.len()); // .sz, 0xFFFFFFFF for affiliates
            let mut kept = Run::default();

            // The new pictures are encoded on all threads and written in the order of the rows.
            crate::par::in_order(&finals, crate::par::BATCH, |e| encoded_record(p, e), |e, record| -> Result<()> {
                if e.replacement.is_none() && is_original_affiliate(p, e) {
                    offsets.push(-1);
                    sizes.push(0xFFFF_FFFF);
                    return Ok(());
                }
                offsets.push(i32::try_from(position).map_err(|_| "Output DAT exceeds signed 32-bit TOC offset range")?);
                if let Some(record) = record {
                    let record = record?;
                    kept.write(&mut input, &mut dat)?;
                    dat.write_all(&record).map_err(|_| format!("Failed writing texture: {}", e.name))?;
                    position += record.len() as u64;
                    sizes.push(record.len() as u32 - 12);
                } else {
                    let original = e.original_index.ok_or("Internal error: new texture without replacement image")?;
                    let off = p.offsets[original];
                    if off < 0 {
                        return Err("Internal error: affiliate without replacement".into());
                    }
                    let span = record_span(p, original)?;
                    kept.add(off as u64, span, &mut input, &mut dat)?;
                    position += span;
                    sizes.push(span.wrapping_sub(12) as u32);
                }
                Ok(())
            })?;
            kept.write(&mut input, &mut dat)?;
            dat.flush().map_err(|_| "Failed finalizing output DAT")?;
            drop(dat);
            let new_size = u32::try_from(position).map_err(|_| "Output DAT is larger than 4 GiB")?;

            let table = |values: &mut dyn Iterator<Item = u32>| {
                let mut b = Vec::new();
                p.endian.wr32(&mut b, new_size);
                values.for_each(|v| p.endian.wr32(&mut b, v));
                b
            };
            let tmp_toc = append_suffix(&out_toc, ".tmp");
            fs::write(&tmp_toc, table(&mut offsets.iter().map(|&o| o as u32)))
                .map_err(|_| format!("Cannot create output TOC: {}", out_toc.display()))?;
            // Only write .sz when the source database had one.
            let want_sz = p.dat_path.with_extension("sz").exists();
            let tmp_sz = append_suffix(&out_sz, ".tmp");
            if want_sz {
                fs::write(&tmp_sz, table(&mut sizes.iter().copied()))
                    .map_err(|_| format!("Cannot create output SZ: {}", out_sz.display()))?;
            }

            fs::rename(&tmp_dat, &out_dat).map_err(|e| format!("Cannot finalize DAT: {e}"))?;
            fs::rename(&tmp_toc, &out_toc).map_err(|e| format!("Cannot finalize TOC: {e}"))?;
            if want_sz {
                fs::rename(&tmp_sz, &out_sz).map_err(|e| format!("Cannot finalize SZ: {e}"))?;
            }
        }

        let mut txt = Vec::new();
        let mut line = |bytes: &[u8]| {
            txt.extend_from_slice(bytes);
            txt.extend_from_slice(if self.crlf { b"\r\n" } else { &b"\n"[..] });
        };
        for row in &self.rows {
            match row {
                Row::Texture(i) => {
                    let e = &self.entries[*i];
                    if !e.deleted {
                        line(&encode(&e.line, e.latin1));
                    }
                }
                Row::Other(raw) => line(raw),
            }
        }
        for e in self.entries.iter().filter(|e| e.original_index.is_none() && !e.deleted) {
            line(&encode(&e.line, e.latin1));
        }
        fs::write(out.join(format!("{}.txt", self.base_name)), txt).map_err(|_| "Cannot create output TXT")?;

        // Every .tmb file (one per platform tag, and the uncompressed "unc" one) lists every non-affiliate texture, so
        // each is rebuilt to follow the saved entries.
        let prefix = format!("{}.", self.base_name.to_ascii_lowercase());
        for path in files_in(&self.source_dir)? {
            let name = file_name(&path);
            let lower = name.to_ascii_lowercase();
            if !lower.starts_with(&prefix) || !lower.ends_with(".tmb") || name.len() < prefix.len() + 4 {
                continue;
            }
            let mut t = self.platforms[0].clone();
            t.tag = name[prefix.len()..name.len() - 4].to_string();
            t.tmb_path = path.clone();
            t.endian = endian_for_tag(&t.tag);
            write_tmb(&t, &out.join(&name), &self.entries, &finals)?;
        }
        Ok(())
    }

    /// Writes the database over its own files. The new files are built in a temporary folder first; unchanged files are
    /// left alone. With `keep_backup`, a replaced file is first copied to "<name>.bak" unless that backup exists. This
    /// object still points into the old dat/toc afterwards: open the database again before using it.
    pub fn save_in_place(&self, keep_backup: bool) -> Result<()> {
        struct Cleanup(PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        let stage = Cleanup(self.source_dir.join(format!(".texdb_save_{stamp}")));
        self.save_as(&stage.0)?;

        let mut items: Vec<(PathBuf, PathBuf)> = Vec::new(); // staged, target
        for staged in files_in(&stage.0)? {
            let target = self.source_dir.join(file_name(&staged));
            let size = |p: &Path| fs::metadata(p).ok().map(|m| m.len());
            if target.exists() && size(&staged) == size(&target) && fs::read(&staged).ok() == fs::read(&target).ok() {
                continue;
            }
            items.push((staged, target));
        }
        // The TXT goes last: it is what the database is opened from.
        items.sort_by_key(|(_, t)| t.extension().is_some_and(|e| e.eq_ignore_ascii_case("txt")));
        // All backups first, so the originals are safe before the first file is replaced.
        if keep_backup {
            for (_, target) in items.iter().filter(|(_, t)| t.exists()) {
                let backup = append_suffix(target, ".bak");
                if !backup.exists() {
                    fs::copy(target, &backup).map_err(|e| format!("Cannot create backup {}: {e}", backup.display()))?;
                }
            }
        }
        for (staged, target) in &items {
            fs::rename(staged, target).map_err(|e| {
                let note = if keep_backup { " (the .bak backups hold the original files)" } else { "" };
                format!("Cannot replace {}: {e}{note}", target.display())
            })?;
        }
        Ok(())
    }
}
