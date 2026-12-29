//! The guild capture table (`StoC 282` /
//! `283`): which alliance holds a Cantha town, for the world map's faction
//! fill emblem.
//!
//! | Rule |
//! |---|
//! | `282 Capture` adds one entry: mission, name, tag, faction and cape |
//! | An add after a finalize first empties the table (count and the per-faction counts) |
//! | `283 CaptureFinalize {value, boundary}`: the batch ends; `boundary` is the capture boundary |
//! | The faction fill's emblem is the cape's emblem |
//! | The capture of `m`: the entry for mission `m` (assumed: the first entry for `m`) |

use std::collections::BTreeMap;

/// One entry, as the world map reads it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CaptureEntry {
    /// The faction id.
    pub faction: u8,
    /// The cape's emblem (the emblem file table's index).
    pub emblem: u16,
}

/// The capture table.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CaptureTable {
    entries: BTreeMap<u32, CaptureEntry>,
    finalized: bool,
    boundary: Option<u32>,
}

impl CaptureTable {
    /// `282 Capture`.
    pub fn add(&mut self, mission: u32, entry: CaptureEntry) {
        if self.finalized {
            self.entries.clear();
            self.finalized = false;
        }
        self.entries.entry(mission).or_insert(entry);
    }

    /// `283 CaptureFinalize`.
    pub fn finalize(&mut self, boundary: u32) {
        self.finalized = true;
        self.boundary = Some(boundary);
    }

    /// The capture of `mission`.
    #[must_use]
    pub fn get(&self, mission: u32) -> Option<CaptureEntry> {
        self.entries.get(&mission).copied()
    }

    /// The capture boundary, once a `283` arrived.
    #[must_use]
    pub const fn boundary(&self) -> Option<u32> {
        self.boundary
    }
}

/// The faction fill emblem's texture
/// from the emblem file's image: alpha unpacked, then
/// colour-adjusted (grey; brightness 0.7, 0.9
/// at the hover frame, [`super::icons::EMBLEM_BRIGHTNESS`]). Assumed: the
/// material's texture transform is the emblems' upright turn
/// ([`crate::tabard::portrait`]); the top mip's removal is not modelled.
#[must_use]
pub fn emblem_image(
    mut image: crate::tabard::EmblemImage,
    hovered: bool,
) -> crate::tabard::EmblemImage {
    let [normal, hover] = super::icons::EMBLEM_BRIGHTNESS;
    image.unpack_alpha();
    image.adjust(eden_assets::composite::color::ColorShift {
        brightness: if hovered { hover } else { normal },
        contrast: 1.0,
        hue: 0.0,
        saturation: 0.0,
        lightness: 1.0,
    });
    crate::tabard::portrait(&image)
}

#[cfg(test)]
mod tests {
    use super::{CaptureEntry, CaptureTable, emblem_image};

    /// The emblem's texture is grey (saturation 0) and brighter at the
    /// hover frame; a 1 × 2 image turns upright to 2 × 1. **Fails if** the
    /// colour survives or the hover value is not the brighter.
    #[test]
    fn the_emblem_is_grey_and_brighter_under_the_pointer() {
        let image = || crate::tabard::EmblemImage {
            width: 1,
            height: 2,
            pixels: vec![40, 10, 10, 0xff, 40, 10, 10, 0xff],
        };
        let (normal, hover) = (emblem_image(image(), false), emblem_image(image(), true));
        assert_eq!((normal.width, normal.height), (2, 1));
        let [r, g, b, _] = <[u8; 4]>::try_from(&normal.pixels[..4]).expect("a texel");
        assert!(
            r.abs_diff(g) <= 1 && g.abs_diff(b) <= 1,
            "grey: {r} {g} {b}"
        );
        assert!(
            hover.pixels[0] > normal.pixels[0],
            "brighter at the hover frame"
        );
    }

    /// The capture's batch: adds, a finalize with the boundary, then a new
    /// batch empties the old one first. **Fails if**
    /// a new batch keeps the old entries.
    #[test]
    fn a_new_batch_replaces_the_old_one() {
        let held = |emblem| CaptureEntry { faction: 1, emblem };
        let mut t = CaptureTable::default();
        t.add(10, held(5));
        t.add(11, held(6));
        t.finalize(3);
        assert_eq!(t.get(10), Some(held(5)));
        assert_eq!(t.boundary(), Some(3));
        t.add(11, held(7));
        assert_eq!(t.get(10), None, "the old batch went");
        assert_eq!(t.get(11), Some(held(7)));
    }
}
