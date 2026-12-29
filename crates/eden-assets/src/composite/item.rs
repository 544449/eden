//! The composite **item** record: which `.dat` images one wearable piece
//! contributes, for each of the two **sexes**.
//!
//! This module holds the *semantics* of one record — what each of its twelve
//! words means and how the component's set reads them. The record's on-disk
//! form is **variable length** and lives in [`super::data`], which reads it;
//! the twelve-word shape here is what both the client and Eden hold after
//! construction.
//!
//! # The field meanings
//!
//! The loader scatters the *k*-th present field to word `ctz(bit) + 1` of the record, with `ctz(bit) < 11`: eleven fields and one flags word, which is why [`ITEM_WORDS`] is 12. The component's set reads them:
//!
//! ```text
//! set(component, uint itemId, uint sex, uint res, int *err)
//!
//! resOff              = (sex == 0) ? 0 : 5;
//! component.geometry  = item[resOff + 1];
//! component.colour_a  = item[resOff + 2];   // -> blit slot 1, the armour atlas
//! component.mask_a    = item[resOff + 3];
//! component.colour_b  = item[resOff + 4];   // -> blit slot 0, the skin atlas
//! component.mask_b    = item[resOff + 5];
//! ```
//!
//! So words `1..=5` are the **sex 0** set, `6..=10` the **sex 1** set, and
//! word `11` is the UI-preview geometry override that the component's set never
//! reads — see [`CompositeItem::ground_file_id`].
//!
//! # The selector is sex, not resolution
//!
//! The two sets (words `1..=5` and `6..=10`) are **not** a full- and a
//! half-resolution set: a consumer that read words `1..=5` for a sex-1
//! character would fetch the other sex's geometry *and* its whole texture
//! set: no error, no assertion, plausible ids, wrong character.
//!
//! The composite player's geometry get, its constructor and the completeness
//! check all pick word 1 or word 6 by the character's sex.

//! Resolution is carried separately: the component's set takes it as its next argument, and
//!    the composite item-files lookup as `id + 1` on a *texture* field, the `N` full / `N +
//!    1` half `.dat` pairing that [`Quality`] below carries.
//!
//! # The flags word does double duty
//!
//! `item[0]` is both the loader's **presence mask** (bits `0..=10`, see
//! [`super::data::PRESENCE_MASK`]) and the flags word the component's set
//! tests. The two uses do not overlap: every flag bit `Set` reads —
//! `0x800`, `0x4000`, and the `< 0x0380_0000` threshold on the whole word —
//! sits **above** bit 10. That is a real unification, not a coincidence, and
//! it is why the presence mask stops at eleven bits rather than sixteen.
//!
//! The record is twelve words, not eleven (the twelfth is field 11 above), and
//! its two halves are the two sexes, not full and half resolution.

use super::layout::Sex;

/// Words in one runtime record: one flags word plus eleven fields.
pub const ITEM_WORDS: usize = 12;

/// One sex's five file ids.
///
/// Every field is a raw `.dat` file id: the id-to-path conversion
/// refuses a file id with the reserved bit set and hands it
/// straight to the id-to-path conversion. In the retail file they reach 375810.
///
/// `0` means **absent**: each record is zero-filled before the load, so a zero is
/// always a field the file did not supply.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub struct ItemFiles {
    /// The piece's geometry file (`item[resOff + 1]`). Not a texture; carried
    /// because it is part of the record and the mesh side will want it.
    pub geometry: u32,
    /// Pair **A** colour image (`item[resOff + 2]`) — composited into blit
    /// slot 1, the armour atlas, with op `0`.
    pub colour_a: u32,
    /// Pair **A** dye mask (`item[resOff + 3]`).
    pub mask_a: u32,
    /// Pair **B** colour image (`item[resOff + 4]`) — composited into blit
    /// slot 0, the skin atlas, with op `1`.
    pub colour_b: u32,
    /// Pair **B** dye mask (`item[resOff + 5]`).
    pub mask_b: u32,
}

/// One constructed item record: the flags word, both sexes' field sets, and
/// field 11.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub struct CompositeItem {
    /// `item[0]`: the presence mask in bits `0..=10`, flags above. See the
    /// module docs.
    pub flags: u32,
    /// `item[1..=5]`, the set the component's set reads at `resOff = 0` — the
    /// **sex 0** set.
    pub sex0: ItemFiles,
    /// `item[6..=10]`, the set read at `resOff = 5` — the **sex 1** set.
    pub sex1: ItemFiles,
    /// `item[11]` — presence bit 10: the **UI-preview geometry override**.
    ///
    /// The composite player's geometry get reads word 11 **first** and returns
    /// it whenever it is non-zero, falling through to the sex-selected geometry
    /// (word 1 or
    /// word 6) only when it is `0`. Only the UI asks for it, so this is the
    /// sex-independent geometry an item is drawn with in inventory and
    /// equipment previews. The in-world path runs through the component's set,
    /// which reads only `resOff + 1..=5` and never touches it.
    pub ground_file_id: u32,
}

impl CompositeItem {
    /// Builds a record from its twelve words, in the loader's own order.
    ///
    /// This is the seam [`super::data::CompositeData::parse`] fills after
    /// scattering the file's sparse fields — it is deliberately *not* a byte
    /// parser. There is no 48-byte run of bytes in any archive record with
    /// this layout, so a `&[u8]` entry point here would be an invitation to
    /// point it at the file and get plausible nonsense.
    #[must_use]
    pub const fn from_words(w: [u32; ITEM_WORDS]) -> Self {
        Self {
            flags: w[0],
            sex0: ItemFiles {
                geometry: w[1],
                colour_a: w[2],
                mask_a: w[3],
                colour_b: w[4],
                mask_b: w[5],
            },
            sex1: ItemFiles {
                geometry: w[6],
                colour_a: w[7],
                mask_a: w[8],
                colour_b: w[9],
                mask_b: w[10],
            },
            ground_file_id: w[11],
        }
    }

    /// The twelve words back, the inverse of [`CompositeItem::from_words`].
    #[must_use]
    pub const fn words(&self) -> [u32; ITEM_WORDS] {
        [
            self.flags,
            self.sex0.geometry,
            self.sex0.colour_a,
            self.sex0.mask_a,
            self.sex0.colour_b,
            self.sex0.mask_b,
            self.sex1.geometry,
            self.sex1.colour_a,
            self.sex1.mask_a,
            self.sex1.colour_b,
            self.sex1.mask_b,
            self.ground_file_id,
        ]
    }

    /// The file ids for one sex — the client's `resOff = (sex == 0) ? 0 : 5`.
    ///
    /// [`Sex`] is bounded to `0..CHAR_APPEARANCE_SEXES`, which is 2, so the
    /// `else` arm is sex 1 and there is no third case to handle.
    #[must_use]
    pub const fn files(&self, sex: Sex) -> &ItemFiles {
        if sex.index() == 0 {
            &self.sex0
        } else {
            &self.sex1
        }
    }

    /// The composite type this item fills — the flags word's top ten bits.
    ///
    /// The composite player's item set picks a worn piece's component from
    /// these bits of its record. So a worn piece names its own slot; the
    /// summary does not have to, which is why
    /// [`super::ModelPart::composite_type`] is `None` for one.
    ///
    /// Pass it to [`super::component_for_type`] to get the body region, which
    /// is what the component lookup is.
    #[must_use]
    pub const fn composite_type(&self) -> u32 {
        self.flags >> 22
    }

    /// Whether pair **A**'s dye mask is used.
    ///
    /// The component's set verbatim: when
    /// `flags < 0x0380_0000` both masks are enabled unconditionally,
    /// otherwise pair A's is enabled only when its mask file id is non-zero.
    ///
    /// **That threshold is [`composite_type`](Self::composite_type) `< 14`**,
    /// and it is exact rather than approximate: `0x0380_0000` is `14 << 22`,
    /// so comparing the whole word against it *is* comparing the top ten bits
    /// against 14. Types `0..=13` therefore mask unconditionally and types `14`
    /// and up mask only when they ship an image, which is the behaviour a
    /// late-added category of item needs and the base body does not.
    #[must_use]
    pub const fn mask_a_enabled(&self, sex: Sex) -> bool {
        self.flags < 0x0380_0000 || self.files(sex).mask_a != 0
    }

    /// Whether pair **B**'s dye mask is used.
    ///
    /// Same shape as [`CompositeItem::mask_a_enabled`], with one extra term:
    /// bit `0x800` of the flags word forces pair B's mask on even when its
    /// file id is zero.
    #[must_use]
    pub const fn mask_b_enabled(&self, sex: Sex) -> bool {
        self.flags < 0x0380_0000 || self.files(sex).mask_b != 0 || self.flags & 0x800 != 0
    }
}

/// The `quality` argument of the item texture cache create,
/// which decides *which* `.dat` file a source image comes
/// from and whether its top mip survives.
///
/// This **is** the resolution, and it is one of the three places resolution is
/// carried — none of which is the choice of field set. See the module docs.
///
/// Only the low two bits are read, and they are read separately:
///
/// | bits | file loaded | then |
/// |---|---|---|
/// | `0` | `id` | as-is |
/// | `1` | **`id + 1`** | as-is |
/// | `2` | `id`, or `id + 1` upscaled 2x if `id` does not exist | as-is |
/// | `3` | `id` | top mip removed |
///
/// The consequence that matters offline: **each composite source image is a
/// pair of `.dat` ids, `N` full-size and `N + 1` half-size**, and the client
/// has a 2x upscale fallback for a missing `N` (recorded in the cache entry as
/// a low-quality flag so a later full-quality request evicts and rebuilds).
/// The retail file shows the pairing directly — consecutive ids in words 1
/// and 6 of the same record.
///
/// `effectiveId = fileId + ((quality & 1) & !(quality & 2))`. The cache key is
/// `(quality << 31) | fileId` — one `u32`, carrying only bit 0 of the quality
/// and the *original* file id.
///
/// The component's set passes `2` at full resolution and `1` at half. The
/// component's update passes `0` and `1`.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Quality(u32);

impl Quality {
    /// Wraps a raw quality value.
    #[must_use]
    pub const fn new(raw: u32) -> Self {
        Self(raw)
    }

    /// The raw value.
    #[must_use]
    pub const fn raw(self) -> u32 {
        self.0
    }

    /// The file id actually opened for a source image whose record names
    /// `base`: `base + 1` exactly when bit 0 is set and bit 1 is clear.
    ///
    /// Saturates rather than wrapping at `u32::MAX`, which the client's `+ 1`
    /// would wrap; a file id that high is not reachable from a real record
    /// (`FILE_ID_RESERVED_BIT` is asserted clear), so the difference is
    /// unobservable and the saturating form cannot produce id `0`, which means
    /// "absent" everywhere else in this module.
    #[must_use]
    pub const fn source_file_id(self, base: u32) -> u32 {
        if self.0 & 1 != 0 && self.0 & 2 == 0 {
            base.saturating_add(1)
        } else {
            base
        }
    }

    /// Whether the client removes mip level 0 after loading — quality `3`.
    #[must_use]
    pub const fn drops_top_level(self) -> bool {
        self.0 & 3 == 3
    }

    /// Whether the "hi-res file absent" path can run: bit 1 set, bit 0 clear.
    /// On that path the client loads `base + 1`, doubles it, and flags the
    /// cache entry low-quality.
    #[must_use]
    pub const fn may_upscale_from_half(self) -> bool {
        self.0 & 2 != 0 && self.0 & 1 == 0
    }

    /// The cache key `(quality << 31) | file_id`.
    #[must_use]
    pub const fn cache_key(self, file_id: u32) -> u32 {
        (self.0 << 31) | file_id
    }
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::cast_possible_truncation,
        clippy::arithmetic_side_effects,
        reason = "test arithmetic over small known values"
    )]

    use super::*;

    fn sex(n: u8) -> Sex {
        Sex::new(n).expect("sex in range")
    }

    /// A record with every field distinct, so a swapped pair is visible.
    fn item() -> CompositeItem {
        CompositeItem::from_words([
            0x0000_0801,
            0x1001,
            0x1002,
            0x1003,
            0x1004,
            0x1005,
            0x2001,
            0x2002,
            0x2003,
            0x2004,
            0x2005,
            0xdead_beef,
        ])
    }

    #[test]
    fn fields_land_where_the_client_reads_them() {
        let it = item();
        assert_eq!(it.flags, 0x0000_0801);
        assert_eq!(
            it.sex0,
            ItemFiles {
                geometry: 0x1001,
                colour_a: 0x1002,
                mask_a: 0x1003,
                colour_b: 0x1004,
                mask_b: 0x1005,
            }
        );
        assert_eq!(
            it.sex1,
            ItemFiles {
                geometry: 0x2001,
                colour_a: 0x2002,
                mask_a: 0x2003,
                colour_b: 0x2004,
                mask_b: 0x2005,
            }
        );
        assert_eq!(it.ground_file_id, 0xdead_beef);
        assert_eq!(it.files(sex(0)).colour_a, 0x1002);
        assert_eq!(it.files(sex(1)).colour_a, 0x2002);
    }

    #[test]
    fn mask_gates_follow_the_client_rules() {
        let mut it = item();

        // Below the threshold: both masks on regardless of the file ids.
        it.flags = 0x0037_ffff;
        it.sex0.mask_a = 0;
        it.sex0.mask_b = 0;
        assert!(it.mask_a_enabled(sex(0)));
        assert!(it.mask_b_enabled(sex(0)));

        // At or above it: each mask needs its own file id ...
        it.flags = 0x0380_0000;
        assert!(!it.mask_a_enabled(sex(0)));
        assert!(!it.mask_b_enabled(sex(0)));
        it.sex0.mask_a = 7;
        assert!(it.mask_a_enabled(sex(0)));
        assert!(!it.mask_b_enabled(sex(0)));

        // ... except that bit 0x800 forces pair B's on.
        it.flags = 0x0380_0800;
        assert!(it.mask_b_enabled(sex(0)));

        // The gates are per-sex, because the file ids they test are.
        it.flags = 0x0380_0000;
        it.sex0.mask_a = 7;
        it.sex1.mask_a = 0;
        assert!(it.mask_a_enabled(sex(0)));
        assert!(!it.mask_a_enabled(sex(1)));
    }

    /// The `.dat` pairing rule, over every quality value the two callers use
    /// plus the two that only the bit tests reach.
    #[test]
    fn quality_selects_the_paired_file_id() {
        assert_eq!(Quality::new(0).source_file_id(100), 100);
        assert_eq!(Quality::new(1).source_file_id(100), 101);
        assert_eq!(Quality::new(2).source_file_id(100), 100);
        assert_eq!(Quality::new(3).source_file_id(100), 100);
        assert!(!Quality::new(0).drops_top_level());
        assert!(!Quality::new(1).drops_top_level());
        assert!(!Quality::new(2).drops_top_level());
        assert!(Quality::new(3).drops_top_level());
        assert!(!Quality::new(0).may_upscale_from_half());
        assert!(!Quality::new(1).may_upscale_from_half());
        assert!(Quality::new(2).may_upscale_from_half());
        assert!(!Quality::new(3).may_upscale_from_half());
    }

    #[test]
    fn quality_never_produces_the_absent_sentinel() {
        assert_eq!(Quality::new(1).source_file_id(u32::MAX), u32::MAX);
        assert_ne!(Quality::new(1).source_file_id(u32::MAX), 0);
    }

    #[test]
    fn cache_key_carries_only_bit_zero_of_the_quality() {
        assert_eq!(Quality::new(0).cache_key(0x1234), 0x1234);
        assert_eq!(Quality::new(1).cache_key(0x1234), 0x8000_1234);
        // Bit 1 does not reach the key: quality 2 keys the same as quality 0.
        assert_eq!(
            Quality::new(2).cache_key(0x1234),
            Quality::new(0).cache_key(0x1234)
        );
        assert_eq!(
            Quality::new(3).cache_key(0x1234),
            Quality::new(1).cache_key(0x1234)
        );
    }
}
