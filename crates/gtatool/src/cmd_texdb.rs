//! The texdb commands. Edits are made in memory and written once to OUTDIR.
use crate::common::*;
use crate::Options;
use gtacore::archive::img::{self, Archive};
use gtacore::texture::db::{self, ListSortKey, TextureDatabase};
use gtacore::texture::{imageio, txd};
use gtacore::{ops, par, Result};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

fn sort_key_from(s: &str) -> Result<ListSortKey> {
    Ok(match s {
        "" => ListSortKey::None,
        "name" => ListSortKey::Name,
        "size" => ListSortKey::Size,
        "alpha" => ListSortKey::Alpha,
        "state" => ListSortKey::State,
        _ => return Err("--sort is name, size, alpha or state".into()),
    })
}

// Writes the edited database to OUTDIR (never over the source: save_as refuses that).
fn write_database(db: &TextureDatabase, out: &Path, changes: usize, dry_run: bool) -> Result<()> {
    if dry_run {
        println!("dry run: {changes} change(s), nothing was written");
    } else if changes == 0 {
        println!("nothing changed: nothing was written");
    } else {
        create_dirs(out)?;
        db.save_as(out)?;
        println!("wrote {changes} change(s) to {}", out.display());
    }
    Ok(())
}

pub fn list(txt: &Path, o: &Options) -> Result<u8> {
    let db = TextureDatabase::open(txt)?;
    let mut order: Vec<usize> = (0..db.entries.len()).collect();
    let key = sort_key_from(&o.sort)?;
    if key != ListSortKey::None || o.descending {
        db.sort_indices(&mut order, key, !o.descending);
    }
    let needle = lower(&o.find);
    println!("{:<32} {:>6} {:>6}  state", "name", "width", "height");
    for i in order {
        let e = &db.entries[i];
        if !needle.is_empty() && !lower(&e.name).contains(&needle) {
            continue;
        }
        let state = if db.is_affiliate(i) { "affiliate" } else { "texture" };
        println!("{:<32} {:>6} {:>6}  {state}", e.name, db.width_of(i), db.height_of(i));
    }
    println!("{}", db.validation_summary());
    Ok(0)
}

pub fn validate(txt: &Path) -> Result<u8> {
    println!("{}", TextureDatabase::open(txt)?.validation_summary());
    Ok(0)
}

pub fn export(txt: &Path, out: &Path, names: &[String], platform: &str) -> Result<u8> {
    let db = TextureDatabase::open(txt)?;
    let wanted: Vec<usize> = if names.is_empty() {
        (0..db.entries.len()).collect()
    } else {
        names.iter().map(|n| db.find_by_name(n).ok_or_else(|| format!("not in the database: {n}"))).collect::<Result<_>>()?
    };
    create_dirs(out)?;
    let mut exported = 0;
    for i in wanted {
        let name = db.entries[i].name.clone();
        let mut source = i;
        if db.is_affiliate(i) {
            // An affiliate has no image of its own: export the one the game shows for it.
            let Some(root) = db.affiliate_root_of(i) else {
                println!("SKIPPED {name}: it is an affiliate to a texture that does not exist");
                continue;
            };
            source = root;
        }
        if name.contains(['/', '\\', ':']) {
            return Err(format!("unsafe texture name '{name}'"));
        }
        let image = if platform.is_empty() { db.decode(source)? } else { db.decode_platform(source, platform)? };
        imageio::save_png(&out.join(format!("{name}.png")), &image)?;
        println!("exported {name}");
        exported += 1;
    }
    println!("exported {exported} texture(s) to {}", out.display());
    Ok(0)
}

struct Job {
    index: usize,
    file: PathBuf,
    name: String,
}

pub fn replace(txt: &Path, out: &Path, inputs: &[String], o: &Options) -> Result<u8> {
    let mut db = TextureDatabase::open(txt)?;
    let mut jobs: Vec<Job> = Vec::new();
    for input in inputs {
        let p = Path::new(input);
        if p.is_dir() {
            // A folder: every texture that has an image of its name inside it, in path order, so a later image is
            // applied after an earlier one. Affiliates have no image of their own.
            let mut images: BTreeMap<String, Vec<PathBuf>> = BTreeMap::new();
            for f in files_in(p, o.recursive)? {
                if ops::is_image_file(&f) {
                    images.entry(lower(&stem(&f))).or_default().push(f);
                }
            }
            for (i, e) in db.entries.iter().enumerate() {
                if e.deleted || db.is_affiliate(i) {
                    continue;
                }
                let mut key = lower(&e.name);
                let mut found = images.get(&key);
                if found.is_none() && o.strip_suffix {
                    // "texture_variant" rows: drop the last "_part" until the rest is the name of an image.
                    while found.is_none() {
                        match key.rfind('_') {
                            Some(cut) if cut > 0 => key.truncate(cut),
                            _ => break,
                        }
                        found = images.get(&key);
                    }
                    if found.is_some() {
                        println!("pattern  {} -> {key}", e.name);
                    }
                }
                for f in found.into_iter().flatten() {
                    jobs.push(Job { index: i, file: f.clone(), name: e.name.clone() });
                }
            }
        } else {
            let name = stem(p);
            let i = db.find_by_name(&name).ok_or_else(|| format!("'{name}' is not in the database (use texdb add)"))?;
            if db.is_affiliate(i) {
                return Err(format!(
                    "'{name}' is an affiliate: it has no image of its own and is never replaced; replace '{}' instead",
                    db.affiliate_target_name(i)
                ));
            }
            jobs.push(Job { index: i, file: p.to_path_buf(), name });
        }
    }
    // --same-size: an image is used only when its size equals the row's size; the last matching one is used.
    if o.same_size {
        let mut kept: Vec<Job> = Vec::new();
        let mut skipped = 0;
        for j in jobs {
            if imageio::read_size(&j.file) != Some((db.width_of(j.index), db.height_of(j.index))) {
                skipped += 1;
                continue;
            }
            match kept.iter_mut().find(|k| k.index == j.index) {
                Some(k) => *k = j,
                None => kept.push(j),
            }
        }
        println!("{skipped} image(s) skipped: size differs from the row (kept {})", kept.len());
        jobs = kept;
    }
    for j in &jobs {
        let image = imageio::load_rgba(&j.file)?;
        println!("replace  {} ({}x{} -> {}x{})", j.name, db.width_of(j.index), db.height_of(j.index), image.width, image.height);
        db.replace(j.index, image, ops::file_hash(&j.file))?;
    }
    write_database(&db, out, jobs.len(), o.dry_run)?;
    Ok(0)
}

pub fn add(txt: &Path, out: &Path, inputs: &[String], o: &Options) -> Result<u8> {
    let mut db = TextureDatabase::open(txt)?;
    let mut added = 0;
    for input in inputs {
        let p = Path::new(input);
        let folder = p.is_dir();
        let files = if folder {
            files_in(p, false)?.into_iter().filter(|f| ops::is_image_file(f)).collect()
        } else {
            vec![p.to_path_buf()]
        };
        for f in files {
            let name = stem(&f);
            if db.find_by_name(&name).is_some() {
                if folder {
                    println!("skip     {name}: already in the database");
                    continue;
                }
                return Err(format!("'{name}' is already in the database (use texdb replace)"));
            }
            let image = imageio::load_rgba(&f)?;
            println!("add      {name} ({}x{})", image.width, image.height);
            db.add(&name, image, ops::file_hash(&f))?;
            added += 1;
        }
    }
    write_database(&db, out, added, o.dry_run)?;
    Ok(0)
}

pub fn delete(txt: &Path, out: &Path, names: &[String], o: &Options) -> Result<u8> {
    let mut db = TextureDatabase::open(txt)?;
    let mut removed = 0;
    for name in names {
        let i = db.find_by_name(name).ok_or_else(|| format!("not in the database: {name}"))?;
        if let Some(&user) = db.affiliates_of(i).first() {
            // Deleting it would leave an affiliate pointing at nothing, which the game does not handle.
            return Err(format!(
                "'{name}' is used by affiliate '{}'; delete or re-point that affiliate first",
                db.entries[user].name
            ));
        }
        db.erase(i);
        println!("delete   {name}");
        removed += 1;
    }
    write_database(&db, out, removed, o.dry_run)?;
    Ok(0)
}

pub fn import_txd(txt: &Path, source: &Path, out: &Path, dry_run: bool, allow_resize: bool) -> Result<u8> {
    let mut db = TextureDatabase::open(txt)?;
    let mut dicts: Vec<(String, Vec<u8>)> = Vec::new();
    if extension(source) == ".txd" {
        dicts.push((stem(source), read_file(source)?));
    } else {
        let a = Archive::load(source)?;
        for w in &a.warnings {
            println!("WARNING: {w}");
        }
        for e in &a.entries {
            if let Some((name, ext)) = e.name.rsplit_once('.') {
                if ext.eq_ignore_ascii_case("txd") {
                    dicts.push((name.to_string(), img::exact_bytes(e)));
                }
            }
        }
    }
    let (mut replaced, mut added, mut same, mut affiliates, mut failed, mut seen, mut other_size) = (0, 0, 0, 0, 0, 0, 0);
    let (mut conflicts, mut missing) = (0, 0);
    // Rows are named txd_texture (player databases) or by the texture alone (gta3, gta_int, cutscene).
    let rows: BTreeMap<String, usize> =
        db.entries.iter().enumerate().rev().filter(|(_, e)| !e.deleted).map(|(i, e)| (lower(&e.name), i)).collect();
    let mut wanted: BTreeMap<usize, Vec<txd::Texture>> = BTreeMap::new();
    let mut unknown: Vec<(String, txd::Texture)> = Vec::new();
    let (mut by_prefix, mut by_name) = (0, 0);
    for (stem, bytes) in &dicts {
        let dict = match txd::read(bytes) {
            Ok(d) => d,
            Err(e) => {
                println!("SKIPPED {stem}.txd: {e}");
                failed += 1;
                continue;
            }
        };
        for t in dict.textures {
            seen += 1;
            let full = format!("{stem}_{}", t.name);
            if let Some(&i) = rows.get(&lower(&full)) {
                by_prefix += 1;
                wanted.entry(i).or_default().push(t);
            } else if let Some(&i) = rows.get(&lower(&t.name)) {
                by_name += 1;
                wanted.entry(i).or_default().push(t);
            } else {
                unknown.push((full, t));
            }
        }
    }
    for (i, mut found) in wanted {
        let name = db.entries[i].name.clone();
        if db.is_affiliate(i) {
            println!("skip     {name} is an affiliate (it uses another texture's image)");
            affiliates += 1;
            continue;
        }
        // One row, several TXDs: only an image they all agree on can be chosen.
        if found.iter().any(|t| t.image != found[0].image) {
            println!("skip     {name}: {} TXD textures of this name differ (import the .txd you want on its own)", found.len());
            conflicts += 1;
            continue;
        }
        let t = found.swap_remove(0);
        let (w, h) = (t.image.width, t.image.height);
        if db.entries[i].line.contains(&format!("img={:08x}", db::image_hash(&t.image))) {
            same += 1;
            continue;
        }
        if !allow_resize && (db.width_of(i) != w || db.height_of(i) != h) {
            println!(
                "skip     {name}: the database holds {}x{}, the TXD {w}x{h} (use --allow-resize to replace it anyway)",
                db.width_of(i),
                db.height_of(i)
            );
            other_size += 1;
            continue;
        }
        println!("replace  {name} ({}x{} -> {w}x{h})", db.width_of(i), db.height_of(i));
        if !dry_run {
            db.replace(i, t.image, None)?;
        }
        replaced += 1;
    }
    // New rows are named txd_texture, which a database that goes by texture names would never look up.
    let plain = by_name > by_prefix;
    for (name, t) in unknown {
        if plain {
            println!("skip     {name}: not in the database");
            missing += 1;
            continue;
        }
        if db.find_by_name(&name).is_some() {
            continue;
        }
        println!("add      {name} ({}x{})", t.image.width, t.image.height);
        if !dry_run {
            db.add(&name, t.image, None)?;
        }
        added += 1;
    }
    println!("{conflicts} row(s) skipped because TXDs disagree, {missing} texture(s) not in the database");
    println!(
        "{seen} texture(s) in {} dictionary(ies): {replaced} replaced, {added} added, {same} already identical, {affiliates} affiliate(s) skipped, {other_size} skipped for a different size, {failed} dictionary(ies) failed",
        dicts.len()
    );
    let status = u8::from(failed > 0);
    if dry_run {
        println!("dry run: nothing was written");
    } else if replaced + added == 0 {
        println!("nothing changed: nothing was written");
    } else {
        create_dirs(out)?;
        db.save_as(out)?;
        println!("wrote the updated database to {}", out.display());
    }
    Ok(status)
}

// Difference of two RGBA images of one size, 0..255: the larger of the mean colour difference (each colour weighted by
// its own alpha: a colour under alpha 0 is never seen) and the mean alpha difference. Opaque pictures: the RGB mean. Gang-tag masks hold their shape in alpha only
// (DECISIONS 101): with RGB alone, two black masks of different shapes counted as the same picture.
fn difference(a: &[u8], b: &[u8], width: usize) -> f64 {
    let seen = |p: &[u8], c: usize| u32::from(p[c]) * u32::from(p[3]) / 255;
    let direct = |flip: bool| {
        let rows = a.len() / (width * 4);
        let (mut colour, mut alpha) = (0u64, 0u64);
        for (y, row) in a.chunks_exact(width * 4).enumerate() {
            let other = &b[(if flip { rows - 1 - y } else { y }) * width * 4..][..width * 4];
            for (p, q) in row.chunks_exact(4).zip(other.chunks_exact(4)) {
                colour += (0..3).map(|c| u64::from(seen(p, c).abs_diff(seen(q, c)))).sum::<u64>();
                alpha += u64::from(p[3].abs_diff(q[3]));
            }
        }
        let pixels = (a.len() / 4) as f64;
        (colour as f64 / (3.0 * pixels)).max(alpha as f64 / pixels)
    };
    // Database rows may be stored either way up, so the better of the two counts.
    direct(false).min(direct(true))
}

#[cfg(test)]
mod tests {
    use super::difference;

    #[test]
    fn alpha_counts_and_hidden_colour_does_not() {
        // 2x1: same black colour, alpha shape differs -> different
        let mask = [0, 0, 0, 255, 0, 0, 0, 0];
        let empty = [0, 0, 0, 0, 0, 0, 0, 0];
        assert!(difference(&mask, &empty, 2) > 20.0); // above the "different" limit of compare
        // colour under alpha 0 differs, nothing visible differs -> identical
        let hidden = [200, 10, 90, 0, 5, 5, 5, 0];
        assert_eq!(difference(&hidden, &empty, 2), 0.0);
        // opaque pictures: the RGB mean, as before
        let red = [255, 0, 0, 255, 255, 0, 0, 255];
        let black = [0, 0, 0, 255, 0, 0, 0, 255];
        assert!((difference(&red, &black, 2) - 255.0 / 3.0).abs() < 1e-9);
    }
}

/// A CSV that says, for every TXD texture, how it relates to the database. Nothing else is written.
pub fn compare(txt: &Path, source: &Path, report: &Path) -> Result<u8> {
    if report.exists() {
        return Err(format!("{} already exists", report.display()));
    }
    let db = TextureDatabase::open(txt)?;
    let mut names: BTreeMap<String, usize> = BTreeMap::new();
    for (i, e) in db.entries.iter().enumerate() {
        if !e.deleted {
            names.insert(lower(&e.name), i);
        }
    }
    let mut dicts: Vec<(String, Vec<u8>)> = Vec::new();
    if extension(source) == ".txd" {
        dicts.push((stem(source), read_file(source)?));
    } else {
        for e in &Archive::load(source)?.entries {
            if let Some((name, ext)) = e.name.rsplit_once('.') {
                if ext.eq_ignore_ascii_case("txd") {
                    dicts.push((name.to_string(), img::exact_bytes(e)));
                }
            }
        }
    }
    let quote = |s: &str| format!("\"{}\"", s.replace('"', "\"\""));
    let mut csv = String::from("status,txd,texture,database_name,source_width,source_height,database_width,database_height,difference\n");
    let mut totals: BTreeMap<&str, usize> = BTreeMap::new();
    // The lines of one dictionary: (status, CSV line) of each texture.
    let relate = |(txd_name, bytes): &(String, Vec<u8>)| -> Result<Vec<(&str, String)>> {
        let mut lines = Vec::new();
        for t in &txd::read(bytes)?.textures {
            // Player databases name rows txd_texture, the others by the texture alone.
            let found = names.get(&lower(&format!("{txd_name}_{}", t.name))).or_else(|| names.get(&lower(&t.name))).copied();
            let (w, h) = (t.image.width, t.image.height);
            let (mut row, mut dw, mut dh, mut diff) = (String::new(), 0, 0, String::new());
            let status = match found {
                None => "not in database",
                Some(i) => {
                    row = db.entries[i].name.clone();
                    let root = if db.is_affiliate(i) { db.affiliate_root_of(i) } else { Some(i) };
                    match root.map(|r| (r, db.decode(r))) {
                        Some((r, Ok(image))) => {
                            (dw, dh) = (db.width_of(r), db.height_of(r));
                            if (image.width, image.height) != (w, h) {
                                if u64::from(image.width) * u64::from(image.height) > u64::from(w) * u64::from(h) {
                                    "database is larger"
                                } else {
                                    "source is larger or other shape"
                                }
                            } else {
                                let d = difference(&t.image.pixels, &image.pixels, w as usize);
                                diff = format!("{d:.1}");
                                if d < 20.0 {
                                    "similar"
                                } else {
                                    "different"
                                }
                            }
                        }
                        _ => "database image unreadable",
                    }
                }
            };
            lines.push((status, format!("{status},{},{},{},{w},{h},{dw},{dh},{diff}\n", quote(txd_name), quote(&t.name), quote(&row))));
        }
        Ok(lines)
    };
    for ((txd_name, _), lines) in dicts.iter().zip(par::map(&dicts, relate)) {
        match lines {
            Ok(lines) => {
                for (status, line) in lines {
                    *totals.entry(status).or_insert(0) += 1;
                    csv.push_str(&line);
                }
            }
            Err(e) => {
                println!("SKIPPED {txd_name}.txd: {e}");
                *totals.entry("unreadable dictionary").or_insert(0) += 1;
            }
        }
    }
    write_file(report, csv.as_bytes())?;
    for (status, count) in &totals {
        println!("{count:>7}  {status}");
    }
    println!("report written to {}", report.display());
    Ok(0)
}
