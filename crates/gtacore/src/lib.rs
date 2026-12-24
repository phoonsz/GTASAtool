//! Core library of GTASAtool (formats and shared operations, no UI). Port of core/ (C++).
pub mod archive;
pub mod data;
pub mod identify;
pub mod import;
pub mod model;
pub mod ops;
pub mod par;
pub mod texture;

/// Every failure is a message for the user, as in the C++ code.
pub type Result<T> = std::result::Result<T, String>;

pub(crate) fn rd16(d: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([d[at], d[at + 1]])
}
pub(crate) fn rd32(d: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([d[at], d[at + 1], d[at + 2], d[at + 3]])
}
