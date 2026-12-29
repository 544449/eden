#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    reason = "test fixtures: literal programs, a panic is the failure report"
)]

//! The record form's layout held in three places (the Rust
//! records, the translated fragment module, `dx9s_record.vert`) and its
//! registries' dedup. The pictures are `draw::tests`.

use std::collections::BTreeSet;
use std::mem::{offset_of, size_of};

use rspirv::dr::{Operand, load_words};
use rspirv::spirv::{Capability, Decoration, Op as SpvOp};

use super::super::tests::{FULL, decorated, decorations, dst, ins, options, ps20, src, validate};
use super::super::vertex::DX9S_RECORD_VERT;
use super::super::{Dialect, File, Op, PASS_LOCATION, SamplerKind, translate};
use super::{
    CUBES_BINDING, DRAW_PASS_OFFSET, DRAW_RECORD_SIZE, DRAWS_BINDING, DrawRecord, Interner,
    PASS_CONSTANTS_OFFSET, PASS_IMAGES_OFFSET, PASS_RECORD_SIZE, PASS_SAMPLERS_OFFSET,
    PASS_TABLE_SWEEP_FLOOR, PASS_VERTEX_OFFSET, PASS_VS_CONSTANTS_OFFSET, PASSES_BINDING,
    PassRecord, PassTable, RECORD_SET, SAMPLERS_BINDING, TEXTURES_BINDING,
};
use crate::dx9s::{AddressMode, Filter, SamplerState};

/// Every `OpMemberDecorate <struct> <member> Offset <n>` in `words`, as
/// `(struct, member, n)`.
fn member_offsets(words: &[u32]) -> Vec<(u32, u32, u32)> {
    let module = load_words(words).expect("loads");
    module
        .annotations
        .iter()
        .filter(|i| i.class.opcode == SpvOp::MemberDecorate)
        .filter_map(|i| match i.operands.as_slice() {
            [
                Operand::IdRef(id),
                Operand::LiteralBit32(member),
                Operand::Decoration(Decoration::Offset),
                Operand::LiteralBit32(offset),
            ] => Some((*id, *member, *offset)),
            _ => None,
        })
        .collect()
}

/// A struct's member offsets in member order, for every struct in `words`.
fn structs(words: &[u32]) -> Vec<Vec<u32>> {
    let mut by_struct: std::collections::BTreeMap<u32, Vec<(u32, u32)>> =
        std::collections::BTreeMap::new();
    for (id, member, offset) in member_offsets(words) {
        by_struct.entry(id).or_default().push((member, offset));
    }
    by_struct
        .into_values()
        .map(|mut members| {
            members.sort_unstable();
            members.into_iter().map(|(_, offset)| offset).collect()
        })
        .collect()
}

/// Every `ArrayStride` in `words`.
fn strides(words: &[u32]) -> BTreeSet<u32> {
    decorated(words, Decoration::ArrayStride)
        .into_iter()
        .map(|(_, stride)| stride)
        .collect()
}

/// **The records are laid out as both stages read them**: the Rust
/// `PassRecord` / `DrawRecord` at the offsets and sizes `record.rs` names,
/// and `dx9s_record.vert` (glslang's `std430`) at the same offsets and array
/// strides. Fails on: a field added, moved or resized on one side (the vertex
/// stage reading another pass's keys, a draw's pass index from its lamps).
#[test]
fn the_records_are_laid_out_as_both_stages_read_them() {
    let rust_pass = [
        offset_of!(PassRecord, constants),
        offset_of!(PassRecord, images),
        offset_of!(PassRecord, samplers),
        offset_of!(PassRecord, vertex),
        size_of::<PassRecord>(),
    ];
    let named = [
        PASS_CONSTANTS_OFFSET,
        PASS_IMAGES_OFFSET,
        PASS_SAMPLERS_OFFSET,
        PASS_VERTEX_OFFSET,
        PASS_RECORD_SIZE,
    ]
    .map(|n| usize::try_from(n).expect("small"));
    assert_eq!(rust_pass, named, "PassRecord");
    let rust_draw = [offset_of!(DrawRecord, pass), size_of::<DrawRecord>()];
    let named = [DRAW_PASS_OFFSET, DRAW_RECORD_SIZE].map(|n| usize::try_from(n).expect("small"));
    assert_eq!(rust_draw, named, "DrawRecord");

    let words: Vec<u32> = DX9S_RECORD_VERT
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .collect();
    let all = structs(&words);
    // `Dx9sPassRecord`: constants, images, samplers, keys, config, tex_trans,
    // vs_constants.
    let pass = vec![
        PASS_CONSTANTS_OFFSET,
        PASS_IMAGES_OFFSET,
        PASS_SAMPLERS_OFFSET,
        PASS_VERTEX_OFFSET,
        PASS_VERTEX_OFFSET + 32,
        PASS_VERTEX_OFFSET + 48,
        PASS_VS_CONSTANTS_OFFSET,
    ];
    assert!(
        all.contains(&pass),
        "dx9s_record.vert's pass record: {all:?}"
    );
    // `Dx9sDrawRecord`: model, base_and_flag, texture_flag, pal, lights, pass.
    let draw = vec![0, 64, 80, 96, 112, DRAW_PASS_OFFSET];
    assert!(
        all.contains(&draw),
        "dx9s_record.vert's draw record: {all:?}"
    );
    let strides = strides(&words);
    assert!(
        strides.contains(&PASS_RECORD_SIZE) && strides.contains(&DRAW_RECORD_SIZE),
        "the tables' strides: {strides:?}"
    );
}

/// A `ps_2_0` program reading `c3`, a 2D sampler `s1` and a cube `s4`.
fn records_program() -> super::super::Program {
    let mut program = ps20(vec![
        ins(
            Op::TexLd,
            dst(File::Temp, 1, FULL),
            &[src(File::Texture, 0), src(File::Sampler, 1)],
        ),
        ins(
            Op::TexLd,
            dst(File::Temp, 2, FULL),
            &[src(File::Texture, 1), src(File::Sampler, 4)],
        ),
        ins(
            Op::Mad,
            dst(File::Temp, 0, FULL),
            &[src(File::Temp, 1), src(File::Temp, 2), src(File::Const, 3)],
        ),
    ]);
    program.samplers = vec![(1, SamplerKind::Dim2), (4, SamplerKind::Cube)];
    program
}

/// **The record form's module reads the pass table where the records put
/// it**: the pass record's members at `PassRecord`'s offsets, the table's
/// stride `PASS_RECORD_SIZE`; the table, `sampler[]`, `texture2D[]` and
/// `textureCube[]` at their set-2 bindings; the pass index a flat input at
/// `PASS_LOCATION`; the descriptor-indexing capabilities; and the module
/// passes `spirv-val`. Fails on: an offset or binding apart from the Rust side,
/// a cube read from the 2D array, the index not flat.
#[test]
fn the_record_form_reads_the_pass_table_where_the_records_put_it() {
    let program = records_program();
    let record = translate(&program, &options(Dialect::D3d9)).expect("translates");
    let words = record.words();
    assert!(
        structs(words).contains(&vec![
            PASS_CONSTANTS_OFFSET,
            PASS_IMAGES_OFFSET,
            PASS_SAMPLERS_OFFSET
        ]),
        "the pass record's members: {:?}",
        structs(words)
    );
    assert!(strides(words).contains(&PASS_RECORD_SIZE));
    let mut bound: Vec<(u32, u32)> = decorated(words, Decoration::Binding)
        .into_iter()
        .map(|(id, binding)| {
            let set = decorations(words, id)
                .into_iter()
                .find(|&(d, _)| d == Decoration::DescriptorSet)
                .map(|(_, set)| set)
                .expect("a set");
            (set, binding)
        })
        .collect();
    bound.sort_unstable();
    let mut expected = vec![
        (RECORD_SET, PASSES_BINDING),
        (RECORD_SET, SAMPLERS_BINDING),
        (RECORD_SET, CUBES_BINDING),
        (RECORD_SET, TEXTURES_BINDING),
    ];
    expected.sort_unstable();
    assert_eq!(bound, expected, "the table and the three arrays");
    let (input, _) = decorated(words, Decoration::Location)
        .into_iter()
        .find(|&(_, location)| location == PASS_LOCATION)
        .expect("the pass index input");
    assert!(
        decorations(words, input)
            .iter()
            .any(|&(d, _)| d == Decoration::Flat)
            || load_words(words)
                .expect("loads")
                .annotations
                .iter()
                .any(|i| {
                    i.class.opcode == SpvOp::Decorate
                        && i.operands
                            == [Operand::IdRef(input), Operand::Decoration(Decoration::Flat)]
                }),
        "the pass index is flat"
    );
    let module = load_words(words).expect("loads");
    let capabilities: Vec<Capability> = module
        .capabilities
        .iter()
        .filter_map(|i| match i.operands.first() {
            Some(Operand::Capability(c)) => Some(*c),
            _ => None,
        })
        .collect();
    for needed in [
        Capability::ShaderNonUniform,
        Capability::RuntimeDescriptorArray,
        Capability::SampledImageArrayNonUniformIndexing,
    ] {
        assert!(capabilities.contains(&needed), "{needed:?}");
    }
    let non_uniform = module
        .annotations
        .iter()
        .filter(|i| {
            i.class.opcode == SpvOp::Decorate
                && i.operands.get(1) == Some(&Operand::Decoration(Decoration::NonUniform))
        })
        .count();
    // Per sampler: two indices, two pointers, the image, the sampler, the
    // combined image.
    assert_eq!(non_uniform, 2 * 7, "every value on the indexed path");
    if let Some(Err(report)) = validate(words, "record_form") {
        panic!("the record form fails spirv-val:\n{report}");
    }
}

/// A module's push block, its `BuiltIn InstanceIndex`, the (set, binding) of
/// every variable and whether the pass index goes out `Flat`.
fn record_facts(words: &[u32]) -> (bool, bool, BTreeSet<(u32, u32)>, bool) {
    let module = load_words(words).expect("loads");
    let push = module.types_global_values.iter().any(|i| {
        i.class.opcode == SpvOp::Variable
            && i.operands.first()
                == Some(&Operand::StorageClass(
                    rspirv::spirv::StorageClass::PushConstant,
                ))
    });
    let instance = module.annotations.iter().any(|i| {
        i.operands.get(2) == Some(&Operand::BuiltIn(rspirv::spirv::BuiltIn::InstanceIndex))
    });
    let sets: BTreeSet<(u32, u32)> = decorated(words, Decoration::DescriptorSet)
        .into_iter()
        .map(|(id, set)| {
            let binding = decorations(words, id)
                .into_iter()
                .find_map(|(d, v)| (d == Decoration::Binding).then_some(v))
                .expect("a binding");
            (set, binding)
        })
        .collect();
    let flat_pass = decorated(words, Decoration::Location)
        .into_iter()
        .filter(|&(_, l)| l == PASS_LOCATION)
        .any(|(id, _)| {
            module.annotations.iter().any(|i| {
                i.operands.first() == Some(&Operand::IdRef(id))
                    && i.operands.get(1) == Some(&Operand::Decoration(Decoration::Flat))
            })
        });
    (push, instance, sets, flat_pass)
}

/// **An authored vertex program's record form reads the
/// records where `record.rs` lays them out**: the draw records (set 1,
/// binding 9, stride 144: the push block's members, then the pass index) at
/// `gl_InstanceIndex`, the pass table (set 2, binding 0, stride 1456: the
/// vertex block's `tex_trans` at 688, `vs_constants` at 944), no push block
/// and no per-pass uniform, and the pass index out flat at location 13.
/// Fails on: a module still reading the push block (a draw's model from another draw),
/// a uniform slot read from the fragment's constants (offset 0), a stride off the
/// table's.
#[test]
fn an_authored_vertex_program_reads_the_records_in_the_record_form() {
    use super::super::vs::{
        ConstantSource as C, VertexProgram, VsDest, VsFile, VsInput, VsInstruction, VsOp,
        VsOptions, VsReg, VsSource, translate_vertex,
    };
    let reg = |file, index| VsReg { file, index };
    let s = |file, index| VsSource {
        reg: reg(file, index),
        swizzle: [0, 1, 2, 3],
        negate: false,
    };
    let d = |file, index, mask| VsDest {
        reg: reg(file, index),
        mask,
        saturate: false,
    };
    let op = |op, dst, src: Vec<VsSource>| VsInstruction { op, dst, src };
    let mut instructions: Vec<_> = (0..4)
        .map(|k| {
            op(
                VsOp::Dp4,
                d(VsFile::Position, 0, 1 << k),
                vec![s(VsFile::Input, 0), s(VsFile::Const, k)],
            )
        })
        .collect();
    instructions.push(op(
        VsOp::Mul,
        d(VsFile::Temp, 0, 0b1111),
        vec![s(VsFile::Input, 1), s(VsFile::Const, 4)],
    ));
    instructions.push(op(
        VsOp::Add,
        d(VsFile::TexCoord, 0, 0b1111),
        vec![s(VsFile::Temp, 0), s(VsFile::Const, 5)],
    ));
    let program = VertexProgram {
        instructions,
        defs: Vec::new(),
        inputs: vec![(0, VsInput::Position), (1, VsInput::TexCoord(0))],
    };
    let mut constants: Vec<(u16, C)> = (0..4)
        .map(|r| (u16::from(r), C::WorldViewProj(r)))
        .collect();
    constants.extend([(4, C::Uniform(5)), (5, C::TexTrans { stage: 0, row: 1 })]);
    let options = VsOptions { constants };

    let record = translate_vertex(&program, &options).expect("translates");
    let words = record.words();
    let (push, instance, sets, flat_pass) = record_facts(words);
    assert!(!push, "the record form declares no push block");
    assert!(instance, "gl_InstanceIndex picks the draw's record");
    assert!(flat_pass, "the pass index goes out flat at {PASS_LOCATION}");
    assert!(
        sets.contains(&(1, DRAWS_BINDING)),
        "the draw records: {sets:?}"
    );
    assert!(
        sets.contains(&(RECORD_SET, PASSES_BINDING)),
        "the pass table: {sets:?}"
    );
    let all = structs(words);
    assert!(
        all.contains(&vec![0, 64, 80, 96, 112, DRAW_PASS_OFFSET]),
        "the draw record: {all:?}"
    );
    assert!(
        all.contains(&vec![PASS_VERTEX_OFFSET + 48, PASS_VS_CONSTANTS_OFFSET]),
        "the pass record's tex_trans and vs_constants: {all:?}"
    );
    assert!(
        !all.contains(&vec![0, 48, 304]),
        "no classic per-pass uniform: {all:?}"
    );
    let strides = strides(words);
    assert!(
        strides.contains(&PASS_RECORD_SIZE) && strides.contains(&DRAW_RECORD_SIZE),
        "the tables' strides: {strides:?}"
    );
    if let Some(report) = validate(words, "authored_record") {
        report.unwrap_or_else(|r| {
            panic!(
                "the record form fails spirv-val:
{r}"
            )
        });
    }
}

/// **The sampler registry keeps one element per distinct state** (and the
/// pass table one row per distinct record): a state seen again takes its
/// first index, a new one the next; the order is first use. Fails on: a
/// registry that appends every ask (the set grows per draw), or hands two
/// states one element.
#[test]
fn the_registries_keep_one_element_per_distinct_key() {
    let state = |address: AddressMode, mip: Option<Filter>| SamplerState {
        address: [address; 2],
        mag: Filter::Linear,
        min: Filter::Linear,
        mip,
        anisotropic: false,
    };
    let wrap = state(AddressMode::Wrap, Some(Filter::Linear));
    let clamp = state(AddressMode::Clamp, Some(Filter::Linear));
    let flat = state(AddressMode::Wrap, None);
    let mut samplers: Interner<SamplerState> = Interner::default();
    let asks = [wrap, clamp, wrap, flat, clamp, wrap];
    let got: Vec<(u32, bool)> = asks
        .iter()
        .map(|&s| samplers.intern(s).expect("fits"))
        .collect();
    assert_eq!(
        got,
        vec![
            (0, true),
            (1, true),
            (0, false),
            (2, true),
            (1, false),
            (0, false)
        ]
    );
    assert_eq!(samplers.items(), &[wrap, clamp, flat]);
    assert_eq!(samplers.len(), 3);

    let mut passes: Interner<Vec<u32>> = Interner::default();
    let zero = passes.intern(constant_record(0.0).words()).expect("fits");
    let negative_zero = passes.intern(constant_record(-0.0).words()).expect("fits");
    let again = passes.intern(constant_record(0.0).words()).expect("fits");
    assert_eq!(
        (zero, negative_zero, again),
        ((0, true), (1, true), (0, false)),
        "equal bits share a row; -0.0 is its own"
    );
}

/// A pass record whose constants all read `c`.
fn constant_record(c: f32) -> PassRecord {
    PassRecord {
        constants: [[c; 4]; 32],
        images: [0; 16],
        samplers: [0; 16],
        vertex: super::RecordVertex {
            keys: [[0; 4]; 2],
            config: [0; 4],
            tex_trans: [[0.0; 4]; 16],
            vs_constants: [[0.0; 4]; 32],
        },
    }
}

/// A part prepared again every frame at new constants (animated material
/// constants) reuses the rows its replaced passes released: the table stays
/// flat over many frames.
#[test]
fn a_pass_reprepared_every_frame_at_new_constants_keeps_the_table_flat() {
    let mut table = PassTable::default();
    // A static part's pass, held throughout.
    let (still, _) = table.lease(constant_record(-1.0), 0).expect("fits");
    let mut animated = Vec::new();
    for frame in 0..10_000_u16 {
        // Two animated passes, each replaced every frame.
        let c = f32::from(frame);
        animated = vec![
            table.lease(constant_record(c), 0).expect("fits").0,
            table.lease(constant_record(c + 0.5), 0).expect("fits").0,
        ];
    }
    assert!(
        table.rows().len() <= PASS_TABLE_SWEEP_FLOOR,
        "{} rows after 10000 frames",
        table.rows().len()
    );
    // The held rows still read their own records.
    assert_eq!(table.rows()[still.index() as usize], constant_record(-1.0));
    assert_eq!(
        table.rows()[animated[1].index() as usize],
        constant_record(9999.5)
    );
}

/// A lease shares an equal record's row (in the same texture array); a held
/// row is never handed to another record, a released one is.
#[test]
fn a_held_pass_row_is_shared_by_its_equal_and_never_reused() {
    let mut table = PassTable::default();
    let (zero, new) = table.lease(constant_record(0.0), 0).expect("fits");
    assert!(new);
    let (again, new) = table.lease(constant_record(0.0), 0).expect("fits");
    assert_eq!(
        (again.index(), new),
        (zero.index(), false),
        "equal records share"
    );
    let (other_array, _) = table.lease(constant_record(0.0), 1).expect("fits");
    assert_ne!(
        other_array.index(),
        zero.index(),
        "another array is another row"
    );
    drop(again);
    for c in 1..1000_u16 {
        let (lease, _) = table.lease(constant_record(f32::from(c)), 0).expect("fits");
        assert_ne!(lease.index(), zero.index(), "a held row is not reused");
        assert_ne!(
            lease.index(),
            other_array.index(),
            "a held row is not reused"
        );
    }
    assert_eq!(table.rows()[zero.index() as usize], constant_record(0.0));
    drop(zero);
    let mut reused = false;
    for c in 1000..1100_u16 {
        let (lease, _) = table.lease(constant_record(f32::from(c)), 0).expect("fits");
        reused |= lease.index() == 0;
    }
    assert!(reused, "a released row is taken again");
}
