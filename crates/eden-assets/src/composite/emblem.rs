//! The guild cape's texture: the emblem render into blit slot 2
//! ([`TexBlitId::Emblem`]), from a [`GuildTabard`].
//!
//! The steps, each blit at the origin unless stated (blit ops by number):
//!
//! 1. Background: the first texture of background set `tabard[3]`, blitted
//!    with op 0, then tinted by guild colour `tabard[0]`.
//! 2. Pattern `tabard[4]`, when present: a copy of the background takes the
//!    pattern's alpha (op 4), is tinted by guild colour `tabard[1]` and
//!    blitted with op 3.
//! 3. Dye `tabard[6]` (1..=13), when set: the set's second texture is blitted
//!    with op 5, then a copy tinted by dye entry `tabard[6] - 1`, its alpha
//!    unpacked with 1, is blitted with op 3.
//! 4. Emblem `tabard[5]`, when present: at x = `((width * 2 / 12) * 4 - 64) /
//!    scale` (104), blitted with op 5, then tinted by guild colour
//!    `tabard[2]`, alpha unpacked with 1, and blitted with op 3.
//!
//! The tables are the guild background (9 file-id pairs), the guild pattern
//! (32 file ids), the guild emblem (the caller's, read from the exe), the guild
//! colours (high nibble a colour, low nibble a brightness step `/15` between
//! the colour's pair; hue, saturation and lightness from its record,
//! contrast 1) and the 13 dye overlay shifts. An out-of-range index takes entry 0.
//!
//! The alpha unpack: a texel whose alpha has bit 7 set becomes opaque, else
//! `(a & 0x7F) << 1`. Assumed: this is the lower of the two unpacks.
//!
//! With a team colour ([`render_team_emblem`]), its colour-shift record
//! replaces the guild colour of `tabard[0]` on the background and, brightness
//! `- 0.25`, the guild colour of `tabard[1]` on the pattern; the dye and the
//! emblem keep the guild's. With no tabard the background set is 0 and only the
//! background draws. A team colour or a tabard is required. The tabard frame
//! draws this at the res it asks for and then unpacks the alpha
//! ([`render_tabard_frame`]).
//!
//! Not here: half-resolution caching: the loader hands over images at `res`.

use super::color::ColorShift;
use super::exec::{Image, apply};
use super::layout::{CompositeRes, TexBlitId, slot_desc};
use super::plan::BlitOp;

/// `GuildTabard`, 7 x `u32`.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct GuildTabard {
    /// `[0]`: the background's guild colour.
    pub background_colour: u32,
    /// `[1]`: the pattern's guild colour.
    pub pattern_colour: u32,
    /// `[2]`: the emblem's guild colour.
    pub emblem_colour: u32,
    /// `[3]`: the background set, `< 9`.
    pub background: u32,
    /// `[4]`: the pattern, `< 32`.
    pub pattern: u32,
    /// `[5]`: the emblem, `< 174`.
    pub emblem: u32,
    /// `[6]`: the dye overlay, `1..=13`; `0` none.
    pub dye: u32,
}

/// Each background set's two file ids: the base image, then the dye overlay.
pub const GUILD_BACKGROUNDS: [[u32; 2]; 9] = [
    [90_043, 170_907],
    [90_045, 170_909],
    [90_047, 170_911],
    [90_049, 170_913],
    [90_051, 170_915],
    [90_053, 170_917],
    [91_634, 170_919],
    [91_636, 170_921],
    [91_638, 170_923],
];

/// Each pattern's file id, by pattern.
pub const GUILD_PATTERNS: [u32; 32] = [
    64_405, 64_407, 65_794, 64_411, 91_468, 91_469, 65_835, 91_470, // 0..8
    91_471, 91_472, 64_425, 91_473, 91_474, 91_475, 64_433, 65_839, // 8..16
    91_476, 91_477, 64_441, 91_478, 91_479, 64_447, 91_480, 91_481, // 16..24
    64_453, 64_455, 91_482, 91_640, 91_642, 91_644, 91_646, 91_648, // 24..32
];

/// Guild colours.
const GUILD_COLOURS: usize = 16;

/// One guild colour: the brightness at step 0 and at step 15, then the hue,
/// saturation and lightness every step shares.
#[derive(Clone, Copy, Debug)]
struct GuildColourRow {
    dark: f32,
    light: f32,
    hue: f32,
    saturation: f32,
    lightness: f32,
}

/// A [`GuildColourRow`] from the five floats' bits.
const fn colour_row(
    dark: u32,
    light: u32,
    hue: u32,
    saturation: u32,
    lightness: u32,
) -> GuildColourRow {
    GuildColourRow {
        dark: f32::from_bits(dark),
        light: f32::from_bits(light),
        hue: f32::from_bits(hue),
        saturation: f32::from_bits(saturation),
        lightness: f32::from_bits(lightness),
    }
}

/// The guild colours, by colour (the high nibble of a packed colour).
#[rustfmt::skip]
const GUILD_COLOUR_ROWS: [GuildColourRow; GUILD_COLOURS] = [
    //         dark        light       hue         saturation  lightness
    colour_row(0xbecc_cccd, 0x3ecc_cccd, 0x0000_0000, 0x3f80_0000, 0x3f80_0000),
    colour_row(0xbdcc_cccd, 0x3e99_999a, 0x3f19_999a, 0x3f80_0000, 0x3f80_0000),
    colour_row(0xbe19_999a, 0x3e99_999a, 0x3f3a_e148, 0x3f4c_cccd, 0x3f33_3333),
    colour_row(0xbdcc_cccd, 0x3f33_3333, 0x3f75_c28f, 0x3f80_0000, 0x3f00_0000),
    colour_row(0xbf80_0000, 0x3dcc_cccd, 0x3fb4_7ae1, 0x3f80_0000, 0x3e4c_cccd),
    colour_row(0xbdcc_cccd, 0x3e99_999a, 0x3fe6_6666, 0x3f19_999a, 0x3f80_0000),
    colour_row(0x3dcc_cccd, 0x3f00_0000, 0x3f66_6666, 0x3f80_0000, 0x3f80_0000),
    colour_row(0xbdcc_cccd, 0x3eb3_3333, 0x4031_eb85, 0x3f4c_cccd, 0x3f4c_cccd),
    colour_row(0xbe99_999a, 0x3e99_999a, 0x4085_1eb8, 0x3f80_0000, 0x3f80_0000),
    colour_row(0xbf00_0000, 0x0000_0000, 0x4075_c28f, 0x3f66_6666, 0x3f4c_cccd),
    colour_row(0xbdcc_cccd, 0x3f19_999a, 0x405a_e148, 0x3f80_0000, 0x3f80_0000),
    colour_row(0xbe99_999a, 0x3e99_999a, 0x40aa_3d71, 0x3f4c_cccd, 0x3ecc_cccd),
    colour_row(0xbdcc_cccd, 0x3f00_0000, 0x409a_8f5c, 0x3f4c_cccd, 0x3f30_a3d7),
    colour_row(0xbecc_cccd, 0x3f33_3333, 0x40b1_999a, 0x3f80_0000, 0x3e19_999a),
    colour_row(0xbd4c_cccd, 0x3f00_0000, 0x40bc_cccd, 0x3f4c_cccd, 0x3f19_999a),
    colour_row(0xbe4c_cccd, 0x3f19_999a, 0x0000_0000, 0x0000_0000, 0x3f80_0000),
];

/// A dye overlay's [`ColorShift`] from the five floats' bits, in field order.
const fn dye_row(
    brightness: u32,
    contrast: u32,
    hue: u32,
    saturation: u32,
    lightness: u32,
) -> ColorShift {
    ColorShift {
        brightness: f32::from_bits(brightness),
        contrast: f32::from_bits(contrast),
        hue: f32::from_bits(hue),
        saturation: f32::from_bits(saturation),
        lightness: f32::from_bits(lightness),
    }
}

/// The dye overlays' shifts, by `tabard[6] - 1`.
#[rustfmt::skip]
const DYES: [ColorShift; 13] = [
    //      brightness  contrast    hue         saturation  lightness
    dye_row(0x3e19_999a, 0x3f19_999a, 0x0000_0000, 0x0000_0000, 0x3f80_0000),
    dye_row(0x3e19_999a, 0x3f80_0000, 0x3f4c_cccd, 0x3f26_6666, 0x3f80_0000),
    dye_row(0x3e19_999a, 0x3f80_0000, 0x3f19_999a, 0x3f66_6666, 0x3ecc_cccd),
    dye_row(0x3e19_999a, 0x3f66_6666, 0x0000_0000, 0x3f66_6666, 0x3eb3_3333),
    dye_row(0x3e19_999a, 0x3f80_0000, 0x4073_3333, 0x3f4c_cccd, 0x3f00_0000),
    dye_row(0x3e19_999a, 0x3f4c_cccd, 0x400c_cccd, 0x3f19_999a, 0x3f33_3333),
    dye_row(0x3e19_999a, 0x3f00_0000, 0x40a0_0000, 0x3f80_0000, 0x3e4c_cccd),
    dye_row(0x3e19_999a, 0x3f80_0000, 0x3f00_0000, 0x3f4c_cccd, 0x3f33_3333),
    dye_row(0x3e19_999a, 0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000),
    dye_row(0x3e99_999a, 0x3f4c_cccd, 0x0000_0000, 0x0000_0000, 0x3f80_0000),
    dye_row(0x3e19_999a, 0x3f80_0000, 0x40b9_999a, 0x3f33_3333, 0x3f19_999a),
    dye_row(0x3e99_999a, 0x3f80_0000, 0x0000_0000, 0x0000_0000, 0x3f80_0000),
    dye_row(0x3f66_6666, 0x3f80_0000, 0x4033_3333, 0x3f66_6666, 0x3f80_0000),
];

/// A packed guild colour is below this.
const GUILD_COLOUR_LIMIT: u32 = 0x100;
/// The brightness step's top (`low nibble / 15`).
const BRIGHTNESS_STEPS: f32 = 15.0;
/// The emblem layer's x before the resolution divisor:
/// `(dims.x * 2 / 12) * 4 - 64`.
const EMBLEM_X_PARTS: u32 = 12;
/// See [`EMBLEM_X_PARTS`].
const EMBLEM_X_BIAS: u32 = 64;
/// Added to the team record's brightness for the pattern.
const TEAM_PATTERN_BRIGHTNESS: f32 = -0.25;
/// The lower unpack's selector bit.
const ALPHA_SELECTOR: u8 = 0x80;

/// Guild colour `packed` as a shift.
#[must_use]
pub fn guild_colour(packed: u32) -> ColorShift {
    let packed = if packed < GUILD_COLOUR_LIMIT {
        packed
    } else {
        0
    };
    let row = usize::try_from(packed >> 4)
        .ok()
        .and_then(|i| GUILD_COLOUR_ROWS.get(i))
        .copied()
        .unwrap_or(colour_row(0, 0, 0, 0, 0));
    #[expect(clippy::cast_precision_loss, reason = "a nibble")]
    let step = (packed & 0xF) as f32 / BRIGHTNESS_STEPS;
    ColorShift {
        brightness: (row.light - row.dark) * step + row.dark,
        contrast: 1.0,
        hue: row.hue,
        saturation: row.saturation,
        lightness: row.lightness,
    }
}

/// The dye overlay's shift for `tabard[6]` (`1..=13`), `None` otherwise.
#[must_use]
pub fn dye_shift(dye: u32) -> Option<ColorShift> {
    DYES.get(usize::try_from(dye.checked_sub(1)?).ok()?)
        .copied()
}

/// An owned straight `R8G8B8A8` image.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct EmblemImage {
    /// Texels across.
    pub width: u32,
    /// Texels down.
    pub height: u32,
    /// `4 * width * height` bytes.
    pub pixels: Vec<u8>,
}

impl EmblemImage {
    fn blank(width: u32, height: u32) -> Self {
        let len = u64::from(width)
            .checked_mul(u64::from(height))
            .and_then(|n| n.checked_mul(4))
            .and_then(|n| usize::try_from(n).ok())
            .unwrap_or(0);
        Self {
            width,
            height,
            pixels: vec![0; len],
        }
    }

    fn from_image(image: Image<'_>) -> Self {
        Self {
            width: image.width,
            height: image.height,
            pixels: image.pixels.to_vec(),
        }
    }

    /// Blits `src` whole at `at`, clipped to `self`.
    fn blt(&mut self, at: (u32, u32), src: &Self, op: BlitOp) {
        let (w, h) = (self.width, self.height);
        for y in 0..src.height {
            for x in 0..src.width {
                let (dx, dy) = (x.saturating_add(at.0), y.saturating_add(at.1));
                if dx >= w || dy >= h {
                    continue;
                }
                let (Some(s), Some(d)) = (offset(src.width, x, y), offset(w, dx, dy)) else {
                    continue;
                };
                let (Some(texel), Some(dst)) = (
                    src.pixels
                        .get(s..s.saturating_add(4))
                        .and_then(|t| <[u8; 4]>::try_from(t).ok()),
                    self.pixels
                        .get(d..d.saturating_add(4))
                        .and_then(|t| <[u8; 4]>::try_from(t).ok()),
                ) else {
                    continue;
                };
                if let Some(out) = self.pixels.get_mut(d..d.saturating_add(4)) {
                    out.copy_from_slice(&apply(op, texel, dst));
                }
            }
        }
    }

    /// Applies `shift` to the colour channels.
    pub fn adjust(&mut self, shift: ColorShift) {
        let matrix = shift.matrix().to_fixed();
        for texel in self.pixels.as_chunks_mut::<4>().0 {
            let [r, g, b, a] = *texel;
            let [a, r, g, b] = matrix
                .adjust_argb8888(u32::from_be_bytes([a, r, g, b]))
                .to_be_bytes();
            texel.copy_from_slice(&[r, g, b, a]);
        }
    }

    /// The lower alpha unpack.
    pub fn unpack_alpha(&mut self) {
        for texel in self.pixels.as_chunks_mut::<4>().0 {
            if let Some(a) = texel.get_mut(3) {
                *a = if *a & ALPHA_SELECTOR != 0 {
                    u8::MAX
                } else {
                    (*a & !ALPHA_SELECTOR) << 1
                };
            }
        }
    }
}

fn offset(width: u32, x: u32, y: u32) -> Option<usize> {
    let texel = u64::from(y)
        .checked_mul(u64::from(width))?
        .checked_add(u64::from(x))?;
    usize::try_from(texel.checked_mul(4)?).ok()
}

/// Renders `tabard` at full resolution with the emblem file-id table `emblems`
/// (read from the exe; empty when it was not read: no emblem), each image file
/// through `load`; a layer whose image will not load is skipped. `None` when
/// the background will not load.
pub fn render_emblem(
    tabard: &GuildTabard,
    emblems: &[u32],
    load: impl FnMut(u32) -> Option<EmblemImage>,
) -> Option<EmblemImage> {
    render_team_emblem(None, Some(tabard), emblems, CompositeRes::Full, load)
}

/// The tabard frame's texture: the [`render_team_emblem`] composite, then the
/// alpha unpack. The caller resolves `team` (the colour shift of `colour`, or
/// `None` for colour 0) and picks `res`: [`CompositeRes::Half`] unless the
/// frame asks for full resolution.
pub fn render_tabard_frame(
    team: Option<ColorShift>,
    tabard: Option<&GuildTabard>,
    emblems: &[u32],
    res: CompositeRes,
    load: impl FnMut(u32) -> Option<EmblemImage>,
) -> Option<EmblemImage> {
    let mut image = render_team_emblem(team, tabard, emblems, res, load)?;
    image.unpack_alpha();
    Some(image)
}

/// The emblem render: `team` is the colour shift of the team colour id (`None`
/// for id 0), `emblems` the emblem file-id table (read from the exe), images
/// through `load` at `res`. `None` without either input or when the background
/// will not load.
pub fn render_team_emblem(
    team: Option<ColorShift>,
    tabard: Option<&GuildTabard>,
    emblems: &[u32],
    res: CompositeRes,
    mut load: impl FnMut(u32) -> Option<EmblemImage>,
) -> Option<EmblemImage> {
    if team.is_none() && tabard.is_none() {
        return None;
    }
    let slot = slot_desc(TexBlitId::Emblem);
    let scale = res.scale();
    let mut dest = EmblemImage::blank(
        slot.width.checked_div(scale)?,
        slot.height.checked_div(scale)?,
    );
    let pick = |i: u32, len: usize| usize::try_from(i).ok().filter(|i| *i < len).unwrap_or(0);
    let [base_id, overlay_id] = GUILD_BACKGROUNDS
        .get(pick(
            tabard.map_or(0, |t| t.background),
            GUILD_BACKGROUNDS.len(),
        ))
        .copied()?;
    let base = load(base_id)?;
    dest.blt((0, 0), &base, BlitOp::COPY);
    dest.adjust(team.unwrap_or_else(|| guild_colour(tabard.map_or(0, |t| t.background_colour))));
    let Some(tabard) = tabard else {
        return Some(dest);
    };

    let pattern_id = GUILD_PATTERNS
        .get(pick(tabard.pattern, GUILD_PATTERNS.len()))
        .copied()
        .unwrap_or(0);
    if let Some(pattern) = load(pattern_id) {
        let mut work = base.clone();
        work.blt((0, 0), &pattern, BlitOp::COPY_ALPHA);
        work.adjust(team.map_or_else(
            || guild_colour(tabard.pattern_colour),
            |s| ColorShift {
                brightness: s.brightness + TEAM_PATTERN_BRIGHTNESS,
                ..s
            },
        ));
        dest.blt((0, 0), &work, BlitOp::BLEND_RGB_KEEP_DEST_ALPHA);
    }

    // The overlay loads only for a dye.
    if let Some(shift) = dye_shift(tabard.dye)
        && let Some(mut work) = load(overlay_id)
    {
        dest.blt((0, 0), &work, BlitOp::BLEND_ALPHA);
        work.adjust(shift);
        work.unpack_alpha();
        dest.blt((0, 0), &work, BlitOp::BLEND_RGB_KEEP_DEST_ALPHA);
    }

    let emblem_id = emblems
        .get(pick(tabard.emblem, emblems.len()))
        .copied()
        .unwrap_or(0);
    if let Some(mut work) = load(emblem_id) {
        let x = slot
            .width
            .saturating_mul(2)
            .checked_div(EMBLEM_X_PARTS)
            .unwrap_or(0)
            .saturating_mul(4)
            .saturating_sub(EMBLEM_X_BIAS)
            .checked_div(scale)
            .unwrap_or(0);
        dest.blt((x, 0), &work, BlitOp::BLEND_ALPHA);
        work.adjust(guild_colour(tabard.emblem_colour));
        work.unpack_alpha();
        dest.blt((x, 0), &work, BlitOp::BLEND_RGB_KEEP_DEST_ALPHA);
    }
    Some(dest)
}

impl From<Image<'_>> for EmblemImage {
    fn from(image: Image<'_>) -> Self {
        Self::from_image(image)
    }
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::unwrap_used,
        clippy::arithmetic_side_effects,
        reason = "test fixtures"
    )]

    use super::*;

    /// A solid `w x h` image of `texel`.
    fn solid(w: u32, h: u32, texel: [u8; 4]) -> EmblemImage {
        let mut image = EmblemImage::blank(w, h);
        for t in image.pixels.as_chunks_mut::<4>().0 {
            *t = texel;
        }
        image
    }

    fn texel(image: &EmblemImage, x: u32, y: u32) -> [u8; 4] {
        let at = offset(image.width, x, y).unwrap();
        <[u8; 4]>::try_from(&image.pixels[at..at + 4]).unwrap()
    }

    /// `shift` applied to one straight RGBA texel, as `adjust` does.
    fn shifted(shift: ColorShift, [r, g, b, a]: [u8; 4]) -> [u8; 4] {
        let [a, r, g, b] = shift
            .matrix()
            .to_fixed()
            .adjust_argb8888(u32::from_be_bytes([a, r, g, b]))
            .to_be_bytes();
        [r, g, b, a]
    }

    const GREY: [u8; 4] = [0x80, 0x60, 0x40, 0xff];

    /// The low nibble walks the colour's brightness from its step-0 value to
    /// its step-15 value; contrast is 1; a packed value past 255 is colour 0.
    #[test]
    fn a_guild_colour_steps_between_its_two_brightnesses() {
        let row = GUILD_COLOUR_ROWS[3];
        let dark = guild_colour(0x30);
        let light = guild_colour(0x3f);
        assert_eq!(dark.brightness.to_bits(), row.dark.to_bits());
        assert!((light.brightness - row.light).abs() < 1e-6);
        assert!(dark.brightness < guild_colour(0x37).brightness);
        assert_eq!(
            (dark.contrast, dark.hue, dark.lightness),
            (1.0, row.hue, row.lightness)
        );
        assert_eq!(guild_colour(0x100), guild_colour(0));
    }

    /// Dyes `1..=13` take rows 0..13 as they are; 0 and 14 are none.
    #[test]
    fn a_dye_takes_its_row_and_out_of_range_is_none() {
        assert_eq!(dye_shift(1), Some(DYES[0]));
        assert_eq!(dye_shift(13), Some(DYES[12]));
        assert_eq!(dye_shift(0), None);
        assert_eq!(dye_shift(14), None);
    }

    /// A team colour with no tabard: background set 0 only, coloured by the
    /// team's record; nothing else is loaded.
    #[test]
    fn a_team_without_a_tabard_draws_only_the_team_background() {
        let team = ColorShift::prop_tint(1);
        let mut asked = Vec::new();
        let image = render_team_emblem(Some(team), None, &[], CompositeRes::Full, |id| {
            asked.push(id);
            Some(solid(256, 128, GREY))
        })
        .unwrap();
        assert_eq!(asked, [GUILD_BACKGROUNDS[0][0]]);
        assert_eq!((image.width, image.height), (256, 128));
        assert_eq!(texel(&image, 10, 10), shifted(team, GREY));
    }

    /// With a tabard the team's record colours the pattern at brightness
    /// `- 0.25` (an opaque pattern leaves only that layer), and the emblem's
    /// file comes from the table handed in.
    #[test]
    fn the_team_colours_the_pattern_darker_and_the_table_names_the_emblem() {
        let team = ColorShift::prop_tint(3);
        let tabard = GuildTabard {
            pattern: 2,
            emblem: 1,
            ..GuildTabard::default()
        };
        let emblems = [11, 777];
        let mut asked = Vec::new();
        let image = render_team_emblem(
            Some(team),
            Some(&tabard),
            &emblems,
            CompositeRes::Full,
            |id| {
                asked.push(id);
                (id != 777).then(|| solid(256, 128, GREY))
            },
        )
        .unwrap();
        assert_eq!(
            asked,
            [GUILD_BACKGROUNDS[0][0], GUILD_PATTERNS[2], 777],
            "background, pattern, the table's emblem"
        );
        let darker = ColorShift {
            brightness: team.brightness - 0.25,
            ..team
        };
        assert_eq!(texel(&image, 10, 10), shifted(darker, GREY));
        assert_ne!(shifted(darker, GREY), shifted(team, GREY));
    }

    /// No team and no tabard is refused; half res halves the slot; the frame
    /// unpacks the composite's alpha.
    #[test]
    fn edges_res_and_the_frame_unpack() {
        assert!(render_team_emblem(None, None, &[], CompositeRes::Full, |_| None).is_none());
        let team = Some(ColorShift::prop_tint(2));
        let half = render_team_emblem(team, None, &[], CompositeRes::Half, |_| {
            Some(solid(128, 64, GREY))
        })
        .unwrap();
        assert_eq!((half.width, half.height), (128, 64));
        let frame = render_tabard_frame(team, None, &[], CompositeRes::Half, |_| {
            Some(solid(128, 64, [0x80, 0x60, 0x40, 0x30]))
        })
        .unwrap();
        assert_eq!(
            texel(&frame, 0, 0)[3],
            0x60,
            "the lower unpack to 8 bits: (a & 0x7f) << 1"
        );
    }

    /// No team: the guild's own colours, as `render_emblem` draws a cape.
    #[test]
    fn no_team_is_the_cape_composite() {
        let tabard = GuildTabard {
            background_colour: 0x35,
            ..GuildTabard::default()
        };
        let load = |id| (id == GUILD_BACKGROUNDS[0][0]).then(|| solid(256, 128, GREY));
        // A made-up emblem table.
        let emblems = [11, 777];
        let cape = render_emblem(&tabard, &emblems, load).unwrap();
        let card =
            render_team_emblem(None, Some(&tabard), &emblems, CompositeRes::Full, load).unwrap();
        assert_eq!(cape, card);
        assert_eq!(texel(&cape, 1, 1), shifted(guild_colour(0x35), GREY));
    }
}
