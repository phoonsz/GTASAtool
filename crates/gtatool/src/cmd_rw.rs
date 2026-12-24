//! The rw, dff and txd commands.
use crate::common::*;
use crate::{Options, TargetOptions};
use gtacore::archive::img::{self, Archive};
use gtacore::model::{convert, mesh, rw};
use gtacore::texture::{imageio, lookup, txd};
use gtacore::{ops, par, Result};
use std::path::{Path, PathBuf};

pub fn info(file: &Path) -> Result<u8> {
    let geometries = rw::read_wdgl_geometries(&read_file(file)?);
    if geometries.is_empty() {
        println!("no mobile (WDGL) native geometry found");
        return Ok(1);
    }
    let mut bad = false;
    for g in &geometries {
        println!(
            "geometry at {}: flags 0x{:08X}, {} vertices, {} attribute(s), buffer {} bytes, declared {} bytes",
            g.header_offset,
            g.flags,
            g.vertices,
            g.attributes.len(),
            g.buffer_bytes,
            g.declared_bytes
        );
        for a in &g.attributes {
            println!(
                "    attribute id {} type {} x{} stride {} offset {}{}",
                a.id,
                a.kind,
                a.components,
                a.stride,
                a.offset,
                if a.normalized { " normalized" } else { "" }
            );
        }
        if !g.readable {
            println!("    PROBLEM: the vertex buffer runs past the end of the file");
            bad = true;
        } else if g.has_positions {
            println!(
                "    positions x {:.3}..{:.3}  y {:.3}..{:.3}  z {:.3}..{:.3}",
                g.min_pos[0], g.max_pos[0], g.min_pos[1], g.max_pos[1], g.min_pos[2], g.max_pos[2]
            );
        }
    }
    Ok(u8::from(bad))
}

pub fn rename(dff: &Path, out: &Path, pairs: &[String]) -> Result<u8> {
    println!("{}", rename_file(dff, out, pairs)?);
    Ok(0)
}

fn rename_file(dff: &Path, out: &Path, pairs: &[String]) -> Result<String> {
    let mut renames = Vec::new();
    for pair in pairs {
        let (old, new) = pair.split_once('=').ok_or_else(|| format!("{pair} is not OLD=NEW"))?;
        renames.push((old.to_string(), new.to_string()));
    }
    if std::fs::canonicalize(out).is_ok_and(|o| std::fs::canonicalize(dff).is_ok_and(|i| i == o)) {
        return Err("the output must be another file".into());
    }
    let data = gtacore::model::rename::rename_textures(&read_file(dff)?, &renames)?;
    write_file(out, &data)?;
    Ok(format!("wrote {}: {}", out.display(), mesh::load_dff(&data)?.texture_names().join(", ")))
}

/// `dff rename` for many models: each line of LIST is IN.dff, OUT.dff and the OLD=NEW pairs, separated by tabs. Prints for
/// each line, in order, the exit code `dff rename` gives and its message.
pub fn rename_list(list: &Path) -> Result<u8> {
    let text = String::from_utf8(read_file(list)?).map_err(|_| format!("{} is not UTF-8", list.display()))?;
    let lines: Vec<Vec<String>> = text.lines().filter(|l| !l.is_empty()).map(|l| l.split('\t').map(str::to_string).collect()).collect();
    if let Some(bad) = lines.iter().position(|l| l.len() < 3) {
        return Err(format!("line {} of the list is not IN, OUT, OLD=NEW...", bad + 1));
    }
    let done = par::map(&lines, |l| rename_file(Path::new(&l[0]), Path::new(&l[1]), &l[2..]));
    for r in done {
        match r {
            Ok(message) => println!("0\t{message}"),
            Err(message) => println!("2\tERROR: {}", message.replace(['\r', '\n'], " ")),
        }
    }
    Ok(0)
}

pub fn textures(dff: &Path, o: &Options) -> Result<u8> {
    let model = mesh::load_dff(&read_file(dff)?)?;
    let key = lookup::model_key(&file_name(dff));
    let names = model.texture_names();
    for [r, g, b] in model.untextured_colours() {
        println!("material without a texture: flat colour RGB {r}, {g}, {b}");
    }
    // Which TXD the IDE gives the model. Without --ide, the IDE files of the game are used.
    let mut ide = lookup::IdeMap::default();
    let ide_files: Vec<PathBuf> = if o.ide_files.is_empty() {
        lookup::game_data_folder_for(dff).map_or_else(Vec::new, |d| lookup::ide_files_in(&d))
    } else {
        o.ide_files.iter().map(PathBuf::from).collect()
    };
    for f in &ide_files {
        ide.add_text(&String::from_utf8_lossy(&read_file(f)?), &file_name(f));
    }
    for w in ide.warnings() {
        println!("WARNING: {w}");
    }
    let mut txd_name = ide.txd_for(&key);
    let from_ide = !txd_name.is_empty();
    if !from_ide {
        txd_name = key.clone();
    }
    let listings = ide.listings(&key);
    let source = listings.first().map_or("no IDE entry, same name assumed".to_string(), |(f, _)| format!("from {f}"));
    if names.is_empty() {
        println!("{key}.dff uses no textures (no material names one)");
        for (file, txd) in listings {
            println!("{file} assigns it {txd}.txd");
        }
        if !from_ide {
            println!("no IDE file lists it");
        }
        return Ok(0);
    }
    println!("{key}.dff uses {txd_name}.txd ({source})");
    for (file, txd) in listings.iter().skip(1) {
        let note = if *txd == txd_name { "same dictionary" } else { "DIFFERENT dictionary, not checked" };
        println!("also listed in {file}: {txd}.txd ({note})");
    }

    let imgs: Vec<PathBuf> = o.txd_imgs.iter().map(PathBuf::from).collect();
    let Some(found) = lookup::find_txd_for(&txd_name, dff, &imgs) else {
        // Mobile and PS3: the textures are in the texdb databases next to the archive.
        let files = lookup::texdb_files_for(dff);
        if files.is_empty() {
            println!(
                "TXD {txd_name}.txd: NOT FOUND (looked in {} given archive(s), the game's models archives and the model folders)",
                imgs.len()
            );
            for name in &names {
                println!("  {name}");
            }
            println!("{} texture(s) named by the model, sizes unknown", names.len());
            return Ok(1);
        }
        let db = lookup::textures_from_databases(&model, &files);
        println!("no TXD; texture databases: {} file(s)", files.len());
        let mut missing = 0;
        for u in &db.uses {
            if u.found {
                println!("  {:<32} {:>4}x{:<4} from {}", u.name, u.width, u.height, u.source);
            } else {
                missing += 1;
                println!("  {:<32} MISSING from the texture databases", u.name);
            }
        }
        for w in &db.warnings {
            println!("WARNING: {w}");
        }
        println!("{} texture(s) used, {missing} missing", db.uses.len());
        return Ok(u8::from(missing > 0));
    };
    println!("TXD found in {} ({} bytes)", found.source, found.bytes.len());
    let mut dict = txd::read(&found.bytes)?;
    let (from, warnings) = lookup::add_fallback_textures(&model, &mut dict, &ide.fallbacks(&key, &txd_name), |name| {
        lookup::find_txd_for(name, dff, &imgs)
    });
    for w in &warnings {
        println!("WARNING: {w}");
    }
    let uses = lookup::used_textures(&model, &dict);
    let mut missing = 0;
    for u in &uses {
        if u.found {
            let other = from.get(&u.name.to_ascii_lowercase()).map_or(String::new(), |d| format!(" from {d}"));
            println!("  {:<32} {:>4}x{:<4}{other}", u.name, u.width, u.height);
        } else {
            missing += 1;
            println!("  {:<32} MISSING from the TXD", u.name);
        }
    }
    println!("{} texture(s) used, {missing} missing", uses.len());
    Ok(u8::from(missing > 0))
}

pub fn convert_file(input: &Path, out: &Path, to_mobile: bool) -> Result<u8> {
    let data = read_file(input)?;
    let r = if to_mobile { convert::pc_to_wdgl(&data) } else { convert::wdgl_to_pc(&data) };
    for w in &r.warnings {
        println!("WARNING: {w}");
    }
    if !r.ok {
        println!("CANNOT CONVERT: {}", r.error);
        return Ok(1);
    }
    write_file(out, &r.data)?;
    println!("wrote {}: {} geometries, {} vertices, {} triangles, {} bytes", out.display(), r.geometries, r.vertices, r.triangles, r.data.len());
    for t in &r.textures {
        println!("texture needed: {t}");
    }
    Ok(0)
}

fn is_safe_name(name: &str) -> bool {
    !name.is_empty() && !name.contains(['/', '\\', ':']) && name != "." && name != ".."
}

/// The textures of every TXD in an IMG (or of one .txd file) written as PNG: OUTDIR/<txd>/<texture>.png.
pub fn txd_export(source: &Path, outdir: &Path, txd_names: &[String]) -> Result<u8> {
    let wanted = |s: &str| txd_names.is_empty() || txd_names.iter().any(|w| w.eq_ignore_ascii_case(s));
    let mut dicts: Vec<(String, Vec<u8>)> = Vec::new();
    if extension(source) == ".txd" {
        dicts.push((stem(source), read_file(source)?));
    } else {
        for e in &Archive::load(source)?.entries {
            let Some((name, ext)) = e.name.rsplit_once('.') else { continue };
            if ext.eq_ignore_ascii_case("txd") && wanted(name) {
                dicts.push((name.to_string(), img::exact_bytes(e)));
            }
        }
    }
    let (mut written, mut skipped) = (0, 0);
    // One dictionary: its number of pictures, or why it cannot be read.
    let export = |name: &str, bytes: &[u8]| -> Result<std::result::Result<usize, String>> {
        let dict = match txd::read(bytes) {
            Ok(d) => d,
            Err(e) => return Ok(Err(e)),
        };
        if !is_safe_name(name) {
            return Err(format!("unsafe dictionary name '{name}'"));
        }
        let folder = outdir.join(name);
        create_dirs(&folder)?;
        let mut n = 0;
        for t in dict.textures.iter().filter(|t| t.image.valid()) {
            if !is_safe_name(&t.name) {
                return Err(format!("unsafe texture name '{}' in {name}.txd", t.name));
            }
            imageio::save_png(&folder.join(format!("{}.png", t.name)), &t.image)?;
            n += 1;
        }
        Ok(Ok(n))
    };
    // Dictionaries of one name write into one folder: those stay on one thread, in their order.
    let mut folders: std::collections::BTreeMap<String, Vec<usize>> = std::collections::BTreeMap::new();
    for (i, (name, _)) in dicts.iter().enumerate() {
        folders.entry(lower(name)).or_default().push(i);
    }
    let folders: Vec<Vec<usize>> = folders.into_values().collect();
    let done = par::map(&folders, |same| same.iter().map(|&i| (i, export(&dicts[i].0, &dicts[i].1))).collect::<Vec<_>>());
    let mut done: Vec<_> = done.into_iter().flatten().collect();
    done.sort_by_key(|d| d.0);
    for (i, result) in done {
        match result? {
            Ok(n) => written += n,
            Err(e) => {
                println!("SKIPPED {}.txd: {e}", dicts[i].0);
                skipped += 1;
            }
        }
    }
    println!("{written} PNG(s) written to {} from {} TXD(s), {skipped} skipped", outdir.display(), dicts.len() - skipped);
    Ok(0)
}

/// Every DFF in an IMG archive or in a folder, converted to the target and written to OUTDIR.
pub fn batch(source: &Path, outdir: &Path, names: &[String], t: &TargetOptions) -> Result<u8> {
    let Some(target) = t.target else { return Err("dff batch needs --target pc|mobile".into()) };
    let wanted = |n: &str| names.is_empty() || names.iter().any(|w| w.eq_ignore_ascii_case(n));
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    if source.is_dir() {
        for f in files_in(source, false)? {
            let name = file_name(&f);
            if extension(&f) == ".dff" && wanted(&name) {
                files.push((name, read_file(&f)?));
            }
        }
    } else {
        for e in &Archive::load(source)?.entries {
            if lower(&e.name).ends_with(".dff") && wanted(&e.name) {
                files.push((e.name.clone(), img::exact_bytes(e)));
            }
        }
    }
    create_dirs(outdir)?;
    let (mut written, mut failed) = (0, 0);
    for r in files.chunks(par::BATCH).flat_map(|b| ops::convert_dff_batch(b, target, &t.prepare)) {
        for w in &r.warnings {
            println!("WARNING {}: {w}", r.name);
        }
        if !r.ok {
            println!("ERROR {}: cannot prepare: {}", r.name, r.error);
            failed += 1;
            continue;
        }
        if !is_safe_name(&r.name) {
            return Err(format!("unsafe entry name '{}'", r.name));
        }
        write_file(&outdir.join(&r.name), &r.data)?;
        println!("{:<28} {}", r.name, r.action);
        written += 1;
    }
    println!(
        "{written} DFF(s) written to {} ({}), {failed} failed",
        outdir.display(),
        match target {
            convert::Target::Pc => "PC",
            convert::Target::Mobile => "mobile",
            convert::Target::Ps2 => "PS2",
        }
    );
    Ok(u8::from(failed > 0))
}

pub fn check(file: &Path) -> Result<u8> {
    let r = ops::check_render_ware(&read_file(file)?);
    print_report(&r);
    Ok(u8::from(r.problems > 0))
}
