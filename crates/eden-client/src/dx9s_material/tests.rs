#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::panic,
    reason = "a hand-laid fixture: every offset is a small literal"
)]

//! The fixture's layout is `eden_assets::material::dx9s::program`'s table
//! (its own tests lay the same chunk out by hand).

use super::{DEFAULT_QUALITY, DEVICE_CAPS, Dx9sDrawError, picked_passes, ps};

/// `ps_1_1`, then `end`.
const PS_1_1: [u32; 2] = [0xFFFF_0101, 0x0000_FFFF];
/// `ps_1_4`, then `end`.
const PS_1_4: [u32; 2] = [0xFFFF_0104, 0x0000_FFFF];
/// `vs_1_1`, then `end`: not a pixel program.
const VS_1_1: [u32; 2] = [0xFFFE_0101, 0x0000_FFFF];
/// The technique needs every retail `ps_1_x` technique carries.
const NEEDS_PS_1_1: u32 = 0x0101;
/// A sampler record's texture slot.
const SLOT: u32 = 5;
/// `D3DSAMP_MINFILTER` and a value.
const MIN_FILTER: u32 = 6;
const LINEAR: u32 = 2;
/// A constant word: `(1 << 16) | c3`.
const CONSTANT_WORD: u32 = 0x0001_0003;
/// A stage texcoord key: UV set 1, transform bit `0x8000`.
const STAGE_KEY: u32 = 0x8001;
/// The pass's cull / quality word.
const QUALITY_WORD: u32 = 0xC1;

/// A `DX9S` chunk laid out by hand; positions are chunk-relative.
struct Asm {
    b: Vec<u8>,
}

impl Asm {
    fn new() -> Self {
        let mut asm = Self { b: Vec::new() };
        let header = asm.alloc(0x20);
        asm.b[header..header + 4].copy_from_slice(b"DX9S");
        asm
    }

    fn alloc(&mut self, n: usize) -> usize {
        let at = self.b.len();
        self.b.resize(at + n, 0);
        at
    }

    fn put(&mut self, at: usize, value: u32) {
        self.b[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }

    fn rel(&mut self, field: usize, target: usize) {
        let delta = i32::try_from(
            i64::try_from(target).expect("fits") - i64::try_from(field).expect("fits"),
        )
        .expect("fits");
        self.b[field..field + 4].copy_from_slice(&delta.to_le_bytes());
    }

    fn words(&mut self, words: &[u32]) -> usize {
        let at = self.alloc(words.len() * 4);
        for (i, w) in words.iter().enumerate() {
            self.put(at + i * 4, *w);
        }
        at
    }

    fn string(&mut self, s: &str) -> usize {
        let at = self.alloc((s.len() + 4) & !3);
        self.b[at..at + s.len()].copy_from_slice(s.as_bytes());
        at
    }

    fn table(&mut self, count_at: usize, records: &[usize]) {
        self.put(count_at, u32::try_from(records.len()).expect("fits"));
        let table = self.alloc(records.len() * 4);
        self.rel(count_at + 4, table);
        for (i, &record) in records.iter().enumerate() {
            self.rel(table + i * 4, record);
        }
    }

    fn file(mut self) -> Vec<u8> {
        let size = u32::try_from(self.b.len() - 8).expect("fits");
        self.put(4, size);
        let mut out = b"AMAT".to_vec();
        out.extend_from_slice(&4_u32.to_le_bytes());
        out.extend_from_slice(&self.b);
        out
    }

    /// A `SHAD` record with `tokens` and one named constant.
    fn shader(&mut self, tokens: &[u32]) -> usize {
        let shad = self.alloc(0x1C);
        self.b[shad..shad + 4].copy_from_slice(b"SHAD");
        self.put(shad + 8, u32::try_from(tokens.len()).expect("fits"));
        let at = self.words(tokens);
        self.rel(shad + 0x0C, at);
        self.put(shad + 0x10, 1);
        let words = self.words(&[CONSTANT_WORD]);
        self.rel(shad + 0x14, words);
        let names = self.alloc(4);
        self.rel(shad + 0x18, names);
        let name = self.string("perturb");
        self.rel(names, name);
        shad
    }

    /// A one-stage `PASS` naming pixel shader `pixel` and sampler record
    /// `sampler`.
    fn pass(&mut self, pixel: u32, sampler: u32) -> usize {
        let pass = self.alloc(0x34);
        self.b[pass..pass + 4].copy_from_slice(b"PASS");
        self.put(pass + 8, 2);
        let states = self.words(&[0, 0]);
        self.rel(pass + 0x0C, states);
        self.put(pass + 0x10, 1);
        let samplers = self.words(&[sampler]);
        self.rel(pass + 0x14, samplers);
        self.put(pass + 0x18, pixel);
        self.put(pass + 0x1C, u32::MAX);
        self.put(pass + 0x20, 1);
        let keys = self.words(&[STAGE_KEY]);
        self.rel(pass + 0x24, keys);
        let xforms = self.words(&[0]);
        self.rel(pass + 0x28, xforms);
        self.put(pass + 0x30, QUALITY_WORD);
        pass
    }

    /// A `TECH` named `name` with `passes`.
    fn technique(&mut self, name: &str, passes: &[usize]) -> usize {
        let tech = self.alloc(0x1C);
        self.b[tech..tech + 4].copy_from_slice(b"TECH");
        let at = self.string(name);
        self.rel(tech + 8, at);
        self.put(tech + 0x18, NEEDS_PS_1_1);
        self.table(tech + 0x10, passes);
        tech
    }
}

/// One sampler record; shaders `programs`; a `high` technique on shader 1,
/// then a `low` one on shader 0, each pass naming sampler record `sampler`.
fn material(programs: &[&[u32]], sampler: u32) -> Vec<u8> {
    let mut asm = Asm::new();
    let record = asm.alloc(0x0C);
    asm.put(record, SLOT);
    asm.put(record + 4, 1);
    let block = asm.words(&[1 << MIN_FILTER, LINEAR]);
    asm.rel(record + 8, block);
    let shaders: Vec<usize> = programs.iter().map(|p| asm.shader(p)).collect();
    let low_pass = asm.pass(0, sampler);
    let high_pass = asm.pass(1, sampler);
    let low = asm.technique("low", &[low_pass]);
    let high = asm.technique("high", &[high_pass]);
    asm.table(0x08, &[record]);
    asm.table(0x10, &shaders);
    // File order decides: the first `l` is taken at any quality above 0.
    asm.table(0x18, &[high, low]);
    asm.file()
}

/// **The device's technique, pass by pass, with its program decoded and its
/// records resolved**: `high` at the default quality, `low` at quality 1,
/// none at 0. Fails on the first technique taken regardless of quality, the
/// pass's sampler index left unresolved, or the constants of the wrong shader.
#[test]
fn the_picked_technique_resolves_pass_by_pass() {
    let amat = material(&[&PS_1_1, &PS_1_4], 0);
    let high = picked_passes(&amat, DEFAULT_QUALITY, DEVICE_CAPS)
        .expect("draws")
        .expect("a technique");
    assert_eq!(high.len(), 1);
    let pass = &high[0];
    assert_eq!(pass.pixel, ps::decode(&PS_1_4).expect("decodes"));
    assert_eq!(pass.constants, vec![("perturb".to_owned(), CONSTANT_WORD)]);
    assert_eq!(pass.samplers.len(), 1);
    assert_eq!(pass.samplers[0].slot, SLOT);
    assert_eq!(pass.samplers[0].states, vec![(6, LINEAR)]);
    assert_eq!(pass.pass.stage_keys, vec![STAGE_KEY]);
    assert_eq!(pass.pass.quality, QUALITY_WORD);
    let low = picked_passes(&amat, 1, DEVICE_CAPS)
        .expect("draws")
        .expect("a technique");
    assert_eq!(low[0].pixel.version, (1, 1));
    assert_eq!(picked_passes(&amat, 0, DEVICE_CAPS), Ok(None));
}

/// **No `DX9S` chunk is no technique**, not an error. Fails when a material
/// without the chunk is refused.
#[test]
fn no_chunk_is_no_technique() {
    let mut amat = b"AMAT".to_vec();
    amat.extend_from_slice(&4_u32.to_le_bytes());
    assert_eq!(picked_passes(&amat, DEFAULT_QUALITY, DEVICE_CAPS), Ok(None));
}

/// **A dangling sampler index and a refused program fail the material, with
/// the pass.** Fails on a missing record skipped, or a vertex program decoded
/// as a pixel one.
#[test]
fn dangling_records_and_refused_programs_name_the_pass() {
    let dangling = material(&[&PS_1_1, &PS_1_4], 9);
    assert_eq!(
        picked_passes(&dangling, DEFAULT_QUALITY, DEVICE_CAPS),
        Err(Dx9sDrawError::Index { pass: 0 })
    );
    let vertex = material(&[&PS_1_1, &VS_1_1], 0);
    let Err(Dx9sDrawError::Decode { pass: 0, refusal }) =
        picked_passes(&vertex, DEFAULT_QUALITY, DEVICE_CAPS)
    else {
        panic!("a vertex program is not drawn");
    };
    assert_eq!(refusal.reason, ps::Refusal::NotPixel);
}

/// **"Shader Quality" picks the technique**: Low 1 takes the low technique,
/// Medium 2 the medium one, High 3 the high one; a value past High reads as
/// High.
#[test]
fn shader_quality_picks_the_technique_tier() {
    use super::{program, quality_from_pref};
    let tech = |name: &str| program::Technique {
        name: name.as_bytes().to_vec(),
        needs: [0; 2],
        passes: Vec::new(),
    };
    let tiers = [tech("high"), tech("medium"), tech("low")];
    let picked = [1, 2, 3, 9]
        .map(|pref| program::choose_technique(&tiers, quality_from_pref(pref), DEVICE_CAPS));
    assert_eq!(picked, [Some(2), Some(1), Some(0), Some(0)]);
    assert_eq!(quality_from_pref(3), DEFAULT_QUALITY);
}
