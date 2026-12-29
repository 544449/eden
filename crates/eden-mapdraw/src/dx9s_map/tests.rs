#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::arithmetic_side_effects,
    clippy::float_cmp,
    reason = "test fixtures and survey counters over one archive's entries; constants copied, so compared exactly"
)]

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::process::Command;

use eden_client::dx9s_material::{DEFAULT_QUALITY, DEVICE_CAPS, picked_passes, program, ps, state};
use eden_container::legacy::{Compression, LegacyArchive, RawStream};
use eden_core::SourceKey;
use eden_render::dx9s::vertex::VertexInputs;
use eden_render::dx9s::{Dialect, Epilogue, Options, translate};
use eden_render::{AlphaTest, FogTarget};

/// Every decoded op, register file, source modifier, texture form and
/// sampler kind (`eden_assets::material::dx9s::ps`).
const OPS: [ps::Op; 24] = [
    ps::Op::Mov,
    ps::Op::Add,
    ps::Op::Sub,
    ps::Op::Mad,
    ps::Op::Mul,
    ps::Op::Rcp,
    ps::Op::Rsq,
    ps::Op::Dp3,
    ps::Op::Dp4,
    ps::Op::Min,
    ps::Op::Max,
    ps::Op::Slt,
    ps::Op::Sge,
    ps::Op::Exp,
    ps::Op::Log,
    ps::Op::Lrp,
    ps::Op::Frc,
    ps::Op::Pow,
    ps::Op::Nrm,
    ps::Op::Cmp,
    ps::Op::Cnd,
    ps::Op::TexCoord,
    ps::Op::TexKill,
    ps::Op::TexLd,
];
const FILES: [ps::RegFile; 6] = [
    ps::RegFile::Temp,
    ps::RegFile::Input,
    ps::RegFile::Const,
    ps::RegFile::Texture,
    ps::RegFile::ColorOut,
    ps::RegFile::Sampler,
];
const MODIFIERS: [ps::SrcMod; 13] = [
    ps::SrcMod::None,
    ps::SrcMod::Negate,
    ps::SrcMod::Bias,
    ps::SrcMod::BiasNegate,
    ps::SrcMod::Sign,
    ps::SrcMod::SignNegate,
    ps::SrcMod::Complement,
    ps::SrcMod::X2,
    ps::SrcMod::X2Negate,
    ps::SrcMod::Abs,
    ps::SrcMod::AbsNegate,
    ps::SrcMod::DivideZ,
    ps::SrcMod::DivideW,
];
const TEX_FORMS: [ps::TexForm; 3] = [ps::TexForm::Plain, ps::TexForm::Project, ps::TexForm::Bias];
const SAMPLER_KINDS: [ps::SamplerKind; 3] = [
    ps::SamplerKind::Dim2,
    ps::SamplerKind::Cube,
    ps::SamplerKind::Volume,
];

/// The two descriptions name their variants alike, so a variant maps to its
/// namesake exactly when the `Debug` names agree.
fn same_name(a: impl std::fmt::Debug, b: impl std::fmt::Debug) -> bool {
    format!("{a:?}") == format!("{b:?}")
}

/// **Every variant maps to its namesake, and every field crosses**: op,
/// destination register / mask / saturate / shift, each source's register /
/// swizzle / modifier, co-issue, texture form, `def`s and sampler kinds.
/// Fails on two arms swapped (`Bias` for `BiasNegate`, `Cube` for `Volume`), a
/// field dropped or defaulted.
#[test]
fn every_variant_maps_to_its_namesake() {
    let reg = |file, index| ps::Reg { file, index };
    let mut instructions = Vec::new();
    for (n, ((&op, &file), &modifier)) in OPS
        .iter()
        .zip(FILES.iter().cycle())
        .zip(MODIFIERS.iter().cycle())
        .enumerate()
    {
        let n16 = u16::try_from(n).expect("small");
        instructions.push(ps::Instruction {
            op,
            dst: ps::Dst {
                reg: reg(file, n16),
                mask: u8::try_from(n % 15 + 1).expect("small"),
                saturate: n % 2 == 0,
                shift: i8::try_from(n % 7).expect("small") - 3,
            },
            src: vec![
                ps::Src {
                    reg: reg(FILES[(n + 1) % FILES.len()], n16 + 1),
                    swizzle: [3, 2, 1, 0],
                    modifier,
                },
                ps::Src {
                    reg: reg(file, n16 + 2),
                    swizzle: [1, 1, 2, 3],
                    modifier: MODIFIERS[(n + 5) % MODIFIERS.len()],
                },
            ],
            co_issue: n % 3 == 0,
            tex: TEX_FORMS[n % TEX_FORMS.len()],
        });
    }
    let decoded = ps::PixelProgram {
        version: (1, 4),
        instructions,
        phase: Some(2),
        defs: vec![(7, [1, 2, 3, 4])],
        samplers: SAMPLER_KINDS
            .iter()
            .enumerate()
            .map(|(s, &k)| (u16::try_from(s).expect("small") + 4, k))
            .collect(),
        texcoord_mask: 0,
        input_mask: 0,
        sampler_mask: 0,
    };
    let mapped = super::program(&decoded);
    assert_eq!((mapped.version.major, mapped.version.minor), (1, 4));
    assert_eq!(mapped.defs, decoded.defs);
    assert_eq!(mapped.samplers.len(), SAMPLER_KINDS.len());
    for (&(s, kind), &(ms, mkind)) in decoded.samplers.iter().zip(&mapped.samplers) {
        assert!(s == ms && same_name(kind, mkind), "{kind:?} -> {mkind:?}");
    }
    assert_eq!(mapped.instructions.len(), OPS.len());
    for (d, m) in decoded.instructions.iter().zip(&mapped.instructions) {
        assert!(same_name(d.op, m.op), "{:?} -> {:?}", d.op, m.op);
        assert!(same_name(d.tex, m.tex), "{:?} -> {:?}", d.tex, m.tex);
        assert_eq!(d.co_issue, m.co_issue);
        assert!(same_name(d.dst.reg.file, m.dst.reg.file));
        assert_eq!(
            (d.dst.reg.index, d.dst.mask, d.dst.saturate, d.dst.shift),
            (m.dst.reg.index, m.dst.mask, m.dst.saturate, m.dst.shift)
        );
        assert_eq!(d.src.len(), m.src.len());
        for (ds, ms) in d.src.iter().zip(&m.src) {
            assert!(same_name(ds.reg.file, ms.reg.file));
            assert!(
                same_name(ds.modifier, ms.modifier),
                "{:?} -> {:?}",
                ds.modifier,
                ms.modifier
            );
            assert_eq!((ds.reg.index, ds.swizzle), (ms.reg.index, ms.swizzle));
        }
    }
}

/// A client pass state with one sampler.
fn client_state(
    blend: Option<(u32, u32)>,
    alpha_test: Option<(u32, u32)>,
    fog: state::PassFog,
    address: [u32; 2],
) -> state::PassState {
    state::PassState {
        blend,
        alpha_test,
        fog,
        samplers: vec![state::SamplerState {
            slot: 0,
            address,
            filter: [2, 2, 0],
            anisotropic: false,
        }],
        projected: 0,
    }
}

/// **A pass state maps into the renderer's**: the blend pair through
/// `Blend::from_d3d`, `GREATEREQUAL` / `LESSEQUAL` into the alpha test with
/// `ALPHAREF`'s low byte over 255, `ALWAYS` as no test, each fog colour to
/// its namesake, and the samplers. Anything else is refused by name.
/// Fails on `LESSEQUAL` read as `GREATEREQUAL`, the reference left in
/// `0..=255`, an unknown function or factor mapped to a neighbour, fog targets
/// swapped.
#[test]
fn a_pass_state_maps_into_the_renderer() {
    use eden_render::dx9s::{AddressMode, Filter};
    use eden_render::{AlphaTest, Blend, BlendFactor, FogTarget};
    let mapped = super::pass_state(&client_state(
        Some((5, 6)),
        Some((7, 0x180)),
        state::PassFog::Black,
        [3, 1],
    ))
    .expect("maps");
    assert_eq!(
        mapped.blend,
        Some(Blend {
            src: BlendFactor::SrcAlpha,
            dst: BlendFactor::InvSrcAlpha
        })
    );
    assert_eq!(
        mapped.alpha_test,
        Some(AlphaTest {
            greater_equal: true,
            reference: 128.0 / 255.0
        })
    );
    assert_eq!(mapped.fog, FogTarget::Black);
    assert_eq!(
        mapped.samplers[0].address,
        [AddressMode::Clamp, AddressMode::Wrap]
    );
    assert_eq!(mapped.samplers[0].mip, None);
    assert_eq!(mapped.samplers[0].mag, Filter::Linear);
    let less = super::pass_state(&client_state(
        None,
        Some((4, 255)),
        state::PassFog::Haze,
        [1, 1],
    ))
    .expect("maps");
    assert_eq!(
        less.alpha_test,
        Some(AlphaTest {
            greater_equal: false,
            reference: 1.0
        })
    );
    assert_eq!(less.blend, None);
    let always = super::pass_state(&client_state(
        None,
        Some((8, 9)),
        state::PassFog::Haze,
        [1, 1],
    ))
    .expect("maps");
    assert_eq!(always.alpha_test, None);
    for (fog, target) in [
        (state::PassFog::Haze, FogTarget::Haze),
        (state::PassFog::Black, FogTarget::Black),
        (state::PassFog::Grey, FogTarget::Grey),
        (state::PassFog::White, FogTarget::White),
    ] {
        let mapped = super::pass_state(&client_state(None, None, fog, [1, 1])).expect("maps");
        assert_eq!(mapped.fog, target);
    }
    for (state, refusal) in [
        (
            client_state(Some((7, 1)), None, state::PassFog::Haze, [1, 1]),
            super::StateRefusal::Blend(7, 1),
        ),
        (
            client_state(None, Some((5, 1)), state::PassFog::Haze, [1, 1]),
            super::StateRefusal::AlphaFunc(5),
        ),
        (
            client_state(None, None, state::PassFog::Haze, [4, 1]),
            super::StateRefusal::Sampler(0),
        ),
    ] {
        assert_eq!(super::pass_state(&state), Err(refusal));
    }
}

/// Every step a draw can add after a program
/// (an alpha test and the haze fog, which reads the render-state block).
const EPILOGUE: Epilogue = Epilogue {
    alpha_test: Some(AlphaTest {
        greater_equal: true,
        reference: 128.0 / 255.0,
    }),
    fog: Some(FogTarget::Haze),
};
/// Largest payload this test will decompress, matching the container's
/// ceiling.
const MAX_PLAIN: u64 = 0x3f0_0000;

/// `spirv-val --target-env vulkan1.0` over `words`: `Ok(())` or the report;
/// `None` when no validator runs (`EDEN_SPIRV_VAL` names it, else `PATH`).
fn spirv_val(words: &[u32], n: usize) -> Option<Result<(), String>> {
    let tool = std::env::var_os("EDEN_SPIRV_VAL")
        .map_or_else(|| PathBuf::from("spirv-val"), PathBuf::from);
    let path = std::env::temp_dir().join(format!(
        "eden-dx9s-population-{}-{n}.spv",
        std::process::id()
    ));
    let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
    std::fs::write(&path, bytes).expect("write the module");
    let run = Command::new(&tool)
        .args(["--target-env", "vulkan1.0"])
        .arg(&path)
        .output();
    let _ = std::fs::remove_file(&path);
    match run {
        Ok(out) if out.status.success() => Some(Ok(())),
        Ok(out) => Some(Err(String::from_utf8_lossy(&out.stderr).into_owned())),
        Err(_) => None,
    }
}

fn plaintext(raw: RawStream) -> Option<Vec<u8>> {
    match raw.compression {
        Compression::Stored => Some(raw.bytes),
        Compression::Compressed => {
            let (body, len) = eden_container::legacy::split_plain_size_trailer(&raw.bytes)?;
            if u64::from(len) >= MAX_PLAIN {
                return None;
            }
            let mut out = vec![0u8; usize::try_from(len).ok()?];
            eden_compress::decompress_into(body, &mut out, None).ok()?;
            Some(out)
        }
    }
}

fn fail(seen: &mut Population, key: String) {
    *seen.failed.entry(key).or_default() += 1;
}

/// What the population test saw.
#[derive(Default)]
struct Population {
    amat: usize,
    /// Pass pixel programs over every technique, and the distinct streams.
    passes: usize,
    distinct: BTreeSet<Vec<u32>>,
    /// Materials whose picked technique `picked_passes` resolved.
    picked: usize,
    /// Failures by stage and reason.
    failed: BTreeMap<String, usize>,
}

/// **Every retail pass program maps, translates and validates, in both
/// dialects, and every material's picked technique resolves** (the retail
/// archive, 1,804 materials, 3,278 pass programs). Each distinct token stream
/// runs once per dialect, with the fullest epilogue a draw adds
/// ([`EPILOGUE`]), through `spirv-val --target-env vulkan1.0`. Fails on a
/// retail form the emitter mistypes, a refusal on a retail program, a pass
/// `picked_passes` cannot resolve. Prints counts only.
///
/// `EDEN_GAME_DAT` names the archive; `EDEN_REQUIRE_GAME_DAT=1` and
/// `EDEN_REQUIRE_SPIRV_VAL=1` turn the skips into failures.
#[test]
#[ignore = "needs the 4.2 GB retail Gw.dat and spirv-val"]
fn every_retail_program_translates() {
    let required = |var: &str| std::env::var_os(var).is_some_and(|v| v == "1");
    let Some(path) = std::env::var_os("EDEN_GAME_DAT").map(PathBuf::from) else {
        assert!(!required("EDEN_REQUIRE_GAME_DAT"), "EDEN_GAME_DAT is unset");
        println!("SKIPPED -- NOT A PASS: set EDEN_GAME_DAT");
        return;
    };
    let archive = std::fs::File::open(&path)
        .ok()
        .and_then(|file| LegacyArchive::open(file).ok());
    let Some(mut archive) = archive else {
        assert!(
            !required("EDEN_REQUIRE_GAME_DAT"),
            "{} is unusable",
            path.display()
        );
        println!("SKIPPED -- NOT A PASS: {} is unusable", path.display());
        return;
    };
    if spirv_val(&[], 0).is_none() {
        assert!(!required("EDEN_REQUIRE_SPIRV_VAL"), "no spirv-val runs");
        println!("SKIPPED -- NOT A PASS: no spirv-val; set EDEN_SPIRV_VAL");
        return;
    }
    let mut seen = walk(&mut archive);
    let distinct = std::mem::take(&mut seen.distinct);
    for (n, tokens) in distinct.iter().enumerate() {
        translate_both(&mut seen, n, tokens);
    }
    println!("\n=== DX9S materials in {} ===", path.display());
    println!("AMAT files               : {}", seen.amat);
    println!("picked techniques drawn  : {}", seen.picked);
    println!("pass pixel programs      : {}", seen.passes);
    println!("distinct token streams   : {}", distinct.len());
    println!("failures                 : {:?}", seen.failed);
    assert!(seen.amat > 0 && seen.passes > 0, "nothing read");
    assert!(seen.failed.is_empty(), "failures: {:?}", seen.failed);
}

/// Every `.amat` in the archive: its picked technique resolved, and every
/// pass's pixel program collected.
fn walk(archive: &mut LegacyArchive<std::fs::File>) -> Population {
    let ids: Vec<(u32, u16)> = archive
        .directory_records()
        .filter_map(|r| {
            archive
                .entry(r.mft_index)
                .map(|e| (r.file_id, u16::from(e.stream_index)))
        })
        .collect();
    let mut seen = Population::default();
    for (file_id, stream) in ids {
        let Some(bytes) = archive
            .read_raw(SourceKey::Archive { file_id, stream })
            .ok()
            .and_then(plaintext)
        else {
            continue;
        };
        if bytes.get(..4) != Some(b"AMAT".as_slice()) {
            continue;
        }
        seen.amat += 1;
        match picked_passes(&bytes, DEFAULT_QUALITY, DEVICE_CAPS) {
            Ok(Some(passes)) => {
                seen.picked += 1;
                for p in &passes {
                    if let Err(refusal) = super::pass_state(&p.state) {
                        fail(&mut seen, format!("pass state: {refusal:?}"));
                    }
                }
            }
            Ok(None) => {}
            Err(e) => fail(&mut seen, format!("picked: {e}")),
        }
        let Ok(Some(material)) = program::read(&bytes) else {
            continue;
        };
        for pass in material.techniques.iter().flat_map(|t| &t.passes) {
            seen.passes += 1;
            let Some(shader) = usize::try_from(pass.pixel_shader)
                .ok()
                .and_then(|n| material.shaders.get(n))
            else {
                fail(&mut seen, "pixel shader index".to_owned());
                continue;
            };
            seen.distinct.insert(shader.tokens.clone());
        }
    }
    seen
}

/// Every `.amat` file in the archive at `EDEN_GAME_DAT`, `(file id, bytes)` in
/// directory order, or `None` (skip, or a panic under
/// `EDEN_REQUIRE_GAME_DAT=1`).
pub(super) fn retail_amats() -> Option<Vec<(u32, Vec<u8>)>> {
    let required = std::env::var_os("EDEN_REQUIRE_GAME_DAT").is_some_and(|v| v == "1");
    let path = std::env::var_os("EDEN_GAME_DAT").map(PathBuf::from);
    let archive = path
        .as_ref()
        .and_then(|p| std::fs::File::open(p).ok())
        .and_then(|file| LegacyArchive::open(file).ok());
    let Some(mut archive) = archive else {
        assert!(!required, "EDEN_GAME_DAT is unset or unusable");
        println!("SKIPPED -- NOT A PASS: set EDEN_GAME_DAT to a usable archive");
        return None;
    };
    let ids: Vec<(u32, u16)> = archive
        .directory_records()
        .filter_map(|r| {
            archive
                .entry(r.mft_index)
                .map(|e| (r.file_id, u16::from(e.stream_index)))
        })
        .collect();
    Some(
        ids.into_iter()
            .filter_map(|(file_id, stream)| {
                archive
                    .read_raw(SourceKey::Archive { file_id, stream })
                    .ok()
                    .and_then(plaintext)
                    .map(|bytes| (file_id, bytes))
            })
            .filter(|(_, bytes)| bytes.get(..4) == Some(b"AMAT".as_slice()))
            .collect(),
    )
}

/// What the picked techniques' passes ask the draw for, as histograms.
#[derive(Default)]
struct Contract {
    passes: usize,
    render_states: BTreeMap<(u8, u32), usize>,
    sampler_states: BTreeMap<(u8, u32), usize>,
    stage_keys: BTreeMap<u32, usize>,
    transforms: BTreeMap<u32, usize>,
    /// `(pass flags, the colours the program reads)`.
    flags: BTreeMap<(u32, u16), usize>,
    quality: BTreeMap<u32, usize>,
    constants: BTreeMap<(String, u32), usize>,
    slots: BTreeMap<u32, usize>,
    /// `(stage count, sampler count, program sampler mask, texcoord mask,
    /// colour mask)`.
    shapes: BTreeMap<(usize, usize, u16, u16, u16), usize>,
    vertex_programs: usize,
    /// `vertex_block`'s verdict per pass, by refusal class.
    vertex: BTreeMap<String, usize>,
}

/// A mesh with four UV sets, normals and the tangent frame under a
/// two-directional rig: the most the vertex layout carries, so a refusal is
/// the pass's own.
const RETAIL_MESH: VertexInputs = VertexInputs {
    uv_sets: 4,
    has_normal: true,
    has_frame: true,
    directional: 2,
    tex_trans: [[[0.0; 4]; 2]; 8],
};

/// A pass with stage key `[0]` and lighting flags `flags`, its vertex
/// program `vertex_shader`.
fn generated_pass(flags: u32, vertex_shader: Option<u32>) -> program::Pass {
    program::Pass {
        render_states: Vec::new(),
        samplers: Vec::new(),
        pixel_shader: 0,
        vertex_shader,
        stage_keys: vec![0],
        stage_transforms: vec![u32::MAX],
        flags,
        quality: 0,
    }
}

/// **A pass naming an authored vertex program is refused before its keys
/// are looked at, and the block carries the request it is given** (the
/// mod2x bit included, `shader_flags::lighting_request`). Fails on an authored
/// pass drawn through `dx9s.vert`, or the pass's own flags packed over the
/// runtime request.
#[test]
fn the_vertex_block_refuses_authored_programs_and_packs_the_request() {
    use eden_client::dx9s_material::shader_flags::{
        LIGHT_HALVE, binary_shader_flags, lighting_request,
    };
    assert_eq!(
        super::vertex_block(&generated_pass(1, Some(0)), 1, 0b01, &RETAIL_MESH).err(),
        Some(super::VertexMapRefusal::AuthoredProgram)
    );
    let mod2x = binary_shader_flags(0x4000).expect("a valid word");
    let request = lighting_request(1, mod2x);
    let block =
        super::vertex_block(&generated_pass(1, None), request, 0b01, &RETAIL_MESH).expect("ports");
    assert_eq!(block.config[2], 1 | LIGHT_HALVE);
}

/// A vertex refusal as a histogram key: its class and the key or bits,
/// never the stage.
fn vertex_class(refusal: super::VertexMapRefusal) -> String {
    use eden_render::dx9s::vertex::{KeyRefusal, LightingRefusal, VertexRefusal};
    match refusal {
        super::VertexMapRefusal::AuthoredProgram => "authored vertex program".to_owned(),
        super::VertexMapRefusal::Authored(why) => {
            format!("authored vertex program refused: {why:?}")
        }
        super::VertexMapRefusal::Generated(VertexRefusal::Key(key)) => match key {
            KeyRefusal::TangentSpace { key, .. } => format!("tangent space {key:#x}"),
            KeyRefusal::Bits { key, .. } => format!("bits {key:#x}"),
            KeyRefusal::UvSet { key, .. } => format!("uv set {key:#x}"),
            KeyRefusal::Unsupported { key, .. } => format!("unsupported {key:#x}"),
            other => format!("{other}"),
        },
        super::VertexMapRefusal::Generated(VertexRefusal::Lighting(lighting)) => match lighting {
            LightingRefusal::Bits(bits) => format!("lighting bits {bits:#x}"),
            LightingRefusal::Unwritten(v) => format!("reads v{v} unlit"),
            other => format!("{other}"),
        },
        super::VertexMapRefusal::Generated(other) => format!("{other}"),
    }
}

/// **What the draw must bind**: over every
/// material's picked technique, what each pass's render states, sampler
/// states, stage keys / transforms, flags and quality word, named constants
/// and sampler slots hold, and how the stage / sampler counts line up with
/// what the program reads. Prints histogram keys and counts only.
#[test]
#[ignore = "needs the 4.2 GB retail Gw.dat"]
fn bind_contract_survey_over_retail() {
    let Some(amats) = retail_amats() else {
        return;
    };
    let mut c = Contract::default();
    for (_, bytes) in &amats {
        let Ok(Some(passes)) = picked_passes(bytes, DEFAULT_QUALITY, DEVICE_CAPS) else {
            continue;
        };
        for p in passes {
            c.passes += 1;
            for &s in &p.pass.render_states {
                *c.render_states.entry(s).or_default() += 1;
            }
            for record in &p.samplers {
                *c.slots.entry(record.slot).or_default() += 1;
                for &s in &record.states {
                    *c.sampler_states.entry(s).or_default() += 1;
                }
            }
            for &k in &p.pass.stage_keys {
                *c.stage_keys.entry(k).or_default() += 1;
            }
            for &t in &p.pass.stage_transforms {
                *c.transforms.entry(t).or_default() += 1;
            }
            *c.flags
                .entry((p.pass.flags, p.pixel.input_mask))
                .or_default() += 1;
            *c.quality.entry(p.pass.quality).or_default() += 1;
            for (name, word) in &p.constants {
                *c.constants.entry((name.clone(), *word)).or_default() += 1;
            }
            let shape = (
                p.pass.stage_keys.len(),
                p.samplers.len(),
                p.pixel.sampler_mask,
                p.pixel.texcoord_mask,
                p.pixel.input_mask,
            );
            *c.shapes.entry(shape).or_default() += 1;
            c.vertex_programs += usize::from(p.pass.vertex_shader.is_some());
            let verdict =
                super::vertex_block(&p.pass, p.pass.flags, p.pixel.input_mask, &RETAIL_MESH);
            assert_eq!(
                p.pass.vertex_shader.is_some(),
                matches!(verdict, Err(super::VertexMapRefusal::AuthoredProgram)),
                "an authored vertex program is the authored refusal, and only it"
            );
            let verdict = match verdict {
                Ok(_) => "ok".to_owned(),
                Err(refusal) => vertex_class(refusal),
            };
            *c.vertex.entry(verdict).or_default() += 1;
        }
    }
    println!("vertex stage (per pass): {:?}", c.vertex);
    // Every generated pass draws: only the authored ones
    // are refused, 21 in the retail archive (printed above).
    assert!(
        c.vertex
            .keys()
            .all(|k| k == "ok" || k == "authored vertex program"),
        "a generated pass is refused: {:?}",
        c.vertex
    );
    println!("\n=== DX9S bind contract survey ===");
    println!("AMAT files {} / picked passes {}", amats.len(), c.passes);
    println!("passes with a vertex program: {}", c.vertex_programs);
    println!("render states (state, value): {:?}", c.render_states);
    println!("sampler states (state, value): {:?}", c.sampler_states);
    println!("sampler slots: {:?}", c.slots);
    println!("stage keys: {:x?}", c.stage_keys);
    println!("stage transforms: {:x?}", c.transforms);
    println!("(flags, v mask): {:x?}", c.flags);
    println!("quality words: {:x?}", c.quality);
    println!("named constants (name, word): {:x?}", c.constants);
    println!(
        "(stages, samplers, s mask, t mask, v mask): {:x?}",
        c.shapes
    );
    assert!(c.passes > 0, "no picked pass read");
}

/// One token stream decoded, mapped, translated in both dialects and each
/// module validated; failures counted in `seen`.
fn translate_both(seen: &mut Population, n: usize, tokens: &[u32]) {
    let decoded = match ps::decode(tokens) {
        Ok(decoded) => decoded,
        Err(refusal) => {
            fail(seen, format!("decode: {}", refusal.reason.name()));
            return;
        }
    };
    let mapped = super::program(&decoded);
    for dialect in [Dialect::D3d9, Dialect::ClientGlsl] {
        let options = Options {
            dialect,
            projected: 0,
            epilogue: EPILOGUE,
            plates: 0,
            sun: 0,
            // Validate the AO prologue on every program.
            ao: true,
            // And the weather's epilogue.
            surface: true,
            // And the air fog's.
            air: true,
            // And the painted light's.
            painted: true,
            glow: false,
        };
        match translate(&mapped, &options) {
            Ok(translated) => match spirv_val(translated.words(), n) {
                Some(Ok(())) => {}
                // `error: line N: <rule>`: keyed by the rule alone.
                Some(Err(report)) => fail(
                    seen,
                    format!(
                        "spirv-val ({dialect:?}): {}",
                        report
                            .lines()
                            .next()
                            .unwrap_or("")
                            .splitn(3, ": ")
                            .last()
                            .unwrap_or("")
                    ),
                ),
                None => fail(seen, "spirv-val stopped running".to_owned()),
            },
            Err(e) => fail(seen, format!("translate ({dialect:?}): {e}")),
        }
    }
}

/// **Named constants fill their registers from the draw's engine values**:
/// `grModelColor` and `grLightDirDiffuse0` at their own registers, the rest
/// zero; any other engine name, a material-local name (the model's array is
/// not read yet), or a count other than 1 / a register past `c31` is refused by
/// name. Fails on the two values swapped, a material constant zero-filled, a
/// wide word filling one register.
#[test]
fn named_constants_fill_their_registers() {
    let engine = super::EngineConstants {
        model_colour: [1.0, 0.5, 0.25, 1.0],
        light_dir_diffuse0: [0.8, 0.7, 0.6, 0.0],
    };
    let filled = super::constants(
        &[
            ("grLightDirDiffuse0".to_owned(), 0x0001_0003),
            ("grModelColor".to_owned(), 0x0001_0000),
            ("perturb".to_owned(), 0x0001_0005),
        ],
        &engine,
        &|name| (name == "perturb").then_some([0.15; 4]),
    )
    .expect("fills");
    assert_eq!(filled[5], [0.15; 4], "the model's array");
    assert_eq!(filled[0], engine.model_colour);
    assert_eq!(filled[3], engine.light_dir_diffuse0);
    assert!(
        filled
            .iter()
            .enumerate()
            .all(|(c, v)| c == 0 || c == 3 || c == 5 || *v == [0.0; 4])
    );
    for (table, refusal) in [
        (("grTime", 0x0001_0000), super::ConstantRefusal::Engine(50)),
        (
            ("spec", 0x0001_0000),
            super::ConstantRefusal::Material("spec".to_owned()),
        ),
        (
            ("grModelColor", 0x0002_0000),
            super::ConstantRefusal::Registers(0, 2),
        ),
        (
            ("grModelColor", 0x0001_0020),
            super::ConstantRefusal::Registers(32, 1),
        ),
    ] {
        assert_eq!(
            super::constants(&[(table.0.to_owned(), table.1)], &engine, &|_| None),
            Err(refusal)
        );
    }
}

/// **The layered techniques Eden builds translate like a decoded pass**: each
/// of the five variants maps through `program`, translates in both dialects,
/// takes its stage keys (UV set 0 and the view-space reflection) on a mesh
/// with one UV set, maps its state and fills its constants; each module goes
/// through `spirv-val` when one runs.
#[test]
fn the_layered_techniques_translate() {
    let variants = eden_client::layered_ps::variants();
    assert_eq!(variants.len(), 5);
    let engine = super::EngineConstants {
        model_colour: [1.0; 4],
        light_dir_diffuse0: [0.0; 4],
    };
    for (n, passes) in variants.iter().enumerate() {
        let [pass] = &passes[..] else {
            panic!("variant {n}: one pass")
        };
        eden_render::dx9s::vertex::stage_keys(&pass.pass.stage_keys, 1, false)
            .unwrap_or_else(|e| panic!("variant {n}: {e}"));
        super::pass_state(&pass.state).unwrap_or_else(|e| panic!("variant {n}: {e:?}"));
        super::constants(&pass.constants, &engine, &|_| None)
            .unwrap_or_else(|e| panic!("variant {n}: {e:?}"));
        let mapped = super::program(&pass.pixel);
        for dialect in [Dialect::D3d9, Dialect::ClientGlsl] {
            let options = Options {
                dialect,
                projected: 0,
                epilogue: EPILOGUE,
                plates: 0,
                sun: 0,
                ao: true,
                surface: true,
                air: true,
                painted: true,
                glow: false,
            };
            let translated = translate(&mapped, &options)
                .unwrap_or_else(|e| panic!("variant {n} ({dialect:?}): {e}"));
            if let Some(Err(report)) = spirv_val(translated.words(), 900 + n) {
                panic!("variant {n} ({dialect:?}) fails spirv-val:\n{report}");
            }
        }
    }
}

/// Only a pass nothing lights, that covers what is behind it and stands
/// still, has its daylight painted in: leaf cards. A lit pass, a sun constant,
/// a blend (sparks, a glow), moving textures (lava) and an authored vertex
/// program are not.
///
/// Fails when any one of the conditions is dropped.
#[test]
fn only_a_still_opaque_pass_without_a_light_is_painted() {
    /// `ps_1_1`: `tex t0`, then `mov r0, t0` or `mul r0, t0, v0`.
    const TEX: [u32; 3] = [0xFFFF_0101, 0x0000_0042, 0xB00F_0000];
    const UNLIT: [u32; 3] = [0x0000_0001, 0x800F_0000, 0xB0E4_0000];
    const LIT: [u32; 4] = [0x0000_0005, 0x800F_0000, 0xB0E4_0000, 0x90E4_0000];
    let pass = |ins: &[u32]| {
        let record = program::Pass {
            render_states: Vec::new(),
            samplers: Vec::new(),
            pixel_shader: 0,
            vertex_shader: None,
            stage_keys: vec![0],
            stage_transforms: vec![u32::MAX],
            flags: 0,
            quality: 0,
        };
        let tokens = [&TEX, ins, &[0x0000_FFFF]].concat();
        eden_client::dx9s_material::Dx9sPass {
            pixel: ps::decode(&tokens).expect("decodes"),
            state: state::pass_state(&record, &[]).expect("a default state"),
            pass: record,
            constants: Vec::new(),
            vertex: None,
            samplers: Vec::new(),
        }
    };
    let painted = super::paints_light;
    let blend = eden_render::Blend::from_d3d;
    let leaf = pass(&UNLIT);
    let (zero, one, src, inv_src) = (1, 2, 5, 6);
    assert!(painted(&leaf, None, true));
    assert!(painted(&leaf, blend(one, zero), true));
    assert!(!painted(&leaf, None, false), "lava");
    assert!(!painted(&leaf, blend(src, inv_src), true), "sparks");
    assert!(!painted(&leaf, blend(one, one), true), "a glow");
    assert!(!painted(&pass(&LIT), None, true), "lit");
    let mut sun = leaf.clone();
    sun.constants = vec![("grLightDirDiffuse0".to_owned(), 0x0001_0000)];
    assert!(!painted(&sun, None, true), "a sun constant");
    let mut authored = leaf;
    authored.vertex = Some(program::Shader {
        tokens: Vec::new(),
        constants: Vec::new(),
    });
    assert!(
        !painted(&authored, None, true),
        "an authored vertex program"
    );
}
