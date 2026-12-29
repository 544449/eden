//! Armour dye: from the two cosmetic fields of a worn piece to the
//! [`ColorShift`] the compositor bakes into the atlas.
//!
//! A character summary's `pieces[]` element carries three numbers, and only
//! the first of them is geometry:
//!
//! ```text
//! +0x00  u16  compositeId   which item
//! +0x02  u16  color         WHAT COLOUR, in one of two encodings
//! +0x04  u8   material      item material id -- and the encoding selector
//! ```
//!
//! [`item_color_shift`] is the whole of the decode: an identity colour changes
//! nothing; otherwise the shift is computed from `color` and `material` and set
//! as the piece's colour. It takes `material` alone to pick the encoding.
//!
//! # Two encodings, and `material` is the discriminant
//!
//! **`material == 0`: `color` is a packed [`ColorShift`], 16 bits, five
//! fields.** No table is consulted. See [`unpack_shift`].
//!
//! **`material != 0`: `color` is up to four 4-bit dye colour indices**,
//! least-significant nibble first, each looked up in the dye palette
//! ([`ITEM_COLOURS`]) and blended
//! subtractively. See `blend_dyes`.
//!
//! The two encodings have different identities: `color == 0` in dye mode and
//! `color == `[`ITEM_COLOR_IDENTITY`] in packed mode. That is [`is_identity`],
//! and it is the reason [`item_color_shift`] returns `Option`: an identity
//! colour is not a neutral shift applied, it is **no shift applied at all**,
//! and the difference is visible in the plan — a component with no colour takes
//! the plain texture blit, allocates no working texture and issues one blit per
//! rect instead of two (`super::plan::plan_component`).
//!
//! `0xE038` decodes to exactly [`ColorShift::IDENTITY`]; a test checks it.
//!
//! # The palette
//!
//! The palette is [`ITEM_COLOURS`], indexed by material, then colour:
//! **50 materials x 14 colours x 5 bytes** = 3500 bytes. Each entry is the same
//! authored packed form [`ColorShift::decode`] already reads.
//!
//! The 14 colours are the dye colour indices: blue, green, purple, red, yellow,
//! brown, orange, silver, black, gray, white and pink at 2..=13. Index 0 and
//! index 1 are both the neutral packing, which is what "no dye" and the unused
//! slot look like.
//!
//! # The three binary-parsing questions
//!
//! 1. **Minimum input.** The inputs are two integers off an
//!    already-bounds-checked wire, and every value of both is accepted.
//!
//! 2. **Maximum induced allocation: none.** The palette is a fixed
//!    3500-byte constant. [`item_color_shift`] returns a
//!    `Copy` value and allocates nothing. The blend buffer is a fixed
//!    `[_; 4]` array on the stack: a `u16` cannot carry a fifth nibble.
//!
//! 3. **Truncation, unknown version, invalid offset.** There is no version
//!    and no offset. What there is instead is **three inputs with no defined
//!    colour**, and this module answers each:
//!
//!    * a dye index of `14` or `15` in the single-dye fast path: past the
//!      palette's colours. Eden yields `None`.
//!    * `material > 0x31`: clamped to material `1`.
//!    * a multi-nibble colour whose every nibble is `0`, `14` or `15`, e.g.
//!      `0xEE`: no dye to average. Eden yields `None`.
//!
//! # GWCA's `DyeInfo`
//!
//! GWCA's `GameEntities/Item.h` `DyeInfo` names four 4-bit `dye1..dye4` fields and a `DyeColor`
//! enum, and puts a `dye_tint` byte *before* the nibbles in a 3-byte record. The wire has no such
//! byte: it is `{u16 color, u8 material}`, the nibbles are the low half of the `u16`, and the byte
//! after them is the item material id, which is the palette *row* rather than a tint. This module
//! follows the wire.

use std::cell::Cell;
use std::sync::OnceLock;

use super::color::ColorShift;

/// The number of dye colour index values the palette has a column for: 14.
pub const PALETTE_COLOURS: usize = 14;

/// The number of item material id values the palette has a row for: 50.
pub const PALETTE_MATERIALS: usize = 50;

/// The most dyes one `color` word can blend: a `u16` holds four nibbles.
pub const MAX_BLENDED_DYES: usize = 4;

/// The `color` word that means "no recolouring" when `material == 0`.
///
/// It decodes through [`unpack_shift`] to exactly [`ColorShift::IDENTITY`].
pub const ITEM_COLOR_IDENTITY: u16 = 0xE038;

/// The two cosmetic fields of one worn piece, exactly as the wire carries
/// them.
///
/// Plain integers, no [`ColorShift`] — so this stays `Eq` and `Hash`, and so
/// it can cross a crate boundary without dragging float semantics with it.
/// The decode is [`Self::shift`], and it is deliberately not eager: a piece's
/// dye is two numbers until somebody asks for a colour.
///
/// There is **no meaningful `Default`**, and the type does not have one.
/// `{ color: 0, material: 0 }` is not "no dye": material `0` selects the
/// packed encoding, in which `0` is a real and rather dark shift. "No dye" is
/// spelled `Option::<PieceDye>::None` by every caller here.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct PieceDye {
    /// The `color` word of the piece: either four dye colour index nibbles or a
    /// packed [`ColorShift`], per [`Self::material`].
    pub color: u16,
    /// The item material id of the piece — the palette row, **and** the
    /// discriminant that says which encoding [`Self::color`] is in.
    pub material: u8,
}

impl PieceDye {
    /// The recolouring this piece asks for, or `None` for none at all.
    ///
    /// [`item_color_shift`], as a method, because a piece is where the two
    /// fields are found together.
    #[must_use]
    pub fn shift(self) -> Option<ColorShift> {
        item_color_shift(self.color, self.material)
    }
}

/// Whether `color` means "leave this piece alone".
///
/// The identity value is `0` in dye mode and [`ITEM_COLOR_IDENTITY`] in packed
/// mode. **The two are not interchangeable** — `0` in packed mode is a real
/// shift (a dark, low contrast one), and [`ITEM_COLOR_IDENTITY`] in dye mode is
/// a real four-dye blend.
#[must_use]
pub const fn is_identity(color: u16, material: u8) -> bool {
    if material == 0 {
        color == ITEM_COLOR_IDENTITY
    } else {
        color == 0
    }
}

/// The recolouring a worn piece's `(color, material)` pair asks for, or
/// `None` for no recolouring at all.
///
/// This is the decode behind the identity gate. The result goes to **both** of
/// the component's colour slots — so a `Some(shift)` here is
/// `plan_component`'s `colour_a` *and* its `colour_b`, not one of them.
///
/// `None` is returned for an identity colour ([`is_identity`]) and for the
/// three undefined inputs the module docs list. A caller that wants "the
/// neutral shift" rather than "no shift" wants [`ColorShift::IDENTITY`] and
/// should say so; they are different plans.
#[must_use]
pub fn item_color_shift(color: u16, material: u8) -> Option<ColorShift> {
    if is_identity(color, material) {
        return None;
    }
    if material == 0 {
        return Some(unpack_shift(color));
    }
    blend_dyes(color, material)
}

/// The `material == 0` encoding: `color` **is** a [`ColorShift`], packed into
/// 16 bits.
///
/// With these constants:
///
/// ```text
/// lightness  = ((c >>  0) & 0x03) * 0.09999998 + 1.0
/// saturation = ((c >>  2) & 0x1f) * 0.07141935
/// hue        = ((c >>  7) & 0x1f) * 0.2026834      // radians
/// contrast   = ((c >> 12) & 0x03) * 0.25       + 0.5
/// brightness = ((c >> 14) & 0x03) * 0.083333336 - 0.25
/// ```
///
/// `2 + 5 + 5 + 2 + 2 = 16`, with no spare bit, and the hue step is
/// `2*PI / 31` so index 31 is one full turn. The literals are kept as they are:
/// `0.09999998` is one ULP below `0.1f`, and writing `0.1` here would be a
/// different `f32`.
#[must_use]
#[allow(
    clippy::cast_precision_loss,
    reason = "operands are 0..=31, exactly representable in f32"
)]
pub fn unpack_shift(color: u16) -> ColorShift {
    let field = |shift: u32, mask: u16| f32::from((color >> shift) & mask);
    ColorShift {
        brightness: field(14, 0x3) * 0.083_333_336 - 0.25,
        contrast: field(12, 0x3) * 0.25 + 0.5,
        hue: field(7, 0x1f) * 0.202_683_4,
        saturation: field(2, 0x1f) * 0.071_419_35,
        lightness: field(0, 0x3) * 0.099_999_98 + 1.0,
    }
}

/// The dye encoding whatever `material` is: the colour pick asks for material
/// 0's row to colour a swatch. `None` for the inputs `blend_dyes` refuses.
#[must_use]
pub fn dye_color_shift(color: u16, material: u8) -> Option<ColorShift> {
    blend_dyes(color, material)
}

/// The `material != 0` encoding: up to [`MAX_BLENDED_DYES`] dye indices,
/// blended through [`ITEM_COLOURS`].
///
/// `color`'s nibbles are read least-significant first, and a nibble is a dye
/// only when it is in `1..=13`, which rejects `0` (no dye), `14` and `15` (past
/// the palette). The loop stops when the remaining word is zero, so a high zero
/// nibble ends it and a *low* zero nibble merely skips a slot.
///
/// One dye takes a fast path: `color < 0x10` converts that single palette entry
/// directly, which is not the same thing as blending a set of one (the blend
/// re-derives saturation and lightness through HSL and adds `10` to the
/// contrast byte).
fn blend_dyes(color: u16, material: u8) -> Option<ColorShift> {
    // An out-of-range material is material 1.
    let row = if usize::from(material) >= PALETTE_MATERIALS {
        1
    } else {
        usize::from(material)
    };
    let palette = item_colour_table().get(row)?;

    if color < 0x10 {
        // The single-dye fast path takes the index unfiltered; 14 and 15 are
        // past the palette's colours and yield `None`.
        return palette
            .get(usize::from(color))
            .copied()
            .map(ColorShift::decode);
    }

    let mut rgb = [[0u8; 3]; MAX_BLENDED_DYES];
    let mut count = 0usize;
    let mut brightness_sum = 0u32;
    let mut contrast_sum = 0u32;
    let mut word = color;
    loop {
        let index = usize::from(word & 0xF);
        if (1..PALETTE_COLOURS).contains(&index) {
            let packed = *palette.get(index)?;
            // Unreachable rather than clamped: a `u16` has four nibbles and
            // the array has four slots. See `MAX_BLENDED_DYES`.
            *rgb.get_mut(count)? = packed_to_rgb(packed);
            count = count.saturating_add(1);
            brightness_sum = brightness_sum.saturating_add(u32::from(packed[0]));
            contrast_sum = contrast_sum.saturating_add(u32::from(packed[1]));
        }
        word >>= 4;
        if word == 0 {
            break;
        }
    }
    // `0xEE` and friends: every nibble filtered out, nothing to average.
    let divisor = u32::try_from(count).ok()?;
    if divisor == 0 {
        return None;
    }

    let blended = blend_cmy(rgb.get(..count)?);
    // `blended` is `(b, g, r)`.
    let (hue, saturation, lightness) = rgb_to_hsl(
        f32::from(blended[2]) / 255.0,
        f32::from(blended[1]) / 255.0,
        f32::from(blended[0]) / 255.0,
    );

    // The float-to-int rounds, so `9.6` is 10, and the contrast byte is an 8-bit
    // wrapping add.
    #[allow(
        clippy::cast_possible_truncation,
        reason = "each operand is an average of u8s, so at most 255; the add is wrapping on purpose"
    )]
    #[allow(
        clippy::integer_division,
        clippy::arithmetic_side_effects,
        reason = "the client's own integer mean; `divisor` is checked non-zero just above,                   and rounding to a float would change which byte the palette encodes"
    )]
    let repacked = [
        (brightness_sum / divisor) as u8,
        10u8.wrapping_add((contrast_sum / divisor) as u8),
        round_to_byte(hue * 255.0),
        round_to_byte((saturation + 0.1) * 255.0 * 0.25),
        round_to_byte(lightness * 255.0),
    ];
    Some(ColorShift::decode(repacked))
}

/// The dye indices `color` names, low nibble first.
///
/// A convenience over the same nibble walk `blend_dyes` does, for a caller
/// that wants to *show* the dyes rather than apply them. Empty when
/// `material == 0`, because there are no dye indices in that encoding.
#[must_use]
pub fn dye_indices(color: u16, material: u8) -> heapless_dyes::Dyes {
    let mut out = heapless_dyes::Dyes::default();
    if material == 0 {
        return out;
    }
    let mut word = color;
    loop {
        let index = word & 0xF;
        // `PALETTE_COLOURS` is 14 and `index` is one nibble, so both fit a `u8`
        // with room to spare.
        if (1..14).contains(&index) {
            #[allow(clippy::cast_possible_truncation, reason = "a nibble is 0..=15")]
            out.push(index as u8);
        }
        word >>= 4;
        if word == 0 {
            return out;
        }
    }
}

/// A fixed four-slot list of dye indices — no allocation. See
/// [`MAX_BLENDED_DYES`].
pub mod heapless_dyes {
    use super::MAX_BLENDED_DYES;

    /// Up to [`MAX_BLENDED_DYES`] dye colour indices, each in `1..=13`.
    #[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
    pub struct Dyes {
        slots: [u8; MAX_BLENDED_DYES],
        len: u8,
    }

    impl Dyes {
        /// The indices, in the order the `color` word names them.
        #[must_use]
        pub fn as_slice(&self) -> &[u8] {
            self.slots
                .get(..usize::from(self.len))
                .unwrap_or(&self.slots)
        }

        /// Appends an index, silently ignoring anything past the four slots.
        /// Unreachable from a `u16` colour word; see [`MAX_BLENDED_DYES`].
        pub(super) fn push(&mut self, index: u8) {
            if let Some(slot) = self.slots.get_mut(usize::from(self.len)) {
                *slot = index;
                self.len = self.len.saturating_add(1);
            }
        }
    }
}

/// One palette entry as an RGB triple — stored `(b, g, r)`.
///
/// Note what it ignores: the entry's brightness and contrast bytes take no
/// part in the colour. They are averaged separately by the caller.
fn packed_to_rgb(packed: [u8; 5]) -> [u8; 3] {
    let hue = f32::from(packed[2]) / 255.0;
    let saturation = (f32::from(packed[3]) * 0.015_625).min(1.0);
    let lightness = f32::from(packed[4]) / 510.0 + 0.25;
    let (r, g, b) = hsl_to_rgb(hue, saturation, lightness);
    [
        round_to_byte(b * 255.0),
        round_to_byte(g * 255.0),
        round_to_byte(r * 255.0),
    ]
}

/// The CMY colour blend: average the channels' **complements**,
/// then complement back. Subtractive mixing, so two dyes darken.
fn blend_cmy(colors: &[[u8; 3]]) -> [u8; 3] {
    let n = u32::try_from(colors.len()).unwrap_or(u32::MAX).max(1);
    let mut sums = [0u32; 3];
    for c in colors {
        for (sum, channel) in sums.iter_mut().zip(c.iter()) {
            *sum = sum.saturating_add(u32::from(!channel));
        }
    }
    let mut out = [0u8; 3];
    for (slot, sum) in out.iter_mut().zip(sums.iter()) {
        #[allow(
            clippy::cast_possible_truncation,
            clippy::integer_division,
            clippy::arithmetic_side_effects,
            reason = "255 minus an integer mean of u8s is in 0..=255; the mean is                       integer because the client's is, and `n` is clamped to at                       least 1 so the divide cannot trap"
        )]
        {
            *slot = (255u32.saturating_sub(sum / n)).min(255) as u8;
        }
    }
    out
}

/// `x` rounded half away from zero (as `f32::round`), then clamped:
/// `< 1 -> 0`, `> 0xfe -> 0xff`.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "clamped to 0..=255 before the cast; NaN takes the 0 branch"
)]
fn round_to_byte(v: f32) -> u8 {
    let r = v.round();
    // `r < 1.0` is not the negation of `r >= 1.0` for NaN, and NaN must take
    // the zero branch.
    if r.is_nan() || r < 1.0 {
        return 0;
    }
    if r > 254.0 { 255 } else { r as u8 }
}

/// The HSL-to-RGB convert, hue in **turns**, with `0.333333` / `0.666666`
/// constants rather than exact thirds.
fn hsl_to_rgb(hue: f32, saturation: f32, lightness: f32) -> (f32, f32, f32) {
    if saturation == 0.0 {
        return (lightness, lightness, lightness);
    }
    let hi = if lightness < 0.5 {
        lightness * (saturation + 1.0)
    } else {
        (saturation + lightness) - lightness * saturation
    };
    let lo = (lightness + lightness) - hi;
    let channel = |mut t: f32| {
        if t < 0.0 {
            t += 1.0;
        } else if t > 1.0 {
            t -= 1.0;
        }
        let v = if t * 6.0 < 1.0 {
            (hi - lo) * 6.0 * t + lo
        } else if t + t < 1.0 {
            hi
        } else if t * 3.0 < 2.0 {
            (hi - lo) * (0.666_666 - t) * 6.0 + lo
        } else {
            lo
        };
        // Not `clamp`: these two comparisons send NaN to 0, which `clamp`
        // would not.
        #[allow(clippy::manual_clamp, reason = "NaN handling differs from clamp")]
        v.min(1.0).max(0.0)
    };
    (
        channel(hue + 0.333_333),
        channel(hue),
        channel(hue - 0.333_333),
    )
}

/// The RGB-to-HSL convert. Hue comes back in turns, wrapped into
/// `[0, 1]`.
fn rgb_to_hsl(r: f32, g: f32, b: f32) -> (f32, f32, f32) {
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let lightness = f32::midpoint(max, min);
    let delta = max - min;
    if delta == 0.0 {
        return (0.0, 0.0, lightness);
    }
    let denom = if lightness >= 0.5 {
        (2.0 - max) - min
    } else {
        max + min
    };
    let saturation = delta / denom;
    let half = delta * 0.5;
    let dr = ((max - r) / 6.0 + half) / delta;
    let dg = ((max - g) / 6.0 + half) / delta;
    let db = ((max - b) / 6.0 + half) / delta;
    #[allow(
        clippy::float_cmp,
        reason = "the client's own exact comparisons pick which channel is the maximum;                   `max` is one of r, g, b by construction, so equality is bit-identity"
    )]
    let mut hue = if r == max {
        db - dg
    } else if g == max {
        (dr + 0.333_333) - db
    } else {
        (dg + 0.666_666) - dr
    };
    if hue < 0.0 {
        hue += 1.0;
    } else if hue > 1.0 {
        hue -= 1.0;
    }
    (hue, saturation, lightness)
}

/// The palette, `[material][colour]`, each entry the 5-byte
/// packed form [`ColorShift::decode`] reads.
///
/// Rows are materials and columns are colours. Column names are the
/// dye colour indices; column `1` is unused and holds the neutral packing, as column
/// `0` ("no dye") does.
pub type ItemColourTable = [[[u8; 5]; PALETTE_COLOURS]; PALETTE_MATERIALS];

/// One packed entry, its five bytes the low five of `v`, high first.
#[allow(
    clippy::many_single_char_names,
    reason = "five bytes, named by position"
)]
const fn p(v: u64) -> [u8; 5] {
    let [_, _, _, a, b, c, d, e] = v.to_be_bytes();
    [a, b, c, d, e]
}

/// One material's row of packed entries.
#[allow(
    clippy::many_single_char_names,
    reason = "fourteen columns, named by position"
)]
const fn row(e: [u64; PALETTE_COLOURS]) -> [[u8; 5]; PALETTE_COLOURS] {
    let [a, b, c, d, f, g, h, i, j, k, l, m, n, o] = e;
    [
        p(a),
        p(b),
        p(c),
        p(d),
        p(f),
        p(g),
        p(h),
        p(i),
        p(j),
        p(k),
        p(l),
        p(m),
        p(n),
        p(o),
    ]
}

/// The item-colour palette, material-major.
#[rustfmt::skip]
pub const ITEM_COLOURS: ItemColourTable = [
    // Material 0.
    row([
        0x80_4000_4080, 0x80_4000_4080, 0x80_4092_224a, 0x80_405e_1f43, 0x80_40c9_166d,
        0x80_4000_2f47, 0x80_4025_8040, 0x80_400f_1050, 0x80_401b_4159, 0x80_4094_059d,
        0x80_4000_001e, 0x80_4012_026d, 0x9d_401b_00ff, 0xd2_5ffa_50d2,
    ]),
    // Material 1.
    row([
        0x80_4000_4080, 0x80_4000_4080, 0x80_408b_4e62, 0x80_4053_3d45, 0x80_40ae_2f4e,
        0x80_40ed_5c43, 0x80_400b_6780, 0x80_4000_4080, 0x80_4000_795c, 0x9a_6d77_0977,
        0x7b_9da1_0314, 0x80_3122_0e57, 0x80_4000_1fc7, 0x96_41e8_9696,
    ]),
    // Material 2.
    row([
        0x80_4000_4080, 0x80_4000_4080, 0x80_4079_2b48, 0x80_402f_333f, 0x80_40c0_1d3d,
        0x80_40ef_4e1f, 0x80_4009_a151, 0x80_4000_4080, 0x80_4000_7d34, 0x8f_4700_0080,
        0x80_4000_0321, 0x80_4008_2055, 0xa6_4000_00b5, 0xa0_46ed_50aa,
    ]),
    // Material 3.
    row([
        0x80_4000_4080, 0x80_4000_4080, 0x80_408d_4b4b, 0x80_4043_413f, 0x80_40b5_413c,
        0x80_40e6_5a3c, 0x80_4000_4a80, 0x80_3af8_2d31, 0x80_40f8_604a, 0xa1_737f_0967,
        0x55_5096_0014, 0x80_3619_0d53, 0x80_4000_0dd0, 0xac_64e4_5fac,
    ]),
    // Material 4.
    row([
        0x80_4000_4080, 0x80_4000_4080, 0x80_4088_5e59, 0x80_4030_4038, 0x80_40c0_1d6d,
        0x80_40e8_5351, 0x80_3a07_b88b, 0x80_4000_4080, 0x80_40fa_6d74, 0x8f_3d77_0dcb,
        0x80_4000_0d21, 0x80_4008_2055, 0xa6_40fa_10e0, 0xa0_46ed_50aa,
    ]),
    // Material 5.
    row([
        0x80_4000_4080, 0x80_4000_4080, 0x80_4088_84b5, 0x80_4053_3341, 0x80_40ae_344c,
        0x80_40e6_6328, 0x80_400c_51be, 0x80_4000_3843, 0x80_4000_6b55, 0x98_6b79_0ba1,
        0x00_8f00_0100, 0x80_361d_0d8f, 0x80_3800_0bef, 0x9b_64e6_5ab9,
    ]),
    // Material 6.
    row([
        0x80_4000_4080, 0x80_4000_4080, 0x86_4098_3c8f, 0x62_4833_7733, 0x80_40be_2a88,
        0x80_4000_4080, 0x82_4727_9c89, 0x80_4012_2479, 0x80_4018_626d, 0xd4_6d6d_07a6,
        0x86_3c60_0314, 0x80_3831_0980, 0xb1_436d_07e7, 0xaa_64fa_41dc,
    ]),
    // Material 7.
    row([
        0x80_4000_4080, 0x80_4000_4080, 0x80_4a88_1b2f, 0x80_4a28_1d2d, 0x80_5ca6_1442,
        0x80_53e2_2f2b, 0x80_4000_4080, 0x80_48f2_182f, 0x80_57f8_3141, 0x80_5750_058f,
        0x5a_829f_011e, 0x80_3814_1451, 0x80_3d00_10ce, 0x8c_64e4_4bb4,
    ]),
    // Material 8.
    row([
        0x80_4000_4080, 0x80_4000_4080, 0x86_40e7_6986, 0x80_408b_5759, 0x80_4000_4080,
        0x80_403f_7941, 0x80_405c_ac74, 0x80_4053_4841, 0x80_4055_9d4e, 0x91_4cd5_0dba,
        0x70_6300_0328, 0x80_406d_0b63, 0x80_4055_10d7, 0x87_4141_6482,
    ]),
    // Material 9.
    row([
        0x80_4000_4080, 0x80_4000_4080, 0x80_5059_4376, 0x80_4000_4080, 0x80_4074_4877,
        0x80_40b3_6050, 0x80_40d0_8da1, 0x80_40c2_243f, 0x80_40c5_6e6e, 0x9a_5c55_0cbf,
        0x80_5155_031e, 0x80_3ce0_1479, 0x9f_53c5_10f2, 0xc8_69af_64d2,
    ]),
    // Material 10.
    row([
        0x80_4000_4080, 0x80_4000_4080, 0x80_4000_4080, 0x80_40ce_3c51, 0x80_4028_2f67,
        0x80_406d_723d, 0x80_2a89_aa79, 0x80_367f_5c4e, 0x80_367f_8d5e, 0x8d_5300_05ae,
        0x4a_5900_0328, 0x80_2d96_1467, 0x80_3100_0bf6, 0xdc_7364_5fdc,
    ]),
    // Material 11.
    row([
        0x80_4000_4080, 0x80_4000_4080, 0x80_4000_4080, 0x80_40af_4c6d, 0x80_4021_4080,
        0x80_3a60_a155, 0x80_407f_a8c2, 0x80_4072_4c72, 0x80_4073_a38d, 0xc5_8000_00a6,
        0x8d_5e00_0328, 0x80_387a_0680, 0x91_4073_0ef1, 0xa0_415c_a0a0,
    ]),
    // Material 12.
    row([
        0x80_4000_4080, 0x80_4000_4080, 0x80_408b_335e, 0x80_403a_2b57, 0x80_40b7_1b62,
        0x80_40f1_453d, 0x80_400b_5e86, 0x80_4002_2645, 0x80_4000_5180, 0x98_6e88_05b3,
        0x59_6288_0341, 0x80_341f_1062, 0x80_4000_0dfa, 0x96_50ec_50dc,
    ]),
    // Material 13.
    row([
        0x80_4000_4080, 0x80_4000_4080, 0x89_3c82_628b, 0x80_403a_5143, 0x80_40a5_2a55,
        0x80_40e6_6e3a, 0x80_4000_4796, 0x80_3afb_484e, 0x84_3afa_8050, 0x88_4a7d_0eb3,
        0x4a_626d_0328, 0x80_3505_0f4a, 0x80_3a00_07c9, 0xa0_5ad7_55b9,
    ]),
    // Material 14.
    row([
        0x80_4000_4080, 0x80_4000_4080, 0x80_4005_3386, 0x80_40d2_2443, 0x80_404a_1665,
        0x80_407a_384c, 0x84_409b_599d, 0x80_408b_1948, 0x80_408f_4769, 0x82_400e_05a3,
        0x72_6d31_0338, 0x80_28a7_1080, 0x89_458f_05f5, 0xd2_6e78_3cd2,
    ]),
    // Material 15.
    row([
        0x80_4000_4080, 0x80_4000_4080, 0x80_4e84_4350, 0x80_4347_262d, 0x80_40ac_263d,
        0x80_40ef_632b, 0x80_400b_5563, 0x80_4000_333f, 0x80_4000_5970, 0x82_7777_0b5a,
        0x47_7d96_030a, 0x6e_401b_0e53, 0x6e_3a00_099f, 0x78_64ec_5578,
    ]),
    // Material 16.
    row([
        0x80_4000_4080, 0x80_4000_4080, 0x80_4086_4177, 0x80_4048_2f4c, 0x80_40c0_1f53,
        0x80_40ef_554c, 0x80_4009_608f, 0x80_4000_4080, 0x80_4000_6265, 0x9c_6d6e_0799,
        0x69_53a6_0314, 0x80_4012_1463, 0x80_4000_0bff, 0xa5_50eb_7da5,
    ]),
    // Material 17.
    row([
        0x80_4000_4080, 0x80_4000_4080, 0x80_488b_1d45, 0x80_403a_1d2d, 0x80_40a5_213a,
        0x80_40e6_332a, 0x80_4000_4080, 0x80_40fb_192f, 0x80_40f4_3a45, 0x62_6972_0262,
        0x3a_76aa_011e, 0x80_400b_073f, 0x80_4000_0988, 0x82_64e1_3c8c,
    ]),
    // Material 18.
    row([
        0x80_4000_4080, 0x80_4000_4080, 0x80_4098_4080, 0x80_4040_2a62, 0x80_40ba_368b,
        0x80_40f9_5565, 0xa9_400f_7870, 0x80_4000_4080, 0x80_4005_82ae, 0x87_454e_04b5,
        0x64_31aa_0128, 0x80_3812_0b6b, 0x87_2b00_0ecc, 0xaf_50f3_6ebe,
    ]),
    // Material 19.
    row([
        0x80_4000_4080, 0x80_4000_4080, 0x80_408f_3a43, 0x80_404c_263d, 0x80_40c3_2253,
        0x80_40f2_5343, 0x80_400b_69ae, 0x80_4000_4080, 0x80_4000_6d8f, 0xa3_6369_09c3,
        0x57_3669_0328, 0x80_2f1d_10c3, 0x9a_4a00_12f6, 0xbe_69eb_5abe,
    ]),
    // Material 20.
    row([
        0x80_4000_4080, 0x80_4000_4080, 0x80_4ca3_3f7b, 0x80_404a_3f53, 0x80_40ce_346d,
        0x80_4000_4080, 0x80_3d26_9cb5, 0x80_4012_345c, 0x80_4014_7977, 0x91_5588_13e2,
        0x80_40c5_0314, 0x80_3831_0980, 0xd9_7088_05fb, 0xaa_64fa_41dc,
    ]),
    // Material 21.
    row([
        0x80_4000_4080, 0x80_4000_4080, 0x80_409a_2d5a, 0x80_404e_2a51, 0x80_40c9_2d80,
        0x80_4000_4080, 0x80_3a21_57d7, 0x80_4012_1f5c, 0x80_4018_676d, 0xd4_6d6d_07a6,
        0x86_3c60_031e, 0x80_3831_0980, 0xb1_436d_07e7, 0xc8_64fa_3cf0,
    ]),
    // Material 22.
    row([
        0x80_4000_4080, 0x80_4000_4080, 0x80_4088_383d, 0x80_4528_2b2b, 0x80_40a5_2d3c,
        0x80_40e6_5c3a, 0x80_4000_5380, 0x80_40f8_3c31, 0x80_40fa_5e43, 0x80_7759_076e,
        0x64_5099_010a, 0x80_3814_1057, 0x80_40f6_16c0, 0x78_55e4_5578,
    ]),
    // Material 23.
    row([
        0x80_4000_4080, 0x80_4000_4080, 0x80_408d_4c3d, 0x80_4024_5c2f, 0x80_40b5_3669,
        0x80_40ed_803d, 0x80_4009_778d, 0x80_4005_5c3f, 0x80_4004_a357, 0x80_4089_09cc,
        0x64_5099_0114, 0x80_360b_1b5a, 0x84_4000_12fa, 0x8c_80ed_50aa,
    ]),
    // Material 24.
    row([
        0x80_4000_4080, 0x80_4000_4080, 0x80_40eb_6377, 0x80_409c_4070, 0x80_4000_4080,
        0x80_4050_9855, 0x80_406d_949f, 0x80_4061_415e, 0x80_4061_8680, 0xac_62e2_1b92,
        0x70_4c00_0328, 0x80_3a7f_0b77, 0x80_2d00_14e9, 0xaf_414b_91af,
    ]),
    // Material 25.
    row([
        0x80_4000_4080, 0x80_4000_4080, 0x80_40de_5957, 0x80_4089_5955, 0x80_4000_4080,
        0x80_4045_983d, 0x80_405a_9270, 0x80_4051_2d38, 0x80_4051_9f6b, 0x88_70d0_0982,
        0x80_4000_031e, 0x80_387f_0d4d, 0x80_43d0_09d4, 0x96_733c_50a5,
    ]),
    // Material 26.
    row([
        0x80_4000_4080, 0x80_4000_4080, 0x80_40e6_5065, 0x80_4099_3a65, 0x80_4000_4080,
        0x80_404e_a64a, 0x80_4067_9183, 0x80_405e_3f50, 0x80_405e_9a80, 0x86_5ccc_0962,
        0x4c_2f00_0328, 0x80_346e_1065, 0x82_3dcc_09b5, 0x87_464b_9b87,
    ]),
    // Material 27.
    row([
        0x80_4000_4080, 0x80_4000_4080, 0x80_40dd_6962, 0x80_4092_5a48, 0x80_4000_4080,
        0x80_4041_863d, 0x80_405e_a377, 0x80_404e_3143, 0x80_404e_865a, 0x86_5ccc_0988,
        0x4c_4700_0328, 0x80_346e_1065, 0x80_3dcc_09b7, 0x8c_463c_8c8c,
    ]),
    // Material 28.
    row([
        0x80_4000_4080, 0x80_4000_4080, 0x80_40e6_6584, 0x80_4098_706e, 0x80_4000_4080,
        0x80_4147_791f, 0x80_3f66_a379, 0x80_415c_381d, 0x80_415c_b76b, 0x8d_63dc_098f,
        0x80_6e00_031e, 0x80_3872_125c, 0x80_3889_0df0, 0x96_4146_7396,
    ]),
    // Material 29.
    row([
        0x80_4000_4080, 0x80_4000_4080, 0x80_40e6_6584, 0x80_4098_706e, 0x80_4000_4080,
        0x80_4147_791f, 0x80_3f66_a379, 0x80_415c_381d, 0x80_415c_b76b, 0x74_6def_0bb3,
        0x6e_4000_031e, 0x80_3872_125c, 0x80_4033_06eb, 0x7d_4146_6e7d,
    ]),
    // Material 30.
    row([
        0x80_4000_4080, 0x80_4000_4080, 0x80_40e6_6584, 0x80_4098_706e, 0x80_4000_4080,
        0x80_4147_791f, 0x80_3f66_a379, 0x80_415c_381d, 0x80_415c_b76b, 0x80_73d5_09ae,
        0x80_6e00_031e, 0x80_3872_125c, 0x80_405c_09ed, 0x91_6941_4b91,
    ]),
    // Material 31.
    row([
        0x80_4000_4080, 0x80_4000_4080, 0x80_4ce0_5c76, 0x80_40a6_485c, 0x80_4000_4080,
        0x80_404a_7451, 0x80_4067_a594, 0x80_4059_4760, 0x80_4059_9176, 0x89_6559_09ae,
        0x80_3800_031e, 0x80_3872_0e5c, 0x80_2f59_09b8, 0x96_4146_6e96,
    ]),
    // Material 32.
    row([
        0x80_4000_4080, 0x80_4000_4080, 0x80_404a_315a, 0x80_4000_4080, 0x80_4079_2a5c,
        0x80_40a5_4c3d, 0x80_40cc_a86e, 0x80_40c0_284c, 0x80_40c0_5a59, 0xb7_7022_059c,
        0x8f_634c_031e, 0x80_3ce0_1479, 0x86_3dbe_04f6, 0xc8_64a5_5fc8,
    ]),
    // Material 33.
    row([
        0x80_4000_4080, 0x80_4000_4080, 0x80_4050_4a63, 0x80_4000_4080, 0x80_406e_2d6b,
        0x80_40b2_5a53, 0x84_3dc9_9caf, 0x80_40b5_2a60, 0x80_40bc_9694, 0x94_5021_05dd,
        0x80_472d_031e, 0x80_3ce0_0979, 0xaa_4000_05d4, 0xd2_6ca8_82d2,
    ]),
    // Material 34.
    row([
        0x80_4000_4080, 0x80_4000_4080, 0x80_404c_4384, 0x80_4000_4080, 0x80_407d_3172,
        0x80_40a8_5e6d, 0x89_3dc5_aae7, 0x80_40b8_2d7b, 0x88_40b8_6b9f, 0xbc_5a34_09bf,
        0x80_4055_031e, 0x80_3ce0_1479, 0xbc_4cc5_09e9, 0xdc_69a0_6edc,
    ]),
    // Material 35.
    row([
        0x80_4000_4080, 0x80_4000_4080, 0x80_46a0_1e96, 0x80_403a_1d2d, 0x80_46c3_1682,
        0x80_5000_235a, 0x80_3a21_57d7, 0x80_3e16_0f46, 0x8c_4010_3c82, 0x82_50a0_06f0,
        0x6e_41aa_0446, 0x87_430d_03c8, 0xfa_781b_00ff, 0xd0_5afa_2dd0,
    ]),
    // Material 36.
    row([
        0x80_4000_4080, 0x80_4000_4080, 0x80_5aa3_3416, 0x80_5059_2f09, 0x80_40bc_283d,
        0x80_40ef_5716, 0x80_3821_603d, 0x80_400e_2131, 0x80_4014_4e3a, 0x88_40a8_09ae,
        0x92_40b8_0307, 0x74_3c19_09ae, 0x80_4014_14eb, 0xbe_5af5_3cb9,
    ]),
    // Material 37.
    row([
        0x80_4000_4080, 0x80_4000_4080, 0x80_4000_4080, 0x80_40af_4c6d, 0x80_4021_4080,
        0x80_4065_9145, 0x80_4082_a17f, 0x80_3877_472d, 0x80_4877_865c, 0xc5_8000_005a,
        0x8d_5e00_0314, 0x80_387a_066b, 0x91_4073_0eb1, 0xa0_6464_50a5,
    ]),
    // Material 38.
    row([
        0x80_4000_4080, 0x80_4000_4080, 0x80_4096_3d9f, 0x80_4064_50a9, 0x80_40c8_36a9,
        0x80_40fa_409f, 0x80_4028_409c, 0x80_4008_169c, 0x80_4016_469c, 0x80_4096_0d9c,
        0x80_40b4_0880, 0x80_400d_0680, 0x80_4000_00ff, 0x80_40fa_40c8,
    ]),
    // Material 39.
    row([
        0x80_4000_4080, 0x80_4000_4080, 0x80_4092_224a, 0x80_405e_1f43, 0x80_40c9_166d,
        0x80_4000_2f47, 0x80_4025_8040, 0x80_400f_1050, 0x80_401b_4159, 0x80_4094_059d,
        0x80_4000_001e, 0x80_4012_026d, 0x9d_401b_00ff, 0xd2_5ffa_50d2,
    ]),
    // Material 40.
    row([
        0x80_4000_4080, 0x80_4000_4080, 0x80_3cac_1950, 0x87_3c55_145a, 0x8c_37c8_1950,
        0x87_3e06_234b, 0x80_3e23_3ca0, 0x80_3e16_0f46, 0x80_3c19_3278, 0x82_41a0_06c8,
        0x69_37b4_0241, 0x80_3c32_0582, 0x96_320f_04b4, 0xbe_5feb_32d2,
    ]),
    // Material 41.
    row([
        0x80_4000_4080, 0x80_4000_4080, 0x80_40a0_2350, 0x80_403c_1e4b, 0x78_40be_1978,
        0x80_4602_2d4b, 0x82_4118_3296, 0x6e_4110_1e6e, 0x6e_4619_466e, 0x82_469b_07c8,
        0x6e_41aa_0446, 0x80_461e_088c, 0x82_3732_03e6, 0xb9_5ffa_32b9,
    ]),
    // Material 42.
    row([
        0x80_4000_4080, 0x80_4000_4080, 0x80_46a5_126e, 0x80_464e_145f, 0x80_46c3_1682,
        0x80_5000_235a, 0x96_461e_2db4, 0x80_4616_0f5a, 0x80_4612_2d78, 0x80_4b8c_02b6,
        0x80_4bb9_022d, 0x80_4619_06a0, 0x87_4116_04ff, 0xa5_4bfa_23a5,
    ]),
    // Material 43.
    row([
        0x80_4000_4080, 0x80_4000_4080, 0x80_46a0_1e96, 0x80_4b41_195a, 0x80_41b9_19a0,
        0x80_41ff_235a, 0x82_4124_5078, 0x8c_460f_1450, 0x82_3c14_3764, 0x82_50a0_06f0,
        0x80_4baf_0232, 0x87_411e_02a5, 0x82_321e_06f0, 0xaa_41ff_32aa,
    ]),
    // Material 44.
    row([
        0x80_4000_4080, 0x80_4000_4080, 0x91_438a_28c8, 0x80_404b_1e6e, 0x80_3ec3_1bb4,
        0x7d_40fc_3296, 0x94_3e20_4bb4, 0x80_3c0f_0f6e, 0x80_3e15_46be, 0xb4_5a96_05fa,
        0x72_50b4_0350, 0x87_430d_03c8, 0x9b_410d_02fa, 0xd7_64fa_32d7,
    ]),
    // Material 45.
    row([
        0x80_4000_4080, 0x80_4000_4080, 0x89_3c99_3282, 0x89_4050_3250, 0x89_40be_1e50,
        0x80_4002_463c, 0x87_4019_2891, 0x8c_3c16_283c, 0x8c_4014_4155, 0x8c_3c91_08a0,
        0x80_4046_021e, 0x89_3c32_065a, 0x8c_3719_08aa, 0xd2_64fa_46eb,
    ]),
    // Material 46.
    row([
        0x80_4000_4080, 0x80_4000_4080, 0x80_409b_1e6e, 0x80_4050_236e, 0x87_40c3_1482,
        0x80_40fc_3c46, 0x87_401e_4bb4, 0x8c_4012_1e50, 0x8c_4010_3c82, 0xa0_5a8c_04ff,
        0x7d_5a8c_023c, 0x80_3428_0862, 0x96_3c10_08e6, 0xc8_55fa_34d2,
    ]),
    // Material 47.
    row([
        0x80_4000_4080, 0x80_4000_4080, 0x80_409b_28a0, 0x73_4037_3c50, 0x80_3cc8_196c,
        0x80_4000_2878, 0x82_472a_6464, 0x80_4016_1464, 0x80_4020_505a, 0xb4_6c96_02b4,
        0x86_4b28_0314, 0x80_408c_0664, 0x9b_4096_06e6, 0xd2_64fc_3feb,
    ]),
    // Material 48.
    row([
        0x80_4000_4080, 0x80_4000_4080, 0x87_3c9f_1946, 0x87_4050_193c, 0x91_40c8_193c,
        0x80_4000_1e50, 0xa0_3719_2884, 0x82_3714_143c, 0x82_3714_2d46, 0x82_4682_045a,
        0x82_5000_021e, 0x80_3632_0053, 0x8c_2d82_04c8, 0xb9_50fa_3cb9,
    ]),
    // Material 49.
    row([
        0x80_4000_4080, 0x80_4000_4080, 0x82_40a5_0f4b, 0x83_3c4c_1446, 0x80_3cc3_0f50,
        0x82_40ff_223c, 0x91_321e_2d64, 0x91_4012_1341, 0x8c_3c13_285f, 0x8a_41a0_06a0,
        0x79_46c8_0328, 0x80_4623_0491, 0x95_321e_02af, 0xa5_41fa_32a5,
    ]),
];

thread_local! {
    /// A test's made-up palette ([`use_test_item_colours`]), this thread only.
    static TEST_ITEM_COLOURS: Cell<Option<&'static ItemColourTable>> =
        const { Cell::new(None) };
}

/// This thread's test palette, else the shipped one.
fn item_colour_table() -> &'static ItemColourTable {
    TEST_ITEM_COLOURS.get().unwrap_or(&ITEM_COLOURS)
}

/// Makes a made-up palette this thread's: for tests (here and in other
/// crates) that want plain hues. Each dye colour index's name at a plain
/// colour-wheel hue, each material row one brightness step above the one
/// before; not the real values.
#[doc(hidden)]
pub fn use_test_item_colours() {
    static MADE_UP: OnceLock<ItemColourTable> = OnceLock::new();
    TEST_ITEM_COLOURS.set(Some(MADE_UP.get_or_init(made_up_item_colours)));
}

/// [`use_test_item_colours`]'s palette.
fn made_up_item_colours() -> ItemColourTable {
    const NEUTRAL: [u8; 5] = [0x80, 0x40, 0x00, 0x40, 0x80];
    // Hue byte, saturation and lightness for dye colour indices 2..=13: blue,
    // green, purple, red, yellow, brown, orange, silver, black, gray, white
    // and pink.
    const COLOURS: [[u8; 3]; 12] = [
        [0xaa, 0x30, 0x60],
        [0x55, 0x30, 0x60],
        [0xc6, 0x30, 0x60],
        [0x00, 0x30, 0x60],
        [0x2a, 0x30, 0x80],
        [0x15, 0x10, 0x40],
        [0x15, 0x30, 0x60],
        [0x00, 0x00, 0xa0],
        [0x00, 0x00, 0x10],
        [0x00, 0x00, 0x70],
        [0x00, 0x00, 0xf0],
        [0x00, 0x30, 0xc0],
    ];
    let mut table = [[NEUTRAL; PALETTE_COLOURS]; PALETTE_MATERIALS];
    for (brightness, row) in (0x70u8..).zip(table.iter_mut()) {
        for (entry, [hue, saturation, lightness]) in row.iter_mut().skip(2).zip(COLOURS) {
            *entry = [brightness, 0x40, hue, saturation, lightness];
        }
    }
    table
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::indexing_slicing,
        reason = "fixed-size table indexing with constants the same module declares"
    )]

    use super::{
        ITEM_COLOR_IDENTITY, ITEM_COLOURS, PALETTE_COLOURS, PALETTE_MATERIALS, blend_cmy,
        dye_indices, is_identity, item_color_shift, unpack_shift, use_test_item_colours,
    };
    use crate::composite::color::ColorShift;

    /// The red dye colour index, a column of the palette.
    const RED: u16 = 5;

    /// The identity colour word decodes to the neutral shift.
    ///
    /// Every one of [`unpack_shift`]'s five widths, offsets and scales has to be
    /// right.
    ///
    /// Fails on any wrong field width, offset, scale or bias: a 4-bit
    /// saturation reads 14 as 14 rather than as neutral; a hue at bit 6 or 8
    /// picks up a set bit; dropping the `+0.5` on contrast or the `-0.25` on
    /// brightness moves both off neutral.
    ///
    /// The saturation term is `14 * 0.07141935`, which is not exactly `1.0`, so
    /// the tolerance is `1e-3`: far tighter than any wrong field would land.
    #[test]
    fn the_identity_colour_word_decodes_to_the_neutral_shift() {
        let s = unpack_shift(ITEM_COLOR_IDENTITY);
        let n = ColorShift::IDENTITY;
        for (got, want, name) in [
            (s.brightness, n.brightness, "brightness"),
            (s.contrast, n.contrast, "contrast"),
            (s.hue, n.hue, "hue"),
            (s.saturation, n.saturation, "saturation"),
            (s.lightness, n.lightness, "lightness"),
        ] {
            assert!(
                (got - want).abs() < 1e-3,
                "{name}: {got} is not neutral {want}"
            );
        }
    }

    /// An identity colour yields no shift at all, and which value is the
    /// identity depends on the material.
    ///
    /// The cross case is the interesting one: `0` is neutral in dye mode and
    /// a real shift in packed mode, and `0xE038` the other way round. A
    /// decoder that tested one constant for both would fail exactly here.
    #[test]
    fn the_identity_value_follows_the_encoding_and_never_the_other_one() {
        use_test_item_colours();
        assert!(is_identity(0, 1) && item_color_shift(0, 1).is_none());
        assert!(
            is_identity(ITEM_COLOR_IDENTITY, 0)
                && item_color_shift(ITEM_COLOR_IDENTITY, 0).is_none()
        );

        assert!(!is_identity(0, 0), "0 is a real packed shift");
        assert!(item_color_shift(0, 0).is_some());
        assert!(
            !is_identity(ITEM_COLOR_IDENTITY, 1),
            "0xE038 is a real four-dye blend"
        );
        assert!(item_color_shift(ITEM_COLOR_IDENTITY, 1).is_some());
    }

    /// The palette is material-major, each entry's bytes high first, and a dye
    /// decodes through it with no test palette in use. Catches a transposed
    /// table (colours outer), an entry's bytes reversed, or a row dropped.
    #[test]
    fn the_clients_palette_is_material_major() {
        assert_eq!((PALETTE_MATERIALS, PALETTE_COLOURS), (50, 14));
        let neutral = [0x80, 0x40, 0x00, 0x40, 0x80];
        assert_eq!(ITEM_COLOURS[0][0], neutral);
        assert_eq!(ITEM_COLOURS[49][1], neutral);
        assert_eq!(ITEM_COLOURS[0][13], [0xd2, 0x5f, 0xfa, 0x50, 0xd2]);
        assert_eq!(ITEM_COLOURS[1][2], [0x80, 0x40, 0x8b, 0x4e, 0x62]);
        assert_eq!(ITEM_COLOURS[5][10], [0x00, 0x8f, 0x00, 0x01, 0x00]);
        assert_eq!(ITEM_COLOURS[49][13], [0xa5, 0x41, 0xfa, 0x32, 0xa5]);
        assert_eq!(
            item_color_shift(RED, 1),
            Some(ColorShift::decode(ITEM_COLOURS[1][usize::from(RED)]))
        );
        assert_eq!(item_color_shift(0x1234, 0), Some(unpack_shift(0x1234)));
    }

    /// The CMY colour blend is a per-channel **mean**, and the algebra says so:
    /// `255 - (sum of (255 - c)) / n` is `(sum of c) / n` up to where the
    /// integer divide rounds.
    ///
    /// Worth a test precisely because the name says otherwise. "Subtractive
    /// CMY blend" sounds like it should darken, and it does not — two dyes
    /// give the midpoint, so red plus blue is a **mid purple**, not the dark
    /// one a real subtractive mix would give and not the bright magenta an
    /// additive one would. Getting this wrong in either direction changes
    /// every multi-dye armour.
    ///
    /// Fails on multiplying the channels, saturating-adding them, or
    /// complementing only one side. The expectation is a complement mean, which
    /// for `n = 3` differs from a plain average by one.
    #[test]
    fn blending_dyes_is_the_per_channel_mean_with_the_clients_rounding() {
        let red = [0x00u8, 0x00, 0xFF];
        let blue = [0xFFu8, 0x00, 0x00];
        assert_eq!(
            blend_cmy(&[red, blue]),
            [0x80, 0x00, 0x80],
            "the midpoint, not a dark mix and not magenta"
        );

        // One dye blends to itself, and a dye with itself does too.
        assert_eq!(blend_cmy(&[red]), red);
        assert_eq!(blend_cmy(&[red, red]), red);

        // Where the two roundings part: the plain floor-mean of 0, 0 and 4 is
        // 1; the complement-mean is 255 - floor(761 / 3) = 2.
        let mixed = blend_cmy(&[[0x00, 0, 0], [0x00, 0, 0], [0x04, 0, 0]]);
        assert_eq!(mixed[0], 2, "255 - floor((255 + 255 + 251) / 3)");
    }

    /// A colour word naming several dyes reads them low nibble first, and a
    /// nibble past the palette is not a dye.
    #[test]
    fn dye_indices_are_the_nibbles_the_palette_has_a_column_for() {
        assert_eq!(dye_indices(0x0025, 1).as_slice(), &[5, 2]);
        assert_eq!(dye_indices(0x0505, 1).as_slice(), &[5, 5]);
        // 14 and 15 are past PALETTE_COLOURS; 0 is "no dye".
        assert_eq!(dye_indices(0x00F5, 1).as_slice(), &[5]);
        assert_eq!(dye_indices(0x0E05, 1).as_slice(), &[5]);
        // Packed mode has no dye indices at all.
        assert_eq!(dye_indices(0x0025, 0).as_slice(), []);
    }

    /// The three undefined inputs yield `None` rather than a wrong colour or a
    /// panic.
    ///
    /// Fails on indexing the palette with the raw nibble (14 and 15 would run
    /// into the next material's row, and material 49's row off the table), or
    /// on dividing by a zero dye count.
    #[test]
    fn the_inputs_the_client_faults_on_yield_no_shift() {
        use_test_item_colours();
        assert!(
            item_color_shift(14, 1).is_none(),
            "index 14 is past the palette"
        );
        assert!(
            item_color_shift(15, 1).is_none(),
            "index 15 is past the palette"
        );
        assert!(item_color_shift(0x00EE, 1).is_none(), "no nibble is a dye");
        assert!(item_color_shift(0x00FF, 1).is_none(), "no nibble is a dye");
    }

    /// An out-of-range material is material 1.
    #[test]
    fn a_material_past_the_table_is_material_one() {
        use_test_item_colours();
        let clamped = item_color_shift(RED, 250).expect("clamped, not rejected");
        let one = item_color_shift(RED, 1).expect("material 1 has a red");
        assert_eq!(clamped, one);
        assert_ne!(item_color_shift(RED, 49), Some(one), "the rows differ");
    }

    /// The decoder never panics, whatever a server sends in either field.
    mod properties {
        use super::super::{dye_indices, item_color_shift, use_test_item_colours};

        quickcheck::quickcheck! {
            fn qc_item_color_shift_never_panics(color: u16, material: u8) -> bool {
                use_test_item_colours();
                #[allow(
                    clippy::let_underscore_must_use,
                    reason = "the property under test is 'does not panic', not the Option"
                )]
                let _ = item_color_shift(color, material);
                let _ = dye_indices(color, material);
                true
            }

            /// Every dye index a colour word yields is one the palette has a
            /// column for. The bound the array indexing rests on, stated as a
            /// property rather than left to the reader.
            fn qc_dye_indices_are_always_in_range(color: u16, material: u8) -> bool {
                dye_indices(color, material)
                    .as_slice()
                    .iter()
                    .all(|&i| (1..14).contains(&i))
            }
        }
    }
}
