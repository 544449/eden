//! A fast, non-keyed hasher for the record's per-draw maps
//! (pipeline keys, page ordinals, stage-table records): the multiply-rotate
//! word hash rustc's own maps use (the "Fx" hash), here because a frame of
//! 1,200 draws hashed their large `PipelineKey`s through `SipHash` for ~0.25 ms.
//!
//! **Only for maps whose iteration order nothing reads** (lookups and
//! inserts, ordinals counted on insert): the order differs from std's, and
//! nothing here resists a chosen-key flood, which no caller's keys can be
//! (they come from the frame's own draws).
//!
//! Eden-original (the constant and the step are the published Fx hash's).

use std::hash::{BuildHasherDefault, Hasher};

/// The Fx hash's multiplier (`rustc-hash`, 64-bit).
const SEED: u64 = 0x51_7c_c1_b7_27_22_0a_95;

/// A map with [`FxHasher`].
pub(crate) type FastMap<K, V> = std::collections::HashMap<K, V, BuildHasherDefault<FxHasher>>;

/// The Fx word hash: per 8-byte word, `rotl(h, 5) ^ word`, times [`SEED`].
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct FxHasher {
    hash: u64,
}

impl FxHasher {
    const fn add(&mut self, word: u64) {
        self.hash = (self.hash.rotate_left(5) ^ word).wrapping_mul(SEED);
    }
}

impl Hasher for FxHasher {
    fn write(&mut self, bytes: &[u8]) {
        let (words, tail) = bytes.as_chunks::<8>();
        for word in words {
            self.add(u64::from_le_bytes(*word));
        }
        let mut last = [0_u8; 8];
        if let Some(head) = last.get_mut(..tail.len()) {
            head.copy_from_slice(tail);
            if !tail.is_empty() {
                self.add(u64::from_le_bytes(last));
            }
        }
    }

    fn write_u8(&mut self, i: u8) {
        self.add(u64::from(i));
    }

    fn write_u16(&mut self, i: u16) {
        self.add(u64::from(i));
    }

    fn write_u32(&mut self, i: u32) {
        self.add(u64::from(i));
    }

    fn write_u64(&mut self, i: u64) {
        self.add(i);
    }

    fn write_usize(&mut self, i: usize) {
        self.add(u64::try_from(i).unwrap_or(u64::MAX));
    }

    fn finish(&self) -> u64 {
        self.hash
    }
}
