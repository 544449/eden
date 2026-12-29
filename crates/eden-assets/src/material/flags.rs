//! The two flag decoders.
//!
//! Both are pure functions from one small disk field to runtime words. They
//! are in their own module because the normalisation in [`TexFlags::decode`]
//! is the part a reimplementation silently gets wrong: the file can express
//! contradictory bit pairs and they are **canonicalised rather than
//! rejected**, so a parser that skips the rules diverges on exactly those
//! materials and the divergence is invisible.

/// `(disk bit, runtime bit)` for each texture-flag bit a 16-bit field can
/// carry: every disk bit set ORs its runtime bit in ([`TexFlags::decode_wide`]).
/// Not sorted by either column: disk `0x800` and `0x1000` sit between `0x8` and
/// `0x20`, and disk `0x10` comes late.
const BIT_MAP: [(u16, u32); 16] = [
    (0x0001, 0x0000_0001),
    (0x0002, 0x0000_0002),
    (0x0004, 0x0000_0008),
    (0x0008, 0x0000_0020),
    (0x0800, 0x0000_0010),
    (0x1000, 0x0000_0040),
    (0x0020, 0x0004_0000),
    (0x0040, 0x0000_0800),
    (0x0080, 0x0000_0080),
    (0x0100, 0x0000_0100),
    (0x0200, 0x0000_0200),
    (0x0400, 0x0000_0400),
    (0x2000, 0x0000_4000),
    (0x4000, 0x0000_8000),
    (0x0010, 0x0020_0000),
    (0x8000, 0x0002_0000),
];

/// The one disk bit past 16 bits (a 32-bit field reaches it), checked after
/// [`BIT_MAP`], and its runtime bit.
const WIDE_DISK_BIT: u32 = 0x0001_0000;
const WIDE_RUNTIME_BIT: u32 = 0x0008_0000;

/// Per-layer texture flags, after the decoder's bit permutation **and**
/// its four normalisation rules.
///
/// [`TexFlags::decode`] is the only constructor. There is deliberately no
/// `from_bits_retain`-style escape hatch: the normalisation is what makes two
/// different disk words mean the same thing, and a constructor that skipped
/// it would let a caller build a state that cannot occur.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct TexFlags(u32);

impl TexFlags {
    /// The transform flag, runtime bit 11.
    ///
    /// Gates the cross-array invariant: a generated
    /// texcoord *without* this flag must carry a zero texgen index.
    pub const TRANSFORM: u32 = 0x0000_0800;

    /// Runtime bit 21 — the exemption from the layered dialect's texture
    /// index bound check. A layer carrying it may name an index past the
    /// string table's end and is accepted, so the bound cannot be
    /// hoisted into an unconditional invariant.
    pub const TEXTURE_BOUND_EXEMPT: u32 = 0x0020_0000;

    /// Runtime bit 18, the `ALPHAREF 0xC0` "sharp cutout" selector.
    ///
    /// **Disk bit 5 (`0x0020`) is its only origin.**
    pub const SHARP_CUTOUT: u32 = 0x0004_0000;

    /// The pair the layered parser ORs across a material's layers; if either
    /// bit survives, the material's second flag word gets bit `1`.
    pub const MATERIAL_BIT1_TRIGGER: u32 = 0x0000_0060;

    /// Decodes one 16-bit disk word.
    ///
    /// Disk `0x10000` maps too, but a model's 16-bit field cannot reach it; the
    /// effect table does ([`TexFlags::decode_wide`]).
    #[must_use]
    pub fn decode(raw: u16) -> Self {
        Self::decode_wide(u32::from(raw))
    }

    /// [`TexFlags::decode`] of a 32-bit word, with the seventeenth branch:
    /// disk `0x10000` → runtime `0x80000`. The model effect table's per-layer
    /// flags use it.
    #[must_use]
    #[allow(
        clippy::verbose_bit_mask,
        reason = "each mask test is one rule of the decode; `trailing_zeros` would obscure it"
    )]
    pub fn decode_wide(raw: u32) -> Self {
        let mut r: u32 = 0;
        for (disk, runtime) in BIT_MAP {
            if raw & u32::from(disk) != 0 {
                r |= runtime;
            }
        }
        if raw & WIDE_DISK_BIT != 0 {
            r |= WIDE_RUNTIME_BIT;
        }

        // The four normalisation rules, in order. The first
        // three resolve mutually exclusive pairs by clearing *both* members;
        // the last two say bits 3..=6 and bits 0..=1 only exist together.
        if r & 0x03 == 0x03 {
            r &= !0x03;
        }
        if r & 0x28 == 0x28 {
            r &= !0x28;
        }
        if r & 0x50 == 0x50 {
            r &= !0x50;
        }
        if r & 0x03 == 0 {
            r &= !0x78;
        }
        if r & 0x78 == 0 {
            r &= !0x03;
        }
        Self(r)
    }

    /// The decoded word.
    #[must_use]
    pub const fn bits(self) -> u32 {
        self.0
    }

    /// Whether every bit in `mask` is set.
    #[must_use]
    pub const fn contains(self, mask: u32) -> bool {
        self.0 & mask == mask
    }
}

/// The two words a material's flag byte decodes into.
///
/// Both dialects decode byte 0 the same way.
///
/// The field names claim no meaning.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct MaterialFlags {
    /// The producible set is exactly `{0x40, 0x80, 0x20000, 0x40000, 0x80000}`,
    /// which is why a file can **never** reach sort bands 12/13/14: those need
    /// `0x100000 / 0x200000 / 0x400000`, and no disk byte produces them.
    pub word0: u32,
    /// `((b0 >> 2) & 0xC) | (b0 & 2)`, so the producible set is `{0, 2, 4, 8,
    /// 0xA, 0xC, 0xE}` before the `| 1` below.
    ///
    /// This is the word [`MaterialFlags::cull`] reads. Bit `1` is set
    /// afterwards: unconditionally in the binary dialect, and in the layered
    /// dialect when any of the material's layers carries
    /// [`TexFlags::MATERIAL_BIT1_TRIGGER`].
    pub word1: u32,
}

impl MaterialFlags {
    /// Decodes a material record's byte 0.
    #[must_use]
    pub fn decode(b0: u8) -> Self {
        let mut word0: u32 = if b0 & 2 != 0 { 0x0002_0000 } else { 0 };
        if b0 & 4 != 0 {
            word0 |= 0x0008_0000;
        }
        if b0 & 6 == 6 {
            word0 |= 0x0004_0000;
        }
        if b0 & 1 != 0 {
            word0 |= 0x0000_0080;
        }
        if b0 & 8 != 0 {
            word0 |= 0x0000_0040;
        }
        let wide = u32::from(b0);
        let word1 = (wide >> 2 & 0xC) | (wide & 2);
        Self { word0, word1 }
    }

    /// Sets [`MaterialFlags::word1`]'s bit `1`, as both parsers do.
    #[must_use]
    pub const fn with_word1_bit1(self) -> Self {
        Self {
            word0: self.word0,
            word1: self.word1 | 1,
        }
    }

    /// Whether a **layered** material's textures are loaded with one level and
    /// no mip chain ([`MaterialFlags::word1`]'s bit 8, from `b0`'s bit 5). The
    /// bit is also set on every material a particle cloud draws with.
    #[must_use]
    pub const fn one_level(self) -> bool {
        self.word1 & 8 != 0
    }

    /// The face-culling mode, from [`MaterialFlags::word1`].
    ///
    /// `word0` can never contain `4` or `8` (see its producible set). `word1`
    /// reaches both bits, from `b0`'s bits 4 and 5 respectively.
    #[must_use]
    pub const fn cull(self) -> Cull {
        if self.word1 & 4 != 0 {
            Cull::Ccw
        } else if self.word1 & 8 != 0 {
            Cull::Cw
        } else {
            Cull::None
        }
    }
}

/// Which faces a material discards.
///
/// Renderer-neutral by construction: three named cases, no API's enum values.
/// `eden-render` maps them; nothing here knows there is a GPU.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum Cull {
    /// Draw both faces. The default.
    #[default]
    None,
    /// Discard counter-clockwise faces.
    Ccw,
    /// Discard clockwise faces.
    Cw,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The permutation, applied to one disk bit at a time. Single bits cannot
    /// trip any normalisation rule that clears a *pair*, but three of them
    /// land in `0x78` or `0x03` and are cleared by rules 4 and 5 — which is
    /// itself the point of the rules, so those are asserted as they land.
    #[test]
    fn each_disk_bit_maps_to_its_documented_runtime_bit() {
        // By disk bit.
        let expected: [(u16, u32); 16] = [
            (0x0001, 0x0000_0001),
            (0x0002, 0x0000_0002),
            (0x0004, 0x0000_0008),
            (0x0008, 0x0000_0020),
            (0x0010, 0x0020_0000),
            (0x0020, 0x0004_0000),
            (0x0040, 0x0000_0800),
            (0x0080, 0x0000_0080),
            (0x0100, 0x0000_0100),
            (0x0200, 0x0000_0200),
            (0x0400, 0x0000_0400),
            (0x0800, 0x0000_0010),
            (0x1000, 0x0000_0040),
            (0x2000, 0x0000_4000),
            (0x4000, 0x0000_8000),
            (0x8000, 0x0002_0000),
        ];
        for (disk, runtime) in expected {
            let got = TexFlags::decode(disk).bits();
            // A lone bit inside 0x78 is cleared by rule 4 (needs bit 0 or 1);
            // a lone bit inside 0x03 is cleared by rule 5 (needs one of 3..6).
            let cleared = runtime & 0x78 != 0 || runtime & 0x03 != 0;
            if cleared {
                assert_eq!(got, 0, "disk {disk:#06x} should normalise away");
            } else {
                assert_eq!(got, runtime, "disk {disk:#06x}");
            }
        }
    }

    /// The wide disk bit reaches its runtime bit through `decode_wide` only;
    /// the 16-bit `decode` cannot express it.
    #[test]
    fn the_wide_disk_bit_needs_a_32_bit_field() {
        assert_eq!(TexFlags::decode_wide(0x0001_0000).bits(), 0x0008_0000);
        assert_eq!(
            TexFlags::decode_wide(0x0001_8000).bits(),
            0x0008_0000 | 0x0002_0000
        );
        assert_eq!(TexFlags::decode_wide(0x0002_0000).bits(), 0);
    }

    #[test]
    fn a_pair_of_disk_bits_survives_where_a_lone_bit_does_not() {
        // 0x0001 -> runtime 0x01 alone is cleared by rule 5; paired with
        // 0x0004 -> runtime 0x08 it satisfies both rules and both survive.
        assert_eq!(TexFlags::decode(0x0001).bits(), 0);
        assert_eq!(TexFlags::decode(0x0004).bits(), 0);
        assert_eq!(TexFlags::decode(0x0005).bits(), 0x09);
    }

    #[test]
    fn contradictory_pairs_are_canonicalised_not_rejected() {
        // Runtime bits 0 and 1 come from disk 0x0001 and 0x0002. Setting both
        // trips rule 1, which clears both; rule 5 then has nothing to keep.
        assert_eq!(TexFlags::decode(0x0003).bits(), 0);
        // Runtime 0x08|0x20 (disk 0x0004|0x0008) trips rule 2. With disk
        // 0x0001 present to satisfy rule 4, the 0x28 pair still clears, and
        // then rule 5 removes the lone 0x01.
        assert_eq!(TexFlags::decode(0x000D).bits(), 0);
        // Runtime 0x10|0x40 (disk 0x0800|0x1000) trips rule 3, same shape.
        assert_eq!(TexFlags::decode(0x1801).bits(), 0);
    }

    #[test]
    fn the_transform_and_exempt_bits_come_from_the_bits_documented() {
        assert!(TexFlags::decode(0x0040).contains(TexFlags::TRANSFORM));
        assert!(TexFlags::decode(0x0010).contains(TexFlags::TEXTURE_BOUND_EXEMPT));
        assert!(TexFlags::decode(0x0020).contains(TexFlags::SHARP_CUTOUT));
        // and from no other disk bit, single or combined
        for raw in 0..=u16::MAX {
            assert_eq!(
                TexFlags::decode(raw).contains(TexFlags::SHARP_CUTOUT),
                raw & 0x0020 != 0,
                "raw {raw:#06x}"
            );
        }
    }

    #[test]
    #[allow(
        clippy::verbose_bit_mask,
        reason = "deliberately re-states the rules in the client's own form"
    )]
    fn decode_is_idempotent_over_every_disk_word() {
        // Normalisation must reach a fixed point: re-running the rules on an
        // already-decoded word must not change it. If it did, a single pass
        // would not be enough.
        for raw in 0..=u16::MAX {
            let once = TexFlags::decode(raw).bits();
            let mut r = once;
            if r & 0x03 == 0x03 {
                r &= !0x03;
            }
            if r & 0x28 == 0x28 {
                r &= !0x28;
            }
            if r & 0x50 == 0x50 {
                r &= !0x50;
            }
            if r & 0x03 == 0 {
                r &= !0x78;
            }
            if r & 0x78 == 0 {
                r &= !0x03;
            }
            assert_eq!(r, once, "raw {raw:#06x}");
        }
    }

    #[test]
    fn material_flag_word0_producible_set_is_exactly_five_bits() {
        let mut seen: u32 = 0;
        for b0 in 0..=u8::MAX {
            seen |= MaterialFlags::decode(b0).word0;
        }
        // Never 0x100000/0x200000/0x400000 — the three bits that select
        // sort bands 12/13/14. That is why a file-only route cannot reach
        // the stencil bands.
        assert_eq!(seen, 0x40 | 0x80 | 0x0002_0000 | 0x0004_0000 | 0x0008_0000);
        assert_eq!(seen & 0x0070_0000, 0);
    }

    #[test]
    fn material_flag_word1_carries_the_cull_bits_and_word0_cannot() {
        for b0 in 0..=u8::MAX {
            let f = MaterialFlags::decode(b0);
            assert_eq!(f.word1 & !0xEu32, 0, "b0 {b0:#04x}");
            assert_eq!(f.word0 & 0xC, 0, "b0 {b0:#04x}");
        }
        // b0 bit 4 -> word1 bit 2 (value 4) -> CCW.
        assert_eq!(MaterialFlags::decode(0x10).cull(), Cull::Ccw);
        // b0 bit 5 -> word1 bit 3 (value 8) -> CW.
        assert_eq!(MaterialFlags::decode(0x20).cull(), Cull::Cw);
        // CCW wins when both are set.
        assert_eq!(MaterialFlags::decode(0x30).cull(), Cull::Ccw);
        assert_eq!(MaterialFlags::decode(0x00).cull(), Cull::None);
    }

    #[test]
    fn material_flag_bit_six_needs_both_of_bits_one_and_two() {
        // word0 0x40000 requires (b0 & 6) == 6, not either bit alone.
        assert_eq!(MaterialFlags::decode(0x02).word0 & 0x0004_0000, 0);
        assert_eq!(MaterialFlags::decode(0x04).word0 & 0x0004_0000, 0);
        assert_ne!(MaterialFlags::decode(0x06).word0 & 0x0004_0000, 0);
    }
}
