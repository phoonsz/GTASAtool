//! The dat commands.
use crate::common::*;
use gtacore::data::dat;
use gtacore::Result;
use std::collections::BTreeMap;
use std::path::Path;

// Writes never change the input.
fn write_new(out: &Path, data: &[u8], input: &Path) -> Result<()> {
    if let (Ok(a), Ok(b)) = (out.canonicalize(), input.canonicalize()) {
        if a == b {
            return Err("output must not be the input file".into());
        }
    }
    write_file(out, data)
}

fn load(file: &Path) -> Result<dat::File> {
    dat::parse(&read_file(file)?, &file_name(file))
}

pub fn info(file: &Path) -> Result<u8> {
    let f = load(file)?;
    let mut sections: BTreeMap<&str, (usize, usize)> = BTreeMap::new(); // rows, widest row
    let mut columns = 0;
    for line in f.lines.iter().filter(|l| !l.cells.is_empty()) {
        columns = columns.max(line.cells.len());
        let s = sections.entry(&line.section).or_default();
        s.0 += 1;
        s.1 = s.1.max(line.cells.len());
    }
    println!("{} lines, {} data lines, up to {columns} values per line", f.lines.len(), f.data_lines());
    for (name, (rows, widest)) in sections.iter().filter(|(n, _)| !n.is_empty()) {
        println!("  section {name}: {rows} rows, up to {widest} values");
    }
    Ok(0)
}

pub fn export(file: &Path, csv: &Path) -> Result<u8> {
    let f = load(file)?;
    write_new(csv, &dat::export_csv(&f), file)?;
    println!("exported {} rows", f.data_lines());
    Ok(0)
}

pub fn import(file: &Path, csv: &Path, out: &Path) -> Result<u8> {
    let r = dat::import_csv(&load(file)?, &read_file(csv)?)?;
    write_new(out, &r.bytes, file)?;
    println!("{} changed, {} added, {} deleted", r.changed, r.added, r.deleted);
    Ok(0)
}
