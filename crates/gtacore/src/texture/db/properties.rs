//! Row properties the texture editor shows as controls.
// Derived from MobileTexDBEditor by rod1onov98, https://github.com/rod1onov98/MobileTexDBEditor
// Copyright (c) 2026 rod1onov98, MIT License: see LICENSE-MobileTexDBEditor in the texture folder.

/// Row properties the editor shows as controls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PropertyKind {
    Flag,
    Number,
}

pub struct PropertySpec {
    pub key: &'static str,
    pub kind: PropertyKind,
    pub choices: &'static [i32],
}

pub(super) const DETAIL: &[i32] = &[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14];

/// Every property the editor knows about. Flags are the keys the game's databases write as key=1 plus mipmode;
/// numbers list the values seen across all 16 .txt files.
pub fn texture_properties() -> &'static [PropertySpec] {
    use PropertyKind::{Flag, Number};
    pub(super) const fn flag(key: &'static str) -> PropertySpec {
        PropertySpec { key, kind: Flag, choices: &[] }
    }
    pub(super) const fn number(key: &'static str, choices: &'static [i32]) -> PropertySpec {
        PropertySpec { key, kind: Number, choices }
    }
    static SPECS: [PropertySpec; 12] = [
        flag("camnorm"),
        flag("decalz"),
        flag("forcez"),
        flag("hassibling"),
        flag("mipmode"),
        flag("noalphatest"),
        flag("streammode"),
        number("alphamode", &[1, 2]),
        number("detailtile", &[20, 25, 30, 40, 50, 60, 70, 100, 120, 160, 250]),
        number("format", &[1, 3, 4, 6, 7, 8]),
        number("hasdetail", DETAIL),
        number("isdetail", DETAIL),
    ];
    &SPECS
}

/// Text to store for a flag: "1" when on, "" (remove) when off, "0" for mipmode when off.
pub fn flag_value_text(key: &str, on: bool) -> &'static str {
    match (on, key) {
        (true, _) => "1",
        (false, "mipmode") => "0",
        _ => "",
    }
}
