//! Test-only helpers. Compiled out of production builds entirely.
//!
//! The format is a `u16` sequence but the parser takes bytes, so every test
//! writes its fixture as code units and converts here. Keeping the conversion
//! in one place is what stops a test from accidentally asserting against
//! big-endian bytes and "passing" for the wrong reason.

/// Encodes a code-unit sequence as the little-endian bytes the parser reads.
pub(crate) fn le_bytes(units: &[u16]) -> Vec<u8> {
    let mut out = Vec::with_capacity(units.len().saturating_mul(2));
    for unit in units {
        out.extend_from_slice(&unit.to_le_bytes());
    }
    out
}
