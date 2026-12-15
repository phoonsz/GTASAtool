//! Texture database helpers: text rows, byte order.
// Derived from MobileTexDBEditor by rod1onov98, https://github.com/rod1onov98/MobileTexDBEditor
// Copyright (c) 2026 rod1onov98, MIT License: see LICENSE-MobileTexDBEditor in the texture folder.

/// Byte order used by a platform's TOC, DAT record headers and texel data.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Endian {
    #[default]
    Little,
    Big,
}

impl Endian {
    /// The first two bytes of `p` (callers check the length).
    pub fn rd16(self, p: &[u8]) -> u16 {
        let b = [p[0], p[1]];
        match self {
            Endian::Little => u16::from_le_bytes(b),
            Endian::Big => u16::from_be_bytes(b),
        }
    }
    pub fn rd32(self, p: &[u8]) -> u32 {
        let b = [p[0], p[1], p[2], p[3]];
        match self {
            Endian::Little => u32::from_le_bytes(b),
            Endian::Big => u32::from_be_bytes(b),
        }
    }
    pub fn wr16(self, out: &mut Vec<u8>, v: u16) {
        out.extend_from_slice(&match self {
            Endian::Little => v.to_le_bytes(),
            Endian::Big => v.to_be_bytes(),
        });
    }
    pub fn wr32(self, out: &mut Vec<u8>, v: u32) {
        out.extend_from_slice(&match self {
            Endian::Little => v.to_le_bytes(),
            Endian::Big => v.to_be_bytes(),
        });
    }
}

/// PS3 and Xbox 360 databases are big-endian; every other platform tag seen so far is little-endian.
pub fn endian_for_tag(tag: &str) -> Endian {
    if tag.eq_ignore_ascii_case("ps3") || tag == "360" {
        Endian::Big
    } else {
        Endian::Little
    }
}

/// The lines of a database text, without line ends.
pub fn split_lines(bytes: &[u8]) -> Vec<&[u8]> {
    let mut out: Vec<&[u8]> = bytes.split(|&b| b == b'\n').map(|l| l.strip_suffix(b"\r").unwrap_or(l)).collect();
    if bytes.last() == Some(&b'\n') {
        out.pop();
    }
    out
}

pub fn parse_texture_name(line: &str) -> Option<&str> {
    if line.len() < 3 || !line.starts_with('"') {
        return None;
    }
    let name = &line[1..1 + line[1..].find('"')?];
    (!name.is_empty()).then_some(name)
}

fn value_end(line: &str, begin: usize) -> usize {
    line.as_bytes()[begin..].iter().position(|&c| c == b' ' || c == b'\t' || c == b'"').map_or(line.len(), |i| begin + i)
}

pub fn get_property(line: &str, key: &str) -> Option<String> {
    let needle = format!("{key}=");
    let bytes = line.as_bytes();
    let mut from = 0;
    while let Some(found) = line[from..].find(&needle) {
        let pos = from + found;
        let begin = pos + needle.len();
        if pos > 0 && !matches!(bytes[pos - 1], b' ' | b'\t' | b'"') {
            from = begin;
            continue;
        }
        // "key=value with spaces": the whole token is quoted, so the value runs to the closing quote.
        if pos > 0 && bytes[pos - 1] == b'"' {
            let end = line[begin..].find('"').map_or(line.len(), |i| begin + i);
            return Some(line[begin..end].to_string());
        }
        if bytes.get(begin) == Some(&b'"') {
            let end = line[begin + 1..].find('"').map_or(line.len(), |i| begin + 1 + i);
            return Some(line[begin + 1..end].to_string());
        }
        return Some(line[begin..value_end(line, begin)].to_string());
    }
    None
}

pub fn get_int_property(line: &str, key: &str, fallback: i32) -> i32 {
    match get_property(line, key) {
        Some(v) if !v.starts_with('+') => v.parse().unwrap_or(fallback),
        _ => fallback,
    }
}

pub fn remove_property(line: &str, key: &str) -> String {
    let mut line = line.to_string();
    let quoted = format!("\"{key}=");
    if let Some(qp) = line.find(&quoted) {
        if let Some(i) = line[qp + quoted.len()..].find('"') {
            let qe = qp + quoted.len() + i;
            let from = if qp > 0 && line.as_bytes()[qp - 1] == b' ' { qp - 1 } else { qp };
            // The same span the C++ tool removes (length qe - from + 1).
            line.replace_range(from..(qe + 1).min(line.len()), "");
        }
    }
    let needle = format!("{key}=");
    let Some(p) = line.find(&needle) else { return line };
    let mut from = p;
    while from > 0 && line.as_bytes()[from - 1] == b' ' {
        from -= 1;
    }
    let to = value_end(&line, p + needle.len());
    line.replace_range(from..to, "");
    line
}

pub fn set_property(line: &str, key: &str, value: &str) -> String {
    let mut line = line.to_string();
    let needle = format!("{key}=");
    if let Some(p) = line.find(&needle) {
        let begin = p + needle.len();
        let end = value_end(&line, begin);
        line.replace_range(begin..end, value);
        return line;
    }
    if !line.is_empty() && !line.ends_with(' ') {
        line.push(' ');
    }
    line.push_str(&needle);
    line.push_str(value);
    line
}

/// Sets key=value. A missing key is inserted right after `after_key` (so new rows keep the usual
/// "width height png img ..." order); if that key is absent too, it is appended.
pub fn set_property_after(line: &str, key: &str, value: &str, after_key: &str) -> String {
    if get_property(line, key).is_some() {
        return set_property(line, key, value);
    }
    let needle = format!("{after_key}=");
    let Some(p) = line.find(&needle) else { return set_property(line, key, value) };
    let end = value_end(line, p + needle.len());
    let mut out = line.to_string();
    out.insert_str(end, &format!(" {key}={value}"));
    out
}

/// Case-insensitive ASCII compare where digit runs compare by value ("tex2" < "tex10").
pub fn natural_compare(a: &str, b: &str) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    let (a, b) = (a.as_bytes(), b.as_bytes());
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        if a[i].is_ascii_digit() && b[j].is_ascii_digit() {
            let ie = i + a[i..].iter().take_while(|c| c.is_ascii_digit()).count();
            let je = j + b[j..].iter().take_while(|c| c.is_ascii_digit()).count();
            let (mut is, mut js) = (i, j);
            while is + 1 < ie && a[is] == b'0' {
                is += 1; // ignore leading zeros
            }
            while js + 1 < je && b[js] == b'0' {
                js += 1;
            }
            let order = (ie - is).cmp(&(je - js)).then_with(|| a[is..ie].cmp(&b[js..je]));
            if order != Ordering::Equal {
                return order;
            }
            i = ie;
            j = je;
            continue;
        }
        let order = a[i].to_ascii_lowercase().cmp(&b[j].to_ascii_lowercase());
        if order != Ordering::Equal {
            return order;
        }
        i += 1;
        j += 1;
    }
    (i < a.len()).cmp(&(j < b.len()))
}
