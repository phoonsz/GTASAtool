//! TextureDatabase::save_as and save_in_place.
// Derived from MobileTexDBEditor by rod1onov98, https://github.com/rod1onov98/MobileTexDBEditor
// Copyright (c) 2026 rod1onov98, MIT License: see LICENSE-MobileTexDBEditor in the texture folder.
use super::*;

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

            for e in &finals {
                if e.replacement.is_none() && is_original_affiliate(p, e) {
                    offsets.push(-1);
                    sizes.push(0xFFFF_FFFF);
                    continue;
                }
                offsets.push(i32::try_from(position).map_err(|_| "Output DAT exceeds signed 32-bit TOC offset range")?);
                if let Some(img) = &e.replacement {
                    if img.width > 0xFFFF || img.height > 0x3FFF {
                        return Err(format!("Texture is too large for the DAT header: {}", e.name));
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
                    let encode = |level: &ImageRGBA| match how {
                        StoreAs::Rgba4444 => (ENC_RGBA4444, encode_4444(level)),
                        StoreAs::Dxt1 => (ENC_DXT1, encode_dxt_level(level, false)),
                        StoreAs::Dxt5 => (ENC_DXT5, encode_dxt_level(level, true)),
                        StoreAs::Rgba8888 | StoreAs::Auto => (ENC_RGBA8888, level.pixels.clone()),
                    };
                    let (encoding, mut payload) = encode(img);
                    // The row decides: no mipmode (or 1) means the game expects the chain down to 1x1.
                    let chain = p.has_ps3_layout() && text::get_int_property(&e.line, "mipmode", 1) != 0;
                    if chain {
                        let (mut w, mut h) = (img.width, img.height);
                        while w > 1 || h > 1 {
                            (w, h) = ((w / 2).max(1), (h / 2).max(1));
                            payload.extend(encode(&shrink_image(img, w, h)).1);
                        }
                    }
                    // encode_4444 writes little-endian words and PS3 reads them big-endian; DXT stays little-endian on PS3.
                    let big_4444 = how == StoreAs::Rgba4444 && p.endian == Endian::Big;
                    if how != StoreAs::Rgba8888 && p.is_xbox360() || big_4444 && !p.is_xbox360() {
                        swap_texel_words(&mut payload);
                    }
                    // PS3 stores 2 * height (mip bit 0 = no mip chain); the others store the plain height.
                    let height = if p.has_ps3_layout() { (img.height * 2) as u16 | u16::from(chain) } else { img.height as u16 };
                    let stored = payload.len() as u32 + 4;
                    let mut head = Vec::with_capacity(16);
                    p.endian.wr16(&mut head, hash16(&e.name_bytes()));
                    p.endian.wr16(&mut head, encoding);
                    p.endian.wr16(&mut head, img.width as u16);
                    p.endian.wr16(&mut head, height);
                    p.endian.wr32(&mut head, stored);
                    p.endian.wr32(&mut head, 0); // RLE word 0: stored raw
                    dat.write_all(&head)
                        .and_then(|_| dat.write_all(&payload))
                        .map_err(|_| format!("Failed writing texture: {}", e.name))?;
                    position += (head.len() + payload.len()) as u64;
                    sizes.push(stored);
                } else {
                    let original = e.original_index.ok_or("Internal error: new texture without replacement image")?;
                    let off = p.offsets[original];
                    if off < 0 {
                        return Err("Internal error: affiliate without replacement".into());
                    }
                    let span = record_span(p, original)?;
                    copy_range(&mut input, &mut dat, off as u64, span)?;
                    position += span;
                    sizes.push(span.wrapping_sub(12) as u32);
                }
            }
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
            if target.exists() && fs::read(&staged).ok() == fs::read(&target).ok() {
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
