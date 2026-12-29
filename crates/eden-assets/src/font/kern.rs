//! Per-glyph kerning data and the font-wide spacing metrics the client derives
//! from the cell height.
//!
//! Everything here is a property of one glyph or one font. The pen that
//! consumes it (the kern pen) is line layout, which lives in a glyph-drawing
//! crate.

use super::codec::Glyph;

/// Horizontal bands a kern profile cuts the cell into.
pub const KERN_BANDS: usize = 4;

/// Coverage at or above which a pixel counts as ink for a kern profile:
/// `(0 + 255) >> 1`.
pub const KERN_THRESHOLD: u8 = 127;

/// Whether the client kerns `ch`: the ASCII letters and the Latin-1 and Latin
/// Extended-A letters, `×` and `÷` included (the font compile's test).
/// Every other glyph gets a blank profile.
pub const fn kerns(ch: char) -> bool {
    matches!(ch as u32, 0x41..=0x5a | 0x61..=0x7a | 0xc0..=0x17f)
}

/// Letter spacing, in pixels, for a cell `cell_height` rows tall:
/// `(y + 23) / 24`. Applied around kerned glyphs only.
pub const fn letter_spacing(cell_height: u16) -> u16 {
    cell_height.div_ceil(24)
}

/// The gap U+0020 and any code point the font lacks advance by, for a cell
/// `cell_height` rows tall: `(y + 3) >> 2`, measured from the rightmost ink so
/// far.
pub const fn space_gap(cell_height: u16) -> u16 {
    cell_height.div_ceil(4)
}

/// One glyph's ink extent per band — the kern glyph.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct KernProfile {
    /// Leftmost ink column per band; `u32::MAX` for a band with no ink (the
    /// client's `0xffffffff`).
    pub left: [u32; KERN_BANDS],
    /// `rightmost − left + 1` per band; 0 for a band with no ink.
    pub width: [u32; KERN_BANDS],
    /// `true` for a compiled profile, `false` for a blank one.
    pub kerned: bool,
}

impl KernProfile {
    /// The kern-glyph blank: the whole bitmap width in every band.
    pub const fn blank(width: u16) -> Self {
        let w = width as u32;
        Self {
            left: [0; KERN_BANDS],
            width: [w; KERN_BANDS],
            kerned: false,
        }
    }

    /// The profile the client builds for `ch`: compiled for a kerned letter,
    /// blank otherwise.
    pub fn for_glyph(ch: char, glyph: &Glyph, cell_height: u16) -> Self {
        if kerns(ch) {
            Self::compile(glyph, cell_height)
        } else {
            Self::blank(glyph.width)
        }
    }

    /// The kern-glyph compile: band `min(3, 4 × (lead + row) / cell_height)`,
    /// ink = coverage ≥ [`KERN_THRESHOLD`].
    ///
    /// A zero `cell_height` is treated as 1 — the client requires a non-zero cell height
    /// non-zero, so the case does not arise from the font table.
    pub fn compile(glyph: &Glyph, cell_height: u16) -> Self {
        let cell = u32::from(cell_height.max(1));
        let mut left = [u32::MAX; KERN_BANDS];
        let mut right = [0u32; KERN_BANDS];
        let width = usize::from(glyph.width).max(1);
        for (row, pixels) in (0u32..).zip(glyph.coverage.chunks(width)) {
            let band = u32::from(glyph.lead)
                .saturating_add(row)
                .saturating_mul(4)
                .checked_div(cell)
                .unwrap_or(0)
                .min(3);
            let band = usize::try_from(band).unwrap_or(KERN_BANDS - 1);
            for (col, &c) in (0u32..).zip(pixels) {
                if c < KERN_THRESHOLD {
                    continue;
                }
                if let (Some(l), Some(r)) = (left.get_mut(band), right.get_mut(band)) {
                    *l = (*l).min(col);
                    *r = (*r).max(col);
                }
            }
        }
        let mut widths = [0u32; KERN_BANDS];
        for ((w, &l), &r) in widths.iter_mut().zip(&left).zip(&right) {
            *w = if r < l {
                0
            } else {
                r.saturating_sub(l).saturating_add(1)
            };
        }
        Self {
            left,
            width: widths,
            kerned: true,
        }
    }
}
