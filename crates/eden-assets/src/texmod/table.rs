//! The loaded packs, in the user's order, and the one table that says which
//! entry replaces a hash.
//!
//! # The rules
//!
//! - **Order**: GWToolbox's, **the top pack wins**; the
//!   list keeps an order the user can change ([`PackList::move_pack`]), the
//!   UI later. Within a pack the first entry for a hash wins.
//! - **The table is rebuilt from scratch on every change**, so removing or
//!   disabling a pack restores the lower pack it was hiding. **Deviation
//!   (a)** (fixed): gMod's `RemoveFile` drops the hash, and the
//!   lower pack's entry stays lost until it is loaded again.
//! - **Cubes are never replaced**: [`PackList::resolve`] answers
//!   `None` for [`TextureKind::Cube`]; a cube is hashed for capture only.
//! - **The CRC-64**: an entry whose hash is above `0xFFFFFFFF` matches a
//!   texture's CRC-64, any other its CRC-32. The CRC-64 is worth computing
//!   only while such an entry is loaded ([`PackList::needs_crc64`]).
//!   `Deviation` (harmless): gMod latches it on for the session; here it
//!   follows the loaded set. Where a texture matches both an entry by its
//!   CRC-32 and another by its CRC-64, the higher pack wins (assumed).
//!
//! Source: behaviour read from gMod (GPL-3.0) and GWToolbox++ (MIT) —
//! no gMod code transcribed.

use std::collections::HashMap;

use super::hash::HashTuple;
use super::pack::PackIndex;

/// Whether a texture is flat or a cube map.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextureKind {
    /// A 2-D texture: replaceable.
    Flat,
    /// A cube map: hashed for capture, never replaced.
    Cube,
}

/// Which entry of which pack replaces a hash.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct EntryRef {
    /// The pack's place in the list (0 is the top).
    pub pack: usize,
    /// The entry's place in the pack's index.
    pub entry: usize,
}

/// One loaded pack.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackSlot {
    /// What the user loaded it as (its path), shown in the list.
    pub name: String,
    /// Whether its entries take part in the table.
    pub enabled: bool,
    /// Its textures.
    pub index: PackIndex,
}

/// The loaded packs and the effective table.
#[derive(Clone, Debug, Default)]
pub struct PackList {
    packs: Vec<PackSlot>,
    effective: HashMap<u64, EntryRef>,
    crc64: bool,
}

impl PackList {
    /// The packs, top first.
    #[must_use]
    pub fn packs(&self) -> &[PackSlot] {
        &self.packs
    }

    /// Adds a pack at the bottom (the lowest priority); its place.
    pub fn push(&mut self, name: String, index: PackIndex) -> usize {
        self.packs.push(PackSlot {
            name,
            enabled: true,
            index,
        });
        self.rebuild();
        self.packs.len().saturating_sub(1)
    }

    /// Removes pack `at`; what was below moves up.
    pub fn remove(&mut self, at: usize) -> Option<PackSlot> {
        if at >= self.packs.len() {
            return None;
        }
        let slot = self.packs.remove(at);
        self.rebuild();
        Some(slot)
    }

    /// Removes every pack (GWToolbox's *Unload all*).
    pub fn clear(&mut self) {
        self.packs.clear();
        self.rebuild();
    }

    /// Moves pack `from` to place `to` (0 is the top); `false` when either
    /// is past the list.
    pub fn move_pack(&mut self, from: usize, to: usize) -> bool {
        if from >= self.packs.len() || to >= self.packs.len() {
            return false;
        }
        let slot = self.packs.remove(from);
        self.packs.insert(to, slot);
        self.rebuild();
        true
    }

    /// Enables or disables pack `at`; `false` past the list.
    pub fn set_enabled(&mut self, at: usize, enabled: bool) -> bool {
        let Some(slot) = self.packs.get_mut(at) else {
            return false;
        };
        slot.enabled = enabled;
        self.rebuild();
        true
    }

    /// Whether nothing would be replaced: the zero-cost check a decode site
    /// makes before it builds an upload view.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.effective.is_empty()
    }

    /// Whether some enabled entry needs a texture's CRC-64.
    #[must_use]
    pub const fn needs_crc64(&self) -> bool {
        self.crc64
    }

    /// The entry replacing a texture with these hashes, if any.
    #[must_use]
    pub fn resolve(&self, kind: TextureKind, hashes: HashTuple) -> Option<EntryRef> {
        if kind == TextureKind::Cube {
            return None;
        }
        let by32 = self.effective.get(&u64::from(hashes.crc32)).copied();
        let by64 = hashes
            .crc64
            .filter(|&h| h > u64::from(u32::MAX))
            .and_then(|h| self.effective.get(&h).copied());
        match (by32, by64) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    /// The effective table again, from the enabled packs top to bottom,
    /// each pack's entries in order: the first claim on a hash wins.
    fn rebuild(&mut self) {
        self.effective.clear();
        for (pack, slot) in self.packs.iter().enumerate() {
            if !slot.enabled {
                continue;
            }
            for (entry, e) in slot.index.entries.iter().enumerate() {
                self.effective
                    .entry(e.hash)
                    .or_insert(EntryRef { pack, entry });
            }
        }
        self.crc64 = self.effective.keys().any(|&h| h > u64::from(u32::MAX));
    }
}

#[cfg(test)]
mod tests {
    use super::super::pack::PackEntry;
    use super::*;

    fn index(hashes: &[u64]) -> PackIndex {
        PackIndex {
            entries: hashes
                .iter()
                .map(|&hash| PackEntry {
                    hash,
                    name: format!("{hash:#x}.dds"),
                    zip_entry: Some(0),
                })
                .collect(),
        }
    }

    fn crc(crc32: u32) -> HashTuple {
        HashTuple { crc32, crc64: None }
    }

    /// Packs A and B share a hash: A (top) wins; swapped, B wins; A removed,
    /// **B is restored** (deviation (a)). Fails on gMod's drop-on-remove.
    #[test]
    fn the_top_pack_wins_and_a_removed_pack_restores_the_one_below() {
        let mut list = PackList::default();
        assert!(list.is_empty());
        let a = list.push("a.tpf".into(), index(&[0x10, 0x20]));
        let b = list.push("b.zip".into(), index(&[0x20, 0x30]));
        let at = |list: &PackList, h| list.resolve(TextureKind::Flat, crc(h)).map(|r| r.pack);
        assert_eq!((a, b), (0, 1));
        assert_eq!(at(&list, 0x20), Some(0), "A wins");
        assert!(list.move_pack(1, 0));
        assert_eq!(at(&list, 0x20), Some(0), "B, now on top, wins");
        assert_eq!(list.packs()[0].name, "b.zip");
        assert!(list.move_pack(1, 0));
        assert!(list.set_enabled(0, false));
        assert_eq!(at(&list, 0x20), Some(1), "A disabled: B");
        assert!(list.set_enabled(0, true));
        let removed = list.remove(0).expect("A");
        assert_eq!(removed.name, "a.tpf");
        assert_eq!(at(&list, 0x20), Some(0), "A removed: B restored");
        assert_eq!(at(&list, 0x10), None);
        assert!(!list.move_pack(0, 5));
        list.clear();
        assert!(list.is_empty());
    }

    /// A cube never resolves; the CRC-64 is needed only while a 64-bit
    /// entry is loaded, and then matches by the CRC-64.
    #[test]
    fn cubes_never_resolve_and_the_crc64_follows_the_loaded_set() {
        let mut list = PackList::default();
        list.push("p".into(), index(&[0x10, 0x1_0000_0000]));
        assert!(list.needs_crc64());
        assert_eq!(list.resolve(TextureKind::Cube, crc(0x10)), None);
        let both = HashTuple {
            crc32: 0x99,
            crc64: Some(0x1_0000_0000),
        };
        assert_eq!(
            list.resolve(TextureKind::Flat, both),
            Some(EntryRef { pack: 0, entry: 1 })
        );
        assert_eq!(
            list.resolve(TextureKind::Flat, crc(0x99)),
            None,
            "no CRC-64 given"
        );
        list.remove(0);
        list.push("q".into(), index(&[0x10]));
        assert!(!list.needs_crc64());
    }
}
