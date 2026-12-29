//! A team's tabard as the UI draws it: the tabard frame (the two on the
//! observer game card), from an observed game's team.
//!
//! Each tabard on the card is given a colour and maybe a guild tabard: colour 7
//! and no tabard by default; a team with a cape sends its colour and its
//! `GuildTabard`; one without sends its colour when non-zero. The image is the
//! guild cape's own composite with the team-colour arm
//! (`eden_assets::composite::emblem::render_tabard_frame`), so the card's tabard
//! is a 2D image of the cape texture, not a 3D cape.
//!
//! The team comes from `413`: per team the message has `u32` bits (bit 1: a
//! cape follows), `u32` colour and the seven `GuildTabard` words, which the wire
//! narrows to bytes, a `u16` and a byte ([`TeamTabard::from_observe_team`]).
//!
//! The tables are [`EMBLEM_FILES`] and the team colour shifts ([`COLOUR_SHIFTS`]).

use eden_assets::composite::CompositeRes;
use eden_assets::composite::color::ColorShift;
use eden_assets::composite::emblem;
pub use eden_assets::composite::emblem::{EmblemImage, GuildTabard};
use eden_store::AssetSource;

use crate::maps::mission_map::layers::COLOUR_SHIFTS;

/// The colour of a team that sends none.
pub const DEFAULT_TEAM_COLOUR: u32 = 7;
/// `413` team bits: a cape follows.
const CAPE_BIT: u8 = 1 << 1;
/// The tabard style bit asking for the full-resolution composite.
pub const STYLE_FULL_RES: u32 = 0x2000;

/// The guild emblem file ids, by emblem index.
#[rustfmt::skip]
pub const EMBLEM_FILES: [u32; crate::vendor::guild_tabard::EMBLEMS as usize] = [
    64_335, 64_337, 64_339, 64_341, 64_343, 64_345, 64_347, 64_349, 64_351, 66_688,
    64_355, 64_357, 64_359, 66_689, 64_363, 64_365, 64_367, 64_369, 64_371, 64_373,
    64_375, 66_690, 64_379, 64_381, 64_383, 64_385, 64_387, 64_389, 64_391, 64_393,
    64_395, 64_397, 64_399, 64_401, 64_403, 64_548, 66_691, 66_693, 66_695, 66_697,
    66_699, 66_701, 66_703, 66_705, 67_214, 73_166, 73_168, 73_170, 73_172, 73_174,
    73_176, 73_178, 73_180, 77_991, 77_993, 77_995, 77_997, 77_999, 78_001, 78_003,
    78_005, 78_007, 78_009, 78_011, 90_066, 90_068, 90_070, 90_072, 90_074, 90_076,
    90_078, 90_080, 90_082, 90_084, 130_543, 130_545, 130_547, 130_549, 130_551, 130_553,
    130_555, 130_557, 130_559, 130_561, 220_384, 220_386, 220_388, 220_390, 220_392, 220_394,
    220_396, 220_398, 220_400, 220_402, 220_404, 220_406, 220_408, 220_410, 220_412, 220_414,
    220_416, 222_103, 222_105, 222_107, 222_109, 222_111, 222_113, 222_115, 222_117, 222_119,
    222_121, 222_123, 222_125, 222_127, 222_129, 222_131, 222_133, 222_135, 222_137, 222_139,
    222_141, 222_143, 222_145, 222_147, 222_149, 222_151, 257_672, 257_674, 257_676, 257_678,
    257_680, 257_682, 257_684, 257_686, 257_688, 257_690, 257_692, 257_694, 257_696, 257_698,
    257_700, 257_702, 257_704, 257_706, 257_708, 257_710, 257_712, 257_714, 257_716, 257_718,
    257_720, 275_034, 275_036, 275_038, 275_040, 275_042, 275_044, 275_046, 275_048, 275_050,
    275_052, 275_054, 275_056, 275_058, 275_060, 275_062, 275_064, 275_066, 275_068, 275_070,
    275_072, 275_074, 275_076, 275_078,
];

/// The colour shift of `colour` from the team colour shifts
/// ([`COLOUR_SHIFTS`], entry `colour − 1`): `None` for 0 (the composite then
/// takes the guild's colours), the last record past the end.
#[must_use]
pub fn colour_shift(colour: u32) -> Option<ColorShift> {
    let last = COLOUR_SHIFTS.len();
    let index = usize::try_from(colour).map_or(last, |c| c.min(last));
    COLOUR_SHIFTS.get(index.checked_sub(1)?).copied()
}

/// The guild emblem file ids ([`EMBLEM_FILES`]), or a test's made-up table
/// ([`set_test_emblems`]).
#[must_use]
pub fn emblem_file_ids() -> &'static [u32] {
    TEST_EMBLEMS.get().unwrap_or(&EMBLEM_FILES)
}

thread_local! {
    /// A test's made-up emblem table ([`set_test_emblems`]), this thread only.
    static TEST_EMBLEMS: std::cell::Cell<Option<&'static [u32]>> =
        const { std::cell::Cell::new(None) };
}

/// Makes `table` this thread's emblem table: for tests (here and in
/// `eden-cli`) that install a made-up one.
#[doc(hidden)]
pub fn set_test_emblems(table: &'static [u32]) {
    TEST_EMBLEMS.set(Some(table));
}

/// Makes a made-up emblem table this thread's: for tests (here and in
/// other crates). The full count of file ids
/// ([`crate::vendor::guild_tabard::EMBLEMS`]), numbered 1, 2, …; not the
/// client's values.
#[doc(hidden)]
pub fn use_test_emblems() {
    const COUNT: usize = crate::vendor::guild_tabard::EMBLEMS as usize;
    #[allow(clippy::indexing_slicing, reason = "the loop keeps i below COUNT")]
    static MADE_UP: [u32; COUNT] = {
        let mut ids = [0; COUNT];
        let mut i = 0;
        let mut id = 1;
        while i < COUNT {
            ids[i] = id;
            i += 1;
            id += 1;
        }
        ids
    };
    set_test_emblems(&MADE_UP);
}

/// The emblem texture a guild team's gadget and prop show: the guild's cape
/// composite at full res with the team-colour arm
/// ([`emblem::render_team_emblem`]), its images from `source`. `None` when the
/// background will not load.
#[must_use]
pub fn team_emblem(
    source: &dyn AssetSource,
    colour: u32,
    tabard: &GuildTabard,
) -> Option<EmblemImage> {
    emblem::render_team_emblem(
        colour_shift(colour),
        Some(tabard),
        emblem_file_ids(),
        CompositeRes::Full,
        |file_id| {
            if file_id == 0 {
                return None;
            }
            let image = crate::geometry::load_rgba(source, file_id)?;
            Some(EmblemImage {
                width: image.width,
                height: image.height,
                pixels: image.pixels,
            })
        },
    )
}

/// The team tabard: what a tabard is told to draw.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TeamTabard {
    /// The team colour (the color shift's id; 0: the guild's colours).
    pub colour: u32,
    /// The guild cape, when the team has one.
    pub tabard: Option<GuildTabard>,
}

impl TeamTabard {
    /// The colour and tabard of one `413` team: `bytes[0]` the bits, `bytes[1]`
    /// the colour, `bytes[2..7]`, `word` and `byte` the cape's seven words.
    #[must_use]
    pub fn from_observe_team(bytes: &[u8; 7], word: u16, byte: u8) -> Self {
        let [bits, colour, b0, b1, b2, b3, b4] = bytes.map(u32::from);
        if bits & u32::from(CAPE_BIT) == 0 {
            let colour = if colour == 0 {
                DEFAULT_TEAM_COLOUR
            } else {
                colour
            };
            return Self {
                colour,
                tabard: None,
            };
        }
        Self {
            colour,
            tabard: Some(GuildTabard {
                background_colour: b0,
                pattern_colour: b1,
                emblem_colour: b2,
                background: b3,
                pattern: b4,
                emblem: u32::from(word),
                dye: u32::from(byte),
            }),
        }
    }

    /// The tabard image for a frame of `style`, its files from `source`; `None`
    /// when the background will not load.
    #[must_use]
    pub fn render(&self, source: &dyn AssetSource, style: u32) -> Option<EmblemImage> {
        self.render_with(style, |file_id| {
            let image = crate::geometry::load_rgba(source, file_id)?;
            Some(EmblemImage {
                width: image.width,
                height: image.height,
                pixels: image.pixels,
            })
        })
    }

    /// [`Self::render`] with the source images (level 0, straight RGBA)
    /// from `load`: the UI's own decoded art.
    ///
    /// Assumed: at half res the game uses the next mip; Eden halves level 0 with
    /// a 2 x 2 box.
    pub fn render_with(
        &self,
        style: u32,
        mut load: impl FnMut(u32) -> Option<EmblemImage>,
    ) -> Option<EmblemImage> {
        let res = if style & STYLE_FULL_RES == 0 {
            CompositeRes::Half
        } else {
            CompositeRes::Full
        };
        emblem::render_tabard_frame(
            colour_shift(self.colour),
            self.tabard.as_ref(),
            emblem_file_ids(),
            res,
            |file_id| {
                if file_id == 0 {
                    return None;
                }
                let full = load(file_id)?;
                Some(match res {
                    CompositeRes::Full => full,
                    CompositeRes::Half => halve(&full),
                })
            },
        )
    }

    /// Eden's key for this tabard's UI texture at `style` (an FNV-1a hash in
    /// [`UI_KEY_BASE`]`..`, above every archive file id).
    #[must_use]
    pub fn ui_key(&self, style: u32) -> u32 {
        const FNV_OFFSET: u32 = 0x811c_9dc5;
        const FNV_PRIME: u32 = 0x0100_0193;
        let t = self.tabard.unwrap_or_default();
        let words = [
            self.colour,
            u32::from(self.tabard.is_some()),
            t.background_colour,
            t.pattern_colour,
            t.emblem_colour,
            t.background,
            t.pattern,
            t.emblem,
            t.dye,
            style,
        ];
        let hash = words
            .iter()
            .flat_map(|w| w.to_le_bytes())
            .fold(FNV_OFFSET, |h, b| {
                (h ^ u32::from(b)).wrapping_mul(FNV_PRIME)
            });
        UI_KEY_BASE | (hash & !UI_KEY_BASE)
    }
}

/// [`TeamTabard::ui_key`]'s range: the top nibble set.
pub const UI_KEY_BASE: u32 = 0xF000_0000;

/// The image as the tabard frame shows it: frame point `(x, y)` shows texel
/// `(1 - y, x)`, so the wide cape texture stands upright (its left edge, the
/// swallowtail, at the bottom), drawn in a centred 1: 2 rect.
#[must_use]
pub fn portrait(image: &EmblemImage) -> EmblemImage {
    let (w, h) = (image.height, image.width);
    let len = u64::from(w).saturating_mul(u64::from(h)).saturating_mul(4);
    let mut pixels = Vec::with_capacity(usize::try_from(len).unwrap_or(0));
    for y in 0..h {
        for x in 0..w {
            let (tx, ty) = (image.width.saturating_sub(1).saturating_sub(y), x);
            let at = u64::from(ty)
                .saturating_mul(u64::from(image.width))
                .saturating_add(u64::from(tx))
                .saturating_mul(4);
            let at = usize::try_from(at).unwrap_or(usize::MAX);
            let texel = image
                .pixels
                .get(at..at.saturating_add(4))
                .and_then(|t| <[u8; 4]>::try_from(t).ok())
                .unwrap_or([0; 4]);
            pixels.extend_from_slice(&texel);
        }
    }
    EmblemImage {
        width: w,
        height: h,
        pixels,
    }
}

/// The observe tab's background colour (opaque red), as straight RGBA.
const FACE_BACKGROUND: [u8; 4] = [0xff, 0x00, 0x00, 0xff];
/// The background's brightness step on the party's shift.
const FACE_BACKGROUND_BRIGHTNESS: f32 = -0.3;
/// The emblem's brightness step on the party's shift.
const FACE_EMBLEM_BRIGHTNESS: f32 = 0.6;
/// Two levels dropped: the emblem at a quarter size.
const FACE_EMBLEM_LEVELS_DROPPED: usize = 2;

/// The observe tab's face: two layers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ObserveTabFace {
    /// Layer 0: a solid red texture, 1 x 1, adjusted by the party's shift at
    /// brightness `- 0.3`.
    pub background: EmblemImage,
    /// Layer 1: the guild emblem at a quarter size, its alpha unpacked, adjusted
    /// at brightness `+ 0.6`; `None` without a tabard or an emblem file.
    pub emblem: Option<EmblemImage>,
}

impl ObserveTabFace {
    /// The face's two layers for a party of `colour` (0 → 7) and `tabard`, the
    /// emblem's image through `load` (level 0, straight RGBA).
    pub fn new(
        colour: u32,
        tabard: Option<&GuildTabard>,
        mut load: impl FnMut(u32) -> Option<EmblemImage>,
    ) -> Self {
        let colour = if colour == 0 {
            DEFAULT_TEAM_COLOUR
        } else {
            colour
        };
        let shift = colour_shift(colour).unwrap_or(ColorShift::IDENTITY);
        let step = |b: f32| ColorShift {
            brightness: shift.brightness + b,
            ..shift
        };
        let mut background = EmblemImage {
            width: 1,
            height: 1,
            pixels: FACE_BACKGROUND.to_vec(),
        };
        background.adjust(step(FACE_BACKGROUND_BRIGHTNESS));
        let emblem = tabard
            .and_then(|t| {
                let ids = emblem_file_ids();
                let index = usize::try_from(t.emblem)
                    .ok()
                    .filter(|&i| i < ids.len())
                    .unwrap_or(0);
                ids.get(index).copied()
            })
            .filter(|&id| id != 0)
            .and_then(&mut load)
            .map(|mut image| {
                for _ in 0..FACE_EMBLEM_LEVELS_DROPPED {
                    image = halve(&image);
                }
                image.unpack_alpha();
                image.adjust(step(FACE_EMBLEM_BRIGHTNESS));
                image
            });
        Self { background, emblem }
    }

    /// One image of the face: the emblem over the background by its alpha.
    /// Assumed: the emblem layer is blended by its texture alpha. Without an
    /// emblem, the 1 x 1 background.
    #[must_use]
    pub fn flatten(&self) -> EmblemImage {
        let Some(emblem) = &self.emblem else {
            return self.background.clone();
        };
        let bg = self
            .background
            .pixels
            .get(..4)
            .and_then(|t| <[u8; 4]>::try_from(t).ok())
            .unwrap_or([0; 4]);
        let mut out = emblem.clone();
        for texel in out.pixels.as_chunks_mut::<4>().0 {
            let a = u32::from(texel[3]);
            for (c, b) in texel.iter_mut().zip(bg).take(3) {
                let v = u32::from(*c)
                    .saturating_mul(a)
                    .saturating_add(u32::from(b).saturating_mul(255_u32.saturating_sub(a)));
                let v = v.saturating_add(127).checked_div(255).unwrap_or(0);
                *c = u8::try_from(v).unwrap_or(u8::MAX);
            }
            texel[3] = bg[3];
        }
        out
    }
}

/// A 2 x 2 box down-sample (straight RGBA, each channel averaged, rounded).
fn halve(image: &EmblemImage) -> EmblemImage {
    let (w, h) = ((image.width >> 1).max(1), (image.height >> 1).max(1));
    let src = |x: u32, y: u32| -> [u8; 4] {
        let x = x.min(image.width.saturating_sub(1));
        let y = y.min(image.height.saturating_sub(1));
        let at = u64::from(y)
            .saturating_mul(u64::from(image.width))
            .saturating_add(u64::from(x))
            .saturating_mul(4);
        let at = usize::try_from(at).unwrap_or(usize::MAX);
        image
            .pixels
            .get(at..at.saturating_add(4))
            .and_then(|t| <[u8; 4]>::try_from(t).ok())
            .unwrap_or([0; 4])
    };
    let len = u64::from(w).saturating_mul(u64::from(h)).saturating_mul(4);
    let mut pixels = Vec::with_capacity(usize::try_from(len).unwrap_or(0));
    for y in 0..h {
        for x in 0..w {
            let (x2, y2) = (x.saturating_mul(2), y.saturating_mul(2));
            let quad = [
                src(x2, y2),
                src(x2.saturating_add(1), y2),
                src(x2, y2.saturating_add(1)),
                src(x2.saturating_add(1), y2.saturating_add(1)),
            ];
            let mut sum = [2u32; 4];
            for texel in quad {
                for (s, c) in sum.iter_mut().zip(texel) {
                    *s = s.saturating_add(u32::from(c));
                }
            }
            pixels.extend(sum.map(|s| u8::try_from(s >> 2).unwrap_or(u8::MAX)));
        }
    }
    EmblemImage {
        width: w,
        height: h,
        pixels,
    }
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::unwrap_used,
        clippy::cast_possible_truncation,
        clippy::arithmetic_side_effects,
        clippy::indexing_slicing,
        reason = "test fixtures and a test-only PNG writer"
    )]

    use super::*;

    /// A team without a cape draws its colour, or 7 when it has none; one
    /// with a cape sends its colour as is and the cape's seven words.
    #[test]
    fn the_card_message_from_a_413_team() {
        let plain = TeamTabard::from_observe_team(&[0, 3, 9, 9, 9, 9, 9], 99, 9);
        assert_eq!(
            plain,
            TeamTabard {
                colour: 3,
                tabard: None
            }
        );
        let none = TeamTabard::from_observe_team(&[1, 0, 0, 0, 0, 0, 0], 0, 0);
        assert_eq!(none.colour, DEFAULT_TEAM_COLOUR);
        let caped = TeamTabard::from_observe_team(&[CAPE_BIT, 0, 0x12, 0x34, 0x56, 4, 7], 150, 2);
        assert_eq!(
            caped.colour, 0,
            "a cape keeps colour 0: the guild's colours"
        );
        assert_eq!(
            caped.tabard,
            Some(GuildTabard {
                background_colour: 0x12,
                pattern_colour: 0x34,
                emblem_colour: 0x56,
                background: 4,
                pattern: 7,
                emblem: 150,
                dye: 2,
            })
        );
    }

    /// Colour 0 is no shift (the guild's colours); colours 1..=7 are the
    /// team colour shifts the map markers read too, a colour past 7 the
    /// last; the emblem table has 174 file ids, none 0.
    #[test]
    fn colour_shifts_are_the_team_table_and_emblems_are_all_files() {
        assert_eq!(colour_shift(0), None);
        for (c, shift) in (1..).zip(COLOUR_SHIFTS) {
            assert_eq!(colour_shift(c), Some(shift), "colour {c}");
        }
        assert_eq!(colour_shift(8), Some(COLOUR_SHIFTS[6]));
        assert_eq!(colour_shift(u32::MAX), colour_shift(7));
        assert_eq!(emblem_file_ids().len(), 174);
        assert!(emblem_file_ids().iter().all(|&id| id != 0));
    }

    /// The upright image: frame point `(x, y)` shows texel `(w - 1 - y, x)`;
    /// distinct hashes for distinct tabards, all above the file ids.
    #[test]
    fn portrait_rotates_and_keys_are_distinct() {
        // 2 x 1: texel (0, 0) = 1, texel (1, 0) = 2.
        let wide = EmblemImage {
            width: 2,
            height: 1,
            pixels: vec![1, 1, 1, 1, 2, 2, 2, 2],
        };
        let tall = portrait(&wide);
        assert_eq!((tall.width, tall.height), (1, 2));
        assert_eq!(
            tall.pixels,
            [2, 2, 2, 2, 1, 1, 1, 1],
            "the left edge at the bottom"
        );
        let a = TeamTabard {
            colour: 1,
            tabard: None,
        };
        let b = TeamTabard { colour: 2, ..a };
        assert_ne!(a.ui_key(0), b.ui_key(0));
        assert_ne!(a.ui_key(0), a.ui_key(STYLE_FULL_RES));
        assert!(a.ui_key(0) >= UI_KEY_BASE);
    }

    /// The tab's face: colour 0 is colour 7; the background is red adjusted
    /// at `- 0.3`, the emblem a quarter size, unpacked and adjusted at
    /// `+ 0.6`; no tabard, no emblem layer.
    #[test]
    fn the_observe_tab_face_layers() {
        /// A made-up emblem table.
        static EMBLEMS: [u32; 5] = [101, 102, 103, 104, 105];
        let plain = ObserveTabFace::new(0, None, |_| None);
        let seven = ObserveTabFace::new(DEFAULT_TEAM_COLOUR, None, |_| None);
        assert_eq!(plain, seven);
        assert!(plain.emblem.is_none());
        let mut red = EmblemImage {
            width: 1,
            height: 1,
            pixels: FACE_BACKGROUND.to_vec(),
        };
        let shift = colour_shift(DEFAULT_TEAM_COLOUR).unwrap();
        red.adjust(ColorShift {
            brightness: shift.brightness + FACE_BACKGROUND_BRIGHTNESS,
            ..shift
        });
        assert_eq!(plain.background, red);
        assert_eq!(plain.flatten(), red);

        let tabard = GuildTabard {
            emblem: 3,
            ..GuildTabard::default()
        };
        let missing = ObserveTabFace::new(2, Some(&tabard), |_| None);
        assert!(missing.emblem.is_none(), "no file: no emblem");
        set_test_emblems(&EMBLEMS);
        let mut asked = Vec::new();
        let face = ObserveTabFace::new(2, Some(&tabard), |id| {
            asked.push(id);
            Some(EmblemImage {
                width: 8,
                height: 8,
                pixels: vec![0x40; 8 * 8 * 4],
            })
        });
        assert_eq!(asked, [EMBLEMS[3]]);
        let emblem = face.emblem.as_ref().unwrap();
        assert_eq!((emblem.width, emblem.height), (2, 2), "two levels dropped");
        assert_eq!(
            emblem.pixels[3], 0x80,
            "the 8-bit lower unpack: (a & 0x7f) << 1"
        );
        assert_eq!(face.flatten().pixels[3], 0xff, "the background's alpha");
    }

    /// The box halves each axis and averages each channel.
    #[test]
    fn halve_averages_two_by_two() {
        let image = EmblemImage {
            width: 2,
            height: 2,
            pixels: vec![0, 0, 0, 0, 4, 4, 4, 4, 8, 8, 8, 8, 12, 12, 12, 12],
        };
        let half = halve(&image);
        assert_eq!((half.width, half.height), (1, 1));
        assert_eq!(half.pixels, [6, 6, 6, 6]);
    }
}
