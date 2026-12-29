//! **OURS** (neither the client nor GWToolbox's Armory has it): every colour
//! the Armory's dye mix can make, and the mixes that make each.
//!
//! A mix is one to four of the twelve dyes, order-free (the client's blend
//! is a mean, `blend_dyes`): 1,819 multisets. Each is coloured by the rule
//! the dye row's "=>" result swatch is drawn with
//! (`eden_assets::composite::dye_color_shift(word, 0)`, which
//! [`crate::ui_creation::mix_swatch`] applies to the swatch art), and mixes
//! with the same final colour shift — the same swatch, texel for texel — are
//! one colour ([`palette`]). A colour lists its mixes fewest dyes first, then
//! by the dyes in [`DYES`]' order. The colours are ordered so that similar
//! ones sit together: the greys (saturation under [`GREY_SATURATION`]) first,
//! then by hue in [`HUE_BINS`] bins, each by lightness.
//!
//! Eden-original; the colour rule is `eden_assets`' (the client's).

use std::sync::OnceLock;

use eden_assets::composite::{ColorShift, dye_color_shift};

/// The dyes a mix takes (dye colour ids 2..=13; 1 is unused, 0 is none).
pub const DYES: [u8; 12] = [2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13];
/// The most dyes a mix holds (the row's four slots).
pub const SLOTS: usize = 4;
/// A colour whose shift's saturation is under this sorts with the greys.
pub const GREY_SATURATION: f32 = 0.15;
/// The hue bins the colours sort by before lightness.
pub const HUE_BINS: f32 = 24.0;

/// A mix's colour word: dye `i` in nibble `i` (the row's slots in order).
fn word(dyes: &[u8]) -> u16 {
    dyes.iter()
        .zip((0u32..).step_by(4))
        .fold(0, |w, (&d, shift)| {
            w | u16::from(d).checked_shl(shift).unwrap_or(0)
        })
}

/// Every mix, order-free: each multiset of one to [`SLOTS`] dyes once,
/// fewest dyes first, then by its dyes in [`DYES`]' order.
#[must_use]
pub fn mixes() -> Vec<u16> {
    fn grow(from: usize, held: &mut Vec<u8>, out: &mut Vec<Vec<u8>>) {
        if !held.is_empty() {
            out.push(held.clone());
        }
        if held.len() == SLOTS {
            return;
        }
        for (i, &d) in DYES.iter().enumerate().skip(from) {
            held.push(d);
            grow(i, held, out);
            held.pop();
        }
    }
    let mut sets = Vec::new();
    grow(0, &mut Vec::new(), &mut sets);
    sets.sort_by(|a, b| a.len().cmp(&b.len()).then_with(|| a.cmp(b)));
    sets.iter().map(|s| word(s)).collect()
}

/// The dyes of colour word `word`, slot order (zero nibbles skipped).
#[must_use]
pub fn dyes_of(word: u16) -> Vec<u8> {
    (0u32..4)
        .filter_map(|i| u8::try_from(word.checked_shr(i.checked_mul(4)?)? & 0xf).ok())
        .filter(|&d| d != 0)
        .collect()
}

/// One colour the mix makes: its shift and the mixes that make it, fewest
/// dyes first.
#[derive(Clone, Debug)]
pub struct MixColour {
    /// The swatch's colour shift (`dye_color_shift(word, 0)`).
    pub shift: ColorShift,
    /// Its mixes' colour words.
    pub words: Vec<u16>,
}

impl MixColour {
    /// The mix shown for it (its first: the fewest dyes).
    #[must_use]
    pub fn word(&self) -> u16 {
        self.words.first().copied().unwrap_or(0)
    }
}

/// The shift's bits: equal bits, the same swatch.
fn key(s: &ColorShift) -> [u32; 5] {
    [s.brightness, s.contrast, s.hue, s.saturation, s.lightness].map(f32::to_bits)
}

/// The sort position (module docs): greys first, then the hue bin, then
/// lightness.
fn order(s: &ColorShift) -> (bool, u32, f32) {
    let grey = s.saturation < GREY_SATURATION;
    let turn = (s.hue / std::f32::consts::TAU).rem_euclid(1.0);
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a bin index in 0..HUE_BINS"
    )]
    let bin = if grey { 0 } else { (turn * HUE_BINS) as u32 };
    (!grey, bin, s.lightness)
}

/// Every colour the mix makes ([`MixColour`]s, module docs' order), made
/// once.
#[must_use]
pub fn palette() -> &'static [MixColour] {
    static PALETTE: OnceLock<Vec<MixColour>> = OnceLock::new();
    PALETTE.get_or_init(|| {
        let mut colours: Vec<MixColour> = Vec::new();
        let mut at: std::collections::HashMap<[u32; 5], usize> = std::collections::HashMap::new();
        for w in mixes() {
            let Some(shift) = dye_color_shift(w, 0) else {
                continue;
            };
            if let Some(&i) = at.get(&key(&shift)) {
                if let Some(c) = colours.get_mut(i) {
                    c.words.push(w);
                }
            } else {
                at.insert(key(&shift), colours.len());
                colours.push(MixColour {
                    shift,
                    words: vec![w],
                });
            }
        }
        colours.sort_by(|a, b| {
            let (ga, ba, la) = order(&a.shift);
            let (gb, bb, lb) = order(&b.shift);
            ga.cmp(&gb).then(ba.cmp(&bb)).then(la.total_cmp(&lb))
        });
        colours
    })
}

/// A colour field's texel count across and down ([`Field`]).
pub const FIELD_SIZE: [u32; 2] = [128, 64];

/// **OURS**: every achievable colour as one continuous field, a rectangle like
/// ordinary colour pickers, on equalised rank axes (every colour owns a block):
/// greys first, then hue across, lightness down within each column (light at
/// the top); gapless, banded, no cell borders. Its RGB is what the colour's
/// result swatch shows: the swatch art's mean texel coloured by the mix rule
/// ([`MixColour::shift`], the matrix `mix_swatch` applies).
#[derive(Clone, Debug)]
pub struct Field {
    /// Straight RGBA, `FIELD_SIZE` texels, rows top down.
    pub rgba: Vec<u8>,
    /// Each texel's [`palette`] index.
    pub index: Vec<u16>,
}

/// `rgb` (0..=255) as (hue 0..1, saturation 0..1, lightness 0..1).
#[allow(
    clippy::many_single_char_names,
    reason = "the HSL formula's own r, g, b, h, s, l, d"
)]
fn hsl([r, g, b]: [u8; 3]) -> [f32; 3] {
    let [r, g, b] = [r, g, b].map(|c| f32::from(c) / 255.0);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = f32::midpoint(max, min);
    let d = max - min;
    if d <= f32::EPSILON {
        return [0.0, 0.0, l];
    }
    let s = d / (1.0 - (2.0 * l - 1.0).abs()).max(f32::EPSILON);
    let h = if (max - r).abs() <= f32::EPSILON {
        ((g - b) / d).rem_euclid(6.0)
    } else if (max - g).abs() <= f32::EPSILON {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    [h / 6.0, s.min(1.0), l]
}

impl Field {
    /// The field over swatch art cell `cell` (straight RGBA): each colour's
    /// RGB from the cell's mean texel, then the nearest-colour map.
    #[must_use]
    #[allow(
        clippy::many_single_char_names,
        reason = "r, g, b, a channels; w, h the field"
    )]
    pub fn new(cell: &[u8]) -> Self {
        let texels = cell.as_chunks::<4>().0;
        let n = u32::try_from(texels.len().max(1)).unwrap_or(u32::MAX);
        let mean = texels.iter().fold([0u32; 4], |mut m, p| {
            for (a, &c) in m.iter_mut().zip(p) {
                *a = a.saturating_add(u32::from(c));
            }
            m
        });
        let [r, g, b, a] =
            mean.map(|c| u8::try_from(c.checked_div(n).unwrap_or(0)).unwrap_or(u8::MAX));
        let base = u32::from_be_bytes([a, r, g, b]);
        let colours: Vec<([u8; 3], [f32; 3])> = palette()
            .iter()
            .map(|c| {
                let [_, r, g, b] = c
                    .shift
                    .matrix()
                    .to_fixed()
                    .adjust_argb8888(base)
                    .to_be_bytes();
                ([r, g, b], hsl([r, g, b]))
            })
            .collect();
        // Equalised rank axes, so every colour is pickable. The colours in
        // order - the greys (saturation under [`GREY_SATURATION`]) by
        // lightness, then the rest by hue - are cut into `columns` runs of
        // equal count; each run is one column, light at the top, and each
        // colour owns an equal share of its column's height. So every colour
        // owns a block of texels (at least `FIELD_SIZE / [columns, run]`, about
        // 2 x 2 at 1,727 colours).
        let lightness = |i: usize| colours.get(i).map_or(0.0, |c| c.1[2]);
        let (mut greys, mut hues): (Vec<usize>, Vec<usize>) = (0..colours.len())
            .partition(|&i| colours.get(i).is_some_and(|c| c.1[1] < GREY_SATURATION));
        greys.sort_by(|&a, &b| lightness(b).total_cmp(&lightness(a)));
        hues.sort_by(|&a, &b| {
            let hue = |i: usize| colours.get(i).map_or(0.0, |c| c.1[0]);
            hue(a).total_cmp(&hue(b))
        });
        let order: Vec<usize> = greys.into_iter().chain(hues).collect();
        let [w, h] = FIELD_SIZE;
        let n = order.len().max(1);
        // Columns for square-ish blocks: n / columns rows each.
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            clippy::cast_precision_loss,
            reason = "a column count under the field's width"
        )]
        let columns =
            ((n as f32 * w as f32 / h as f32).sqrt().ceil() as usize).clamp(1, w as usize);
        let run = n.div_ceil(columns);
        let mut runs: Vec<Vec<usize>> = order.chunks(run).map(<[usize]>::to_vec).collect();
        for r in &mut runs {
            r.sort_by(|&a, &b| lightness(b).total_cmp(&lightness(a)));
        }
        let wu = usize::try_from(w).unwrap_or(1);
        let hu = usize::try_from(h).unwrap_or(1);
        let texels = wu.saturating_mul(hu);
        let mut rgba = Vec::with_capacity(texels.saturating_mul(4));
        let mut index = Vec::with_capacity(texels);
        for y in 0..hu {
            for x in 0..wu {
                let col = x.saturating_mul(runs.len()).checked_div(wu).unwrap_or(0);
                let best = runs
                    .get(col)
                    .and_then(|r| r.get(y.saturating_mul(r.len()).checked_div(hu).unwrap_or(0)))
                    .copied()
                    .unwrap_or(0);
                let [r, g, b] = colours.get(best).map_or([0; 3], |c| c.0);
                rgba.extend_from_slice(&[r, g, b, 0xff]);
                index.push(u16::try_from(best).unwrap_or(u16::MAX));
            }
        }
        Self { rgba, index }
    }

    /// The palette index at field point `p` (0..1 across and down).
    #[must_use]
    pub fn at(&self, p: [f32; 2]) -> Option<usize> {
        let [w, h] = FIELD_SIZE;
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            clippy::cast_precision_loss,
            reason = "a texel index from a clamped fraction"
        )]
        let texel =
            |f: f32, n: u32| ((f.clamp(0.0, 1.0) * n as f32) as u32).min(n.saturating_sub(1));
        let i = texel(p[1], h).checked_mul(w)?.checked_add(texel(p[0], w))?;
        self.index
            .get(usize::try_from(i).ok()?)
            .map(|&c| usize::from(c))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The field maps every texel to a palette colour, its greys on the left,
    /// and a point reads its texel's colour; built in a measured time
    /// (printed).
    #[test]
    fn the_colour_field_maps_points_to_achievable_colours() {
        eden_assets::composite::use_test_item_colours();
        // A coloured stand-in for the swatch art (a shift re-tints the art's
        // own chroma: a grey cell stays grey).
        let cell = [0xc0u8, 0x50, 0x40, 0xff].repeat(32 * 32);
        let at = std::time::Instant::now();
        let field = Field::new(&cell);
        println!(
            "reverse-dye field: built in {:.1} ms",
            at.elapsed().as_secs_f64() * 1e3
        );
        let [w, h] = FIELD_SIZE;
        assert_eq!(field.index.len(), (w * h) as usize);
        assert_eq!(field.rgba.len(), (w * h * 4) as usize);
        let count = palette().len();
        assert!(field.index.iter().all(|&i| usize::from(i) < count));
        let reached: std::collections::BTreeSet<u16> = field.index.iter().copied().collect();
        println!(
            "reverse-dye field: {} of {count} colours reachable",
            reached.len()
        );
        assert_eq!(reached.len(), count, "every colour owns texels");
        let corner = field.at([0.0, 0.0]).expect("a texel");
        assert_eq!(Some(corner), field.index.first().map(|&i| usize::from(i)));
        assert!(palette()[corner].shift.saturation < 0.5, "the grey strip");
    }

    /// Every multiset of one to four of twelve dyes is coloured once; a known
    /// mix's colour is in the palette and lists that mix; a colour's first mix
    /// has the fewest dyes; each colour once. Catches a mix left out, a colour
    /// that does not list its mixes, or a palette coloured by another rule than
    /// the result swatch's. Prints the count of unique colours.
    #[test]
    fn a_known_mixs_colour_is_in_the_palette_and_lists_it() {
        eden_assets::composite::use_test_item_colours();
        let all = mixes();
        assert_eq!(all.len(), 12 + 78 + 364 + 1365);
        let palette = palette();
        println!(
            "reverse-dye: {} unique colours of {} mixes",
            palette.len(),
            all.len()
        );
        let known = word(&[3, 5, 5, 11]);
        let shift = dye_color_shift(known, 0).expect("a mix");
        let colour = palette
            .iter()
            .find(|c| key(&c.shift) == key(&shift))
            .expect("its colour is in the palette");
        assert!(colour.words.contains(&known));
        assert!(
            colour
                .words
                .windows(2)
                .all(|w| dyes_of(w[0]).len() <= dyes_of(w[1]).len())
        );
        let blue = palette
            .iter()
            .find(|c| c.words.contains(&2))
            .expect("one dye alone");
        assert_eq!(blue.word(), 2, "the single dye first");
        let mut keys: Vec<[u32; 5]> = palette.iter().map(|c| key(&c.shift)).collect();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), palette.len());
        assert_eq!(dyes_of(known), [3, 5, 5, 11]);
    }
}
