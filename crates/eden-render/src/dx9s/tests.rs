#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::too_many_lines,
    reason = "test fixtures: literal programs and refusal tables, a panic is the failure report"
)]

//! The translator without a device: every form validated by `spirv-val`
//! (Vulkan 1.0 rules), the binding contract read back out of the module, and
//! every refusal named. The pictures are `gpu_tests.rs`.
//!
//! `EDEN_SPIRV_VAL` names the validator (else `spirv-val` on `PATH`);
//! `EDEN_REQUIRE_SPIRV_VAL=1` turns its absence into a failure, as
//! `EDEN_REQUIRE_VULKAN` does for a device.

use std::collections::HashSet;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{LazyLock, Mutex, PoisonError};

use rspirv::dr::{Operand, load_words};
use rspirv::spirv::{Decoration, Op as SpvOp, StorageClass};

use super::{
    Dest, Dialect, Epilogue, FOG_LOCATION, File, Instruction, Modifier, Op, Options, Program, Reg,
    SamplerKind, Source, TexForm, TranslateError, Version, translate,
};
use crate::mesh::{AlphaTest, FogTarget};

pub(super) const PS_1_1: Version = Version { major: 1, minor: 1 };
pub(super) const PS_1_4: Version = Version { major: 1, minor: 4 };
pub(super) const PS_2_0: Version = Version { major: 2, minor: 0 };
pub(super) const FULL: u8 = 0b1111;
pub(super) const XYZ: u8 = 0b0111;
pub(super) const IDENTITY: [u8; 4] = [0, 1, 2, 3];
pub(super) const WWWW: [u8; 4] = [3; 4];

pub(super) fn options(dialect: Dialect) -> Options {
    Options {
        dialect,
        projected: 0,
        epilogue: Epilogue::default(),
        plates: 0,
        sun: 0,
        ao: false,
        surface: false,
        air: false,
        painted: false,
        glow: false,
    }
}

pub(super) fn reg(file: File, index: u16) -> Reg {
    Reg { file, index }
}

pub(super) fn src(file: File, index: u16) -> Source {
    Source {
        reg: reg(file, index),
        swizzle: IDENTITY,
        modifier: Modifier::None,
    }
}

pub(super) fn modified(source: Source, modifier: Modifier) -> Source {
    Source { modifier, ..source }
}

pub(super) fn swizzled(source: Source, swizzle: [u8; 4]) -> Source {
    Source { swizzle, ..source }
}

pub(super) fn dst(file: File, index: u16, mask: u8) -> Dest {
    Dest {
        reg: reg(file, index),
        mask,
        saturate: false,
        shift: 0,
    }
}

pub(super) fn ins(op: Op, dst: Dest, src: &[Source]) -> Instruction {
    Instruction {
        op,
        dst,
        src: src.to_vec(),
        co_issue: false,
        tex: TexForm::Plain,
    }
}

/// A `ps_2_0` program: `instructions`, then `mov oC0, r0`.
pub(super) fn ps20(instructions: Vec<Instruction>) -> Program {
    let mut instructions = instructions;
    instructions.push(ins(
        Op::Mov,
        dst(File::ColorOut, 0, FULL),
        &[src(File::Temp, 0)],
    ));
    Program {
        version: PS_2_0,
        instructions,
        defs: Vec::new(),
        samplers: vec![(0, SamplerKind::Dim2)],
    }
}

/// A `ps_1_x` program (the colour is `r0`).
pub(super) fn ps1(version: Version, instructions: Vec<Instruction>) -> Program {
    Program {
        version,
        instructions,
        defs: Vec::new(),
        samplers: Vec::new(),
    }
}

/// `spirv-val --target-env vulkan1.0` over `words`: `Ok(())`, `Err(report)`,
/// or `None` when no validator is available (a loud skip, or a panic under
/// `EDEN_REQUIRE_SPIRV_VAL=1`).
pub(super) fn validate(words: &[u32], name: &str) -> Option<Result<(), String>> {
    /// The validator's environment: Vulkan 1.0, as `Translated` promises.
    const TARGET: &str = "vulkan1.0";
    /// Tests run in parallel: each module gets its own file.
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    /// The modules that have validated: the validator is asked once for the
    /// same words.
    static PASSED: LazyLock<Mutex<HashSet<Vec<u32>>>> = LazyLock::new(Mutex::default);
    let passed = || PASSED.lock().unwrap_or_else(PoisonError::into_inner);
    if passed().contains(words) {
        return Some(Ok(()));
    }
    let tool = std::env::var_os("EDEN_SPIRV_VAL")
        .map_or_else(|| PathBuf::from("spirv-val"), PathBuf::from);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let path =
        std::env::temp_dir().join(format!("eden-dx9s-{}-{n}-{name}.spv", std::process::id()));
    let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
    std::fs::write(&path, bytes).expect("write the module");
    let run = Command::new(&tool)
        .args(["--target-env", TARGET])
        .arg(&path)
        .output();
    let _ = std::fs::remove_file(&path);
    match run {
        Ok(out) if out.status.success() => {
            passed().insert(words.to_vec());
            Some(Ok(()))
        }
        Ok(out) => Some(Err(String::from_utf8_lossy(&out.stderr).into_owned())),
        Err(error) => {
            let required = std::env::var("EDEN_REQUIRE_SPIRV_VAL").is_ok_and(|v| v == "1");
            assert!(
                !required,
                "EDEN_REQUIRE_SPIRV_VAL=1 but {} cannot run: {error}",
                tool.display()
            );
            println!("SKIPPED -- NOT A PASS: no spirv-val ({error}); set EDEN_SPIRV_VAL");
            None
        }
    }
}

/// Translates and validates, panicking with the validator's report.
pub(super) fn valid(program: &Program, dialect: Dialect, name: &str) -> Vec<u32> {
    let translated = translate(program, &options(dialect)).expect("translates");
    if let Some(Err(report)) = validate(&translated.words, name) {
        panic!("{name} ({dialect:?}) fails spirv-val:\n{report}");
    }
    translated.words().to_vec()
}

/// One program per instruction form retail carries, each version's texture
/// forms included.
pub(super) fn every_form() -> Vec<(&'static str, Program)> {
    let (r0, r1, r2, c0, c1, t0, v0) = (
        src(File::Temp, 0),
        src(File::Temp, 1),
        src(File::Temp, 2),
        src(File::Const, 0),
        src(File::Const, 1),
        src(File::Texture, 0),
        src(File::Input, 0),
    );
    let d = dst(File::Temp, 0, FULL);
    let arith = |op: Op, n: usize| ps20(vec![ins(op, d, &[c0, c1, r1][..n])]);
    let mut out = vec![
        ("mov", arith(Op::Mov, 1)),
        ("add", arith(Op::Add, 2)),
        ("sub", arith(Op::Sub, 2)),
        ("mad", arith(Op::Mad, 3)),
        ("mul", arith(Op::Mul, 2)),
        ("rcp", arith(Op::Rcp, 1)),
        ("rsq", arith(Op::Rsq, 1)),
        ("dp3", arith(Op::Dp3, 2)),
        ("dp4", arith(Op::Dp4, 2)),
        ("min", arith(Op::Min, 2)),
        ("max", arith(Op::Max, 2)),
        ("slt", arith(Op::Slt, 2)),
        ("sge", arith(Op::Sge, 2)),
        ("exp", arith(Op::Exp, 1)),
        ("log", arith(Op::Log, 1)),
        ("lrp", arith(Op::Lrp, 3)),
        ("frc", arith(Op::Frc, 1)),
        ("pow", arith(Op::Pow, 2)),
        ("cmp", arith(Op::Cmp, 3)),
        (
            "cnd_ps_1_4",
            ps1(PS_1_4, vec![ins(Op::Cnd, d, &[r1, r2, c0])]),
        ),
        (
            "cnd_ps_1_1",
            ps1(PS_1_1, vec![ins(Op::Cnd, d, &[swizzled(r0, WWWW), c0, c1])]),
        ),
        (
            "nrm",
            ps20(vec![ins(Op::Nrm, dst(File::Temp, 0, XYZ), &[c0])]),
        ),
        (
            "tex_ps_1_1",
            ps1(
                PS_1_1,
                vec![
                    ins(Op::TexLd, dst(File::Texture, 0, FULL), &[]),
                    ins(Op::Mul, d, &[t0, v0]),
                ],
            ),
        ),
        (
            "texcoord_ps_1_1",
            ps1(
                PS_1_1,
                vec![
                    ins(Op::TexCoord, dst(File::Texture, 0, FULL), &[]),
                    ins(Op::Mov, d, &[t0]),
                ],
            ),
        ),
        (
            "texkill_ps_1_1",
            ps1(
                PS_1_1,
                vec![
                    ins(Op::TexKill, dst(File::Texture, 0, FULL), &[]),
                    ins(Op::Mov, d, &[t0]),
                ],
            ),
        ),
        ("texld_ps_1_4", ps1(PS_1_4, vec![ins(Op::TexLd, d, &[t0])])),
        (
            "texld_dw_ps_1_4",
            ps1(
                PS_1_4,
                vec![ins(Op::TexLd, d, &[modified(t0, Modifier::DivideW)])],
            ),
        ),
        (
            "texcrd_ps_1_4",
            ps1(
                PS_1_4,
                vec![ins(Op::TexCoord, dst(File::Temp, 0, XYZ), &[t0])],
            ),
        ),
        (
            "texld_ps_2_0",
            ps20(vec![ins(Op::TexLd, d, &[t0, src(File::Sampler, 0)])]),
        ),
    ];
    let mut projected = ps20(vec![ins(Op::TexLd, d, &[t0, src(File::Sampler, 0)])]);
    projected.instructions[0].tex = TexForm::Project;
    out.push(("texldp_ps_2_0", projected));
    let mut biased = ps20(vec![ins(Op::TexLd, d, &[t0, src(File::Sampler, 0)])]);
    biased.instructions[0].tex = TexForm::Bias;
    out.push(("texldb_ps_2_0", biased));
    for (name, kind) in [("cube", SamplerKind::Cube), ("volume", SamplerKind::Volume)] {
        let mut p = ps20(vec![ins(Op::TexLd, d, &[t0, src(File::Sampler, 0)])]);
        p.samplers = vec![(0, kind)];
        out.push((name, p));
    }
    let mut shifted = ps20(vec![ins(
        Op::Mul,
        dst(File::Temp, 0, 0b0011),
        &[
            modified(c0, Modifier::Sign),
            modified(c1, Modifier::Complement),
        ],
    )]);
    shifted.instructions[0].dst.saturate = true;
    shifted.instructions[0].dst.shift = 1;
    out.push(("sat_x2_masked", shifted));
    let mut co = ps1(
        PS_1_1,
        vec![
            ins(Op::Mov, dst(File::Temp, 0, XYZ), &[c0]),
            ins(Op::Mov, dst(File::Temp, 0, 0b1000), &[c1]),
        ],
    );
    co.instructions[1].co_issue = true;
    co.defs = vec![(1, [0x3F80_0000, 0, 0xBF00_0000, 0x4000_0000])];
    out.push(("co_issue_def", co));
    out
}

/// **Every form validates** as a Vulkan 1.0 fragment module, in both
/// dialects (a volume sampler is refused: the registries have no
/// `texture3D[]`). Fails on: a type mismatch (a `vec3` where a `vec4` goes), a
/// shuffle index past its vectors, a `Select` on a scalar condition, a variable
/// outside the entry block, a missing decoration.
#[test]
fn every_form_validates_in_both_dialects() {
    for (name, program) in every_form() {
        for dialect in [Dialect::D3d9, Dialect::ClientGlsl] {
            if name == "texldb_ps_2_0" && dialect == Dialect::ClientGlsl {
                // Refused there: `every_refusal_names_itself_and_where`.
                continue;
            }
            if name == "volume" {
                assert!(
                    translate(&program, &options(dialect)).is_err(),
                    "volume refused"
                );
                continue;
            }
            let translated = translate(&program, &options(dialect))
                .unwrap_or_else(|e| panic!("{name} ({dialect:?}): {e}"));
            match validate(&translated.words, name) {
                None => return,
                Some(Ok(())) => {}
                Some(Err(report)) => panic!("{name} ({dialect:?}) fails spirv-val:\n{report}"),
            }
        }
    }
}

/// Every op, listed once. [`op_slot`] is an exhaustive match, so a new op
/// fails to compile there until it is listed here — and
/// [`the_form_lists_are_the_enums`] then fails until [`every_form`] uses it.
const OPS: [Op; 24] = [
    Op::Mov,
    Op::Add,
    Op::Sub,
    Op::Mad,
    Op::Mul,
    Op::Rcp,
    Op::Rsq,
    Op::Dp3,
    Op::Dp4,
    Op::Min,
    Op::Max,
    Op::Slt,
    Op::Sge,
    Op::Exp,
    Op::Log,
    Op::Lrp,
    Op::Frc,
    Op::Pow,
    Op::Nrm,
    Op::Cmp,
    Op::Cnd,
    Op::TexCoord,
    Op::TexKill,
    Op::TexLd,
];

const fn op_slot(op: Op) -> usize {
    match op {
        Op::Mov => 0,
        Op::Add => 1,
        Op::Sub => 2,
        Op::Mad => 3,
        Op::Mul => 4,
        Op::Rcp => 5,
        Op::Rsq => 6,
        Op::Dp3 => 7,
        Op::Dp4 => 8,
        Op::Min => 9,
        Op::Max => 10,
        Op::Slt => 11,
        Op::Sge => 12,
        Op::Exp => 13,
        Op::Log => 14,
        Op::Lrp => 15,
        Op::Frc => 16,
        Op::Pow => 17,
        Op::Nrm => 18,
        Op::Cmp => 19,
        Op::Cnd => 20,
        Op::TexCoord => 21,
        Op::TexKill => 22,
        Op::TexLd => 23,
    }
}

/// Every source modifier, listed once ([`modifier_slot`] as [`op_slot`]).
const MODIFIERS: [Modifier; 13] = [
    Modifier::None,
    Modifier::Negate,
    Modifier::Bias,
    Modifier::BiasNegate,
    Modifier::Sign,
    Modifier::SignNegate,
    Modifier::Complement,
    Modifier::X2,
    Modifier::X2Negate,
    Modifier::DivideZ,
    Modifier::DivideW,
    Modifier::Abs,
    Modifier::AbsNegate,
];

const fn modifier_slot(modifier: Modifier) -> usize {
    match modifier {
        Modifier::None => 0,
        Modifier::Negate => 1,
        Modifier::Bias => 2,
        Modifier::BiasNegate => 3,
        Modifier::Sign => 4,
        Modifier::SignNegate => 5,
        Modifier::Complement => 6,
        Modifier::X2 => 7,
        Modifier::X2Negate => 8,
        Modifier::DivideZ => 9,
        Modifier::DivideW => 10,
        Modifier::Abs => 11,
        Modifier::AbsNegate => 12,
    }
}

/// Every sampler kind and texture form, listed once (as [`op_slot`]).
const SAMPLER_KINDS: [SamplerKind; 3] = [SamplerKind::Dim2, SamplerKind::Cube, SamplerKind::Volume];

const fn sampler_slot(kind: SamplerKind) -> usize {
    match kind {
        SamplerKind::Dim2 => 0,
        SamplerKind::Cube => 1,
        SamplerKind::Volume => 2,
    }
}

const TEX_FORMS: [TexForm; 3] = [TexForm::Plain, TexForm::Project, TexForm::Bias];

const fn tex_slot(form: TexForm) -> usize {
    match form {
        TexForm::Plain => 0,
        TexForm::Project => 1,
        TexForm::Bias => 2,
    }
}

/// Both dialects ([`Dialect`] is matched exhaustively where it is used).
const DIALECTS: [Dialect; 2] = [Dialect::D3d9, Dialect::ClientGlsl];

/// **The form lists are the enums, and [`every_form`] uses every op,
/// sampler kind and texture form** — the closed set
/// [`super::Translated::entry_point`]'s safety argument names. Fails on: a list
/// out of step with its enum, or an op with no form.
#[test]
fn the_form_lists_are_the_enums() {
    for (i, &op) in OPS.iter().enumerate() {
        assert_eq!(op_slot(op), i, "{op:?}");
    }
    for (i, &m) in MODIFIERS.iter().enumerate() {
        assert_eq!(modifier_slot(m), i, "{m:?}");
    }
    for (i, &k) in SAMPLER_KINDS.iter().enumerate() {
        assert_eq!(sampler_slot(k), i, "{k:?}");
    }
    for (i, &f) in TEX_FORMS.iter().enumerate() {
        assert_eq!(tex_slot(f), i, "{f:?}");
    }
    let forms = every_form();
    let programs = || forms.iter().map(|(_, p)| p);
    for op in OPS {
        assert!(
            programs().any(|p| p.instructions.iter().any(|i| i.op == op)),
            "{op:?} has no form"
        );
    }
    for kind in SAMPLER_KINDS {
        assert!(
            programs().any(|p| p.samplers.iter().any(|&(_, k)| k == kind)),
            "{kind:?} has no form"
        );
    }
    for form in TEX_FORMS {
        assert!(
            programs().any(|p| p
                .instructions
                .iter()
                .any(|i| i.op == Op::TexLd && i.tex == form)),
            "{form:?} has no form"
        );
    }
}

/// Translates `program` in both dialects and validates each; `false` when
/// no validator is available (the caller stops).
fn validates_in_both(program: &Program, options: Options, name: &str) -> bool {
    for dialect in DIALECTS {
        let translated = translate(program, &Options { dialect, ..options })
            .unwrap_or_else(|e| panic!("{name} ({dialect:?}): {e}"));
        match validate(translated.words(), name) {
            None => return false,
            Some(Ok(())) => {}
            Some(Err(report)) => panic!("{name} ({dialect:?}) fails spirv-val:\n{report}"),
        }
    }
    true
}

/// [`validates_in_both`] for the `ps_2_0` program of every form's instruction.
/// When it fails, each form is tried by itself, so that the report names it.
fn forms_validate_in_both(forms: &[(String, Instruction)], options: Options, name: &str) -> bool {
    let program = ps20(forms.iter().map(|(_, i)| i.clone()).collect());
    for dialect in DIALECTS {
        let options = Options { dialect, ..options };
        let report = match translate(&program, &options) {
            Ok(translated) => match validate(translated.words(), name) {
                None => return false,
                Some(Ok(())) => continue,
                Some(Err(report)) => report,
            },
            Err(error) => error.to_string(),
        };
        for (form, instruction) in forms {
            if !validates_in_both(&ps20(vec![instruction.clone()]), options, form) {
                return false;
            }
        }
        panic!("{name} ({dialect:?}): each form passes alone, not all in one:\n{report}");
    }
    true
}

/// **Every source modifier, every destination shift x saturate x write
/// mask, a projected `ps_1_1` stage, and `texkill` between, after and
/// co-issued with other forms validate in both dialects** — the operand and
/// write forms each instruction composes with, and the one control-flow
/// form in sequence. Fails on: a modifier or write form that mistypes, a
/// `texkill` that breaks the block structure for what follows.
#[test]
fn every_operand_and_write_form_validates_in_both_dialects() {
    /// `.wzyx`: a swizzle that is not the identity.
    const REVERSED: [u8; 4] = [3, 2, 1, 0];
    /// `_d8` .. `_x8`.
    const SHIFTS: std::ops::RangeInclusive<i8> = -3..=3;
    let (c0, c1, t0, t1) = (
        src(File::Const, 0),
        src(File::Const, 1),
        src(File::Texture, 0),
        src(File::Texture, 1),
    );
    let base = options(Dialect::D3d9);
    // The `ps_2_0` modifiers, then the write forms, each as the instructions
    // of one program: the validator is a program of its own to start.
    let mut modifiers = Vec::new();
    for modifier in MODIFIERS {
        if matches!(modifier, Modifier::DivideZ | Modifier::DivideW) {
            let program = ps1(
                PS_1_4,
                vec![ins(
                    Op::TexLd,
                    dst(File::Temp, 0, FULL),
                    &[modified(t0, modifier)],
                )],
            );
            if !validates_in_both(&program, base, &format!("{modifier:?}")) {
                return;
            }
        } else {
            let add = ins(
                Op::Add,
                dst(File::Temp, 0, FULL),
                &[
                    modified(c0, modifier),
                    swizzled(modified(c1, modifier), REVERSED),
                ],
            );
            modifiers.push((format!("{modifier:?}"), add));
        }
    }
    let mut writes = Vec::new();
    for shift in SHIFTS {
        for saturate in [false, true] {
            for mask in 1..=FULL {
                let mut mul = ins(Op::Mul, dst(File::Temp, 0, mask), &[c0, c1]);
                mul.dst.shift = shift;
                mul.dst.saturate = saturate;
                writes.push((format!("w{shift}_{saturate}_{mask}"), mul));
            }
        }
    }
    for (name, forms) in [("modifiers", modifiers), ("writes", writes)] {
        if !forms_validate_in_both(&forms, base, name) {
            return;
        }
    }
    let mut co_issued_kill = ps1(
        PS_1_1,
        vec![
            ins(Op::TexLd, dst(File::Texture, 1, FULL), &[]),
            ins(Op::Mov, dst(File::Texture, 0, FULL), &[c0]),
            ins(Op::TexKill, dst(File::Texture, 0, FULL), &[]),
            ins(Op::Mov, dst(File::Temp, 0, XYZ), &[t1]),
            ins(Op::TexKill, dst(File::Texture, 1, FULL), &[]),
            ins(Op::Mov, dst(File::Temp, 0, 0b1000), &[t0]),
        ],
    );
    co_issued_kill.instructions[4].co_issue = true;
    let projected = Options {
        projected: 0b10,
        ..base
    };
    validates_in_both(&co_issued_kill, projected, "kill_sequence_projected");
}

/// Every fog target, in declaration order.
pub(super) const FOG_TARGETS: [FogTarget; 4] = [
    FogTarget::Haze,
    FogTarget::Black,
    FogTarget::White,
    FogTarget::Grey,
];

/// A target's place in [`FOG_TARGETS`]; exhaustive, so a new target fails to
/// compile until it has an epilogue form.
const fn fog_slot(target: FogTarget) -> usize {
    match target {
        FogTarget::Haze => 0,
        FogTarget::Black => 1,
        FogTarget::White => 2,
        FogTarget::Grey => 3,
    }
}

/// **Every epilogue — no / `GREATEREQUAL` / `LESSEQUAL` alpha test × no fog /
/// each fog target — validates in both dialects**, after a program whose
/// `texkill` already split the block and after one that reads the constants
/// block (two `Block`s in one set). Fails on: the alpha test's selection
/// breaking the structure after a `texkill`, the fog mistyping, the
/// render-state block clashing with the constants.
#[test]
fn every_epilogue_validates_in_both_dialects() {
    for (i, &target) in FOG_TARGETS.iter().enumerate() {
        assert_eq!(fog_slot(target), i, "{target:?}");
    }
    let killed = ps1(
        PS_1_1,
        vec![
            ins(Op::TexLd, dst(File::Texture, 0, FULL), &[]),
            ins(Op::TexKill, dst(File::Texture, 1, FULL), &[]),
            ins(Op::Mov, dst(File::Temp, 0, FULL), &[src(File::Texture, 0)]),
        ],
    );
    let constants = ps20(vec![ins(
        Op::Mul,
        dst(File::ColorOut, 0, FULL),
        &[src(File::Const, 0), src(File::Input, 0)],
    )]);
    let tests = [
        None,
        Some(AlphaTest {
            greater_equal: true,
            reference: 0.5,
        }),
        Some(AlphaTest {
            greater_equal: false,
            reference: 0.5,
        }),
    ];
    let fogs = std::iter::once(None).chain(FOG_TARGETS.map(Some));
    for (f, fog) in fogs.enumerate() {
        for (a, alpha_test) in tests.into_iter().enumerate() {
            let options = Options {
                epilogue: Epilogue { alpha_test, fog },
                ..options(Dialect::D3d9)
            };
            for (name, program) in [("killed", &killed), ("constants", &constants)] {
                // A file name: indices, not the Debug forms (`:` is not one).
                let name = format!("epilogue_{name}_test{a}_fog{f}");
                if !validates_in_both(program, options, &name) {
                    return;
                }
            }
        }
    }
}

/// **a `GREATEREQUAL` alpha test declares `mesh.frag`'s
/// `ALPHA_COVERAGE` constant** (`SpecId` 20, which an MSAA pipeline sets:
/// `mesh::pipeline::coverage_stage`); `LESSEQUAL` and no test declare none.
/// Fails on: the translated cut-outs with no coverage under MSAA, or another
/// id.
#[test]
fn a_greater_equal_alpha_test_declares_the_coverage_constant() {
    let program = ps20(vec![ins(
        Op::Mov,
        dst(File::ColorOut, 0, FULL),
        &[src(File::Input, 0)],
    )]);
    for (greater_equal, declared) in [(Some(true), 1), (Some(false), 0), (None, 0)] {
        let alpha_test = greater_equal.map(|greater_equal| AlphaTest {
            greater_equal,
            reference: 0.5,
        });
        let t = translate(
            &program,
            &Options {
                epilogue: Epilogue {
                    alpha_test,
                    fog: None,
                },
                ..options(Dialect::D3d9)
            },
        )
        .expect("translates");
        let ids: Vec<u32> = decorated(&t.words, Decoration::SpecId)
            .into_iter()
            .map(|(_, v)| v)
            .collect();
        assert_eq!(ids.len(), declared, "{greater_equal:?}");
        assert!(
            ids.iter().all(|&id| id == crate::mesh::ALPHA_COVERAGE_ID),
            "{ids:?}"
        );
    }
}

/// **The epilogue's contract**: a fogged module reads the fog factor at
/// [`FOG_LOCATION`], a haze-target one also the render-state block at
/// `record::RENDER_STATE_BINDING` in `record::RECORD_SET`; an unfogged one reads neither,
/// a grey target no block; the module reports the epilogue it bakes in.
/// Fails on: the fog input at another location, the block declared for a grey
/// target or at the constants' binding, the report not the options'. **A SUN
/// CONSTANT DECLARES THE SUN-SHADOW INPUT** — a program reading `c0` with
/// `Options::sun` bit 0 reads location `SUN_LOCATION` and validates in both
/// dialects; with no bit, no such input. Fails on: the input declared without a
/// sun constant (an authored vertex stage would leave it unwritten), or not
/// declared with one (the shadow never reaches the pixel program's sun).
#[test]
fn a_sun_constant_declares_the_sun_shadow_input() {
    let program = ps20(vec![ins(
        Op::Mov,
        dst(File::ColorOut, 0, FULL),
        &[src(File::Const, 0)],
    )]);
    for (sun, wants) in [(0_u32, false), (1, true)] {
        let options = Options {
            sun,
            ..options(Dialect::D3d9)
        };
        let t = translate(&program, &options).expect("translates");
        let reads = decorated(&t.words, Decoration::Location)
            .into_iter()
            .any(|(_, location)| location == super::SUN_LOCATION);
        assert_eq!(reads, wants, "sun mask {sun}");
        assert_eq!(t.reads_sun(), wants, "sun mask {sun}");
        let config = [2, 1, 3, 0x101];
        let out = super::vertex::sun_config(config, t.reads_sun());
        assert_eq!(out, [2, 1, 3, if wants { 0x1101 } else { 0x101 }]);
        let _ = validates_in_both(&program, options, "sun constant");
    }
}

/// A pass that takes the air's fog reads the froxel volume in set 1, whatever
/// it fogs toward; in the glow, whose target has another size, it does not,
/// and a pass without that fog never names it. The constant that leaves the
/// read out of a pipeline stands where the read does.
///
/// Fails when the volume is read in the glow too, or for the haze alone, or
/// without the constant.
#[test]
fn a_pass_in_the_air_reads_the_froxel_volume() {
    let program = ps20(vec![ins(
        Op::Mov,
        dst(File::ColorOut, 0, FULL),
        &[src(File::Const, 0)],
    )]);
    for fog in [FogTarget::Haze, FogTarget::Black, FogTarget::Grey] {
        for (air, glow, wants) in [(true, false, 1), (true, true, 0), (false, false, 0)] {
            let options = Options {
                epilogue: Epilogue {
                    alpha_test: None,
                    fog: Some(fog),
                },
                air,
                glow,
                ..options(Dialect::D3d9)
            };
            let t = translate(&program, &options).expect("translates");
            let volumes = decorated(&t.words, Decoration::Binding)
                .into_iter()
                .filter(|&(_, binding)| binding == super::AIR_VOLUME_BINDING)
                .count();
            let what = format!("{fog:?}, air {air}, glow {glow}");
            assert_eq!(volumes, wants, "{what}");
            let switches = decorated(&t.words, Decoration::SpecId)
                .into_iter()
                .filter(|&(_, id)| id == crate::mesh::AIR_DRAW_ID)
                .count();
            assert_eq!(switches, wants, "{what}: the constant");
            let _ = validates_in_both(&program, options, "air volume");
        }
    }
}

/// A painted pass reads its light at [`super::LIGHT_LOCATION`], flat, and says
/// so; a program that reads a vertex colour is lit, and reads the sun's part there.
///
/// Fails when the light is declared for a lit program too, or left smooth.
#[test]
fn a_painted_pass_declares_its_light_and_a_lit_one_does_not() {
    let reads = |file| {
        ps20(vec![ins(
            Op::Mov,
            dst(File::ColorOut, 0, FULL),
            &[src(file, 0)],
        )])
    };
    for (file, painted, wants) in [
        (File::Const, true, true),
        (File::Const, false, false),
        (File::Input, true, false),
    ] {
        let options = Options {
            ao: true,
            painted,
            ..options(Dialect::D3d9)
        };
        let program = reads(file);
        let what = format!("{file:?}, painted {painted}");
        let t = translate(&program, &options).expect("translates");
        assert_eq!(t.paints_light(), wants, "{what}");
        let at_share: Vec<u32> = decorated(&t.words, Decoration::Location)
            .into_iter()
            .filter(|&(_, location)| location == super::LIGHT_LOCATION)
            .map(|(id, _)| id)
            .collect();
        let lit = file == File::Input;
        assert_eq!(at_share.len(), usize::from(wants || lit), "{what}");
        let flat = load_words(&t.words)
            .expect("loads")
            .annotations
            .iter()
            .any(|i| {
                i.operands.first() == at_share.first().map(|&id| Operand::IdRef(id)).as_ref()
                    && i.operands.get(1) == Some(&Operand::Decoration(Decoration::Flat))
            });
        assert_eq!(flat, wants, "{what}");
        let config = [2, 1, 0, 0x101];
        let out = super::vertex::painted_config(config, t.paints_light());
        assert_eq!(out, [2, 1, 0, if wants { 0x2101 } else { 0x101 }]);
        let _ = validates_in_both(&program, options, "painted light");
    }
}

/// **The sun's shadow and the AO are linked only where a pass takes light**: a
/// program reading `v0` with [`Options::ao`] declares the inputs at
/// [`super::LIT_LOCATION`] and [`super::LIGHT_LOCATION`], the shadow's block and
/// maps and the screen masks in set 1, and validates in both dialects; without
/// the option, or with no colour read, none of them.
///
/// Fails when it is linked for every program, or for an authored vertex stage.
#[test]
fn the_light_library_is_linked_only_when_asked() {
    let reads_v0 = ps20(vec![ins(
        Op::Mov,
        dst(File::ColorOut, 0, FULL),
        &[src(File::Input, 0)],
    )]);
    let reads_const = ps20(vec![ins(
        Op::Mov,
        dst(File::ColorOut, 0, FULL),
        &[src(File::Const, 0)],
    )]);
    for (program, ao, wants) in [
        (&reads_v0, true, true),
        (&reads_v0, false, false),
        (&reads_const, true, false),
    ] {
        let options = Options {
            ao,
            ..options(Dialect::D3d9)
        };
        let t = translate(program, &options).expect("translates");
        let locations: Vec<u32> = decorated(&t.words, Decoration::Location)
            .into_iter()
            .map(|(_, location)| location)
            .collect();
        let inputs = [super::LIT_LOCATION, super::LIGHT_LOCATION]
            .iter()
            .all(|l| locations.contains(l));
        let sets: Vec<(u32, u32)> = decorated(&t.words, Decoration::DescriptorSet);
        let bindings: Vec<(u32, u32)> = decorated(&t.words, Decoration::Binding);
        // `shadow_sample.glsl`: the block, the map, the masks, the transmittance.
        let maps = [2, 3, 4, 6, 7].map(|at| {
            sets.iter()
                .any(|&(id, set)| set == super::AIR_VOLUME_SET && bindings.contains(&(id, at)))
        });
        assert_eq!(
            (inputs, maps),
            (wants, [wants; 5]),
            "ao {ao}, wants {wants}"
        );
        let _ = validates_in_both(program, options, "ao");
    }
}

/// A pass that multiplies the destination takes no AO
/// (the decal gate); any other keeps `config` as it was.
#[test]
fn a_modulate_pass_takes_no_ao() {
    use crate::mesh::{Blend, BlendFactor};
    let config = [2, 1, 3, 0x101];
    let blend = |src, dst| Some(Blend { src, dst });
    for (b, gated) in [
        (blend(BlendFactor::DestColour, BlendFactor::Zero), true),
        (blend(BlendFactor::Zero, BlendFactor::SrcColour), true),
        (blend(BlendFactor::DestColour, BlendFactor::SrcColour), true),
        (
            blend(BlendFactor::SrcAlpha, BlendFactor::InvSrcAlpha),
            false,
        ),
        (blend(BlendFactor::One, BlendFactor::One), false),
        (None, false),
    ] {
        let out = super::vertex::ao_config(config, b);
        assert_eq!(out[..3], config[..3]);
        assert_eq!(out[3] & 0x400 != 0, gated, "{b:?}");
        assert_eq!(out[3] & !0x400, config[3]);
    }
}

/// Props take the weather effect:
/// **a translated pass takes the weather's vertex terms only when asked, and
/// only an opaque pass is asked**. With [`Options::surface`] the module reads
/// the inputs from `SURFACE_LOCATION`, links `dx9s_surface.frag`'s
/// functions (it holds more than one function, and the
/// weather's block at set 1 binding 11) and validates in both dialects;
/// without it, none of them (an authored vertex stage writes none).
/// A blended pass's vertex block carries the no-weather bit (0x800,
/// `dx9s.vert` `CONFIG_NO_SURFACE`), an opaque one's does not, and
/// `dx9s.vert` writes the inputs.
#[test]
fn a_translated_pass_takes_the_weather_only_when_asked_and_opaque() {
    use crate::mesh::{Blend, BlendFactor};
    let program = ps20(vec![ins(
        Op::Mov,
        dst(File::ColorOut, 0, FULL),
        &[src(File::Const, 0)],
    )]);
    for surface in [true, false] {
        let options = Options {
            surface,
            ..options(Dialect::D3d9)
        };
        let t = translate(&program, &options).expect("translates");
        let locations: Vec<u32> = decorated(&t.words, Decoration::Location)
            .into_iter()
            .map(|(_, location)| location)
            .collect();
        for location in super::SURFACE_LOCATION..super::SURFACE_LOCATION + super::SURFACE_INPUTS {
            assert_eq!(locations.contains(&location), surface, "{location}");
        }
        let module = rspirv::dr::load_words(&t.words).expect("a module");
        assert_eq!(module.functions.len() > 1, surface, "the linked library");
        for (at, what) in [(11, "the weather's block"), (17, "the light of fires")] {
            let block = decorated(&t.words, Decoration::Binding)
                .into_iter()
                .any(|(_, binding)| binding == at);
            assert_eq!(block, surface, "{what}");
        }
        let _ = validates_in_both(&program, options, "surface");
    }
    let config = [2, 1, 3, 0x101];
    for (blend, gated) in [
        (None, false),
        (
            Some(Blend {
                src: BlendFactor::One,
                dst: BlendFactor::One,
            }),
            true,
        ),
        (
            Some(Blend {
                src: BlendFactor::DestColour,
                dst: BlendFactor::Zero,
            }),
            true,
        ),
    ] {
        let out = super::vertex::surface_config(config, blend);
        assert_eq!(out[..3], config[..3]);
        assert_eq!(out[3] & 0x800 != 0, gated, "{blend:?}");
        assert_eq!(out[3] & !0x800, config[3]);
    }
    let vert = include_str!("../../shaders/dx9s.vert");
    for line in [
        "layout(location = 16) out vec4 v_surface_world;",
        "layout(location = 17) out vec4 v_surface_normal;",
        "const uint CONFIG_NO_SURFACE = 0x800u;",
        "const uint CONFIG_READS_SUN = 0x1000u;",
        "#define GAME_SURFACE_VERTEX",
        "int bits = weathered ? GAME_PASS_WEATHER : 0;",
    ] {
        assert!(vert.contains(line), "dx9s.vert: {line}");
    }
}

/// With an alpha test, **the weather's footprint and the light of fires are
/// taken before the first discard**, and the linked weather code takes no
/// derivative after it: the library's one `fwidth` is the footprint's.
#[test]
fn the_weathers_footprint_is_taken_before_the_first_discard() {
    let program = ps20(vec![ins(
        Op::Mov,
        dst(File::ColorOut, 0, FULL),
        &[src(File::Const, 0)],
    )]);
    let options = Options {
        surface: true,
        epilogue: Epilogue {
            alpha_test: Some(AlphaTest {
                greater_equal: false,
                reference: 0.5,
            }),
            ..Epilogue::default()
        },
        ..options(Dialect::D3d9)
    };
    let t = translate(&program, &options).expect("translates");
    let module = load_words(&t.words).expect("a module");
    let code = |function: &rspirv::dr::Function| -> Vec<rspirv::dr::Instruction> {
        function.all_inst_iter().cloned().collect()
    };
    let main = module.entry_points[0].operands[1].clone();
    let body = module
        .functions
        .iter()
        .find(|f| {
            let id = f.def.as_ref().and_then(|d| d.result_id);
            id.map(Operand::IdRef).as_ref() == Some(&main)
        })
        .map(code)
        .expect("main");
    let first = |op: SpvOp| body.iter().position(|i| i.class.opcode == op);
    let kill = first(SpvOp::Kill).expect("the alpha test's discard");
    let before = body[..kill]
        .iter()
        .filter(|i| i.class.opcode == SpvOp::FunctionCall)
        .count();
    assert_eq!(before, 3, "the light's, the footprint's and the fires'");
    let derivatives = module
        .functions
        .iter()
        .flat_map(code)
        .filter(|i| i.class.opcode == SpvOp::Fwidth)
        .count();
    assert_eq!(derivatives, 1, "the footprint's alone");
}

/// **Every form's twin validates and samples each texture once**: the program's
/// second and third run stand in a branch, where a sample has no derivative.
///
/// Fails when `texld` is run again in `run_twins`.
#[test]
fn every_forms_twin_validates_and_samples_once() {
    let samples = |words: &[u32]| {
        let module = load_words(words).expect("a module");
        module
            .functions
            .iter()
            .flat_map(rspirv::dr::Function::all_inst_iter)
            .filter(|i| i.class.opcode == SpvOp::ImageSampleImplicitLod)
            .count()
    };
    let library = samples(
        &translate(
            &ps20(vec![ins(
                Op::Mov,
                dst(File::ColorOut, 0, FULL),
                &[src(File::Const, 0)],
            )]),
            &Options {
                surface: true,
                ..options(Dialect::D3d9)
            },
        )
        .expect("translates")
        .words,
    );
    let mut lit = 0;
    for (name, program) in every_form() {
        let Ok(plain) = translate(&program, &options(Dialect::D3d9)) else {
            continue;
        };
        let twin = translate(
            &program,
            &Options {
                surface: true,
                ..options(Dialect::D3d9)
            },
        )
        .expect("its twin translates");
        assert_eq!(
            samples(&twin.words),
            samples(&plain.words) + library,
            "{name}"
        );
        lit += usize::from(plain.colours != 0);
        if let Some(Err(report)) = validate(&twin.words, &format!("twin-{name}")) {
            panic!("{name}: {report}");
        }
    }
    assert!(lit > 0, "a form that takes light");
}

/// **One program is one module, word for word, each time**: the pipeline cache on
/// disk finds a pipeline by its module's words, so words in the order of a hash
/// map build every lit pipeline again at each start.
///
/// Fails when `Vars::colours` is a hash map (the AO of a program that reads
/// both).
#[test]
fn a_program_translates_to_the_same_words_each_time() {
    let mut forms = every_form();
    let many = (0..8).map(|r| ins(Op::Mov, dst(File::Temp, r, FULL), &[src(File::Input, 0)]));
    forms.push(("eight temporaries", ps20(many.collect())));
    let both = [src(File::Input, 0), src(File::Input, 1)];
    let both = ins(Op::Add, dst(File::ColorOut, 0, FULL), &both);
    forms.push(("both colours", ps20(vec![both])));
    let mut twins = 0;
    for (name, program) in forms {
        for surface in [false, true] {
            let options = Options {
                surface,
                ao: true,
                ..options(Dialect::D3d9)
            };
            let Ok(first) = translate(&program, &options) else {
                continue;
            };
            twins += usize::from(surface);
            // Two entries of a hash map change places every other time.
            for _ in 0..16 {
                let again = translate(&program, &options).expect("translates again");
                assert!(again.words == first.words, "{name}, surface {surface}");
            }
            // The cache's key tells the two apart.
            let twin = first.with_surface().expect("its twin translates");
            assert_eq!(first.words == twin.words, surface, "{name}");
        }
    }
    assert!(twins > 0, "a form with a twin");
}

/// **No global of the linked library waits for a start value nobody sets.**
/// glslang writes `float x = 0.0;` as a store in `main`, which is not linked. So
/// what `main` stores by itself is a `game_in_` hand-over, which the translator
/// stores, or is set in the function every module calls first, or nothing that
/// is linked reads it.
///
/// Fails when a start value is left out of `game_dx9s_footprint`.
#[test]
fn every_start_value_of_the_linked_library_is_set() {
    let surface: &[u8] = include_bytes!("../../shaders/dx9s_surface.frag.spv");
    let light: &[u8] = include_bytes!("../../shaders/dx9s_light.frag.spv");
    let stored = start_values(surface, "game_dx9s_footprint(");
    assert!(stored.iter().any(|name| name == "game_low"), "{stored:?}");
    start_values(light, "game_dx9s_light(");
}

/// Checks a library's start values, `first` its function that is called first,
/// and gives what its `main` stores.
fn start_values(bytes: &[u8], first: &str) -> Vec<String> {
    let library = rspirv::dr::load_bytes(bytes).expect("the library");
    let name = |id: u32| {
        library
            .debug_names
            .iter()
            .find(|n| n.operands.first() == Some(&Operand::IdRef(id)))
            .and_then(|n| match n.operands.get(1) {
                Some(Operand::LiteralString(name)) => Some(name.clone()),
                _ => None,
            })
            .unwrap_or_default()
    };
    let globals: Vec<u32> = library
        .types_global_values
        .iter()
        .filter(|i| {
            i.class.opcode == SpvOp::Variable
                && i.operands.first() == Some(&Operand::StorageClass(StorageClass::Private))
        })
        .map(|i| {
            assert_eq!(i.operands.len(), 1, "a start value of its own is linked");
            i.result_id.expect("an id")
        })
        .collect();
    let stored = |wanted: &str| -> Vec<String> {
        let function = library
            .functions
            .iter()
            .find(|f| {
                let id = f.def.as_ref().and_then(|d| d.result_id);
                id.is_some_and(|id| name(id) == wanted)
            })
            .expect("the function");
        function
            .all_inst_iter()
            .filter(|i| i.class.opcode == SpvOp::Store)
            .filter_map(|i| match i.operands.first() {
                Some(&Operand::IdRef(id)) if globals.contains(&id) => Some(name(id)),
                _ => None,
            })
            .collect()
    };
    let read = |global: &String| {
        library.functions.iter().any(|f| {
            let id = f.def.as_ref().and_then(|d| d.result_id);
            id.is_some_and(|id| name(id) != "main")
                && f.all_inst_iter().any(|i| {
                    i.class.opcode != SpvOp::Store
                        && i.operands
                            .iter()
                            .any(|o| matches!(o, Operand::IdRef(id) if name(*id) == *global))
                })
        })
    };
    let set = stored(first);
    let main = stored("main");
    for global in main.iter().filter(|name| !name.starts_with("game_in_")) {
        assert!(
            set.contains(global) || !read(global),
            "{global} has no start value"
        );
    }
    main
}

/// Both vertex stages a later pass's `EQUAL` depth test can meet (the classic
/// one, and the translated one under a classic glow pass) decorate their
/// position `Invariant`.
#[test]
fn the_equal_tested_positions_are_invariant() {
    for (name, bytes) in [
        (
            "mesh_bindless.vert",
            include_bytes!("../../shaders/mesh_bindless.vert.spv").as_slice(),
        ),
        ("dx9s.vert", super::vertex::DX9S_RECORD_VERT),
    ] {
        let module = rspirv::dr::load_bytes(bytes).expect(name);
        let invariant = module.annotations.iter().any(|i| {
            i.operands
                .contains(&Operand::Decoration(Decoration::Invariant))
        });
        assert!(invariant, "{name}");
    }
}

#[test]
fn the_epilogue_binds_what_the_contract_says() {
    let program = ps20(vec![ins(
        Op::Mov,
        dst(File::ColorOut, 0, FULL),
        &[src(File::Input, 0)],
    )]);
    let alpha_test = Some(AlphaTest {
        greater_equal: true,
        reference: 1.0 / 255.0,
    });
    for (fog, locations, blocks) in [
        (None, vec![0, 8], vec![]),
        (Some(FogTarget::Black), vec![0, 8, FOG_LOCATION], vec![]),
        (
            Some(FogTarget::Haze),
            vec![0, 8, FOG_LOCATION],
            vec![vec![
                super::record::RENDER_STATE_BINDING,
                super::record::RECORD_SET,
            ]],
        ),
    ] {
        let epilogue = Epilogue { alpha_test, fog };
        let t = translate(
            &program,
            &Options {
                epilogue,
                ..options(Dialect::D3d9)
            },
        )
        .expect("translates");
        assert_eq!(t.epilogue(), epilogue);
        let mut read: Vec<u32> = decorated(&t.words, Decoration::Location)
            .into_iter()
            .map(|(_, v)| v)
            .collect();
        read.sort_unstable();
        assert_eq!(read, locations, "{fog:?}: output 0, v0 = 8, fog");
        let bound: Vec<Vec<u32>> = decorated(&t.words, Decoration::Binding)
            .into_iter()
            .map(|(id, _)| {
                let mut v: Vec<u32> = decorations(&t.words, id)
                    .into_iter()
                    .map(|(_, v)| v)
                    .collect();
                v.sort_unstable();
                v
            })
            .collect();
        assert_eq!(bound, blocks, "{fog:?}: the render state in the record set");
    }
}

/// **Sampler states map from D3D9 numbers, and only the ones named**:
/// `WRAP`/`MIRROR`/`CLAMP`, `POINT`/`LINEAR`, a `NONE` mip; the client's
/// forced anisotropy writes `LINEAR` minification and mip filter over the
/// block's. With "Use best texture filtering" off the force is not live, so an
/// armed sampler keeps its block's own filters. Fails on: `BORDER` or
/// `ANISOTROPIC` mapped to a neighbour, a `NONE` mag filter accepted,
/// `MAG`/`MIN` swapped, the force keeping a `NONE` mip, the force's `LINEAR`
/// written whatever the option.
#[test]
fn sampler_states_map_from_d3d_and_refuse_the_rest() {
    use super::{AddressMode, Filter, SamplerState};
    assert_eq!(
        SamplerState::from_d3d([3, 2], [2, 1, 0], false),
        Some(SamplerState {
            address: [AddressMode::Clamp, AddressMode::Mirror],
            mag: Filter::Linear,
            min: Filter::Point,
            mip: None,
            anisotropic: false,
        })
    );
    assert_eq!(
        SamplerState::from_d3d([1, 1], [1, 2, 2], false).map(|s| (s.address, s.mip)),
        Some(([AddressMode::Wrap; 2], Some(Filter::Linear)))
    );
    let armed = SamplerState::from_d3d([1, 3], [1, 1, 0], true);
    assert_eq!(
        armed,
        Some(SamplerState {
            address: [AddressMode::Wrap, AddressMode::Clamp],
            mag: Filter::Point,
            min: Filter::Point,
            mip: None,
            anisotropic: true,
        })
    );
    assert_eq!(
        armed.map(|s| s.filters(true)),
        Some((Filter::Linear, Some(Filter::Linear))),
        "the live force"
    );
    for (filter, kept) in [
        ([2, 1, 1], (Filter::Point, Some(Filter::Point))),
        ([2, 2, 0], (Filter::Linear, None)),
    ] {
        assert_eq!(
            SamplerState::from_d3d([1, 1], filter, true).map(|s| s.filters(false)),
            Some(kept),
            "the force off: {filter:?}"
        );
    }
    for (address, filter) in [
        ([4, 1], [2, 2, 2]),
        ([1, 5], [2, 2, 2]),
        ([1, 1], [0, 2, 2]),
        ([1, 1], [2, 3, 2]),
        ([1, 1], [2, 2, 3]),
    ] {
        assert_eq!(
            SamplerState::from_d3d(address, filter, false),
            None,
            "{address:?} {filter:?}"
        );
    }
}

/// The decorations a variable carries: `(decoration, first literal)`.
pub(super) fn decorations(words: &[u32], target: u32) -> Vec<(Decoration, u32)> {
    let module = load_words(words).expect("loads");
    module
        .annotations
        .iter()
        .filter(|i| {
            i.class.opcode == SpvOp::Decorate && i.operands.first() == Some(&Operand::IdRef(target))
        })
        .filter_map(|i| match (i.operands.get(1), i.operands.get(2)) {
            (Some(Operand::Decoration(d)), Some(Operand::LiteralBit32(v))) => Some((*d, *v)),
            _ => None,
        })
        .collect()
}

/// Every variable with `decoration` = `value`, by result id.
pub(super) fn decorated(words: &[u32], decoration: Decoration) -> Vec<(u32, u32)> {
    let module = load_words(words).expect("loads");
    module
        .annotations
        .iter()
        .filter(|i| i.class.opcode == SpvOp::Decorate)
        .filter_map(
            |i| match (i.operands.first(), i.operands.get(1), i.operands.get(2)) {
                (
                    Some(Operand::IdRef(id)),
                    Some(Operand::Decoration(d)),
                    Some(Operand::LiteralBit32(v)),
                ) if *d == decoration => Some((*id, *v)),
                _ => None,
            },
        )
        .collect()
}

/// **The binding contract** (`dx9s.rs` module docs): `t#` at location `#`,
/// `v#` at `8 + #`, the output at 0, the pass index at `PASS_LOCATION`; the
/// pass table, `sampler[]` and `texture2D[]` at their record-set bindings;
/// the report names what is read. Fails on: a texcoord at the colour locations,
/// a `def` reported as a table read.
#[test]
fn the_module_binds_what_the_contract_says() {
    let mut program = ps20(vec![
        ins(
            Op::TexLd,
            dst(File::Temp, 1, FULL),
            &[src(File::Texture, 3), src(File::Sampler, 2)],
        ),
        ins(
            Op::Mad,
            dst(File::Temp, 0, FULL),
            &[src(File::Temp, 1), src(File::Input, 1), src(File::Const, 5)],
        ),
        ins(
            Op::Add,
            dst(File::Temp, 0, FULL),
            &[src(File::Temp, 0), src(File::Const, 7)],
        ),
    ]);
    program.samplers = vec![(2, SamplerKind::Dim2)];
    program.defs = vec![(7, [0; 4])];
    let t = translate(&program, &options(Dialect::D3d9)).expect("translates");
    assert_eq!(
        (t.texcoords, t.colours, t.constants),
        (1 << 3, 1 << 1, 1 << 5)
    );
    assert_eq!(t.samplers, vec![(2, SamplerKind::Dim2)]);
    let mut locations: Vec<u32> = decorated(&t.words, Decoration::Location)
        .into_iter()
        .map(|(_, v)| v)
        .collect();
    locations.sort_unstable();
    assert_eq!(
        locations,
        vec![0, 3, 9, super::PASS_LOCATION],
        "output 0, t3, v1 = 8 + 1, the pass index"
    );
    let mut bindings: Vec<(u32, Vec<(Decoration, u32)>)> = decorated(&t.words, Decoration::Binding)
        .into_iter()
        .map(|(id, _)| (id, decorations(&t.words, id)))
        .collect();
    bindings.sort_by_key(|(_, d)| d.clone().into_iter().map(|(_, v)| v).collect::<Vec<_>>());
    let sets: Vec<Vec<u32>> = bindings
        .iter()
        .map(|(_, d)| {
            let mut v: Vec<u32> = d.iter().map(|&(_, v)| v).collect();
            v.sort_unstable();
            v
        })
        .collect();
    let set = super::record::RECORD_SET;
    assert_eq!(
        sets,
        vec![
            vec![super::record::PASSES_BINDING, set],
            vec![super::record::SAMPLERS_BINDING, set],
            vec![set, super::record::TEXTURES_BINDING],
        ],
        "the pass table, sampler[] and texture2D[] in the record set"
    );
    valid(&program, Dialect::D3d9, "contract");
}

/// Whether a refusal is the expected one.
type Check = fn(&TranslateError) -> bool;

/// **What neither dialect defines is refused, with the instruction.** Fails
/// when any of them is translated into something.
#[test]
fn every_refusal_names_itself_and_where() {
    let (c0, r1, t0) = (
        src(File::Const, 0),
        src(File::Temp, 1),
        src(File::Texture, 0),
    );
    let d = dst(File::Temp, 0, FULL);
    let at1 = |p: Program| (1, p);
    let cases: Vec<(&str, Dialect, (usize, Program), Check)> = vec![
        (
            "temp 12",
            Dialect::D3d9,
            (0, ps20(vec![ins(Op::Mov, d, &[src(File::Temp, 12)])])),
            |e| {
                matches!(
                    e,
                    TranslateError::RegisterOutOfRange {
                        file: File::Temp,
                        index: 12,
                        ..
                    }
                )
            },
        ),
        (
            "c32",
            Dialect::D3d9,
            (0, ps20(vec![ins(Op::Mov, d, &[src(File::Const, 32)])])),
            |e| {
                matches!(
                    e,
                    TranslateError::RegisterOutOfRange {
                        file: File::Const,
                        ..
                    }
                )
            },
        ),
        (
            "write c0",
            Dialect::D3d9,
            (
                0,
                ps20(vec![ins(Op::Mov, dst(File::Const, 0, FULL), &[r1])]),
            ),
            |e| {
                matches!(
                    e,
                    TranslateError::ReadOnlyDestination {
                        file: File::Const,
                        ..
                    }
                )
            },
        ),
        (
            "write t0 in ps_1_4",
            Dialect::D3d9,
            (
                0,
                ps1(
                    PS_1_4,
                    vec![ins(Op::Mov, dst(File::Texture, 0, FULL), &[r1])],
                ),
            ),
            |e| {
                matches!(
                    e,
                    TranslateError::ReadOnlyDestination {
                        file: File::Texture,
                        ..
                    }
                )
            },
        ),
        (
            "oC1",
            Dialect::D3d9,
            (
                0,
                ps20(vec![ins(Op::Mov, dst(File::ColorOut, 1, FULL), &[r1])]),
            ),
            |e| {
                matches!(
                    e,
                    TranslateError::RegisterOutOfRange {
                        file: File::ColorOut,
                        ..
                    }
                )
            },
        ),
        (
            "read oC0",
            Dialect::D3d9,
            at1(ps20(vec![
                ins(Op::Mov, dst(File::ColorOut, 0, FULL), &[r1]),
                ins(Op::Mov, d, &[src(File::ColorOut, 0)]),
            ])),
            |e| {
                matches!(
                    e,
                    TranslateError::UnreadableSource {
                        file: File::ColorOut,
                        ..
                    }
                )
            },
        ),
        (
            "s0 in mov",
            Dialect::D3d9,
            (0, ps20(vec![ins(Op::Mov, d, &[src(File::Sampler, 0)])])),
            |e| {
                matches!(
                    e,
                    TranslateError::UnreadableSource {
                        file: File::Sampler,
                        ..
                    }
                )
            },
        ),
        (
            "undeclared s1",
            Dialect::D3d9,
            (
                0,
                ps20(vec![ins(Op::TexLd, d, &[t0, src(File::Sampler, 1)])]),
            ),
            |e| matches!(e, TranslateError::UndeclaredSampler { index: 1, .. }),
        ),
        (
            "add with one source",
            Dialect::D3d9,
            (0, ps20(vec![ins(Op::Add, d, &[c0])])),
            |e| matches!(e, TranslateError::Operands { op: Op::Add, .. }),
        ),
        (
            "nrm .w",
            Dialect::D3d9,
            (0, ps20(vec![ins(Op::Nrm, d, &[c0])])),
            |e| {
                matches!(
                    e,
                    TranslateError::Unsupported {
                        what: "nrm writing .w",
                        ..
                    }
                )
            },
        ),
        (
            "texcrd .w",
            Dialect::D3d9,
            (0, ps1(PS_1_4, vec![ins(Op::TexCoord, d, &[t0])])),
            |e| {
                matches!(
                    e,
                    TranslateError::Unsupported {
                        what: "texcrd writing .w",
                        ..
                    }
                )
            },
        ),
        (
            "texcrd _dw",
            Dialect::D3d9,
            (
                0,
                ps1(
                    PS_1_4,
                    vec![ins(
                        Op::TexCoord,
                        dst(File::Temp, 0, XYZ),
                        &[modified(t0, Modifier::DivideW)],
                    )],
                ),
            ),
            |e| {
                matches!(
                    e,
                    TranslateError::Unsupported {
                        what: "texcrd with a projective divide",
                        ..
                    }
                )
            },
        ),
        (
            "_dz on mov",
            Dialect::D3d9,
            (
                0,
                ps1(
                    PS_1_4,
                    vec![ins(Op::Mov, d, &[modified(r1, Modifier::DivideZ)])],
                ),
            ),
            |e| {
                matches!(
                    e,
                    TranslateError::Unsupported {
                        what: "a projective divide outside texld",
                        ..
                    }
                )
            },
        ),
        (
            "ps_2_0 texkill (D3D9)",
            Dialect::D3d9,
            (
                0,
                ps20(vec![ins(Op::TexKill, dst(File::Temp, 1, FULL), &[])]),
            ),
            |e| {
                matches!(
                    e,
                    TranslateError::Unsupported {
                        what: "ps_2_0 texkill",
                        ..
                    }
                )
            },
        ),
        (
            "texcoord in ps_2_0",
            Dialect::D3d9,
            (0, ps20(vec![ins(Op::TexCoord, d, &[t0])])),
            |e| {
                matches!(
                    e,
                    TranslateError::Unsupported {
                        what: "texcoord/texcrd in ps_2_0",
                        ..
                    }
                )
            },
        ),
    ];
    for (what, dialect, (at, program), check) in cases {
        let error = translate(&program, &options(dialect)).expect_err(what);
        assert!(check(&error), "{what}: {error}");
        let reported = match error {
            TranslateError::RegisterOutOfRange { at, .. }
            | TranslateError::ReadOnlyDestination { at, .. }
            | TranslateError::UnreadableSource { at, .. }
            | TranslateError::UndeclaredSampler { at, .. }
            | TranslateError::Operands { at, .. }
            | TranslateError::Unsupported { at, .. } => at,
            other => panic!("{what}: {other}"),
        };
        assert_eq!(reported, at, "{what}");
    }
    let mut biased = ps20(vec![ins(Op::TexLd, d, &[t0, src(File::Sampler, 0)])]);
    biased.instructions[0].tex = TexForm::Bias;
    assert!(matches!(
        translate(&biased, &options(Dialect::ClientGlsl)),
        Err(TranslateError::Unsupported {
            what: "texldb (the client's sampler bias)",
            ..
        })
    ));
    let silent = Program {
        instructions: vec![ins(Op::Mov, d, &[c0])],
        ..ps20(Vec::new())
    };
    assert_eq!(
        translate(&silent, &options(Dialect::D3d9)),
        Err(TranslateError::NoOutput)
    );
}
