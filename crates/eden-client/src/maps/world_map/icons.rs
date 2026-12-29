//! The world map's location icons: the 58 image lists, the stack of layers each icon is built
//! from, and the mission bits they read.
//!
//! | Rule |
//! |---|
//! | 58 image lists: file id, op, one frame or a sheet, geometry row ([`LOCATION_IMAGES`]); the cell and the sheet are the geometry row's |
//! | The layers: alias (`flags & 0x08000000`) → the alias button; else by the mission's world (0/1/3 → Ch.1, 2 → Ch.2, 4 → Ch.3E, 5 → Ch.3N, other → the error square) |
//! | The error square: every type a chapter has no art for (Ch.1 types 3, 6–9, 14, 16, unknown; Ch.2 3, 4, 8, 11, 14, 16, 17, ≥ 19; Ch.3E all but 1, 2, 5, 9, 10, 13, 18; Ch.3N all but 2, 5, 8, 9, 10, 13), worlds past 5, an unknown alias; a solid 64 × 64 square anchored on its centre, `0xffb000b0`, `0xffff00ff` under the pointer ([`ERROR_LIST`]) |
//! | The alias button: `0x2f4..=0x2f6` → list `45 + (state & 1)` at the hover frame; `0x176`, `0x17f` → list `25 \| (state & 1) << 1` at frame 0, then `26 + 2·(state & 1)` at the hover frame; any other alias → the error square (`alias_button`) |
//! | Types 17 / 18 (Chapter 1): list 47 / 48 (hard 56 / 57), frame = the primary bit (hard mode's in hard mode), not the hover (`completion`) |
//! | `state = ((flags >> 15) & 2) \| (display state == 1)`; bit 1 → list 4/3; bit 0 → the location marker (list 1, per-mission frame, + list 2 blinking when attracting attention) |
//! | The type → list table per chapter; mission icons (type 5, and 6 in Ch.2) from primary/secondary bits (Ch.1) or the medal (Ch.2/3); hard-mode overlays 50–55 |
//! | "Attracting attention" (the blink layer, `flags = 1`) |
//! | The displayed mission type: mission `0x26` → 5 when 116, 117 and 118 each have a primary bit (normal or hard), else 10; worlds 4/5 with mission flag `0x100`, medal 0 and a challenge (id not `0x5b6`) → 10 until that challenge's bit (`StoC 75`); else the declared type ([`displayed_type`]) |
//! | The mission bits: `StoC 148`'s five arrays in order primary, secondary, HM primary, HM secondary, unlocked; `Medal = primary << 1 \| secondary` |
//! | Vanquish (Ch.1 type 2): hard mode only, list 49, frame `bit ? 0 : 1` over `StoC 250`'s words; `hard` is the party's `StoC 446 HardMode` bit (the host's) |
//! | The blink: timers 0/1 fade blinking layers `0.2 → 0.5` (0.2 s) and `0.5 → 0.2` (1.1 s), first due a random `0..1.3` s after the icon starts blinking ([`blink_opacity`]); the start draw is OURS ([`blink_start`]) |
//!
//! | The Cantha faction fill: Chapter 2 types 7, 9, 10, 13 and the missions, when the controlling faction of `m` is not 4: list 14's hover frame, its texture colour-shifted by the faction's colour id, material op 7 flags `0x12`; then the alliance emblem (the capture's emblem file, 24 × 24 at 12, 12, value 0.7 / 0.9 by frame) only with a capture record; the emblem is [`EMBLEM_LIST`], drawn from `super::capture::CaptureTable` (`StoC 282`) |
//! | A Chapter 1 mission's order: secondary sword (10 / 53), primary sword (9 / 52), the shield at the hover frame (7; hard 55 with both bits, else 50), attention (8 / 51): the swords lie behind the shield (`chapter1_mission`) |
//! | A Chapter 2 / 3 mission's order: normal base (16 / 30 / 39), the fill (Chapter 2 only), a piece per medal step, attention; hard mode pushes **no** normal base and puts the helmet (50, 55 past two medals) **last** (`medal_mission`) |
//!
//! Not built: the art switch of the overview style.

// Frame and cell arithmetic over the 58-row table's small constants.
#![allow(
    clippy::arithmetic_side_effects,
    clippy::integer_division,
    clippy::many_single_char_names,
    reason = "sheet / cell sizes ≤ 256 and frame counts ≤ 16"
)]

use std::cell::Cell;
use std::sync::{LazyLock, OnceLock};

use super::ZoneMapData;

/// One image list: its art, a frame's size, the sheet, the frames registered
/// (1 for a one-frame row, else every cell of the sheet), the op, the
/// geometry row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ImageList {
    /// The archive file id.
    pub file: u32,
    /// One frame, texels; also its frame-unit size (sizing takes `cell −
    /// margins`; assumed: the margins are 0).
    pub cell: [u32; 2],
    /// The whole sheet.
    pub sheet: [u32; 2],
    /// Frames registered.
    pub frames: u32,
    /// The texture op.
    pub op: u32,
    /// Its row of [`ImageGeometry`].
    pub geometry: usize,
}

/// The client's location image lists, by list index:
/// `(file id, one frame, texture flags, geometry row, op)`.
#[allow(
    clippy::unreadable_literal,
    reason = "Gw.dat file ids, written as the archive numbers them"
)]
pub const LOCATION_IMAGES: [(u32, bool, u32, usize, u32); 58] = [
    (55410, false, 0x11, 1, 7),
    (79517, false, 0x11, 2, 7),
    (79518, false, 0x15, 2, 4),
    (164508, false, 0x11, 4, 7),
    (164510, false, 0x13, 5, 7),
    (164512, false, 0x11, 0, 7),
    (337393, false, 0x11, 1, 7),
    (175139, false, 0x11, 0, 7),
    (175141, true, 0x15, 0, 4),
    (175143, true, 0x11, 0, 7),
    (175145, true, 0x11, 0, 7),
    (175147, false, 0x11, 1, 7),
    (175149, false, 0x11, 3, 7),
    (175151, false, 0x11, 1, 7),
    (175153, false, 0x13, 6, 7),
    (175155, false, 0x13, 8, 7),
    (175157, false, 0x13, 7, 7),
    (175159, true, 0x13, 7, 4),
    (175161, true, 0x13, 7, 7),
    (175163, true, 0x13, 7, 7),
    (175165, true, 0x13, 7, 7),
    (175167, false, 0x13, 8, 7),
    (175169, false, 0x13, 9, 7),
    (175171, false, 0x13, 7, 7),
    (265592, true, 0x15, 12, 4),
    (265594, true, 0x13, 13, 7),
    (265596, false, 0x13, 13, 4),
    (265594, true, 0x13, 14, 7),
    (265596, false, 0x13, 14, 4),
    (229446, false, 0x13, 11, 7),
    (229448, false, 0x13, 12, 7),
    (229452, true, 0x13, 12, 7),
    (229454, true, 0x13, 12, 7),
    (229456, true, 0x13, 12, 7),
    (229458, false, 0x13, 12, 7),
    (205483, false, 0x13, 15, 7),
    (205485, false, 0x13, 16, 7),
    (275558, false, 0x13, 10, 7),
    (229462, false, 0x13, 11, 7),
    (229464, false, 0x13, 12, 7),
    (229468, true, 0x13, 12, 7),
    (229470, true, 0x13, 12, 7),
    (229472, true, 0x13, 12, 7),
    (205487, false, 0x13, 15, 7),
    (205489, false, 0x13, 16, 7),
    (329775, false, 0x00, 17, 7),
    (329775, false, 0x00, 18, 7),
    (329777, false, 0x00, 19, 7),
    (329776, false, 0x00, 20, 7),
    (284001, false, 0x13, 22, 7),
    (284003, false, 0x13, 21, 7),
    (284005, true, 0x15, 21, 4),
    (284007, true, 0x13, 21, 7),
    (284009, true, 0x13, 21, 7),
    (284011, true, 0x13, 21, 7),
    (284013, false, 0x13, 21, 7),
    (329779, false, 0x00, 19, 7),
    (329778, false, 0x00, 20, 7),
];

/// The image lists, by location image list index ([`LOCATION_IMAGES`]).
static IMAGE_LISTS: LazyLock<Vec<ImageList>> = LazyLock::new(|| {
    LOCATION_IMAGES
        .iter()
        .filter_map(|&(file, one_frame, _, geometry, op)| list(file, one_frame, geometry, op))
        .collect()
});

thread_local! {
    /// A test's made-up lists ([`use_test_image_lists`]), this thread only.
    static TEST_IMAGE_LISTS: Cell<Option<&'static [ImageList]>> = const { Cell::new(None) };
}

/// This thread's test lists, else the client's.
fn image_lists() -> &'static [ImageList] {
    TEST_IMAGE_LISTS
        .get()
        .unwrap_or_else(|| IMAGE_LISTS.as_slice())
}

/// A list on geometry row `geometry`: the row's cell and sheet; one frame,
/// or every cell of the sheet. `None` past the rows.
fn list(file: u32, one_frame: bool, geometry: usize, op: u32) -> Option<ImageList> {
    let g = GEOMETRY.get(geometry)?;
    let cells = |sheet: u32, cell: u32| sheet / cell.max(1);
    Some(ImageList {
        file,
        cell: g.cell,
        sheet: g.sheet,
        frames: if one_frame {
            1
        } else {
            cells(g.sheet[0], g.cell[0]) * cells(g.sheet[1], g.cell[1])
        },
        op,
        geometry,
    })
}

/// Makes made-up lists this thread's: for tests (here and in other crates).
/// Not the client's rows: 58 lists, list `i` on geometry
/// row `i % 23` with every cell a frame, file `1000 + i`, op 7.
#[doc(hidden)]
pub fn use_test_image_lists() {
    static MADE_UP: OnceLock<Vec<ImageList>> = OnceLock::new();
    let made_up = MADE_UP.get_or_init(|| {
        (0..58_u32)
            .zip((0..GEOMETRY.len()).cycle())
            .filter_map(|(i, row)| list(1000 + i, false, row, 7))
            .collect()
    });
    TEST_IMAGE_LISTS.set(Some(made_up));
}

/// One image list's placement in its icon, from the 23-row geometry table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ImageGeometry {
    /// The whole sheet, texels.
    pub sheet: [u32; 2],
    /// One cell, texels.
    pub cell: [u32; 2],
    /// The transparent border, `[left, bottom, right, top]` texels (y up, as
    /// the anchor). The icon is sized `max(cell − (a + b))` over its layers.
    pub margins: [u32; 4],
    /// The cell's point that sits on the icon's centre: each layer is placed at `(W/2 − anchor.x,
    /// H/2 − anchor.y)` at its cell size, so a layer is never stretched to the icon.
    pub anchor: [u32; 2],
}

const fn g(sheet: [u32; 2], cell: u32, margins: [u32; 4], anchor: [u32; 2]) -> ImageGeometry {
    ImageGeometry {
        sheet,
        cell: [cell, cell],
        margins,
        anchor,
    }
}

const S256: [u32; 2] = [256, 128];
const S128: [u32; 2] = [128, 64];
const S64: [u32; 2] = [64, 32];

/// The geometry rows, by row. Assumed: rows 17 and 18 have zero margins.
const GEOMETRY: [ImageGeometry; 23] = [
    g(S256, 128, [40, 27, 40, 27], [64, 64]),
    g(S128, 64, [8, 2, 8, 2], [30, 40]),
    g([128, 128], 32, [2, 0, 2, 0], [16, 2]),
    g(S64, 32, [3, 2, 3, 2], [15, 20]),
    g(S256, 128, [15, 23, 23, 15], [64, 64]),
    g(S128, 64, [10, 10, 10, 10], [32, 32]),
    g(S128, 64, [16, 13, 16, 13], [32, 32]),
    g(S256, 128, [30, 30, 30, 30], [64, 64]),
    g(S256, 128, [28, 22, 28, 22], [64, 64]),
    g(S128, 64, [7, 2, 7, 2], [32, 32]),
    g(S256, 128, [21, 21, 21, 21], [64, 64]),
    g(S256, 128, [23, 16, 23, 16], [64, 64]),
    g(S256, 128, [18, 18, 18, 18], [64, 64]),
    g(S256, 128, [17, 17, 17, 17], [64, 64]),
    g(S128, 64, [8, 8, 8, 8], [32, 32]),
    g(S256, 128, [36, 36, 36, 36], [64, 64]),
    g(S256, 128, [20, 20, 20, 20], [64, 64]),
    g(S128, 64, [0, 0, 0, 0], [32, 32]),
    g(S64, 32, [0, 0, 0, 0], [16, 16]),
    g(S128, 64, [16, 9, 16, 9], [32, 32]),
    g(S128, 64, [12, 12, 12, 12], [32, 32]),
    g(S256, 128, [18, 18, 18, 18], [64, 64]),
    ImageGeometry {
        sheet: [256, 128],
        cell: [256, 64],
        margins: [0, 0, 0, 0],
        anchor: [128, 56],
    },
];

/// One layer of an icon: an image-list frame; the faction fill's background is list 14 with a
/// `tint`; the error square is [`ERROR_LIST`]; the fill's alliance emblem is [`EMBLEM_LIST`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ImageToken {
    /// The location image list index.
    pub list: u32,
    /// The frame within it.
    pub frame: u32,
    /// The layer blinks.
    pub blink: bool,
    /// The colour-shift id the texture is adjusted by (the
    /// faction fill's background), drawn op 7.
    pub tint: Option<u8>,
}

/// The error square has no image list; Eden marks it with this list.
pub const ERROR_LIST: u32 = u32::MAX;
/// The error square: 64 × 64, anchored on its centre (32, 32), no margins.
const ERROR_SIDE: u16 = 64;
const ERROR_ANCHOR: u16 = 32;
/// Its solid material colour, ARGB: `0xffff00ff` at frame 1 (the
/// hover), else `0xffb000b0`.
const ERROR_ARGB: [u32; 2] = [0xffb0_00b0, 0xffff_00ff];

/// The faction fill's emblem: the capture's alliance emblem. It has no image list (its file is the
/// capture's), so Eden marks it with this list.
pub const EMBLEM_LIST: u32 = 0x3a;
/// Its image: 24 × 24, anchored on its centre (12, 12), no margins.
const EMBLEM_SIDE: u16 = 24;
const EMBLEM_ANCHOR: u16 = 12;
/// The emblem's colour adjust: brightness 0.7, 0.9 at
/// the hover frame; saturation 0 (grey).
pub const EMBLEM_BRIGHTNESS: [f32; 2] = [0.7, 0.9];

impl ImageToken {
    /// The list's row; `None` for the error token.
    #[must_use]
    pub fn image(&self) -> Option<&'static ImageList> {
        image_lists().get(usize::try_from(self.list).ok()?)
    }

    /// The error square: solid, no image.
    #[must_use]
    pub const fn is_error(&self) -> bool {
        self.list == ERROR_LIST
    }

    /// The error square's solid colour, straight RGBA by its frame; `None` for any other layer.
    #[must_use]
    pub fn solid(&self) -> Option<[u8; 4]> {
        if !self.is_error() {
            return None;
        }
        let argb = ERROR_ARGB.get(usize::from(self.frame == 1)).copied()?;
        let [a, r, g, b] = argb.to_be_bytes();
        Some([r, g, b, a])
    }

    /// The list's geometry row.
    #[must_use]
    pub fn geometry(&self) -> Option<&'static ImageGeometry> {
        GEOMETRY.get(self.image()?.geometry)
    }

    /// This layer's share of the icon's size, `cell − (a + b)` per axis; `None` for a list with no
    /// art.
    #[must_use]
    pub fn extent(&self) -> Option<[f32; 2]> {
        if self.is_error() {
            return Some([f32::from(ERROR_SIDE); 2]);
        }
        if self.list == EMBLEM_LIST {
            return Some([f32::from(EMBLEM_SIDE); 2]);
        }
        let (i, g) = (self.image()?, self.geometry()?);
        let [l, b, r, t] = g.margins;
        let side = |cell: u32, a: u32, c: u32| cell.saturating_sub(a.saturating_add(c));
        Some([
            f32::from(u16::try_from(side(i.cell[0], l, r)).ok()?),
            f32::from(u16::try_from(side(i.cell[1], b, t)).ok()?),
        ])
    }

    /// This layer's rect `[x0, y0, x1, y1]` (y up) in an icon centred on
    /// `centre`: its cell, its anchor on the centre.
    #[must_use]
    pub fn rect(&self, centre: [f32; 2]) -> Option<[f32; 4]> {
        if self.is_error() {
            let (x0, y0) = (
                centre[0] - f32::from(ERROR_ANCHOR),
                centre[1] - f32::from(ERROR_ANCHOR),
            );
            let side = f32::from(ERROR_SIDE);
            return Some([x0, y0, x0 + side, y0 + side]);
        }
        if self.list == EMBLEM_LIST {
            let (x0, y0) = (
                centre[0] - f32::from(EMBLEM_ANCHOR),
                centre[1] - f32::from(EMBLEM_ANCHOR),
            );
            let side = f32::from(EMBLEM_SIDE);
            return Some([x0, y0, x0 + side, y0 + side]);
        }
        let (i, g) = (self.image()?, self.geometry()?);
        let v = |n: u32| u16::try_from(n).ok().map(f32::from);
        let (x0, y0) = (centre[0] - v(g.anchor[0])?, centre[1] - v(g.anchor[1])?);
        Some([x0, y0, x0 + v(i.cell[0])?, y0 + v(i.cell[1])?])
    }

    /// `[u0, v0, u1, v1]` of the frame on its sheet, row-major.
    #[must_use]
    pub fn uv(&self) -> [f32; 4] {
        // A one-frame list is registered with `extent = cell`: the
        // file is the cell.
        let Some(i) = self.image().filter(|i| i.frames > 1) else {
            return [0.0, 0.0, 1.0, 1.0];
        };
        let cols = (i.sheet[0] / i.cell[0].max(1)).max(1);
        let (cx, cy) = (self.frame % cols, self.frame / cols);
        #[allow(clippy::cast_precision_loss, reason = "texel counts")]
        let f = |v: u32| v as f32;
        let (u0, v0) = (
            f(cx * i.cell[0]) / f(i.sheet[0]),
            f(cy * i.cell[1]) / f(i.sheet[1]),
        );
        [
            u0,
            v0,
            u0 + f(i.cell[0]) / f(i.sheet[0]),
            v0 + f(i.cell[1]) / f(i.sheet[1]),
        ]
    }
}

/// The server's mission bits (`StoC 148`), one bit per mission.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MissionBits {
    /// The primary bits.
    pub primary: Vec<u32>,
    /// The secondary bits.
    pub secondary: Vec<u32>,
    /// The hard-mode primary bits.
    pub hard_primary: Vec<u32>,
    /// The hard-mode secondary bits.
    pub hard_secondary: Vec<u32>,
    /// The unlocked bits.
    pub unlocked: Vec<u32>,
    /// The vanquish bits (`StoC 250`).
    pub vanquish: Vec<u32>,
    /// The completed challenge bits (`StoC 75`), by challenge id.
    pub challenges: Vec<u32>,
}

/// The one mission the displayed type special-cases.
const SPECIAL_MISSION: u32 = 0x26;
/// The three missions it reads for it (word 3, bits 20–22).
const SPECIAL_GATES: [u32; 3] = [116, 117, 118];
/// The challenge field's "no challenge".
const NO_CHALLENGE: u32 = 0x5b6;
/// The mission flag for a challenge-gated type.
const FLAG_CHALLENGE_GATED: u32 = 0x100;
/// The type shown for a gated location.
const GATED_TYPE: u32 = 10;
/// The type shown for mission `0x26` once open.
const OPEN_TYPE: u32 = 5;

/// The displayed mission type:
/// mission `0x26` shows type 5 once each of missions 116, 117 and 118 has
/// its primary bit in normal or hard mode, else 10; a world-4/5 location
/// with mission flag `0x100`, no medal and a challenge (id not `0x5b6`) shows
/// 10 until that challenge is completed; otherwise the declared type.
#[must_use]
pub fn displayed_type(mission: u32, md: &ZoneMapData, bits: &MissionBits) -> u32 {
    if mission == SPECIAL_MISSION {
        let open = SPECIAL_GATES
            .iter()
            .all(|&m| bit(&bits.primary, m) || bit(&bits.hard_primary, m));
        return if open { OPEN_TYPE } else { GATED_TYPE };
    }
    if md.world & !1 == 4
        && md.flags & FLAG_CHALLENGE_GATED != 0
        && bits.medal(mission, false) == 0
        && md.challenge != NO_CHALLENGE
        && !bit(&bits.challenges, md.challenge)
    {
        return GATED_TYPE;
    }
    md.kind
}

/// `bits[m >> 5] >> (m & 31) & 1`, past the end 0.
#[must_use]
pub fn bit(bits: &[u32], m: u32) -> bool {
    usize::try_from(m >> 5)
        .ok()
        .and_then(|i| bits.get(i))
        .is_some_and(|w| (w >> (m & 31)) & 1 != 0)
}

impl MissionBits {
    /// The medal of `m` (normal or hard mode): `primary << 1 | secondary`.
    #[must_use]
    pub fn medal(&self, m: u32, hard: bool) -> u32 {
        let (p, s) = if hard {
            (&self.hard_primary, &self.hard_secondary)
        } else {
            (&self.primary, &self.secondary)
        };
        (u32::from(bit(p, m)) << 1) | u32::from(bit(s, m))
    }

    /// The unlocked flags per mission, for `TagContext::unlocked`.
    #[must_use]
    pub fn unlocked_flags(&self, missions: usize) -> Vec<bool> {
        (0..u32::try_from(missions).unwrap_or(u32::MAX))
            .map(|m| bit(&self.unlocked, m))
            .collect()
    }
}

/// The blink's low opacity.
pub const BLINK_LOW: f32 = 0.2;
/// The blink's high opacity.
pub const BLINK_HIGH: f32 = 0.5;
/// Timer 0's fade, low → high, seconds.
pub const BLINK_RISE: f32 = 0.2;
/// Timer 1's fade, high → low, seconds.
pub const BLINK_FALL: f32 = 1.1;
/// The blink's start delay bound: a random float times `1.3000001`.
pub const BLINK_START_MAX: f32 = 1.300_000_1;

/// A blinking layer's opacity `elapsed` seconds after the icon began to blink, its first timer due
/// at `start`: timer 0 fades every blinking layer `0.2 → 0.5` over 0.2 s and arms timer 1 for 0.2
/// s; timer 1 fades `0.5 → 0.2` over 1.1 s and arms timer 0 for 1.1 s. Before the first timer the
/// layer keeps its opening opacity, [`BLINK_LOW`] (every other layer fades to 1). The fade is
/// linear (`src + (dst − src)·min(t / s, 1)`).
#[must_use]
pub fn blink_opacity(elapsed: f32, start: f32) -> f32 {
    if elapsed < start {
        return BLINK_LOW;
    }
    let t = (elapsed - start) % (BLINK_RISE + BLINK_FALL);
    if t < BLINK_RISE {
        BLINK_LOW + (BLINK_HIGH - BLINK_LOW) * t / BLINK_RISE
    } else {
        BLINK_HIGH - (BLINK_HIGH - BLINK_LOW) * (t - BLINK_RISE) / BLINK_FALL
    }
}

/// The start delay for `mission`'s icon: the client draws a random float;
/// **OURS**: a fixed hash of the mission, so icons stay out of step but a
/// run is reproducible.
#[must_use]
pub fn blink_start(mission: u32) -> f32 {
    let h = mission.wrapping_mul(0x9e37_79b9) >> 8;
    #[allow(clippy::cast_precision_loss, reason = "24 bits")]
    let unit = h as f32 / 16_777_216.0;
    unit * BLINK_START_MAX
}

/// One icon's inputs.
#[derive(Clone, Copy, Debug)]
pub struct IconInputs<'a> {
    /// The mission.
    pub mission: u32,
    /// Its row.
    pub md: &'a ZoneMapData,
    /// The overview style: zoomed out every location is its small marker (list 1, 32 texels) and
    /// zoomed in its full icon.
    pub marker: bool,
    /// The pointer is over the icon.
    pub hover: bool,
    /// The party's hard mode.
    pub hard: bool,
    /// The bits.
    pub bits: &'a MissionBits,
    /// The controlling faction of `m` ([`controlling_faction`]);
    /// [`NO_FACTION`] draws no fill.
    pub faction: u32,
}

/// The "no controlling faction" value (the only value
/// the builders test).
pub const NO_FACTION: u32 = 4;
/// The world whose locations have a controlling faction (Cantha).
const FACTION_WORLD: u32 = 2;
/// The fill's background image list.
pub const FILL_LIST: u32 = 14;

/// The controlling faction of `m`: 4 outside world 2; in world 2 the mission's static
/// faction unless that is 4; then, when its capture value is non-zero, whether the guild
/// capture boundary is below it (0 or 1), else 4. `boundary` is `StoC 283`'s; **OURS**:
/// before one arrived Eden answers 4.
#[must_use]
pub fn controlling_faction(world: u32, faction: u32, capture: u32, boundary: Option<u32>) -> u32 {
    if world != FACTION_WORLD || faction != NO_FACTION {
        return if world == FACTION_WORLD {
            faction
        } else {
            NO_FACTION
        };
    }
    match boundary {
        Some(b) if capture != 0 => u32::from(b < capture),
        _ => NO_FACTION,
    }
}

/// The faction's colour id: 0 → 1,
/// 1 → 2, else 5 — the colour-shift ids.
#[must_use]
pub fn faction_colour(faction: u32) -> u8 {
    match faction {
        0 => 1,
        1 => 2,
        _ => 5,
    }
}

/// The mission flags' alias bit.
const FLAG_ALIAS: u32 = 0x0800_0000;

/// The aliases drawn as one travel button (lists 45 / 46).
const ALIAS_BUTTONS: [u32; 3] = [0x2f4, 0x2f5, 0x2f6];
/// The aliases drawn as a two-layer button (lists 25 + 26, or 27 + 28).
const ALIAS_PAIRS: [u32; 2] = [0x176, 0x17f];
/// The single button: 64 texels; [`ALIAS_BUTTON_OVERVIEW`] is its 32-texel
/// copy for the overview style.
const ALIAS_BUTTON: u32 = 45;
const ALIAS_BUTTON_OVERVIEW: u32 = 46;
/// The pair's back (frame 0) and face (the hover frame): 128 texels;
/// [`ALIAS_PAIR_OVERVIEW`] is the 64-texel copy of both.
const ALIAS_PAIR_BACK: u32 = 25;
const ALIAS_PAIR_FACE: u32 = 26;
/// Added to both pair lists in overview style (`(state & 1) << 1`).
const ALIAS_PAIR_OVERVIEW: u32 = 2;

/// The alias button
/// by the tag's own mission: `0x2f4..=0x2f6` push list
/// `45 + (state & 1)` at the hover frame; `0x176` and `0x17f` push list
/// `25 | (state & 1) << 1` at frame 0, then `26 + 2·(state & 1)` at the
/// hover frame. Any other alias is the error token (kind 2).
fn alias_button(i: &IconInputs<'_>, overview: bool, out: &mut Vec<ImageToken>) {
    if ALIAS_BUTTONS.contains(&i.mission) {
        let list = if overview {
            ALIAS_BUTTON_OVERVIEW
        } else {
            ALIAS_BUTTON
        };
        base(i, list, out);
    } else if ALIAS_PAIRS.contains(&i.mission) {
        let shift = if overview { ALIAS_PAIR_OVERVIEW } else { 0 };
        piece(ALIAS_PAIR_BACK + shift, false, out);
        base(i, ALIAS_PAIR_FACE + shift, out);
    } else {
        error(i, out);
    }
}

/// The error square ([`ERROR_LIST`]) at the hover frame.
fn error(i: &IconInputs<'_>, out: &mut Vec<ImageToken>) {
    base(i, ERROR_LIST, out);
}

/// The icon's layers, bottom first.
#[must_use]
pub fn icon_layers(i: &IconInputs<'_>) -> Vec<ImageToken> {
    let mut out = Vec::new();
    let state = ((i.md.flags >> 15) & 2) | u32::from(i.marker);
    if i.md.flags & FLAG_ALIAS != 0 {
        alias_button(i, state & 1 != 0, &mut out);
        return out;
    }
    let ty = displayed_type(i.mission, i.md, i.bits);
    match i.md.world {
        0 | 1 | 3 => chapter1(i, ty, state, &mut out),
        2 | 4 | 5 if state != 0 => chapter1(i, ty, state, &mut out),
        2 => chapter2(i, ty, &mut out),
        4 => chapter3(i, ty, &mut out, false),
        5 => chapter3(i, ty, &mut out, true),
        // Worlds past 5.
        _ => error(i, &mut out),
    }
    out
}

fn hover(i: &IconInputs<'_>) -> u32 {
    u32::from(i.hover)
}

fn base(i: &IconInputs<'_>, list: u32, out: &mut Vec<ImageToken>) {
    out.push(ImageToken {
        list,
        frame: hover(i),
        blink: false,
        tint: None,
    });
}

/// The faction fill when the location has a controlling faction: the background (list 14, the hover
/// frame, tinted by the faction's colour) and the emblem ([`EMBLEM_LIST`]; its image exists only
/// with a capture record).
fn faction_fill(i: &IconInputs<'_>, out: &mut Vec<ImageToken>) {
    if i.faction == NO_FACTION {
        return;
    }
    out.push(ImageToken {
        list: FILL_LIST,
        frame: hover(i),
        blink: false,
        tint: Some(faction_colour(i.faction)),
    });
    out.push(ImageToken {
        list: EMBLEM_LIST,
        frame: hover(i),
        blink: false,
        tint: None,
    });
}

/// Attracting attention.
#[must_use]
pub fn attracting_attention(i: &IconInputs<'_>) -> bool {
    let (ty, m, b) = (displayed_type(i.mission, i.md, i.bits), i.mission, i.bits);
    match i.md.world {
        0 => ty == 5 && !bit(if i.hard { &b.hard_primary } else { &b.primary }, m),
        2 => (5..=6).contains(&ty) && b.medal(m, i.hard) == 0,
        4 | 5 => ty == 5 && b.medal(m, i.hard) == 0,
        _ => false,
    }
}

/// The location-marker frame ranges `[lo, hi)` by `type − 1`.
const MARKER: [(u32, u32); 19] = [
    (10, 15),
    (0, 0),
    (0, 0),
    (15, 16),
    (0, 5),
    (0, 5),
    (0, 5),
    (0, 0),
    (0, 5),
    (0, 0),
    (0, 0),
    (10, 15),
    (5, 10),
    (0, 0),
    (10, 15),
    (0, 0),
    (0, 0),
    (0, 0),
    (5, 10),
];

fn chapter1(i: &IconInputs<'_>, ty: u32, state: u32, out: &mut Vec<ImageToken>) {
    if state & 2 != 0 {
        base(i, if state & 1 != 0 { 4 } else { 3 }, out);
        return;
    }
    if state & 1 != 0 {
        let Some(&(lo, hi)) = usize::try_from(ty.wrapping_sub(1))
            .ok()
            .and_then(|t| MARKER.get(t))
        else {
            return;
        };
        if hi <= lo {
            return;
        }
        let frame = lo + i.mission % (hi - lo);
        out.push(ImageToken {
            list: 1,
            frame,
            blink: false,
            tint: None,
        });
        if attracting_attention(i) {
            out.push(ImageToken {
                list: 2,
                frame,
                blink: true,
                tint: None,
            });
        }
        return;
    }
    // Type 14 has no case (the error arm).
    match ty {
        1 | 12 | 15 => base(i, 11, out),
        2 => {
            // Vanquish: hard mode only, frame 0 when the bit is set.
            if i.hard {
                out.push(ImageToken {
                    list: 49,
                    frame: u32::from(!bit(&i.bits.vanquish, i.mission)),
                    blink: false,
                    tint: None,
                });
            }
        }
        4 => base(i, 0, out),
        5 => chapter1_mission(i, out),
        10 => base(i, 12, out),
        11 => base(i, 5, out),
        13 => base(i, 13, out),
        17 => completion(i, TYPE_17_LISTS, out),
        18 => completion(i, TYPE_18_LISTS, out),
        19 => base(i, 6, out),
        _ => error(i, out),
    }
}

/// The Chapter 2 builder: the fill
/// follows the base of types 7, 9, 10 and 13, and of a mission (before its
/// pips).
fn chapter2(i: &IconInputs<'_>, ty: u32, out: &mut Vec<ImageToken>) {
    match ty {
        1 | 12 | 15 => base(i, 21, out),
        2 | 18 => chapter1(i, ty, 0, out),
        5 | 6 => medal_mission(i, &CH2_MISSION, true, out),
        7 | 9 => {
            base(i, 15, out);
            faction_fill(i, out);
        }
        10 => {
            base(i, 22, out);
            faction_fill(i, out);
        }
        13 => {
            base(i, 23, out);
            faction_fill(i, out);
        }
        _ => error(i, out),
    }
}

/// Types 17 and 18's `(normal, hard)` lists.
const TYPE_17_LISTS: (u32, u32) = (47, 56);
const TYPE_18_LISTS: (u32, u32) = (48, 57);

/// Types `0x11` / `0x12` in the Chapter 1 builder:
/// one layer (`(normal, hard)` lists) whose frame is the
/// location's primary bit (hard mode's in hard mode), not the hover; no
/// mouse focus.
fn completion(i: &IconInputs<'_>, (normal, hard): (u32, u32), out: &mut Vec<ImageToken>) {
    let (list, bits) = if i.hard {
        (hard, &i.bits.hard_primary)
    } else {
        (normal, &i.bits.primary)
    };
    out.push(ImageToken {
        list,
        frame: u32::from(bit(bits, i.mission)),
        blink: false,
        tint: None,
    });
}

/// One piece or attention layer: frame 0.
fn piece(list: u32, blink: bool, out: &mut Vec<ImageToken>) {
    out.push(ImageToken {
        list,
        frame: 0,
        blink,
        tint: None,
    });
}

/// The mission lists (location image list indices). Chapter 1: the shield,
/// the attention glow, the primary and secondary swords.
const CH1_BASE: u32 = 7;
const CH1_ATTENTION: u32 = 8;
const CH1_PRIMARY: u32 = 9;
const CH1_SECONDARY: u32 = 10;
/// Hard mode, every chapter: the red helmet (55 once complete), the
/// attention glow, the three pieces (Chapter 1: primary, secondary).
const HARD_BASE: u32 = 50;
const HARD_ATTENTION: u32 = 51;
const HARD_PRIMARY: u32 = 52;
const HARD_SECONDARY: u32 = 53;
const HARD_PIECES: [u32; 3] = [HARD_PRIMARY, HARD_SECONDARY, 54];
const HARD_BASE_DONE: u32 = 55;

/// A Chapter 2 or 3 mission's normal-mode lists.
struct MedalLists {
    base: u32,
    pieces: [u32; 3],
    attention: u32,
}

const CH2_MISSION: MedalLists = MedalLists {
    base: 16,
    pieces: [18, 19, 20],
    attention: 17,
};
const CH3E_MISSION: MedalLists = MedalLists {
    base: 30,
    pieces: [31, 32, 33],
    attention: 24,
};
const CH3N_MISSION: MedalLists = MedalLists {
    base: 39,
    pieces: [40, 41, 42],
    attention: 24,
};

/// The Chapter 1 builder's type 5:
/// the secondary sword (10, hard 53), the primary sword (9, hard 52), the
/// base at the hover frame (7; hard 55 with both bits, else 50), then the
/// attention glow (8, hard 51). Tokens stack bottom first, so the swords
/// lie behind the shield.
fn chapter1_mission(i: &IconInputs<'_>, out: &mut Vec<ImageToken>) {
    let (m, b) = (i.mission, i.bits);
    let (p, s) = if i.hard {
        (&b.hard_primary, &b.hard_secondary)
    } else {
        (&b.primary, &b.secondary)
    };
    let (primary, secondary) = (bit(p, m), bit(s, m));
    if secondary {
        piece(
            if i.hard {
                HARD_SECONDARY
            } else {
                CH1_SECONDARY
            },
            false,
            out,
        );
    }
    if primary {
        piece(if i.hard { HARD_PRIMARY } else { CH1_PRIMARY }, false, out);
    }
    let shield = match (i.hard, primary && secondary) {
        (false, _) => CH1_BASE,
        (true, true) => HARD_BASE_DONE,
        (true, false) => HARD_BASE,
    };
    base(i, shield, out);
    if attracting_attention(i) {
        piece(
            if i.hard {
                HARD_ATTENTION
            } else {
                CH1_ATTENTION
            },
            true,
            out,
        );
    }
}

/// A Chapter 2 or 3 mission (the Chapter 2, 3E and 3N builders):
/// normal mode pushes its
/// base at the hover frame; then the faction fill (Chapter 2), a piece per
/// medal step, the attention glow; hard mode pushes no normal base and puts
/// the helmet (50, or 55 past two medals) at the hover frame **last**.
fn medal_mission(i: &IconInputs<'_>, lists: &MedalLists, fill: bool, out: &mut Vec<ImageToken>) {
    let medal = i.bits.medal(i.mission, i.hard);
    if !i.hard {
        base(i, lists.base, out);
    }
    if fill {
        faction_fill(i, out);
    }
    let pieces = if i.hard { HARD_PIECES } else { lists.pieces };
    for (step, list) in (1..).zip(pieces) {
        if medal >= step {
            piece(list, false, out);
        }
    }
    if attracting_attention(i) {
        let attention = if i.hard {
            HARD_ATTENTION
        } else {
            lists.attention
        };
        piece(attention, true, out);
    }
    if i.hard {
        base(i, if medal > 2 { HARD_BASE_DONE } else { HARD_BASE }, out);
    }
}

fn chapter3(i: &IconInputs<'_>, ty: u32, out: &mut Vec<ImageToken>, nightmare: bool) {
    let lists = if nightmare {
        &CH3N_MISSION
    } else {
        &CH3E_MISSION
    };
    match (nightmare, ty) {
        (false, 1) => base(i, 34, out),
        (_, 2) | (false, 18) => chapter1(i, ty, 0, out),
        (_, 5) => medal_mission(i, lists, false, out),
        (true, 8) => base(i, 37, out),
        (false, 9) => base(i, 29, out),
        (true, 9) => base(i, 38, out),
        (false, 10) => base(i, 35, out),
        (true, 10) => base(i, 43, out),
        (false, 13) => base(i, 36, out),
        (true, 13) => base(i, 44, out),
        _ => error(i, out),
    }
}

#[cfg(test)]
#[allow(clippy::float_cmp, reason = "exact quarters")]
mod tests;
