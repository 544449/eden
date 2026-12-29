//! `ColorShift` — the one colour transform everything is recoloured with.
//!
//! Armour dye, hair, skin, guild and team colour, prop tint and the
//! per-monster-class hue shift all funnel into the same five floats and the
//! same CPU operation: build a row-major 3x4 affine **colour** matrix, then run
//! a texture's colour channels through it in 16.16 fixed point. **Alpha is
//! never touched.**
//!
//! The colour adjust takes `(brightness, contrast, hue, saturation,
//! lightness)`:
//!
//! ```text
//! m = identity
//! if (b != 0 || c != 1)              m := BC(b, c) * m
//! if (h != 0 || s != 1 || l != 1)    m := HSL(h, s, l) * m
//! apply m to every mip level
//! ```
//!
//! Both stages **pre**-multiply (`m := stage * m`), so on a pixel the
//! brightness/contrast stage runs **first** and the HSL stage second:
//!
//! ```text
//! M = R^T * S * R * BC
//! BC = diag(c) with translation ((2b + 1) - c) * 128
//! S  = [[ cos(h)*s, sin(h)*s, 0 ], [ -sin(h)*s, cos(h)*s, 0 ], [ 0, 0, l ]]
//! R  = GREY_BASIS, an orthonormal rotation whose third row is the grey
//!      diagonal (1,1,1)/sqrt(3) -- so hue is a GEOMETRIC rotation about the
//!      RGB cube's grey axis, not a perceptual-luma one.
//! ```
//!
//! The HSL stage concatenates `R`, then folds `S` in by hand, then
//! concatenates `R^T`; because each concatenation pre-multiplies, the *last*
//! factor concatenated is the *first* one a pixel meets. [`GREY_BASIS`] and
//! [`GREY_BASIS_TRANSPOSE`] are each written out from the same six-digit
//! decimals, and the test module asserts that the second really is the
//! transpose of the first rather than assuming it.
//!
//! # The channel order, and why it is stated so loudly
//!
//! **The matrix multiplies `(blue, green, red)`, and its row 0 produces blue.**
//!
//! This is not a labelling convention that washes out. `R`'s first row is
//! `(0.7071, 0, -0.7071)`; applied to `(b, g, r)` that is `0.7071 * (b - r)`,
//! applied to `(r, g, b)` it is `0.7071 * (r - b)`. The two readings differ by
//! a reflection, so **reading it as RGB mirrors every hue rotation** — a
//! `ColorShift` with hue `h` would render as `-h`. Greys are unaffected either
//! way, which is exactly why the error survives casual inspection.
//!
//! On a DXT1 endpoint (RGB565) row 0 reads and writes the **low 5 bits**
//! (blue); on an `0xAARRGGBB` word, bits 0..=7.
//!
//! # Fixed point, and what "exact" means here
//!
//! The twelve floats are converted to **16.16 fixed point** by truncating
//! `m[i] * 65536.0` to `int`, then the per-format adjuster runs integer-only:
//!
//! ```text
//! v = m0*c0 + m1*c1 + m2*c2 + m3       (i32, channels 0..=255)
//! if (v < 1)          v = 0;
//! if (v > 0x00FFFFFE) v = 0x00FFFFFF;
//! out_channel = v >> 16                (truncation, not rounding)
//! ```
//!
//! Eden reproduces that exactly. **It is not required to**: a composited
//! texture is visual only, is never hashed, and reaches no server-observable
//! comparison, so "plausible" would suffice. It is done exactly anyway because
//! it costs nothing — the arithmetic is simpler than a floating-point
//! approximation would be — and because being exact makes a comparison with the
//! game's pixels a meaningful test rather than a tolerance argument.
//!
//! An out-of-range float-to-int saturates (`as i32`). An authored
//! `ColorShift` cannot reach that range (see [`ColorShift::decode`]'s bounds).

/// The rotation `R`, the first factor of the HSL stage, row-major 3x3:
/// the orthonormal basis `(1,0,-1)/sqrt(2)`, `(-1,2,-1)/sqrt(6)`,
/// `(1,1,1)/sqrt(3)`, each component written to six decimal digits (so
/// `sqrt(2)/2` is `0.707107`, not the nearest `f32` to it).
///
/// Row 2 is the grey diagonal `(1,1,1)/sqrt(3)`, which is what makes hue a
/// rotation about the grey axis. The test module asserts orthonormality and
/// `det == +1` rather than taking that on trust.
pub const GREY_BASIS: [[f32; 3]; 3] = [[S2, 0.0, -S2], [-S6, S6X2, -S6], [S3, S3, S3]];

/// `1/sqrt(2)`, `1/sqrt(6)`, `2/sqrt(6)` and `1/sqrt(3)` to six digits: the
/// components of [`GREY_BASIS`] and [`GREY_BASIS_TRANSPOSE`].
#[expect(
    clippy::approx_constant,
    reason = "the six-digit decimal is the value, not FRAC_1_SQRT_2: the table's bits are pinned"
)]
const S2: f32 = 0.707_107;
const S6: f32 = 0.408_248;
const S6X2: f32 = 0.816_497;
const S3: f32 = 0.577_350;

/// The rotation `R^T`, the last factor of the HSL stage, row-major 3x3.
///
/// Written out from the same six-digit decimals, not computed from
/// [`GREY_BASIS`]. A test asserts the two are exact transposes, so a slip in
/// either breaks it.
pub const GREY_BASIS_TRANSPOSE: [[f32; 3]; 3] = [[S2, -S6, S3], [0.0, S6X2, S3], [-S2, -S6, S3]];

/// The five floats that describe one recolouring.
///
/// Field order: brightness, contrast, hue, saturation, lightness.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct ColorShift {
    /// Additive, about mid-grey. `0` is neutral. Authored range
    /// `[-0.502, +0.498]`.
    pub brightness: f32,
    /// Multiplicative about mid-grey. `1` is neutral. Authored range
    /// `[0, 3.98]`.
    pub contrast: f32,
    /// **Radians** about the grey diagonal. `0` is neutral. Authored range
    /// `[0, 2*PI)`.
    pub hue: f32,
    /// Chroma-plane scale. `1` is neutral, `0` is greyscale. Authored range
    /// `[0, 3.98]`.
    pub saturation: f32,
    /// Grey-axis scale. `1` is neutral. Authored range `[0, 1.99)`.
    pub lightness: f32,
}

impl ColorShift {
    /// The shift that changes nothing — exactly the values at which both stages
    /// are skipped.
    pub const IDENTITY: Self = Self {
        brightness: 0.0,
        contrast: 1.0,
        hue: 0.0,
        saturation: 1.0,
        lightness: 1.0,
    };

    /// Whether both stages would be skipped, i.e. the matrix stays identity
    /// and no pixel changes.
    ///
    /// Brightness `0` **and** contrast `1` skips the BC stage; hue `0` **and**
    /// saturation `1` **and** lightness `1` skips the HSL stage. Exact float
    /// comparison is deliberate: only the exact neutral values skip a stage.
    #[must_use]
    #[allow(
        clippy::float_cmp,
        reason = "exact comparison is what the client does; a tolerance here would change which stages run"
    )]
    pub fn is_identity(self) -> bool {
        self.brightness == 0.0
            && self.contrast == 1.0
            && self.hue == 0.0
            && self.saturation == 1.0
            && self.lightness == 1.0
    }

    /// Decodes the authored 5-byte packed form.
    ///
    /// Packed record to colour shift:
    ///
    /// ```text
    /// brightness = (int)(p0 - 0x80) / 255.0
    /// contrast   = (p1 << 2) * 0.00390625      // == p1 / 64
    /// hue        = (p2 << 1) * 3.1415927 * 0.00390625   // == p2 * PI / 128
    /// saturation = (p3 << 2) * 0.00390625
    /// lightness  = (p4 << 1) * 0.00390625
    /// ```
    ///
    /// The shifts and the `1/256` factor are exact in binary floating point,
    /// so this is bit-identical to the divisions. The `3.1415927` literal is
    /// kept as an `f32`.
    ///
    /// The neutral packing is `[0x80, 64, 0, 64, 128]`; a test asserts it
    /// decodes to exactly [`ColorShift::IDENTITY`], which is the invariant
    /// that catches a wrong divisor.
    ///
    /// A *character's own* skin and hair colour are 5-byte records of
    /// per-`(race, sex, profession)` arrays, decoded here too; see
    /// [`super::body_colour`] (the records come from the game executable at run
    /// time).
    #[must_use]
    pub fn decode(packed: [u8; 5]) -> Self {
        // Each `<< 2` / `<< 1` is on a value already widened to u32 from u8,
        // so it cannot overflow; the subtraction is done in i32 where
        // `0 - 0x80` is representable.
        #[allow(
            clippy::arithmetic_side_effects,
            reason = "u8 widened to u32/i32 before a fixed 1- or 2-bit shift; no overflow is reachable"
        )]
        let (bright, contr, hue_raw, sat, light) = {
            let bright = i32::from(packed[0]) - 0x80;
            let contr = u32::from(packed[1]) << 2;
            let hue_raw = u32::from(packed[2]) << 1;
            let sat = u32::from(packed[3]) << 2;
            let light = u32::from(packed[4]) << 1;
            (bright, contr, hue_raw, sat, light)
        };
        // Every value here is a small integer exactly representable in f32.
        #[allow(
            clippy::cast_precision_loss,
            reason = "operands are 0..=1020, exactly representable in f32"
        )]
        #[allow(
            clippy::approx_constant,
            reason = "3.1415927f is the literal in the client's colour convert; naming std's PI would hide which value the client holds"
        )]
        Self {
            brightness: bright as f32 / 255.0,
            contrast: contr as f32 * 0.003_906_25,
            hue: hue_raw as f32 * 3.141_592_7 * 0.003_906_25,
            saturation: sat as f32 * 0.003_906_25,
            lightness: light as f32 * 0.003_906_25,
        }
    }

    /// The shipped **prop** tint table.
    ///
    /// This is prop tinting, not armour dye. **Every entry has brightness `0`
    /// and contrast `1`**, so only the HSL stage does work for props.
    ///
    /// `color_id` `0` is not a colour id and yields [`ColorShift::IDENTITY`];
    /// anything above `6` clamps to `7`. Id `7` has saturation `0`, i.e.
    /// greyscale.
    ///
    /// Values are `f32::from_bits`, so the constants are bit-exact and a typing
    /// slip is a changed hex digit, not a rounding argument.
    #[must_use]
    pub fn prop_tint(color_id: u32) -> Self {
        const fn shift(h: u32, s: u32, l: u32) -> ColorShift {
            ColorShift {
                brightness: 0.0,
                contrast: 1.0,
                hue: f32::from_bits(h),
                saturation: f32::from_bits(s),
                lightness: f32::from_bits(l),
            }
        }
        match color_id {
            0 => Self::IDENTITY,
            1 => shift(0x4078_f5c3, 0x3f17_0a3d, 0x3f80_0000),
            2 => shift(0x0000_0000, 0x3f81_47ae, 0x3f80_0000),
            3 => shift(0x3f86_6666, 0x3f97_0a3d, 0x3f8a_3d71),
            4 => shift(0x4040_0000, 0x3f3a_e148, 0x3f80_0000),
            5 => shift(0x4095_c28f, 0x3f28_f5c3, 0x3f8b_851f),
            6 => shift(0x3ff1_eb85, 0x3f3a_e148, 0x3f80_0000),
            // id 7, also the clamp target for anything above 6.
            _ => shift(0x0000_0000, 0x0000_0000, 0x3f80_0000),
        }
    }

    /// Composes this shift into the 3x4 affine colour matrix, in the game's
    /// order and with exact stage gates.
    #[must_use]
    #[allow(
        clippy::float_cmp,
        reason = "the client's stage gates are exact comparisons; see is_identity"
    )]
    pub fn matrix(self) -> ColorMatrix {
        let mut m = ColorMatrix::IDENTITY;
        if self.brightness != 0.0 || self.contrast != 1.0 {
            m.premultiply(&brightness_contrast_stage(self.brightness, self.contrast));
        }
        if self.hue != 0.0 || self.saturation != 1.0 || self.lightness != 1.0 {
            m.premultiply(&GREY_BASIS_STAGE);
            m.premultiply(&hue_saturation_lightness_stage(
                self.hue,
                self.saturation,
                self.lightness,
            ));
            m.premultiply(&GREY_BASIS_TRANSPOSE_STAGE);
        }
        m
    }
}

/// The brightness/contrast stage: `diag(c)` with a translation of
/// `((b + b + 1) - c) * 128.0`.
///
/// The `128.0` is **not** `0.5 * 255`: the pixel domain is `0..=255`, so in
/// `0..1` units it is `128/255 == 0.50196...`, not `0.5`.
fn brightness_contrast_stage(brightness: f32, contrast: f32) -> [[f32; 4]; 3] {
    let offset = ((brightness + brightness + 1.0) - contrast) * 128.0;
    [
        [contrast, 0.0, 0.0, offset],
        [0.0, contrast, 0.0, offset],
        [0.0, 0.0, contrast, offset],
    ]
}

/// The `S` factor of the HSL stage: rotate the chroma plane by `hue`, scale it
/// by `saturation`, scale the grey axis by `lightness`.
fn hue_saturation_lightness_stage(hue: f32, saturation: f32, lightness: f32) -> [[f32; 4]; 3] {
    let (sin_h, cos_h) = (hue.sin(), hue.cos());
    let c = cos_h * saturation;
    let s = sin_h * saturation;
    [
        [c, s, 0.0, 0.0],
        [-s, c, 0.0, 0.0],
        [0.0, 0.0, lightness, 0.0],
    ]
}

const GREY_BASIS_STAGE: [[f32; 4]; 3] = affine(GREY_BASIS);
const GREY_BASIS_TRANSPOSE_STAGE: [[f32; 4]; 3] = affine(GREY_BASIS_TRANSPOSE);

/// Widens a 3x3 linear stage to the 3x4 affine shape with zero translation.
const fn affine(m: [[f32; 3]; 3]) -> [[f32; 4]; 3] {
    [
        [m[0][0], m[0][1], m[0][2], 0.0],
        [m[1][0], m[1][1], m[1][2], 0.0],
        [m[2][0], m[2][1], m[2][2], 0.0],
    ]
}

/// A row-major 3x4 affine colour matrix: `out = M * (c0, c1, c2, 1)`.
///
/// **`(c0, c1, c2)` is `(blue, green, red)`** — see the module docs. Alpha is
/// not a component and is never touched.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct ColorMatrix([[f32; 4]; 3]);

impl ColorMatrix {
    /// Identity: rows `(1,0,0,0)`, `(0,1,0,0)`, `(0,0,1,0)`.
    pub const IDENTITY: Self = Self([
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
    ]);

    /// The twelve coefficients, row-major.
    #[must_use]
    pub const fn rows(&self) -> &[[f32; 4]; 3] {
        &self.0
    }

    /// `self := stage * self`, the direction both stages concatenate in.
    ///
    /// The terms are accumulated in column order, which fixes the rounding.
    fn premultiply(&mut self, stage: &[[f32; 4]; 3]) {
        let old = self.0;
        self.0 = [
            premultiply_row(stage[0], &old),
            premultiply_row(stage[1], &old),
            premultiply_row(stage[2], &old),
        ];
    }

    /// Converts to the 16.16 fixed-point form the pixel loop uses:
    /// `(int)(m[i] * 65536.0)`, truncating toward zero.
    #[must_use]
    pub fn to_fixed(&self) -> FixedColorMatrix {
        // `as i32` saturates; see the module docs.
        #[allow(
            clippy::cast_possible_truncation,
            reason = "reproduces the client's truncating float->int; saturation replaces C's UB"
        )]
        fn fx(v: f32) -> i32 {
            (v * 65536.0) as i32
        }
        let m = &self.0;
        FixedColorMatrix([
            [fx(m[0][0]), fx(m[0][1]), fx(m[0][2]), fx(m[0][3])],
            [fx(m[1][0]), fx(m[1][1]), fx(m[1][2]), fx(m[1][3])],
            [fx(m[2][0]), fx(m[2][1]), fx(m[2][2]), fx(m[2][3])],
        ])
    }
}

fn premultiply_row(a: [f32; 4], m: &[[f32; 4]; 3]) -> [f32; 4] {
    let [a0, a1, a2, a3] = a;
    [
        a0 * m[0][0] + a1 * m[1][0] + a2 * m[2][0],
        a0 * m[0][1] + a1 * m[1][1] + a2 * m[2][1],
        a0 * m[0][2] + a1 * m[1][2] + a2 * m[2][2],
        a0 * m[0][3] + a1 * m[1][3] + a2 * m[2][3] + a3,
    ]
}

/// The 16.16 fixed-point colour matrix, and the per-pixel loop that applies it.
///
/// This is the form pixels are transformed with: integer arithmetic only.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct FixedColorMatrix([[i32; 4]; 3]);

impl FixedColorMatrix {
    /// The identity transform: `1.0` in 16.16 on the diagonal.
    pub const IDENTITY: Self = Self([
        [0x0001_0000, 0, 0, 0],
        [0, 0x0001_0000, 0, 0],
        [0, 0, 0x0001_0000, 0],
    ]);

    /// The twelve fixed-point coefficients, row-major.
    #[must_use]
    pub const fn rows(&self) -> &[[i32; 4]; 3] {
        &self.0
    }

    /// Transforms one `0xAARRGGBB` texel. Alpha is copied through untouched.
    ///
    /// Three dot products in `i32`, each clamped to `[0, 0x00FF_FFFF]` and then
    /// truncated by `>> 16`.
    ///
    /// Multiplication and addition wrap rather than panic. With an authored
    /// shift the intermediates stay under `2^28`, so this is unreachable from
    /// real data, and the clamp bounds the output whatever happens.
    #[must_use]
    pub fn adjust_argb8888(&self, texel: u32) -> u32 {
        #[allow(
            clippy::cast_possible_wrap,
            reason = "each operand is masked to 0..=255 before the cast"
        )]
        let (c0, c1, c2) = (
            (texel & 0xff) as i32,
            ((texel >> 8) & 0xff) as i32,
            ((texel >> 16) & 0xff) as i32,
        );
        let v0 = self.channel(0, c0, c1, c2);
        let v1 = self.channel(1, c0, c1, c2);
        let v2 = self.channel(2, c0, c1, c2);
        // Each `v` is in `0..=0x00FF_FFFF` after `channel`, so the shifts and
        // masks below stay inside a `u32` and the casts are exact.
        #[allow(
            clippy::cast_sign_loss,
            reason = "clamped to 0..=0x00FF_FFFF by `channel` before the cast"
        )]
        let (v0, v1, v2) = (v0 as u32, v1 as u32, v2 as u32);
        (v0 >> 16) | ((v1 >> 8) & 0xff00) | (v2 & 0x00ff_0000) | (texel & 0xff00_0000)
    }

    /// Transforms a whole `0xAARRGGBB` level in place.
    ///
    /// The same matrix applies to every mip level of a texture; call this once
    /// per level.
    pub fn adjust_argb8888_slice(&self, texels: &mut [u32]) {
        for texel in texels.iter_mut() {
            *texel = self.adjust_argb8888(*texel);
        }
    }

    /// One row's dot product plus clamp, in integers.
    fn channel(&self, row: usize, c0: i32, c1: i32, c2: i32) -> i32 {
        // Constant-index reads only; `row` is 0..=2 supplied by this module.
        let r = match row {
            0 => self.0[0],
            1 => self.0[1],
            _ => self.0[2],
        };
        let v = r[0]
            .wrapping_mul(c0)
            .wrapping_add(r[1].wrapping_mul(c1))
            .wrapping_add(r[2].wrapping_mul(c2))
            .wrapping_add(r[3]);
        if v < 1 {
            0
        } else if v > 0x00ff_fffe {
            0x00ff_ffff
        } else {
            v
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::float_cmp,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss,
        clippy::integer_division,
        clippy::arithmetic_side_effects,
        reason = "test arithmetic over small known values"
    )]

    use super::*;

    /// The grey basis keeps its nine `f32` words, whichever way it is
    /// written. **Fails if** a word changes.
    #[test]
    fn the_grey_basis_keeps_its_words() {
        let digest = GREY_BASIS
            .iter()
            .flatten()
            .flat_map(|v| v.to_bits().to_le_bytes())
            .fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
                (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
            });
        assert_eq!(digest, 11_937_872_890_120_417_710);
    }

    fn det(m: [[f32; 3]; 3]) -> f32 {
        m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1])
            - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
            + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0])
    }

    /// The two constant blocks were typed separately.
    /// If either is mistyped this fails.
    #[test]
    fn grey_basis_transpose_is_the_exact_transpose() {
        for r in 0..3 {
            for c in 0..3 {
                assert_eq!(
                    GREY_BASIS[r][c].to_bits(),
                    GREY_BASIS_TRANSPOSE[c][r].to_bits(),
                    "R[{r}][{c}] != R^T[{c}][{r}]"
                );
            }
        }
    }

    /// `R` must be a proper rotation, or "hue is a rotation about the grey
    /// axis" is not what the matrix does.
    #[test]
    fn grey_basis_is_a_proper_rotation() {
        for row in GREY_BASIS {
            let n = row[0] * row[0] + row[1] * row[1] + row[2] * row[2];
            assert!((n - 1.0).abs() < 1e-6, "row not unit length: {n}");
        }
        for (a, b) in [(0, 1), (0, 2), (1, 2)] {
            let (x, y) = (GREY_BASIS[a], GREY_BASIS[b]);
            let dot = x[0] * y[0] + x[1] * y[1] + x[2] * y[2];
            assert!(dot.abs() < 1e-6, "rows {a},{b} not orthogonal: {dot}");
        }
        let d = det(GREY_BASIS);
        assert!((d - 1.0).abs() < 1e-6, "det(R) == {d}, want +1");
    }

    /// Row 2 is the grey diagonal, which is the property that makes the hue
    /// rotation leave greys alone.
    #[test]
    fn grey_basis_third_row_is_the_grey_diagonal() {
        let inv_sqrt3 = 1.0f32 / 3.0f32.sqrt();
        for v in GREY_BASIS[2] {
            assert!((v - inv_sqrt3).abs() < 1e-6);
        }
    }

    /// The invariant that catches a wrong divisor in [`ColorShift::decode`]:
    /// the neutral packing must decode to *exactly* neutral, with no epsilon.
    #[test]
    fn neutral_packing_decodes_to_exact_identity() {
        let s = ColorShift::decode([0x80, 64, 0, 64, 128]);
        assert_eq!(s.brightness.to_bits(), 0.0f32.to_bits());
        assert_eq!(s.contrast.to_bits(), 1.0f32.to_bits());
        assert_eq!(s.hue.to_bits(), 0.0f32.to_bits());
        assert_eq!(s.saturation.to_bits(), 1.0f32.to_bits());
        assert_eq!(s.lightness.to_bits(), 1.0f32.to_bits());
        assert!(s.is_identity());
    }

    /// The authored ranges quoted on the fields, checked over every byte.
    #[test]
    fn decode_stays_inside_the_documented_ranges() {
        for b in 0..=u8::MAX {
            let s = ColorShift::decode([b, b, b, b, b]);
            assert!((-0.503..=0.499).contains(&s.brightness), "{b}");
            assert!((0.0..=3.99).contains(&s.contrast), "{b}");
            assert!((0.0..6.284).contains(&s.hue), "{b}");
            assert!((0.0..=3.99).contains(&s.saturation), "{b}");
            assert!((0.0..2.0).contains(&s.lightness), "{b}");
        }
    }

    /// The prop tint table is uniformly `(0, 1, *, *, *)`, so the BC stage is
    /// identity for every prop.
    #[test]
    fn prop_tints_have_neutral_brightness_and_contrast() {
        for id in 1..=7u32 {
            let s = ColorShift::prop_tint(id);
            assert_eq!(s.brightness.to_bits(), 0.0f32.to_bits(), "id {id}");
            assert_eq!(s.contrast.to_bits(), 1.0f32.to_bits(), "id {id}");
        }
        assert_eq!(ColorShift::prop_tint(7).saturation, 0.0);
        // Anything above 6 clamps to id 7.
        assert_eq!(ColorShift::prop_tint(9), ColorShift::prop_tint(7));
        // Id 0 is not a colour: it is neutral.
        assert!(ColorShift::prop_tint(0).is_identity());
    }

    #[test]
    fn identity_shift_builds_the_identity_matrix() {
        assert_eq!(ColorShift::IDENTITY.matrix(), ColorMatrix::IDENTITY);
        assert_eq!(
            ColorShift::IDENTITY.matrix().to_fixed(),
            FixedColorMatrix::IDENTITY
        );
    }

    #[test]
    fn identity_matrix_leaves_every_texel_alone() {
        let m = FixedColorMatrix::IDENTITY;
        for v in 0..=255u32 {
            let texel = 0x7f00_0000 | (v << 16) | (v << 8) | (255 - v);
            assert_eq!(m.adjust_argb8888(texel), texel, "texel {texel:#010x}");
        }
    }

    #[test]
    fn alpha_is_never_touched() {
        let m = ColorShift::prop_tint(1).matrix().to_fixed();
        for a in [0x00u32, 0x01, 0x7f, 0xfe, 0xff] {
            let out = m.adjust_argb8888((a << 24) | 0x0012_3456);
            assert_eq!(out >> 24, a);
        }
    }

    /// Saturation 0 collapses the chroma plane, so every output channel is the
    /// same grey. This is the property that a mirrored channel order would
    /// *not* break — which is exactly why this test does not pin the order.
    #[test]
    fn zero_saturation_produces_grey() {
        let m = ColorShift {
            saturation: 0.0,
            ..ColorShift::IDENTITY
        }
        .matrix()
        .to_fixed();
        for texel in [0x00ff_0000u32, 0x0000_ff00, 0x0000_00ff, 0x0012_3456] {
            let out = m.adjust_argb8888(texel);
            let (b, g, r) = (out & 0xff, (out >> 8) & 0xff, (out >> 16) & 0xff);
            assert!(
                b.abs_diff(g) <= 1 && g.abs_diff(r) <= 1,
                "{texel:#010x} -> {out:#010x} is not grey"
            );
        }
    }

    /// Hue rotates the chroma plane, so a full turn returns (to within the
    /// fixed-point quantisation) to where it started.
    #[test]
    fn full_hue_turn_is_nearly_identity() {
        let m = ColorShift {
            hue: std::f32::consts::TAU,
            ..ColorShift::IDENTITY
        }
        .matrix()
        .to_fixed();
        for texel in [0x00ff_0000u32, 0x0000_ff00, 0x0000_00ff, 0x0080_4020] {
            let out = m.adjust_argb8888(texel);
            for shift in [0, 8, 16] {
                let a = (texel >> shift) & 0xff;
                let b = (out >> shift) & 0xff;
                assert!(a.abs_diff(b) <= 2, "{texel:#010x} -> {out:#010x}");
            }
        }
    }

    /// The channel-order claim, stated as a test so it cannot be "fixed" by
    /// accident: with a small positive hue, row 0's coefficients are the ones
    /// that must land on the texel's **low** byte.
    #[test]
    fn row_zero_drives_the_low_byte() {
        let m = ColorShift {
            hue: 1.0,
            ..ColorShift::IDENTITY
        }
        .matrix()
        .to_fixed();
        let rows = m.rows();
        // Pure blue: only component 0 is non-zero, so each output channel is
        // that row's first coefficient times 255, clamped and shifted.
        let out = m.adjust_argb8888(0x0000_00ff);
        let expect = |coeff: i32| -> u32 {
            let v = coeff.wrapping_mul(255).clamp(0, 0x00ff_ffff);
            #[allow(clippy::cast_sign_loss, reason = "clamped non-negative above")]
            {
                (v as u32) >> 16
            }
        };
        assert_eq!(out & 0xff, expect(rows[0][0]));
        assert_eq!((out >> 8) & 0xff, expect(rows[1][0]));
        assert_eq!((out >> 16) & 0xff, expect(rows[2][0]));
    }

    #[test]
    fn slice_form_matches_the_scalar_form() {
        let m = ColorShift::prop_tint(3).matrix().to_fixed();
        let mut buf: Vec<u32> = (0..64u32)
            .map(|i| 0xff00_0000 | (i * 0x0004_0201))
            .collect();
        let expect: Vec<u32> = buf.iter().map(|&t| m.adjust_argb8888(t)).collect();
        m.adjust_argb8888_slice(&mut buf);
        assert_eq!(buf, expect);
    }

    /// Clamping has an asymmetric low test (`v < 1 => 0`) and a saturating high
    /// bound.
    #[test]
    fn out_of_range_products_clamp_rather_than_wrapping_into_the_output() {
        let huge = FixedColorMatrix([[0x0100_0000, 0, 0, 0], [0, 0, 0, -1], [0, 0, 0, 0]]);
        let out = huge.adjust_argb8888(0x0000_0001);
        assert_eq!(out & 0xff, 0xff, "high clamp");
        assert_eq!((out >> 8) & 0xff, 0x00, "low clamp");
    }
}
