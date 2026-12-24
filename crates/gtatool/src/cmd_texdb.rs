//! The texdb commands. Edits are made in memory and written once to OUTDIR.
use crate::common::*;
use crate::Options;
use gtacore::texture::db::{self, ListSortKey, Replacement, TextureDatabase};
use gtacore::texture::{codec::dxt3_to_dxt5, imageio, txd, ImageRGBA};
use gtacore::{ops, par, Result};
use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};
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
    // False: an affiliate to nothing, which has no picture.
    let export = |&i: &usize| -> Result<bool> {
        let name = &db.entries[i].name;
        let mut source = i;
        if db.is_affiliate(i) {
            // An affiliate has no image of its own: export the one the game shows for it.
            let Some(root) = db.affiliate_root_of(i) else { return Ok(false) };
            source = root;
        }
        if name.contains(['/', '\\', ':']) {
            return Err(format!("unsafe texture name '{name}'"));
        }
        let image = if platform.is_empty() { db.decode(source)? } else { db.decode_platform(source, platform)? };
        imageio::save_png(&out.join(format!("{name}.png")), &image)?;
        Ok(true)
    };
    let mut exported = 0;
    for batch in wanted.chunks(LINES) {
        for (&i, done) in batch.iter().zip(par::map_by(batch, |&i| par::file_key(&format!("{}.png", db.entries[i].name)), export)) {
            let name = &db.entries[i].name;
            if done? {
                println!("exported {name}");
                exported += 1;
            } else {
                println!("SKIPPED {name}: it is an affiliate to a texture that does not exist");
            }
        }
    }
    println!("exported {exported} texture(s) to {}", out.display());
    Ok(0)
}

/// How many files are written before what was done with them is printed.
const LINES: usize = 2048;
/// How many pictures or dictionaries are held decoded at a time.
const PICTURES: usize = 64;

/// An image file and the hash of its bytes.
fn picture(file: &Path) -> Result<(ImageRGBA, Option<u32>)> {
    Ok((imageio::load_rgba(file)?, ops::file_hash(file)))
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
        let sizes = par::map(&jobs, |j| imageio::read_size(&j.file));
        for (j, size) in jobs.into_iter().zip(sizes) {
            if size != Some((db.width_of(j.index), db.height_of(j.index))) {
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
    par::in_order(&jobs, PICTURES, |j| picture(&j.file), |j, loaded| {
        let (image, hash) = loaded?;
        println!("replace  {} ({}x{} -> {}x{})", j.name, db.width_of(j.index), db.height_of(j.index), image.width, image.height);
        db.replace(j.index, image, hash)
    })?;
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
        for batch in files.chunks(PICTURES) {
            let loaded = par::map(batch, |f| db.find_by_name(&stem(f)).is_none().then(|| picture(f)));
            for (f, loaded) in batch.iter().zip(loaded) {
                let name = stem(f);
                // Asked again: a file before this one may have added the name.
                let Some(loaded) = loaded.filter(|_| db.find_by_name(&name).is_none()) else {
                    if folder {
                        println!("skip     {name}: already in the database");
                        continue;
                    }
                    return Err(format!("'{name}' is already in the database (use texdb replace)"));
                };
                let (image, hash) = loaded?;
                println!("add      {name} ({}x{})", image.width, image.height);
                db.add(&name, image, hash)?;
                added += 1;
            }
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
    let dicts = Files::dictionaries(source, |_| true)?;
    for w in dicts.warnings()? {
        println!("WARNING: {w}");
    }
    let (mut replaced, mut added, mut same, mut affiliates, mut failed, mut seen, mut other_size) = (0, 0, 0, 0, 0, 0, 0);
    let (mut conflicts, mut missing) = (0, 0);
    // Rows are named txd_texture (player databases) or by the texture alone (gta3, gta_int, cutscene).
    let rows: BTreeMap<String, usize> =
        db.entries.iter().enumerate().rev().filter(|(_, e)| !e.deleted).map(|(i, e)| (lower(&e.name), i)).collect();
    // The first texture of each row, how many there are for it and whether their pictures differ.
    let mut wanted: BTreeMap<usize, (txd::Texture, usize, bool)> = BTreeMap::new();
    let mut want = |row: usize, t: txd::Texture| match wanted.entry(row) {
        Entry::Vacant(e) => {
            e.insert((t, 1, false));
        }
        Entry::Occupied(mut e) => {
            let (first, count, differ) = e.get_mut();
            *count += 1;
            *differ |= t.image != first.image;
        }
    };
    let mut unknown: Vec<(String, txd::Texture)> = Vec::new();
    let (mut by_prefix, mut by_name) = (0, 0);
    let all: Vec<usize> = (0..dicts.len()).collect();
    let read = |&i: &usize| dicts.read(i).and_then(|d| txd::read(&d));
    par::in_order(&all, PICTURES, read, |&i, dict| -> Result<()> {
        let stem = entry_stem(dicts.name(i));
        let dict = match dict {
            Ok(d) => d,
            Err(e) => {
                println!("SKIPPED {stem}.txd: {e}");
                failed += 1;
                return Ok(());
            }
        };
        for t in dict.textures {
            seen += 1;
            let full = format!("{stem}_{}", t.name);
            if let Some(&i) = rows.get(&lower(&full)) {
                by_prefix += 1;
                want(i, t);
            } else if let Some(&i) = rows.get(&lower(&t.name)) {
                by_name += 1;
                want(i, t);
            } else {
                unknown.push((full, t));
            }
        }
        Ok(())
    })?;
    for (i, (t, count, differ)) in wanted {
        let name = db.entries[i].name.clone();
        if db.is_affiliate(i) {
            println!("skip     {name} is an affiliate (it uses another texture's image)");
            affiliates += 1;
            continue;
        }
        // One row, several TXDs: only an image they all agree on can be chosen.
        if differ {
            println!("skip     {name}: {count} TXD textures of this name differ (import the .txd you want on its own)");
            conflicts += 1;
            continue;
        }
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
    // Stops with infinity when the result is sure to be above `limit`: the sums only grow.
    let direct = |flip: bool, limit: f64| {
        let pixels = (a.len() / 4) as f64;
        let rows = a.len() / (width * 4);
        let (mut colour, mut alpha) = (0u64, 0u64);
        for (y, row) in a.chunks_exact(width * 4).enumerate() {
            let other = &b[(if flip { rows - 1 - y } else { y }) * width * 4..][..width * 4];
            for (p, q) in row.chunks_exact(4).zip(other.chunks_exact(4)) {
                colour += (0..3).map(|c| u64::from(seen(p, c).abs_diff(seen(q, c)))).sum::<u64>();
                alpha += u64::from(p[3].abs_diff(q[3]));
            }
            if (colour as f64 / (3.0 * pixels)).max(alpha as f64 / pixels) > limit {
                return f64::INFINITY;
            }
        }
        (colour as f64 / (3.0 * pixels)).max(alpha as f64 / pixels)
    };
    // Database rows may be stored either way up, so the better of the two counts.
    let upright = direct(false, f64::INFINITY);
    upright.min(direct(true, upright))
}

#[cfg(test)]
mod tests {
    use super::{difference, difference_any_size};
    use gtacore::texture::ImageRGBA;

    #[test]
    fn pictures_of_two_sizes_are_compared() {
        let plain = |w: u32, h: u32, v: u8| ImageRGBA { width: w, height: h, pixels: [v, v, v, 255].repeat((w * h) as usize) };
        assert_eq!(difference_any_size(&plain(8, 4, 90), &plain(2, 8, 90)), 0.0);
        assert_eq!(difference_any_size(&plain(4, 4, 90), &plain(2, 2, 190)), 100.0);
        // a colour under alpha 0 does not tint the smaller picture
        let half = ImageRGBA { width: 2, height: 1, pixels: vec![200, 200, 200, 255, 0, 0, 0, 0] };
        let one = ImageRGBA { width: 1, height: 1, pixels: vec![200, 200, 200, 127] };
        assert_eq!(difference_any_size(&half, &one), 0.0);
    }

    #[test]
    fn alpha_counts_and_hidden_colour_does_not() {
        // 2x1: same black colour, alpha shape differs -> different
        let mask = [0, 0, 0, 255, 0, 0, 0, 0];
        let empty = [0, 0, 0, 0, 0, 0, 0, 0];
        assert!(difference(&mask, &empty, 2) > 20.0); // above the "different" limit of compare
        // colour under alpha 0 differs, nothing visible differs -> identical
        let hidden = [200, 10, 90, 0, 5, 5, 5, 0];
        assert_eq!(difference(&hidden, &empty, 2), 0.0);
        // stored upside down
        let (up, down) = ([9, 9, 9, 255, 80, 80, 80, 255], [80, 80, 80, 255, 9, 9, 9, 255]);
        assert_eq!(difference(&up, &down, 1), 0.0);
        // opaque pictures: the RGB mean, as before
        let red = [255, 0, 0, 255, 255, 0, 0, 255];
        let black = [0, 0, 0, 255, 0, 0, 0, 255];
        assert!((difference(&red, &black, 2) - 255.0 / 3.0).abs() < 1e-9);
    }
}

// The picture at another size: the mean of the pixels each new one covers, colours weighted by their alpha.
fn at_size(image: &ImageRGBA, w: u32, h: u32) -> Vec<u8> {
    if (image.width, image.height) == (w, h) {
        return image.pixels.clone();
    }
    let span = |i: u32, from: u32, to: u32| {
        let start = (u64::from(i) * u64::from(from) / u64::from(to)) as usize;
        start..((u64::from(i + 1) * u64::from(from) / u64::from(to)) as usize).max(start + 1)
    };
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let (mut colour, mut alpha, mut n) = ([0u64; 3], 0u64, 0u64);
            for yy in span(y, image.height, h) {
                for xx in span(x, image.width, w) {
                    let p = &image.pixels[(yy * image.width as usize + xx) * 4..][..4];
                    for c in 0..3 {
                        colour[c] += u64::from(p[c]) * u64::from(p[3]);
                    }
                    alpha += u64::from(p[3]);
                    n += 1;
                }
            }
            out.extend(colour.map(|c| c.checked_div(alpha).unwrap_or(0) as u8));
            out.push((alpha / n) as u8);
        }
    }
    out
}

// The difference of two pictures, the larger one brought to the size of the smaller one in each direction.
fn difference_any_size(a: &ImageRGBA, b: &ImageRGBA) -> f64 {
    let (w, h) = (a.width.min(b.width), a.height.min(b.height));
    difference(&at_size(a, w, h), &at_size(b, w, h), w as usize)
}

/// texdb compare --rows: only the pairs of a list, one `TXD<tab>TEXTURE<tab>DATABASE ROW` a line (the row as the database spells
/// it), each compared with exactly that row and at any size (DECISIONS 131). The CSV has the columns of `compare`.
pub fn compare_rows(txt: &Path, source: &Path, report: &Path, list: &Path) -> Result<u8> {
    if report.exists() {
        return Err(format!("{} already exists", report.display()));
    }
    let db = TextureDatabase::open(txt)?;
    let text = String::from_utf8_lossy(&read_file(list)?).into_owned();
    let mut wanted: BTreeMap<String, Vec<(&str, &str)>> = BTreeMap::new();
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        let f: Vec<&str> = line.split('\t').collect();
        let [txd_name, texture, row] = f[..] else {
            return Err(format!("{}: not TXD, texture and row: {line}", list.display()));
        };
        wanted.entry(lower(txd_name)).or_default().push((texture, row));
    }
    let dicts = Files::of_archive(source, |name| is_dictionary(name) && wanted.contains_key(&lower(entry_stem(name))))?;
    let found: Vec<(usize, String)> = dicts.names().map(|n| lower(entry_stem(n))).enumerate().collect();
    let quote = |s: &str| format!("\"{}\"", s.replace('"', "\"\""));
    let lines = par::map(&found, |(i, name)| -> Result<String> {
        let dict = txd::read(&dicts.read(*i)?)?;
        let mut out = String::new();
        for (texture, row) in &wanted[name] {
            let Some(t) = dict.textures.iter().find(|t| t.name.eq_ignore_ascii_case(texture)) else { continue };
            let (w, h) = (t.image.width, t.image.height);
            let root = db.find_by_name(row).and_then(|i| if db.is_affiliate(i) { db.affiliate_root_of(i) } else { Some(i) });
            let (status, dw, dh, diff) = match root.map(|r| db.decode(r)) {
                None => ("not in database", 0, 0, String::new()),
                Some(Err(_)) => ("database image unreadable", 0, 0, String::new()),
                Some(Ok(image)) => {
                    let d = difference_any_size(&t.image, &image);
                    (if d < 20.0 { "similar" } else { "different" }, image.width, image.height, format!("{d:.1}"))
                }
            };
            out.push_str(&format!("{status},{},{},{},{w},{h},{dw},{dh},{diff}\n", quote(name), quote(texture), quote(row)));
        }
        Ok(out)
    });
    let mut csv = String::from("status,txd,texture,database_name,source_width,source_height,database_width,database_height,difference\n");
    for ((_, name), l) in found.iter().zip(lines) {
        match l {
            Ok(l) => csv.push_str(&l),
            Err(e) => println!("SKIPPED {name}.txd: {e}"),
        }
    }
    write_file(report, csv.as_bytes())?;
    println!("report written to {}", report.display());
    Ok(0)
}

/// texdb take: every texture of the database that is the same picture as one of the PC archive, of the same size, gets the PC's
/// own data, DXT blocks untouched (DECISIONS 134). `list`: exceptions, one a line: `+ROW` takes the PC's even if it looks
/// different, `-ROW` keeps the database's.
pub fn take(txt: &Path, source: &Path, out: &Path, list: &str) -> Result<u8> {
    const DXT1: u32 = 0x3154_5844;
    const DXT3: u32 = 0x3354_5844;
    let mut db = TextureDatabase::open(txt)?;
    let text = if list.is_empty() { String::new() } else { String::from_utf8_lossy(&read_file(Path::new(list))?).into_owned() };
    let marked = |sign: char| -> BTreeSet<String> { text.lines().filter_map(|l| l.trim().strip_prefix(sign)).map(lower).collect() };
    let (force, keep) = (marked('+'), marked('-'));
    let mut names: BTreeMap<String, usize> = BTreeMap::new();
    for (i, e) in db.entries.iter().enumerate() {
        if !e.deleted {
            names.insert(lower(&e.name), i);
        }
    }
    let dicts = Files::of_archive(source, is_dictionary)?;
    let all: Vec<(usize, String)> = dicts.names().map(|n| lower(entry_stem(n))).enumerate().collect();
    // (row, difference, dictionary, texture) of every texture that could be a row's picture
    let near = par::map(&all, |(k, txd_name)| {
        let mut found = Vec::new();
        let Ok(dict) = dicts.read(*k).and_then(|d| txd::read(&d)) else { return found };
        for (n, t) in dict.textures.iter().enumerate() {
            let row = names.get(&lower(&format!("{txd_name}_{}", t.name))).or_else(|| names.get(&lower(&format!("{}_{txd_name}", t.name)))).or_else(|| names.get(&lower(&t.name)));
            let Some(&i) = row else { continue };
            let Some(root) = (if db.is_affiliate(i) { db.affiliate_root_of(i) } else { Some(i) }) else { continue };
            if (db.width_of(root), db.height_of(root)) != (t.image.width, t.image.height) || keep.contains(&lower(&db.entries[root].name)) {
                continue;
            }
            if let Ok(image) = db.decode(root) {
                let d = difference(&t.image.pixels, &image.pixels, image.width as usize);
                if d < 20.0 || force.contains(&lower(&db.entries[root].name)) {
                    found.push((root, d, n));
                }
            }
        }
        found
    });
    let mut best: BTreeMap<usize, (f64, usize, usize)> = BTreeMap::new();
    for (k, l) in near.into_iter().enumerate() {
        for (root, d, n) in l {
            if best.get(&root).is_none_or(|b| d < b.0) {
                best.insert(root, (d, k, n));
            }
        }
    }
    let mut wanted: BTreeMap<usize, Vec<(usize, usize)>> = BTreeMap::new();
    for (root, (_, k, n)) in &best {
        wanted.entry(*k).or_default().push((*root, *n));
    }
    let (mut whole, mut again) = (0, 0);
    // The textures of one dictionary, with their DXT data when that can be stored as it is.
    let taken = |db: &TextureDatabase, (k, rows): &(usize, Vec<(usize, usize)>)| -> Result<Vec<Replacement>> {
        let bytes = dicts.read(*k)?;
        let dict = txd::read(&bytes)?;
        let mut out = Vec::new();
        for &(root, n) in rows {
            let t = &dict.textures[n];
            let data = bytes.get(t.first_level.clone()).unwrap_or_default();
            let image = t.image.clone();
            let (blocks, multiple) = (image.width.div_ceil(4) as usize * image.height.div_ceil(4) as usize, image.width % 4 == 0 && image.height % 4 == 0);
            let whole = if t.d3d_format == DXT1 && !image.has_alpha() && multiple && data.len() >= 8 * blocks {
                Some((false, data[..8 * blocks].to_vec()))
            } else if t.d3d_format == DXT3 && image.has_alpha() && multiple && data.len() >= 16 * blocks {
                Some((true, dxt3_to_dxt5(&data[..16 * blocks])))
            } else {
                None
            };
            out.push(db.replacement(root, image, whole)?);
        }
        Ok(out)
    };
    let wanted: Vec<(usize, Vec<(usize, usize)>)> = wanted.into_iter().collect();
    for batch in wanted.chunks(PICTURES) {
        for replacements in par::map(batch, |w| taken(&db, w)) {
            for r in replacements? {
                *(if r.blocks.is_some() { &mut whole } else { &mut again }) += 1;
                db.put(r);
            }
        }
    }
    println!("{whole} picture(s) with the PC's own data, {again} compressed from the PC's full picture");
    write_database(&db, out, whole + again, false)?;
    Ok(0)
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
    let dicts = Files::dictionaries(source, |_| true)?;
    let all: Vec<(usize, &str)> = dicts.names().map(entry_stem).enumerate().collect();
    let quote = |s: &str| format!("\"{}\"", s.replace('"', "\"\""));
    let mut csv = String::from("status,txd,texture,database_name,source_width,source_height,database_width,database_height,difference\n");
    let mut totals: BTreeMap<&str, usize> = BTreeMap::new();
    // The lines of one dictionary: (status, CSV line) of each texture.
    let relate = |&(i, txd_name): &(usize, &str)| -> Result<Vec<(&str, String)>> {
        let mut lines = Vec::new();
        for t in &txd::read(&dicts.read(i)?)?.textures {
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
    for ((_, txd_name), lines) in all.iter().zip(par::map(&all, relate)) {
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
