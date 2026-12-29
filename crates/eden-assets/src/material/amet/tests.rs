#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    reason = "a hand-built fixture"
)]

use super::{AMET_MAGIC, AMET_VERSION, Amet, AmetError, EffectTexture, effect_key};
/// A little-endian word sink with self-relative offset patching.
#[derive(Default)]
struct File(Vec<u8>);

impl File {
    fn put(&mut self, at: usize, word: u32) {
        if self.0.len() < at + 4 {
            self.0.resize(at + 4, 0);
        }
        self.0[at..at + 4].copy_from_slice(&word.to_le_bytes());
    }

    /// Appends `words`, and points the offset field at `field` at them.
    fn array(&mut self, field: usize, words: &[u32]) -> usize {
        let at = self.0.len();
        for (i, &w) in words.iter().enumerate() {
            self.put(at + 4 * i, w);
        }
        self.put(field, u32::try_from(at - field).expect("small"));
        at
    }
}

/// A two-key table as retail authors them: hover (5) appends one solid
/// layer, disk op 7, disk flags `0x10000`, colour 1; damage (8) one solid
/// layer, disk op 1, colour 0; named texture `0x325AD`.
fn table() -> Vec<u8> {
    let mut f = File::default();
    f.put(0x00, AMET_MAGIC);
    f.put(0x04, AMET_VERSION);
    f.put(0x0C, 1);
    f.put(0x10, 2);
    f.put(0x3C, 2);
    f.put(0x34, 1);
    f.put(0x48, 0);
    f.array(0x14, &[5, 8]);
    f.array(0x40, &[0xFF30_0000, 0xFFC8_C8C8]);
    f.array(0x38, &[0x325AD]);
    let records = f.array(0x1C, &[0, 0]);
    for (k, (op, colour)) in [(7_u32, 1_u32), (1, 0)].into_iter().enumerate() {
        let rec = f.0.len();
        f.put(rec, 0);
        f.put(rec + 4, 1);
        f.put(rec + 0x18, 0);
        f.array(rec + 0x08, &[op]);
        f.array(rec + 0x0C, &[0]);
        f.array(rec + 0x10, &[colour]);
        f.array(rec + 0x14, &[0x1_0000]);
        f.array(rec + 0x18, &[0]);
        let slot = records + 4 * k;
        f.put(slot, u32::try_from(rec - slot).expect("small"));
    }
    f.0
}

/// **The hover appends one MODULATE2X solid layer of `0xFFC8C8C8`; the
/// damage flash one ADD layer of `0xFF300000`** (runtime ops 14 and 3): disk ops 7 and 1 through
/// the 13-entry table, disk flag `0x10000` → runtime `0x80000`. Fails on: the disk op kept (7 /
/// 1); the wide flag bit dropped; the colours swapped; the keys unsearched. A synthetic table
/// shaped as `0x325AF`.
#[test]
fn hover_and_damage_append_their_solid_layers() {
    let amet = Amet::parse(&table()).expect("parses");
    let hover = amet.layered(5).expect("key 5");
    assert_eq!(hover.layers.len(), 1);
    assert_eq!(hover.layers[0].op, 14);
    assert_eq!(hover.layers[0].texture, EffectTexture::Solid(1));
    assert_eq!(hover.layers[0].tex_flags.bits(), 0x8_0000);
    assert_eq!(amet.colour(1), Some(0xFFC8_C8C8));
    let damage = amet.layered(8).expect("key 8");
    assert_eq!(damage.layers[0].op, 3);
    assert_eq!(amet.colour(0), Some(0xFF30_0000));
    assert_eq!(amet.named(0), Some(0x325AD));
    assert!(amet.layered(6).is_none(), "the key has no effect");
}

/// **The key packs the set ascending, one id per byte**: hover with the
/// flash is `0x508` whichever came first. Fails on: insertion order; a
/// duplicate kept.
#[test]
fn the_key_packs_the_set_ascending() {
    assert_eq!(effect_key(&[5]), 5);
    assert_eq!(effect_key(&[8, 5]), 0x508);
    assert_eq!(effect_key(&[5, 8, 5, 0]), 0x508);
    assert_eq!(effect_key(&[]), 0);
}

/// Not an AMET, and an out-of-range array, are refused by name.
#[test]
fn a_bad_file_is_refused() {
    assert_eq!(Amet::parse(&[0; 8]), Err(AmetError::NotAmet));
    let mut bytes = table();
    bytes.truncate(0x50);
    assert_eq!(Amet::parse(&bytes), Err(AmetError::OutOfBounds));
}

/// A one-key table whose binary side replaces `.amat` `0x32501` by
/// `0x40F5B`, own layers 0 and 1, and sets `"color"` (kind 3) to 0.78 —
/// the retail hover record's shape (`0x325AF`, key 5) — plus a kind-4
/// constant the client does not push as a shader constant.
fn binary_table() -> Vec<u8> {
    let mut f = File::default();
    f.put(0x00, AMET_MAGIC);
    f.put(0x04, AMET_VERSION);
    f.put(0x0C, 1);
    f.put(0x10, 1);
    f.put(0x20, 1);
    f.put(0x48, 0);
    f.array(0x14, &[5]);
    f.array(0x24, &[0x32501]);
    let empty = f.array(0x1C, &[0]);
    let rec = f.0.len();
    f.put(rec, 0);
    f.put(rec + 4, 0);
    f.array(rec + 0x08, &[]);
    f.put(empty, u32::try_from(rec - empty).expect("small"));
    let slot = f.array(0x28, &[0]);
    let effect = f.0.len();
    f.put(effect, 0x40F5B);
    f.put(effect + 4, 2);
    f.put(effect + 0x10, 2);
    f.put(effect + 0x1C, 0);
    f.put(slot, u32::try_from(effect - slot).expect("small"));
    f.array(effect + 0x08, &[2, 2]);
    f.array(effect + 0x0C, &[0, 1]);
    f.array(effect + 0x14, &[0, 0]);
    f.array(effect + 0x18, &[4, 3]);
    f.array(effect + 0x1C, &[1, 0]);
    let names = f.array(0x30, &[0]);
    let text = f.0.len();
    f.0.extend_from_slice(b"color\0\0\0");
    f.put(names, u32::try_from(text - names).expect("small"));
    let values = f.0.len();
    for v in [0.78_f32, 0.78, 0.78, 0.5, 0.1, 0.1, 0.1, 0.0] {
        f.0.extend_from_slice(&v.to_le_bytes());
    }
    f.put(0x48, u32::try_from(values - 0x48).expect("small"));
    f.0
}

/// **A binary material's hover is a replacement `.amat` with its own
/// layers and `"color"`** (kind 3 only). Fails on: the record's `+0x00` read as a
/// self-relative offset; the kind-4 constant pushed; an unknown `.amat` given a
/// record.
#[test]
fn a_binary_material_takes_its_replacement() {
    use super::BinaryEffectLayer;
    let amet = Amet::parse(&binary_table()).expect("parses");
    let effect = amet.binary(5, 0x32501).expect("decodes").expect("a record");
    assert_eq!(effect.amat, 0x40F5B);
    assert_eq!(
        effect.layers,
        [BinaryEffectLayer::Own(0), BinaryEffectLayer::Own(1)]
    );
    assert_eq!(
        effect.constants,
        [("color".to_owned(), [0.78, 0.78, 0.78, 0.5])]
    );
    assert_eq!(amet.binary(5, 0x32503), Ok(None), "no entry for this file");
    assert_eq!(amet.binary(8, 0x32501), Ok(None), "the key has no effect");
}

/// A layered table whose keys all point at one effect whose layer arrays
/// fill the file is refused, rather than building that effect once per key.
/// **Fails if** aliased entries are decoded without a budget (about a million
/// layers here).
#[test]
fn aliased_layered_entries_are_refused() {
    /// The keys, and the one effect's layer count.
    const KEYS: usize = 1024;
    const LAYERS: usize = 1024;
    let mut f = File::default();
    f.put(0x00, AMET_MAGIC);
    f.put(0x04, AMET_VERSION);
    f.put(0x0C, 1);
    f.put(0x10, u32::try_from(KEYS).expect("small"));
    f.put(0x48, 0);
    f.array(0x14, &[0; KEYS]);
    let records = f.array(0x1C, &[0; KEYS]);
    let rec = f.0.len();
    f.put(rec + 4, u32::try_from(LAYERS).expect("small"));
    f.put(rec + 0x18, 0);
    for field in [0x08, 0x0C, 0x10, 0x14, 0x18] {
        f.array(rec + field, &[0; LAYERS]);
    }
    for k in 0..KEYS {
        let slot = records + 4 * k;
        f.put(slot, u32::try_from(rec - slot).expect("small"));
    }
    let result = Amet::parse(&f.0);
    assert!(
        matches!(result, Err(AmetError::DecodeBudget)),
        "not refused: {:?}",
        result.map(|a| a.layered.len())
    );
}
