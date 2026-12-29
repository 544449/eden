//! A run segment's band: coverage, effect converter, colour ramp, ARGB4444.

use super::{ResolvedRun, UiGlyphFace, effect};

/// A band before registration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Baked {
    /// Texels.
    pub size: [u32; 2],
    /// Straight RGBA8, row-major, top row first, ARGB4444-quantised.
    pub rgba: Vec<u8>,
}

/// The font colour ramp's two ranges for every UI font:
/// linear alpha and no gradient (`D = C`, `H` never reached).
pub const RAMP_RANGES: [[u8; 2]; 2] = [[0, 255], [255, 255]];

/// The colour ramp: coverage → straight ARGB.
pub(super) struct Ramp {
    pub(super) alpha: [u8; 256],
    pub(super) col: [[u8; 3]; 256],
}

impl Ramp {
    pub(super) fn new(c: [u8; 4], [ra, rb]: [[u8; 2]; 2]) -> Self {
        let ca = i32::from(c[3]);
        let rgb = [c[0], c[1], c[2]].map(i32::from);
        let [alpha_from, alpha_to] = ra.map(i32::from);
        let [grad_from, grad_to] = rb.map(i32::from);
        // H: a brightened C; D: a darkened C.
        let hi = [0usize, 1, 2].map(|k| {
            let others = rgb
                .iter()
                .enumerate()
                .filter(|&(j, _)| j != k)
                .map(|(_, &v)| v)
                .max()
                .unwrap_or(0);
            let v = rgb.get(k).copied().unwrap_or(0);
            v.saturating_mul(5)
                .saturating_add(others)
                .checked_div(3)
                .unwrap_or(0)
                .min(255)
        });
        let dark = rgb.map(|v| {
            v.saturating_mul(alpha_to.min(grad_from))
                .checked_div(grad_from)
                .unwrap_or(v)
        });
        let lerp = |a: i32, b: i32, t: i32, span: i32| {
            a.saturating_add(
                b.saturating_sub(a)
                    .saturating_mul(t)
                    .checked_div(span)
                    .unwrap_or(0),
            )
        };
        let mut alpha = [0u8; 256];
        let mut col = [[0u8; 3]; 256];
        for ((i, a), cl) in (0i32..).zip(alpha.iter_mut()).zip(col.iter_mut()) {
            let av = if i <= alpha_from {
                0
            } else if i >= alpha_to {
                ca
            } else {
                lerp(
                    0,
                    ca,
                    i.saturating_sub(alpha_from),
                    alpha_to.saturating_sub(alpha_from),
                )
            };
            *a = byte(av);
            for ((o, &cv), (&h, &d)) in cl.iter_mut().zip(&rgb).zip(hi.iter().zip(&dark)) {
                let v = if i > grad_from {
                    if i >= grad_to {
                        h
                    } else {
                        lerp(
                            cv,
                            h,
                            i.saturating_sub(grad_from),
                            grad_to.saturating_sub(grad_from),
                        )
                    }
                } else if i > alpha_to {
                    lerp(
                        d,
                        cv,
                        i.saturating_sub(alpha_to),
                        grad_from.saturating_sub(alpha_to),
                    )
                } else {
                    d
                };
                *o = byte(v);
            }
        }
        Self { alpha, col }
    }

    pub(super) fn alpha_of(&self, i: u8) -> i32 {
        i32::from(self.alpha.get(usize::from(i)).copied().unwrap_or(0))
    }

    pub(super) fn col_of(&self, i: u8) -> [u8; 3] {
        self.col.get(usize::from(i)).copied().unwrap_or([0; 3])
    }

    /// `ramp[i]`: the glyph alone.
    pub(super) fn glyph(&self, i: u8) -> [u8; 4] {
        let [r, g, b] = self.col_of(i);
        [r, g, b, byte(self.alpha_of(i))]
    }

    /// `ramp[0x100 + (e << 8 | i)]`: glyph `i` over black at effect alpha
    /// `alpha[e]`, straight alpha. `e` is already quantised to its high nibble.
    pub(super) fn over_black(&self, effect_level: u8, level: u8) -> [u8; 4] {
        let effect_alpha = self.alpha_of(effect_level);
        let glyph_alpha = self.alpha_of(level);
        // A = 255 − (255 − ea)(255 − ga) / 255.
        let clear = 255_i32
            .saturating_sub(effect_alpha)
            .saturating_mul(255_i32.saturating_sub(glyph_alpha))
            .checked_div(255)
            .unwrap_or(0);
        let alpha = 255_i32.saturating_sub(clear);
        let rgb = self.col_of(level).map(|c| {
            byte(
                glyph_alpha
                    .saturating_mul(i32::from(c))
                    .checked_div(alpha)
                    .unwrap_or(0),
            )
        });
        [rgb[0], rgb[1], rgb[2], byte(alpha)]
    }
}

/// Converts to ARGB4444 and back to RGBA8 for upload; `× 17` expands (the
/// sampler's `k / 15`). The 8→4 step is the client's 4-bit table: step `k`
/// starts at `17k − 9` below 128 and at `17k − 8` from 128, i.e. `(v + 9) / 17`
/// and `(v + 8) / 17`.
pub(super) fn argb4444(px: [u8; 4]) -> [u8; 4] {
    px.map(|v| quantise4(v).saturating_mul(17))
}

/// One channel through the client's 8→4 table.
#[allow(
    clippy::arithmetic_side_effects,
    clippy::integer_division,
    reason = "u8 + 9 fits u16; the table's integer step"
)]
pub(super) fn quantise4(v: u8) -> u8 {
    let bias = if v < 128 { 9 } else { 8 };
    let q = (u16::from(v) + bias) / 17;
    u8::try_from(q).unwrap_or(15)
}

/// A band's coverage bitmap.
pub(super) struct Coverage {
    pub(super) w: usize,
    pub(super) h: usize,
    pub(super) px: Vec<u8>,
}

impl Coverage {
    pub(super) fn new(w: usize, h: usize) -> Self {
        Self {
            w,
            h,
            px: vec![0; w.saturating_mul(h)],
        }
    }

    /// Coverage at `(x, y)`; 0 outside (the effect is clipped to the band).
    pub(super) fn at(&self, x: isize, y: isize) -> u8 {
        let (Ok(x), Ok(y)) = (usize::try_from(x), usize::try_from(y)) else {
            return 0;
        };
        if x >= self.w || y >= self.h {
            return 0;
        }
        y.checked_mul(self.w)
            .and_then(|i| i.checked_add(x))
            .and_then(|i| self.px.get(i))
            .copied()
            .unwrap_or(0)
    }

    pub(super) fn max_into(&mut self, x: usize, y: usize, v: u8) {
        if x < self.w
            && let Some(p) = y
                .checked_mul(self.w)
                .and_then(|i| i.checked_add(x))
                .and_then(|i| self.px.get_mut(i))
        {
            *p = (*p).max(v);
        }
    }

    pub(super) fn fill_row(&mut self, y: usize) {
        for x in 0..self.w {
            self.max_into(x, y, 255);
        }
    }

    pub(super) fn sum(&self, x: isize, y: isize, r: isize) -> u32 {
        let mut s = 0u32;
        for dy in r.saturating_neg()..=r {
            for dx in r.saturating_neg()..=r {
                s = s.saturating_add(u32::from(
                    self.at(x.saturating_add(dx), y.saturating_add(dy)),
                ));
            }
        }
        s
    }
}

/// The font converter picks: `(effects & 0x7d)` must match one
/// registration exactly, else it retries with no effect (Basic).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Converter {
    Basic,
    Bold,
    Inverse,
    Outline,
    Shadow,
    ShadowInv,
    Soft,
}

impl Converter {
    pub(super) const fn of(effects: u32) -> Self {
        match effects & effect::CONVERTER_MASK {
            effect::BOLD => Self::Bold,
            effect::INVERSE => Self::Inverse,
            effect::OUTLINE => Self::Outline,
            effect::SHADOW => Self::Shadow,
            effect::SHADOW_INV => Self::ShadowInv,
            effect::SOFT_SHADOW => Self::Soft,
            _ => Self::Basic,
        }
    }

    /// `(glyph index, effect value)` at `(x, y)`, the effect's reach scaled
    /// by `k` texels (1: the client's own).
    #[allow(
        clippy::many_single_char_names,
        reason = "the filter's coordinate names"
    )]
    pub(super) fn texel(self, c: &Coverage, x: isize, y: isize, k: isize) -> (u8, u8) {
        let here = c.at(x, y);
        match self {
            Self::Basic => (here, 0),
            Self::Bold => (here.max(c.at(x.saturating_sub(1), y)), 0),
            Self::Inverse => (!here, 0), // 255 − c
            Self::Shadow => (here, c.at(x.saturating_sub(k), y.saturating_sub(k))),
            Self::ShadowInv => (here, c.at(x.saturating_add(k), y.saturating_add(k))),
            Self::Outline => {
                // `sum >> 1` over 3 × 3, kept as strong over the wider box.
                let s = u64::from(c.sum(x, y, k)).saturating_mul(9);
                (here, clamp_u8(div_box(s, 2, k, 1)))
            }
            Self::Soft => {
                // `sum / 12` over 5 × 5, likewise.
                let s = u64::from(c.sum(x, y, k.saturating_mul(2))).saturating_mul(25);
                (here, clamp_u8(div_box(s, 12, k, 2)))
            }
        }
    }

    /// Texels the effect reaches past the glyphs at `k`, beyond its reach
    /// at 1, as `(left/top, right/bottom)`.
    pub(super) fn extra_reach(self, k: usize) -> (usize, usize) {
        let more = k.saturating_sub(1);
        match self {
            Self::Basic | Self::Bold | Self::Inverse => (0, 0),
            Self::Shadow => (0, more),
            Self::ShadowInv => (more, 0),
            Self::Outline => (more, more),
            Self::Soft => (more.saturating_mul(2), more.saturating_mul(2)),
        }
    }
}

/// `s / (d · n²)` with `n = 2·r·k + 1` the box side, as `u32`.
#[allow(
    clippy::many_single_char_names,
    reason = "the filter's coordinate names"
)]
pub(super) fn div_box(s: u64, d: u64, k: isize, r: isize) -> u32 {
    let side = u64::try_from(r.saturating_mul(k).saturating_mul(2).saturating_add(1)).unwrap_or(1);
    let q = s
        .checked_div(d.saturating_mul(side.saturating_mul(side)))
        .unwrap_or(0);
    u32::try_from(q).unwrap_or(u32::MAX)
}

/// The band of one run segment: the glyphs (`(char, column)`, columns from the
/// band's left edge) max-blended into a `width × cell_height` coverage band (+1
/// px for bold), the underline and strike rows, the mnemonic underlines (`[from,
/// to)` columns on the underline row), one converter, the ramp, ARGB4444.
pub fn bake_band(
    face: &UiGlyphFace,
    glyphs: &[(char, u32)],
    underlines: &[[u32; 2]],
    width: u32,
    run: ResolvedRun,
) -> Baked {
    bake_band_scaled(face, glyphs, underlines, width, run, 1).0
}

/// [`bake_band`] with the effect's reach scaled by `k` texels (Eden's: at
/// the larger interface sizes the shadow grows with the text), and, above
/// step 0, the band as tall as its lowest glyph when that hangs below the
/// cell. Also returns the texels added left and above, which the band is
/// drawn that much up and left to undo. At `k == 1` and step 0 it is
/// [`bake_band`] exactly.
#[allow(
    clippy::many_single_char_names,
    reason = "the filter's coordinate names"
)]
pub fn bake_band_scaled(
    face: &UiGlyphFace,
    glyphs: &[(char, u32)],
    underlines: &[[u32; 2]],
    width: u32,
    run: ResolvedRun,
    k: u32,
) -> (Baked, [u32; 2]) {
    let k = usize::try_from(k.max(1)).unwrap_or(1);
    let converter = Converter::of(run.effects);
    let (lead, trail) = converter.extra_reach(k);
    let bold = run.effects & effect::BOLD != 0;
    let w = usize::try_from(width)
        .unwrap_or(0)
        .saturating_add(usize::from(bold))
        .max(1)
        .saturating_add(lead)
        .saturating_add(trail);
    let cell = usize::from(face.cell_height).max(1);
    let lowest = if face.size_step > 0 {
        glyphs
            .iter()
            .filter_map(|(ch, _)| face.glyphs.get(ch))
            .map(|g| usize::from(g.bearing_y).saturating_add(usize::from(g.atlas[3])))
            .max()
            .unwrap_or(0)
    } else {
        0
    };
    let h = cell.max(lowest).saturating_add(lead).saturating_add(trail);
    let mut cov = Coverage::new(w, h);
    let atlas_w = usize::try_from(face.atlas_size[0]).unwrap_or(0);
    for &(ch, col) in glyphs {
        let Some(g) = face.glyphs.get(&ch) else {
            continue;
        };
        let [ax, ay, gw, gh] = g.atlas.map(usize::from);
        let (x0, y0) = (
            usize::try_from(col)
                .unwrap_or(usize::MAX)
                .saturating_add(lead),
            usize::from(g.bearing_y).saturating_add(lead),
        );
        for y in 0..gh {
            for x in 0..gw {
                let v = ay
                    .saturating_add(y)
                    .checked_mul(atlas_w)
                    .and_then(|i| i.checked_add(ax.saturating_add(x)))
                    .and_then(|i| face.coverage.get(i))
                    .copied()
                    .unwrap_or(0);
                cov.max_into(x0.saturating_add(x), y0.saturating_add(y), v);
            }
        }
    }
    // The underline row is the cell's last, whatever hangs below it.
    let last_row = lead.saturating_add(cell).saturating_sub(1);
    // Fill before conversion; both take the effect.
    if run.effects & effect::UNDERLINE != 0 {
        cov.fill_row(last_row);
    }
    for &[from, to] in underlines {
        let [from, to] = [from, to].map(|c| usize::try_from(c).unwrap_or(usize::MAX));
        for x in from..to.min(w) {
            cov.max_into(x.saturating_add(lead), last_row, 255);
        }
    }
    if run.effects & effect::STRIKE != 0 {
        // The strike row is half the cell height down.
        cov.fill_row(lead.saturating_add(cell.checked_div(2).unwrap_or(0)));
    }

    let colours = Ramp::new(run.colour, RAMP_RANGES);
    let reach = signed(k);
    let mut rgba = Vec::with_capacity(w.saturating_mul(h).saturating_mul(4));
    for y in 0..h {
        for x in 0..w {
            let (i, e) = converter.texel(&cov, signed(x), signed(y), reach);
            let e = e & 0xf0;
            let texel = if e == 0 {
                colours.glyph(i)
            } else {
                colours.over_black(e, i)
            };
            rgba.extend_from_slice(&argb4444(texel));
        }
    }
    let baked = Baked {
        size: [u32_of(w), u32_of(h)],
        rgba,
    };
    (baked, [u32_of(lead), u32_of(lead)])
}

pub(super) fn u32_of(v: usize) -> u32 {
    u32::try_from(v).unwrap_or(u32::MAX)
}

pub(super) fn signed(v: usize) -> isize {
    isize::try_from(v).unwrap_or(isize::MAX)
}

pub(super) fn byte(v: i32) -> u8 {
    u8::try_from(v.clamp(0, 255)).unwrap_or(u8::MAX)
}

pub(super) fn clamp_u8(v: u32) -> u8 {
    u8::try_from(v.min(255)).unwrap_or(u8::MAX)
}
