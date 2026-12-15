//! Text .dat files: a lossless line/value reader with CSV export and import. Bytes are never re-encoded; only the
//! values a CSV or an edit changes are rewritten (DECISIONS 46).
use crate::Result;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug)]
pub struct Cell {
    pub offset: usize,
    pub length: usize,
}

#[derive(Clone, Default, Debug)]
pub struct Line {
    /// Without the line ending.
    pub text: Vec<u8>,
    /// "\r\n", "\n" or empty (last line).
    pub eol: Vec<u8>,
    /// Empty for blank and comment lines.
    pub cells: Vec<Cell>,
    /// Section or row type; empty when the file has none.
    pub section: String,
}

#[derive(Clone, Default, Debug)]
pub struct File {
    /// Lower-case file name; selects the layout.
    pub name: String,
    pub lines: Vec<Line>,
}

impl File {
    pub fn bytes(&self) -> Vec<u8> {
        self.lines.iter().flat_map(|l| l.text.iter().chain(&l.eol).copied()).collect()
    }
    pub fn value(&self, line: usize, column: usize) -> &[u8] {
        let l = &self.lines[line];
        let c = l.cells[column];
        &l.text[c.offset..c.offset + c.length]
    }
    pub fn data_lines(&self) -> usize {
        self.lines.iter().filter(|l| !l.cells.is_empty()).count()
    }
}

fn is_separator(c: u8) -> bool {
    matches!(c, b' ' | b'\t' | b',' | b'\r')
}

// '#', ';' and "//" end the data wherever they are; '*' marks a comment only at the start of a line.
fn comment_at(text: &[u8], i: usize) -> bool {
    text[i] == b'#' || text[i] == b';' || text[i..].starts_with(b"//")
}

fn tokenize(text: &[u8]) -> Vec<Cell> {
    let mut cells = Vec::new();
    let mut i = 0;
    while i < text.len() {
        if is_separator(text[i]) {
            i += 1;
            continue;
        }
        if comment_at(text, i) || (cells.is_empty() && text[i] == b'*') {
            break;
        }
        let start = i;
        while i < text.len() && !is_separator(text[i]) && !comment_at(text, i) {
            i += 1;
        }
        cells.push(Cell { offset: start, length: i - start });
    }
    cells
}

fn latin1(b: &[u8]) -> String {
    b.iter().map(|&c| c as char).collect()
}

fn assign_sections(file: &mut File) {
    let name = file.name.clone();
    let mut stack: Vec<String> = Vec::new();
    for line in file.lines.iter_mut().filter(|l| !l.cells.is_empty()) {
        let word = |i: usize| line.text[line.cells[i].offset..line.cells[i].offset + line.cells[i].length].to_vec();
        let first = word(0);
        let key = latin1(&first).to_ascii_lowercase();
        let alone = line.cells.len() == 1;
        match name.as_str() {
            "carcols.dat" | "carmods.dat" => {
                if alone && ["col", "car", "car4", "link", "mods", "wheel"].contains(&key.as_str()) {
                    stack = vec![key.clone()];
                }
                if let Some(top) = stack.last() {
                    line.section = top.clone();
                }
                if alone && key == "end" {
                    stack.clear();
                }
            }
            "shopping.dat" => {
                if key == "section" && line.cells.len() > 1 {
                    stack.push(latin1(&word(1)));
                }
                line.section = stack.join("/");
                if alone && key == "end" {
                    stack.pop();
                }
            }
            "weapon.dat" => {
                line.section = match first.as_slice() {
                    b"\xA3" | b"\xC2\xA3" => "melee".into(),
                    b"$" => "gun".into(),
                    b"%" => "aim".into(),
                    _ => String::new(),
                };
            }
            _ => {}
        }
    }
}

/// Splits into lines and values. Fails if the data is binary.
pub fn parse(bytes: &[u8], file_name: &str) -> Result<File> {
    if bytes.iter().any(|&u| u < 9 || (u > 13 && u < 32 && u != 26)) {
        return Err("binary data: not a text .dat file".into());
    }
    let lines = bytes
        .split_inclusive(|&b| b == b'\n')
        .map(|chunk| {
            let mut end = chunk.len();
            if chunk.ends_with(b"\n") {
                end -= 1;
                if chunk[..end].ends_with(b"\r") {
                    end -= 1;
                }
            }
            let text = chunk[..end].to_vec();
            Line { cells: tokenize(&text), eol: chunk[end..].to_vec(), text, section: String::new() }
        })
        .collect();
    let mut file = File { name: file_name.to_ascii_lowercase(), lines };
    assign_sections(&mut file);
    Ok(file)
}

/// Column names for files with one known layout, from each file's own header comments.
pub fn column_names(file_name: &str) -> &'static [&'static str] {
    match file_name.to_ascii_lowercase().as_str() {
        "ar_stats.dat" => &["id", "stat", "value"],
        "gridref.dat" => &["square", "zone"],
        "pedstats.dat" => &["name", "flee_distance", "heading_rate", "fear", "temper", "lawfulness", "sexiness", "attack_strength", "defend_weakness", "shooting_rate", "decision_maker"],
        "procobj.dat" => &["surface", "object", "spacing", "min_dist", "min_rot", "max_rot", "min_scale", "max_scale", "min_scale_z", "max_scale_z", "z_off_min", "z_off_max", "align", "use_grid"],
        "statdisp.dat" => &["stat_num", "stat_name", "condition", "value", "text_id"],
        "surfaud.dat" => &["surface", "concrete", "grass", "sand", "gravel", "wood", "water", "metal", "long_grass", "tile"],
        _ => &[],
    }
}

fn fingerprint(file: &File) -> String {
    let hash = file.bytes().iter().fold(2166136261u32, |h, &c| (h ^ u32::from(c)).wrapping_mul(16777619));
    format!("{hash:08x}")
}

fn csv_field(s: &[u8], out: &mut Vec<u8>) {
    if !s.iter().any(|c| b",;\"\r\n".contains(c)) {
        out.extend_from_slice(s);
        return;
    }
    out.push(b'"');
    for &c in s {
        if c == b'"' {
            out.push(b'"');
        }
        out.push(c);
    }
    out.push(b'"');
}

/// One CSV row per data line: line number, section, values.
pub fn export_csv(file: &File) -> Vec<u8> {
    let columns = file.lines.iter().map(|l| l.cells.len()).max().unwrap_or(0);
    let names = column_names(&file.name);
    let mut out = format!("line@{},section", fingerprint(file)).into_bytes();
    for c in 0..columns {
        out.push(b',');
        match names.get(c) {
            Some(n) => out.extend_from_slice(n.as_bytes()),
            None => out.extend(format!("c{}", c + 1).bytes()),
        }
    }
    out.extend_from_slice(b"\r\n");
    for (i, line) in file.lines.iter().enumerate().filter(|(_, l)| !l.cells.is_empty()) {
        out.extend(format!("{},", i + 1).bytes());
        let section: Vec<u8> = line.section.chars().map(|c| c as u8).collect();
        csv_field(&section, &mut out);
        for c in 0..line.cells.len() {
            out.push(b',');
            csv_field(file.value(i, c), &mut out);
        }
        out.extend_from_slice(b"\r\n");
    }
    out
}

fn read_csv(csv: &[u8], delimiter: u8) -> Vec<Vec<Vec<u8>>> {
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut field = Vec::new();
    let mut quoted = false;
    let mut i = 0;
    while i < csv.len() {
        let c = csv[i];
        if quoted {
            if c != b'"' {
                field.push(c);
            } else if csv.get(i + 1) == Some(&b'"') {
                field.push(b'"');
                i += 1;
            } else {
                quoted = false;
            }
        } else if c == b'"' && field.is_empty() {
            quoted = true;
        } else if c == delimiter {
            row.push(std::mem::take(&mut field));
        } else if c == b'\n' {
            row.push(std::mem::take(&mut field));
            rows.push(std::mem::take(&mut row));
        } else if c != b'\r' {
            field.push(c);
        }
        i += 1;
    }
    if !field.is_empty() || !row.is_empty() {
        row.push(field);
        rows.push(row);
    }
    rows
}

// A spreadsheet saving "CSV UTF-8" writes a BOM; the game files are single-byte, so map it back.
fn utf8_to_bytes(s: &[u8]) -> Result<Vec<u8>> {
    std::str::from_utf8(s)
        .ok()
        .and_then(|t| t.chars().map(|c| u8::try_from(u32::from(c)).ok()).collect())
        .ok_or_else(|| "the CSV has a character that does not fit the single-byte game file".to_string())
}

// Spreadsheets rewrite 0.00000 as 0; that is not an edit.
fn same_number(a: &[u8], b: &[u8]) -> bool {
    let n = |s: &[u8]| std::str::from_utf8(s).ok().and_then(|t| t.parse::<f64>().ok());
    matches!((n(a), n(b)), (Some(x), Some(y)) if x == y)
}

fn splits_value(v: &[u8]) -> bool {
    v.iter().any(|c| b" \t,;#\r\n".contains(c)) || v.windows(2).any(|w| w == b"//")
}

fn check_value(v: &[u8], csv_row: usize) -> Result<()> {
    if v.is_empty() {
        return Err(format!("CSV row {csv_row}: empty value between other values"));
    }
    if splits_value(v) {
        return Err(format!("CSV row {csv_row}: value \"{}\" contains a separator or comment mark", latin1(v)));
    }
    Ok(())
}

// Rewrites a line's values, keeping the text between them. Extra values repeat the last separator.
fn rebuild(line: &Line, values: &[Vec<u8>]) -> Vec<u8> {
    let cells = &line.cells;
    let end_of = |i: usize| cells[i].offset + cells[i].length;
    let n = cells.len();
    let separator: &[u8] = if n > 1 { &line.text[end_of(n - 2)..cells[n - 1].offset] } else { b" " };
    let mut out = line.text[..cells[0].offset].to_vec();
    for (i, v) in values.iter().enumerate() {
        if i > 0 {
            out.extend_from_slice(if i < n { &line.text[end_of(i - 1)..cells[i].offset] } else { separator });
        }
        out.extend_from_slice(v);
    }
    out.extend_from_slice(&line.text[end_of(n - 1)..]);
    out
}

#[derive(Default, Debug)]
pub struct ImportResult {
    pub bytes: Vec<u8>,
    pub changed: usize,
    pub added: usize,
    pub deleted: usize,
}

fn first_eol(file: &File) -> Vec<u8> {
    file.lines.iter().map(|l| &l.eol).find(|e| !e.is_empty()).cloned().unwrap_or_else(|| b"\r\n".to_vec())
}

/// Applies a CSV made by export_csv from the same original. Rows keep their line number; a row with an empty line
/// number is inserted after the row above it; "-N" deletes line N; rows left out stay as they are.
pub fn import_csv(original: &File, csv: &[u8]) -> Result<ImportResult> {
    let converted;
    let csv = match csv.strip_prefix(b"\xEF\xBB\xBF") {
        Some(rest) => {
            converted = utf8_to_bytes(rest)?;
            &converted[..]
        }
        None => csv,
    };
    // Spreadsheets in comma-decimal locales save with ';'.
    let header = csv.split(|&c| c == b'\n').next().unwrap_or_default();
    let rows = read_csv(csv, if header.contains(&b';') { b';' } else { b',' });
    let Some(stamp) = rows.first().and_then(|r| r.first()).filter(|s| s.starts_with(b"line@")) else {
        return Err("not a CSV made by dat export (the first column must be line@...)".into());
    };
    if stamp[5..] != *fingerprint(original).as_bytes() {
        return Err("this CSV was exported from a different version of the file; export it again".into());
    }

    let mut result = ImportResult::default();
    let mut texts: Vec<Vec<u8>> = original.lines.iter().map(|l| l.text.clone()).collect();
    let mut seen = BTreeSet::new();
    let mut removed = BTreeSet::new();
    let mut inserted: BTreeMap<usize, Vec<Vec<u8>>> = BTreeMap::new();
    let mut previous: Option<usize> = None;

    for (r, row) in rows.iter().enumerate().skip(1) {
        let csv_row = r + 1;
        let mut values: Vec<Vec<u8>> = row.iter().skip(2).cloned().collect();
        while values.last().is_some_and(Vec::is_empty) {
            values.pop(); // spreadsheet padding
        }
        let id = row.first().map(Vec::as_slice).unwrap_or_default();
        if id.is_empty() {
            if values.is_empty() {
                continue;
            }
            let Some(previous) = previous else {
                return Err(format!("CSV row {csv_row}: a new row needs a numbered row above it"));
            };
            for v in &values {
                check_value(v, csv_row)?;
            }
            // Copy the spacing of the row above, without its trailing comment.
            let mut model = original.lines[previous].clone();
            let last = model.cells[model.cells.len() - 1];
            model.text.truncate(last.offset + last.length);
            inserted.entry(previous).or_default().push(rebuild(&model, &values));
            result.added += 1;
            continue;
        }
        let remove = id[0] == b'-';
        let digits = &id[usize::from(remove)..];
        let index = Some(digits)
            .filter(|d| d.iter().all(u8::is_ascii_digit))
            .and_then(|d| latin1(d).parse::<usize>().ok())
            .filter(|&n| n >= 1 && n <= original.lines.len() && !original.lines[n - 1].cells.is_empty())
            .map(|n| n - 1)
            .ok_or_else(|| format!("CSV row {csv_row}: \"{}\" is not a data line of the original", latin1(digits)))?;
        if !seen.insert(index) {
            return Err(format!("CSV row {csv_row}: line listed twice"));
        }
        previous = Some(index);
        if remove {
            removed.insert(index);
            result.deleted += 1;
            continue;
        }
        if values.is_empty() {
            return Err(format!("CSV row {csv_row}: no values (use -N to delete a line)"));
        }
        let line = &original.lines[index];
        let mut differs = values.len() != line.cells.len();
        for (c, v) in values.iter_mut().enumerate() {
            if c < line.cells.len() {
                let old = original.value(index, c);
                if v.as_slice() == old || same_number(v, old) {
                    *v = old.to_vec();
                    continue;
                }
            }
            check_value(v, csv_row)?;
            differs = true;
        }
        if differs {
            texts[index] = rebuild(line, &values);
            result.changed += 1;
        }
    }

    let eol = first_eol(original);
    for (i, line) in original.lines.iter().enumerate() {
        let kept = !removed.contains(&i);
        if kept {
            result.bytes.extend_from_slice(&texts[i]);
            result.bytes.extend_from_slice(&line.eol);
        }
        let Some(new_rows) = inserted.get(&i) else { continue };
        if line.eol.is_empty() && kept {
            result.bytes.extend_from_slice(&eol);
        }
        for (n, row) in new_rows.iter().enumerate() {
            result.bytes.extend_from_slice(row);
            if !line.eol.is_empty() || n + 1 < new_rows.len() {
                result.bytes.extend_from_slice(&eol);
            }
        }
    }
    Ok(result)
}

fn reparse(file: &mut File) -> Result<()> {
    *file = parse(&file.bytes(), &file.name)?;
    Ok(())
}

/// Fails if the new value would not read back as one value.
pub fn set_value(file: &mut File, line: usize, column: usize, value: &[u8]) -> Result<()> {
    let l = file.lines.get(line).filter(|l| column < l.cells.len()).ok_or("no such value")?;
    if value.is_empty() || splits_value(value) || (column == 0 && value[0] == b'*') {
        return Err(format!("\"{}\" is empty or contains a separator or comment mark", latin1(value)));
    }
    let mut values: Vec<Vec<u8>> = (0..l.cells.len()).map(|c| file.value(line, c).to_vec()).collect();
    values[column] = value.to_vec();
    let text = rebuild(l, &values);
    file.lines[line].text = text;
    reparse(file)
}

/// The copy follows the line, without its trailing comment.
pub fn duplicate_line(file: &mut File, line: usize) -> Result<()> {
    let mut copy = file.lines.get(line).filter(|l| !l.cells.is_empty()).ok_or("not a data line")?.clone();
    let last = copy.cells[copy.cells.len() - 1];
    copy.text.truncate(last.offset + last.length);
    if file.lines[line].eol.is_empty() {
        let eol = first_eol(file);
        file.lines[line].eol = eol;
    }
    file.lines.insert(line + 1, copy);
    reparse(file)
}

pub fn delete_line(file: &mut File, line: usize) -> Result<()> {
    if line >= file.lines.len() {
        return Err("no such line".into());
    }
    file.lines.remove(line);
    reparse(file)
}

#[cfg(test)]
mod tests {
    use super::*;

    const CARCOLS: &[u8] = b"# colours\r\ncol\r\n0,0,0\t\t# 0 black\r\nend\r\ncar\r\nalpha, 58,1\r\nend";

    fn replaced(text: &[u8], from: &str, to: &str) -> Vec<u8> {
        let s = latin1(text);
        assert!(s.contains(from), "{from}");
        s.replacen(from, to, 1).chars().map(|c| c as u8).collect()
    }

    #[test]
    fn parse_keeps_bytes_and_sections() {
        let f = parse(CARCOLS, "CARCOLS.DAT").unwrap();
        assert_eq!(f.bytes(), CARCOLS);
        assert_eq!(f.data_lines(), 6);
        assert_eq!(f.lines[2].section, "col");
        assert_eq!(f.value(5, 0), b"alpha");
        let o = parse(b"; header\n* end\nbox,\t20.0\t\t0.99, 1 // note\n", "object.dat").unwrap();
        assert_eq!((o.data_lines(), o.lines[2].cells.len()), (1, 4));
    }

    #[test]
    fn csv_edits_add_and_delete_only_what_changed() {
        let f = parse(CARCOLS, "carcols.dat").unwrap();
        let same = import_csv(&f, &export_csv(&f)).unwrap();
        assert_eq!(same.bytes, CARCOLS);
        assert_eq!(same.changed + same.added + same.deleted, 0);
        let csv = replaced(&export_csv(&f), "3,col,0,0,0", "3,col,0,255,0.0");
        let csv = replaced(&csv, "6,car,alpha,58,1", "6,car,alpha,58,1,7,7\r\n,,audi,1,2");
        let r = import_csv(&f, &csv).unwrap();
        assert_eq!(r.bytes, b"# colours\r\ncol\r\n0,255,0\t\t# 0 black\r\nend\r\ncar\r\nalpha, 58,1,7,7\r\naudi, 1,2\r\nend");
        let d = import_csv(&f, &replaced(&export_csv(&f), "6,car,alpha", "-6,car,alpha")).unwrap();
        assert_eq!(d.bytes, b"# colours\r\ncol\r\n0,0,0\t\t# 0 black\r\nend\r\ncar\r\nend");
    }

    #[test]
    fn spreadsheets_and_bad_input() {
        let f = parse(b"\xA3 KNIFE 1.0\n", "weapon.dat").unwrap();
        let semi = latin1(&export_csv(&f)).replace(',', ";").replace("\u{a3};KNIFE;1.0", "\u{a3};KNIFE;2.5");
        let utf8 = format!("\u{feff}{semi}").into_bytes();
        assert_eq!(import_csv(&f, &utf8).unwrap().bytes, b"\xA3 KNIFE 2.5\n");
        let c = parse(CARCOLS, "carcols.dat").unwrap();
        let bad = replaced(&export_csv(&c), "alpha", "al pha");
        assert!(import_csv(&c, &bad).unwrap_err().contains("separator"));
        assert!(import_csv(&f, &export_csv(&c)).unwrap_err().contains("different version"));
        assert!(parse(b"a\0b", "roadblox.dat").unwrap_err().contains("binary"));
    }

    #[test]
    fn single_edits() {
        let mut f = parse(CARCOLS, "carcols.dat").unwrap();
        set_value(&mut f, 2, 1, b"255").unwrap();
        assert_eq!(f.bytes(), replaced(CARCOLS, "0,0,0", "0,255,0"));
        duplicate_line(&mut f, 2).unwrap();
        assert_eq!((f.lines[3].text.as_slice(), f.lines[3].section.as_str()), (&b"0,255,0"[..], "col"));
        delete_line(&mut f, 3).unwrap();
        assert!(set_value(&mut f, 2, 0, b"*1").is_err());
        let mut last = parse(b"A1\tGARY # x", "gridref.dat").unwrap();
        duplicate_line(&mut last, 0).unwrap();
        assert_eq!(last.bytes(), b"A1\tGARY # x\r\nA1\tGARY");
    }
}
