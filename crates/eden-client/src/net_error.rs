//! The client's default error format: the text an error dialog shows for an
//! net-error code that has no special case of its own — the character create's
//! rejection dialog for any code but 25 / 29 / 31, among others.
//!
//! [`default_text`] maps each listed code to its string id, everything else to
//! [`DEFAULT_TEXT`]. Two codes compose a text with a nested string (`0x80`:
//! `encode(0x13fd0, 10, [0x13fc6])`; `0xa7`: the encoding `(0x7ab5, 10,
//! [0x7ab4])`); for them [`composite_text`] gives `(outer, inner)`.

/// The switch's default arm: the encoding `(0x4f8)`.
pub const DEFAULT_TEXT: u32 = 0x4f8;
/// The shared arm of several codes: the encoding `(0x4ee)`.
const SHARED_TEXT: u32 = 0x4ee;

/// The default string id for `code`; `None` for the two composed texts
/// ([`composite_text`]).
#[must_use]
pub const fn default_text(code: u32) -> Option<u32> {
    let id = match code {
        3 | 4 | 10 | 0xd | 0xf | 0x10 | 0x13 | 0x14 | 0x18 | 0x28 | 0x2a | 0x2e | 0x30 | 0x32
        | 0x38 | 0x39 | 0x48 | 0x6d | 0x7f | 0xf1 => SHARED_TEXT,
        5 => 0x4ea,
        6 => 0x4e7,
        7 => 0x4e9,
        9 => 0x503,
        0xb => 0x4f1,
        0xc => 0x4e8,
        0x11 => 0x4ff,
        0x1a => 0x4f0,
        0x22 => 0x516,
        0x23 => 0x502,
        0x29 => 0x4f2,
        0x2b => 0x4f3,
        0x2c => 0x4f4,
        0x2d => 0x4f7,
        0x2f => 0x501,
        0x31 => 0x4ef,
        0x3a => 0x1_36f1,
        0x5d => 0x504,
        0x5e => 0x513,
        0x5f => 0x514,
        0x66 => 0x4dc,
        0x67 => 0x4db,
        0x68 => 0x4de,
        0x69 => 0x4df,
        0x6b => 0x4e6,
        0x74 => 0x508,
        0x77 => 0x4e2,
        0x78 => 0x4e0,
        0x79 => 0x4e1,
        0x7a => 0x4e3,
        0x7d => 0x511,
        0x7e => 0x512,
        0x85 => 0x4dd,
        0x8c => 0x51a,
        0x8d => 0x519,
        0xa4 => 0x4eb,
        0xa5 => 0x4ec,
        0xb4 => 0xf14d,
        0xb5 => 0xa3ff,
        0xba => 0xb8fe,
        0xcf => 0xe9a7,
        0xdf => 0x1_3e43,
        0xf7 => 0x1_857b,
        0xfd => 0x1_36f4,
        0x80 | 0xa7 => return None,
        _ => DEFAULT_TEXT,
    };
    Some(id)
}

/// The two composed texts: `(outer, nested)`, the outer taking the nested
/// string as its parameter (the encoding `(outer, 10, [nested])`).
#[must_use]
pub const fn composite_text(code: u32) -> Option<(u32, u32)> {
    match code {
        0x80 => Some((0x1_3fd0, 0x1_3fc6)),
        0xa7 => Some((0x7ab5, 0x7ab4)),
        _ => None,
    }
}
