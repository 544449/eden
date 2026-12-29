//! The 24-row framebuffer blend table and the alpha-test ladder, as functions
//! of a material's texture-stage op.
//!
//! The table is 24 rows of three `u32`, and the ladder is the final blending
//! stage. `GR_TEXOPS == 24` bounds the colour op.
//!
//! # Which op indexes this table
//!
//! The material's **per-layer array 4**, mapped through
//! [`super::types::ARRAY4_TABLE`]. For a **single-pass** material the
//! framebuffer blend is `ops[0]`.
//!
//! **Two different things come out of one `ops[]` array**, selected by a
//! layer's position *within its pass*. The layer that starts a pass supplies
//! that pass's **terminating stage** op, which is the framebuffer blend; later
//! layers in the same pass supply **texture-stage** colour ops. One uniform
//! texture-stage op field, two roles. So a layer's op is not in general a
//! framebuffer equation.
//!
//! Neither a layer's op taken indiscriminately (op 6 is a texture-stage
//! combine) nor the sort band is the framebuffer equation.
//!
//! # Blending is disabled by the SENTINEL VALUE `0`, and by nothing else
//!
//! No separate enable bit, no material flag, no per-band override: `op == 0`
//! leaves blending off, and every other op turns it on — **including the
//! identity rows**, which is why `D3DRS_ALPHABLENDENABLE` is worthless as a
//! translucency signal.
//!
//! # What is NOT here, deliberately
//!
//! **Depth state.** The op sets neither `ZWRITEENABLE` nor `ZFUNC`.
//!
//! **Cull.** It comes from a flags word, not from the op.

/// One row of the blend table: two factors, and whether the op
/// demands an alpha test.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct BlendRow {
    /// `D3DRS_SRCBLEND`.
    pub src: BlendFactor,
    /// `D3DRS_DESTBLEND`.
    pub dst: BlendFactor,
    /// The row's third `u32`. When false blending is on with no alpha test;
    /// when true the ladder in [`alpha_test`] runs.
    pub needs_alpha_test: bool,
}

/// A blend factor, as Eden's own closed set rather than as `D3DBLEND`
/// integers: `eden-d3d9`'s, shared with `eden-render`.
pub use eden_d3d9::BlendFactor;

/// The comparison an alpha test applies. Only these two are ever produced.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum CompareFunc {
    /// `D3DCMP_GREATEREQUAL` = 7. Keep the fragment when `alpha >= reference`.
    GreaterEqual,
    /// `D3DCMP_LESSEQUAL` = 4. Keep the fragment when `alpha <= reference`.
    LessEqual,
}

/// A resolved alpha test: the comparison and the reference.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct AlphaTest {
    /// The comparison.
    pub func: CompareFunc,
    /// `D3DRS_ALPHAREF`, in `0..=255` units. A consumer that
    /// needs a normalised float divides by 255.
    pub reference: u8,
}

/// The 24 rows of the table, in order.
///
/// Rows 17..=22 duplicate the equations of 1, 2, 4, 5, 7 and 8. **They are not
/// redundant**: the ladder gives them reference `0x01` where 1 and 2 get
/// `0x80`, so the equation and the reference must both be carried from the op
/// and **neither may be inferred from the other**. Rows 17 and 18 are identity
/// equations with reference `0x01`.
pub const BLEND_TABLE: [BlendRow; 24] = {
    use BlendFactor::{DestColour, InvSrcAlpha, InvSrcColour, One, SrcAlpha, SrcColour, Zero};
    /// A row: source factor, destination factor, alpha test.
    const fn row(src: BlendFactor, dst: BlendFactor, needs_alpha_test: bool) -> BlendRow {
        BlendRow {
            src,
            dst,
            needs_alpha_test,
        }
    }
    [
        row(One, Zero, false),
        row(One, Zero, true),
        row(One, Zero, true),
        row(One, One, false),
        row(SrcAlpha, One, true),
        row(One, SrcAlpha, true),
        row(One, InvSrcColour, false),
        row(SrcAlpha, InvSrcAlpha, true),
        row(InvSrcAlpha, SrcAlpha, true),
        row(SrcColour, InvSrcColour, false),
        row(InvSrcColour, SrcColour, false),
        row(One, InvSrcAlpha, false),
        row(InvSrcAlpha, One, true),
        row(DestColour, Zero, false),
        row(DestColour, SrcColour, false),
        row(Zero, InvSrcColour, false),
        row(Zero, One, false),
        row(One, Zero, true),
        row(One, Zero, true),
        row(SrcAlpha, One, true),
        row(One, SrcAlpha, true),
        row(SrcAlpha, InvSrcAlpha, true),
        row(InvSrcAlpha, SrcAlpha, true),
        row(Zero, Zero, false),
    ]
};

/// `GR_TEXOPS`.
///
/// The bound on the colour op.
pub const GR_TEXOPS: u32 = 24;

/// Bit `n` is set when `BLEND_TABLE[n].needs_alpha_test` is false.
///
/// A single checkable number for the whole third column, and the reason it is
/// worth having: it pins the table's **layout and row count together**. A row
/// inserted, dropped or transposed moves it.
pub const ZERO_ALPHA_TEST_MASK: u32 = 0x0081_EE49;

/// The blend equation for an op, or `None` when the op disables blending.
///
/// `None` is returned for **op 0 only**, and that is the whole of the disable
/// rule. An op at or above [`GR_TEXOPS`] is also `None` — an invalid value is
/// a broken input, and it must not silently become a
/// framebuffer operation.
#[must_use]
pub fn blend(op: u32) -> Option<BlendRow> {
    if op == 0 {
        return None;
    }
    usize::try_from(op)
        .ok()
        .and_then(|index| BLEND_TABLE.get(index))
        .copied()
}

/// The alpha test for an op, or `None` when the op writes none.
///
/// `sharp_cutout` is `GR_TEXFLAG` bit 18, whose only origin is per-layer disk
/// bit 5 (`0x0020` → [`super::flags::TexFlags::SHARP_CUTOUT`]). Few retail
/// layers set it, so the `0xC0` arm is authorable, real, and rarely needed.
///
/// The ladder:
///
/// ```text
/// if !row.needs_alpha_test    -> no test
/// else if op == 5             -> GEQUAL 0x00           (short circuit)
/// else {
///     ref = sharp_cutout ? 0xC0 : (op == 1 || op == 2 ? 0x80 : 0x01);
///     if op == 2 || op == 8   -> LESSEQUAL (0xFF - ref)
///     else                    -> GEQUAL ref
/// }
/// ```
///
/// The inversion applies to ops **2 and 8 only** — not to their duplicate rows
/// 18 and 22, which take the `GEQUAL` arm at reference `0x01`.
#[must_use]
pub fn alpha_test(op: u32, sharp_cutout: bool) -> Option<AlphaTest> {
    let row = blend(op)?;
    if !row.needs_alpha_test {
        return None;
    }
    if op == 5 {
        return Some(AlphaTest {
            func: CompareFunc::GreaterEqual,
            reference: 0x00,
        });
    }
    let reference = if sharp_cutout {
        0xC0
    } else if op == 1 || op == 2 {
        0x80
    } else {
        0x01
    };
    if op == 2 || op == 8 {
        return Some(AlphaTest {
            func: CompareFunc::LessEqual,
            // `0xFF - ref`. `saturating_sub` rather than `-`:
            // the three reachable references (0x01, 0x80, 0xC0) cannot
            // underflow, but saying so structurally beats saying so in a
            // comment, and the arithmetic is then total for every input.
            reference: 0xFFu8.saturating_sub(reference),
        });
    }
    Some(AlphaTest {
        func: CompareFunc::GreaterEqual,
        reference,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The third column, as one number.
    ///
    /// This restates nothing: the mask is **computed** from the table and
    /// compared against the constant, so a row edited on either side fails.
    #[test]
    fn the_zero_alpha_test_set_matches_the_table() {
        let mut mask = 0u32;
        for (index, row) in BLEND_TABLE.iter().enumerate() {
            if !row.needs_alpha_test {
                mask |= 1u32 << index;
            }
        }
        assert_eq!(mask, ZERO_ALPHA_TEST_MASK, "{mask:#010x}");
        assert_eq!(u32::try_from(BLEND_TABLE.len()), Ok(GR_TEXOPS));
    }

    /// The rows a reader is most likely to transpose, spelled out as
    /// `D3DBLEND` integers.
    #[test]
    fn the_named_rows_carry_their_blend_factors() {
        let d3d = |op: usize| {
            let row = BLEND_TABLE[op];
            (row.src.d3d_value(), row.dst.d3d_value())
        };
        assert_eq!(d3d(0), (2, 1), "row 0 is ONE/ZERO");
        assert_eq!(d3d(1), (2, 1), "row 1 is ONE/ZERO, the masked class");
        assert_eq!(d3d(3), (2, 2), "row 3 is additive");
        assert_eq!(d3d(4), (5, 2), "row 4 is SRCALPHA/ONE");
        assert_eq!(d3d(6), (2, 4), "row 6 is ONE/INVSRCCOLOR, never a blend");
        assert_eq!(d3d(7), (5, 6), "row 7 is standard alpha");
        assert_eq!(d3d(13), (9, 1), "row 13 is modulate");
        assert_eq!(d3d(14), (9, 3), "row 14 is modulate2x");
        // The duplicate rows carry their originals' equations exactly; only
        // the alpha REFERENCE differs.
        for (dup, original) in [(17, 1), (18, 2), (19, 4), (20, 5), (21, 7), (22, 8)] {
            assert_eq!(d3d(dup), d3d(original), "row {dup} duplicates {original}");
        }
    }

    /// Op 0 is the only value that disables blending, and that is the whole
    /// rule.
    #[test]
    fn only_op_zero_disables_blending() {
        assert_eq!(blend(0), None);
        for op in 1..GR_TEXOPS {
            assert!(blend(op).is_some(), "op {op} must enable blending");
        }
        // Out of domain is `None` rather than a guessed row.
        assert_eq!(blend(GR_TEXOPS), None);
        assert_eq!(blend(u32::MAX), None);
    }

    /// The ladder, arm by arm.
    #[test]
    fn the_alpha_ladder_takes_each_of_its_arms() {
        let geq = |r| {
            Some(AlphaTest {
                func: CompareFunc::GreaterEqual,
                reference: r,
            })
        };
        let leq = |r| {
            Some(AlphaTest {
                func: CompareFunc::LessEqual,
                reference: r,
            })
        };
        for op in [0, 3, 6, 9, 10, 11, 13, 14, 15, 16, 23] {
            assert_eq!(alpha_test(op, false), None, "op {op}");
            assert_eq!(alpha_test(op, true), None, "op {op} with sharp cutout");
        }
        assert_eq!(alpha_test(1, false), geq(0x80), "the cut-out class");
        assert_eq!(
            alpha_test(2, false),
            leq(0x7F),
            "op 2 INVERTS; it is not GEQUAL 0x80"
        );
        assert_eq!(alpha_test(5, false), geq(0x00), "op 5 short-circuits");
        assert_eq!(alpha_test(7, false), geq(0x01), "classic alpha");
        assert_eq!(
            alpha_test(8, false),
            leq(0xFE),
            "op 8 inverts at the default reference"
        );
        // The pair that makes "the reference tells you the equation" false, so
        // it is asserted rather than described.
        assert_eq!(alpha_test(17, false), geq(0x01), "row 17 is NOT 0x80");
        assert_eq!(alpha_test(18, false), geq(0x01), "row 18 is NOT inverted");
        assert_eq!(BLEND_TABLE[17].src, BLEND_TABLE[1].src);
        assert_eq!(BLEND_TABLE[18].src, BLEND_TABLE[2].src);
        // The sharp-cutout arm raises the reference and still inverts on 2/8.
        assert_eq!(alpha_test(1, true), geq(0xC0));
        assert_eq!(alpha_test(7, true), geq(0xC0));
        assert_eq!(alpha_test(2, true), leq(0x3F));
        assert_eq!(alpha_test(8, true), leq(0x3F));
        // ...but never on op 5, which short-circuits before the flag is read.
        assert_eq!(alpha_test(5, true), geq(0x00));
        // Every other tested row takes the default references.
        for op in [4, 12, 17, 18, 19, 20, 21, 22] {
            assert_eq!(alpha_test(op, false), geq(0x01), "op {op}");
            assert_eq!(alpha_test(op, true), geq(0xC0), "op {op} with sharp cutout");
        }
    }
}
