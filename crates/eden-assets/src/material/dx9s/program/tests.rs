#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    reason = "a hand-laid fixture: every offset is a small literal"
)]

use super::{Dx9sError, MIN_CONSTANT_WORD, Technique, choose_technique, read};

/// A `DX9S` chunk laid out by hand: positions are chunk-relative, as every
/// self-relative field resolves.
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

    /// `n` zero bytes at the end; their position.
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

    /// `words` appended; their position.
    fn words(&mut self, words: &[u32]) -> usize {
        let at = self.alloc(words.len() * 4);
        for (i, w) in words.iter().enumerate() {
            self.put(at + i * 4, *w);
        }
        at
    }

    /// A NUL-terminated string, padded to 4; its position.
    fn string(&mut self, s: &str) -> usize {
        let at = self.alloc((s.len() + 4) & !3);
        self.b[at..at + s.len()].copy_from_slice(s.as_bytes());
        at
    }

    /// A count/table pair at `count_at`, pointing at `records`.
    fn table(&mut self, count_at: usize, records: &[usize]) {
        self.put(count_at, u32::try_from(records.len()).expect("fits"));
        let table = self.alloc(records.len() * 4);
        self.rel(count_at + 4, table);
        for (i, &record) in records.iter().enumerate() {
            self.rel(table + i * 4, record);
        }
    }

    /// The `.amat` file around the chunk.
    fn file(mut self) -> Vec<u8> {
        let size = u32::try_from(self.b.len() - 8).expect("fits");
        self.put(4, size);
        let mut out = b"AMAT".to_vec();
        out.extend_from_slice(&4_u32.to_le_bytes());
        out.extend_from_slice(&self.b);
        out
    }
}

/// Knobs for the one-of-everything material.
struct Shape {
    stages: u32,
    constant_word: u32,
    pixel_shader: u32,
    vertex_shader: u32,
    state_count: u32,
    token_count: u32,
}

const GOOD: Shape = Shape {
    stages: 1,
    constant_word: MIN_CONSTANT_WORD,
    pixel_shader: 0,
    vertex_shader: u32::MAX,
    state_count: 3,
    token_count: 2,
};

/// `D3DRS_ALPHABLENDENABLE`.
const ALPHA_BLEND: u32 = 27;
/// `D3DSAMP_MINFILTER`.
const MIN_FILTER: u32 = 6;
/// `ps_1_1`, then `end`.
const PS_1_1: [u32; 2] = [0xFFFF_0101, 0x0000_FFFF];

/// One sampler, one pixel shader with one constant, one `medium` technique
/// with one pass.
fn material(shape: &Shape) -> Vec<u8> {
    let mut asm = Asm::new();
    // Sampler record: slot 5, MINFILTER = 3.
    let sampler = asm.alloc(0x0C);
    asm.put(sampler, 5);
    asm.put(sampler + 4, 1);
    let block = asm.words(&[1 << MIN_FILTER, 3]);
    asm.rel(sampler + 8, block);
    // SHAD.
    let shad = asm.alloc(0x1C);
    asm.b[shad..shad + 4].copy_from_slice(b"SHAD");
    asm.put(shad + 8, shape.token_count);
    let tokens = asm.words(&PS_1_1);
    asm.rel(shad + 0x0C, tokens);
    asm.put(shad + 0x10, 1);
    let constant_words = asm.words(&[shape.constant_word]);
    asm.rel(shad + 0x14, constant_words);
    let names = asm.alloc(4);
    asm.rel(shad + 0x18, names);
    let perturb = asm.string("perturb");
    asm.rel(names, perturb);
    // PASS.
    let pass = asm.alloc(0x34);
    asm.b[pass..pass + 4].copy_from_slice(b"PASS");
    asm.put(pass + 8, shape.state_count);
    let states = asm.words(&[1 << ALPHA_BLEND, 0, 1]);
    asm.rel(pass + 0x0C, states);
    asm.put(pass + 0x10, 1);
    let samplers = asm.words(&[0]);
    asm.rel(pass + 0x14, samplers);
    asm.put(pass + 0x18, shape.pixel_shader);
    asm.put(pass + 0x1C, shape.vertex_shader);
    asm.put(pass + 0x20, shape.stages);
    let keys = asm.words(&[0x8001; 8]);
    asm.rel(pass + 0x24, keys);
    let xforms = asm.words(&[0; 8]);
    asm.rel(pass + 0x28, xforms);
    asm.put(pass + 0x30, 0xC1);
    // TECH.
    let tech = asm.alloc(0x1C);
    asm.b[tech..tech + 4].copy_from_slice(b"TECH");
    let name = asm.string("medium");
    asm.rel(tech + 8, name);
    asm.put(tech + 0x18, 0x0101 | (0x0101 << 16));
    asm.table(tech + 0x10, &[pass]);
    asm.table(0x08, &[sampler]);
    asm.table(0x10, &[shad]);
    asm.table(0x18, &[tech]);
    asm.file()
}

/// **The whole chunk reads back** — samplers with their slot and states,
/// the program's tokens and named constant, the technique's name and needs,
/// the pass's render states, sampler indices, shaders, stage keys and
/// transforms, flags and quality word. Fails on any offset of the module's
/// layout table read one field off.
#[test]
fn a_dx9s_chunk_reads_whole() {
    let read = read(&material(&GOOD))
        .expect("reads")
        .expect("a DX9S chunk");
    assert_eq!(read.samplers.len(), 1);
    assert_eq!(read.samplers[0].slot, 5);
    assert_eq!(read.samplers[0].states, vec![(6, 3)]);
    assert_eq!(read.shaders[0].tokens, PS_1_1);
    assert!(read.shaders[0].is_pixel());
    assert_eq!(
        read.shaders[0].constants,
        vec![("perturb".to_owned(), MIN_CONSTANT_WORD)]
    );
    let tech = &read.techniques[0];
    assert_eq!(tech.name, b"medium");
    assert_eq!(tech.needs, [0x0101, 0x0101]);
    let pass = &tech.passes[0];
    assert_eq!(pass.render_states, vec![(27, 1)]);
    assert_eq!(pass.samplers, vec![0]);
    assert_eq!((pass.pixel_shader, pass.vertex_shader), (0, None));
    assert_eq!(pass.stage_keys, vec![0x8001]);
    assert_eq!(pass.stage_transforms, vec![0]);
    assert_eq!((pass.flags, pass.quality), (0, 0xC1));
}

/// **A vertex program index inside the table names it; at the table's end it
/// is none** — fails on the index one past the table taken as a program.
#[test]
fn a_vertex_program_index_past_the_table_is_none() {
    let vs = |vertex_shader| {
        read(&material(&Shape {
            vertex_shader,
            ..GOOD
        }))
        .expect("reads")
        .expect("a DX9S chunk")
        .techniques[0]
            .passes[0]
            .vertex_shader
    };
    assert_eq!(vs(0), Some(0));
    assert_eq!(vs(1), None, "the shader count");
}

/// **The client's refusals are this reader's**: more than 7 stages, a constant word
/// below `0x10000`, a pixel shader past the table, a render-state block whose length
/// disagrees with its masks, a program with no tokens, and a truncated chunk each
/// refuse the whole material. Fails on any of them read as a usable pass.
#[test]
fn the_clients_refusals_refuse_the_material() {
    for (what, shape) in [
        (
            "a program with no tokens",
            Shape {
                token_count: 0,
                ..GOOD
            },
        ),
        ("8 stages", Shape { stages: 8, ..GOOD }),
        (
            "a small constant word",
            Shape {
                constant_word: MIN_CONSTANT_WORD - 1,
                ..GOOD
            },
        ),
        (
            "a pixel shader past the table",
            Shape {
                pixel_shader: 1,
                ..GOOD
            },
        ),
        (
            "a render-state count off its masks",
            Shape {
                state_count: 4,
                ..GOOD
            },
        ),
    ] {
        assert_eq!(read(&material(&shape)), Err(Dx9sError::BadRecord), "{what}");
    }
    let mut cut = material(&GOOD);
    cut.truncate(cut.len() - 8);
    assert!(read(&cut).is_err(), "a truncated chunk");
}

/// A file with no `DX9S` chunk reads as `None`.
#[test]
fn no_chunk_is_none() {
    let mut file = b"AMAT".to_vec();
    file.extend_from_slice(&4_u32.to_le_bytes());
    assert_eq!(read(&file), Ok(None));
}

fn tech(name: &str, needs: [u16; 2]) -> Technique {
    Technique {
        name: name.as_bytes().to_vec(),
        needs,
        passes: Vec::new(),
    }
}

/// Caps every technique here fits.
const CAPS: [u16; 2] = [0x0300, 0x0300];

/// **The D3D9 device's technique pick**: tiers by
/// quality in file order, an invalid name TAKEN, the last eligible one when
/// none matches, techniques above the caps skipped, quality 0 none.
/// Fails on invalid names skipped with no fallback, the first technique always, or
/// the caps ignored.
#[test]
fn the_technique_pick_is_the_d3d9_devices() {
    let medium_low = [tech("medium", [0; 2]), tech("low", [0; 2])];
    assert_eq!(choose_technique(&medium_low, 3, CAPS), Some(0));
    assert_eq!(choose_technique(&medium_low, 2, CAPS), Some(0));
    assert_eq!(choose_technique(&medium_low, 1, CAPS), Some(1));
    assert_eq!(choose_technique(&medium_low, 0, CAPS), None);
    let invalid = [tech("ignore", [0; 2]), tech("high", [0; 2])];
    assert_eq!(
        choose_technique(&invalid, 3, CAPS),
        Some(0),
        "taken, logged"
    );
    let high_only = [tech("high", [0; 2])];
    assert_eq!(
        choose_technique(&high_only, 2, CAPS),
        Some(0),
        "the last walked"
    );
    let high_medium = [tech("high", [0; 2]), tech("medium", [0; 2])];
    assert_eq!(
        choose_technique(&high_medium, 2, CAPS),
        Some(1),
        "high needs quality 3"
    );
    let too_new = [tech("high", [0x0400, 0]), tech("medium", [0; 2])];
    assert_eq!(
        choose_technique(&too_new, 3, CAPS),
        Some(1),
        "above the caps"
    );
    let vs_too_new = [tech("high", [0, 0x0400]), tech("medium", [0; 2])];
    assert_eq!(
        choose_technique(&vs_too_new, 3, CAPS),
        Some(1),
        "above the second cap"
    );
    assert_eq!(choose_technique(&[], 3, CAPS), None);
}

/// A shader table whose entries all point at one `SHAD` record holding most
/// of the chunk is refused, rather than copying that record once per entry
/// (a decode that grows with the square of the chunk). **Fails if** aliased
/// entries are decoded without a budget (64 MiB copied here).
#[test]
fn aliased_shader_entries_are_refused() {
    /// The one record's token count, and the entries pointing at it.
    const TOKENS: usize = 4096;
    const ENTRIES: usize = 4096;
    let mut asm = Asm::new();
    let shad = asm.alloc(0x1C);
    asm.b[shad..shad + 4].copy_from_slice(b"SHAD");
    asm.put(shad + 8, u32::try_from(TOKENS).expect("fits"));
    let mut tokens = vec![0_u32; TOKENS];
    tokens[0] = PS_1_1[0];
    let at = asm.words(&tokens);
    asm.rel(shad + 0x0C, at);
    asm.table(0x10, &vec![shad; ENTRIES]);
    let result = read(&asm.file());
    assert!(
        matches!(result, Err(Dx9sError::BadRecord)),
        "not refused: {:?}",
        result.map(|m| m.map(|m| m.shaders.len()))
    );
}
