//! `material::dx9s::program::read` over every `DX9S` chunk in the game's
//! archive, and which techniques the D3D9 device picks.
//!
//! The refusals are counted by reason, and the test asserts that it read
//! something (`ffna` and `ATEX` seen) and that nothing was refused: every
//! material read and every pixel program decoded. It also counts instruction
//! features that need care in translation.
//!
//! Prints counts and histogram keys only; no byte of the publisher content.
//!
//! ```text
//! cargo test -p eden-assets --test all -- real_dx9s_program_census:: --include-ignored --nocapture
//! ```
//!
//! `EDEN_GAME_DAT` names the archive (default below). `EDEN_REQUIRE_GAME_DAT=1`
//! turns a skip into a failure.
//!
//! # Why this file may name `eden-container` and `eden-compress`
//!
//! They are `[dev-dependencies]` of `eden-assets`, which
//! the crate-boundary check exempts from the edge table by design.

#![allow(
    clippy::arithmetic_side_effects,
    reason = "census counters over one archive's entries cannot overflow a usize"
)]

use std::collections::BTreeMap;
use std::fs::File;

use eden_assets::material::amet::{AMET_FILE_ID, Amet};
use eden_assets::material::dx9s::program::{Dx9sMaterial, Pass, choose_technique, read};
use eden_assets::material::dx9s::ps::{Instruction, Op, SrcMod, TexForm, decode};
use eden_container::legacy::LegacyArchive;
use eden_core::SourceKey;

use crate::common::{REQUIRE_ENV, plaintext};

/// The shader quality the client defaults to.
const DEFAULT_QUALITY: u8 = 3;
/// A device that runs every program version retail carries (ps/vs 3.0).
const CAPS: [u16; 2] = [0x0300, 0x0300];

#[derive(Default)]
struct Census {
    read: usize,
    control: BTreeMap<[u8; 4], usize>,
    amat: usize,
    with_dx9s: usize,
    refused: BTreeMap<String, usize>,
    techniques: BTreeMap<String, usize>,
    needs: BTreeMap<[u16; 2], usize>,
    picked: BTreeMap<String, usize>,
    passes: BTreeMap<usize, usize>,
    pixel_versions: BTreeMap<u32, usize>,
    vertex_programs: usize,
    stage_counts: BTreeMap<usize, usize>,
    /// Every pixel program a pass names, decoded: `ok` or the refusal's
    /// reason and value.
    decoded: BTreeMap<String, usize>,
    /// The same over the picked technique's passes only: what the translator
    /// serves at the default quality.
    decoded_picked: BTreeMap<String, usize>,
    /// Instruction features that need care in translation, counted per
    /// instruction over every pass's program, and the number of programs holding
    /// each.
    features: BTreeMap<String, usize>,
    feature_programs: BTreeMap<String, usize>,
    /// The largest ratio of bytes a `DX9S` chunk decodes to (every table
    /// entry, array word, state value and name byte) over the chunk's length.
    max_decode_ratio: f64,
    /// The same for the model-effect table, over the file's length.
    amet_decode_ratio: Option<f64>,
}

/// The decoder's verdict as a histogram key.
fn verdict(tokens: &[u32]) -> String {
    match decode(tokens) {
        Ok(_) => "ok".to_owned(),
        Err(r) => format!("{} {:#x}", r.reason.name(), r.value),
    }
}

/// The census keys one instruction carries.
fn instruction_features(version: (u8, u8), ins: &Instruction) -> Vec<String> {
    /// `.xyz` of a write mask.
    const XYZ: u8 = 0b0111;
    /// `.w` of a write mask.
    const W: u8 = 0b1000;
    let mut out = vec![format!("op {:?} ps_{}_{}", ins.op, version.0, version.1)];
    if ins.dst.saturate && ins.dst.shift != 0 {
        out.push("sat with shift".to_owned());
    }
    if ins.dst.shift != 0 {
        out.push(format!("shift {}", ins.dst.shift));
    }
    if ins.co_issue {
        out.push("co-issue".to_owned());
    }
    if ins.tex != TexForm::Plain {
        out.push(format!("texld {:?}", ins.tex));
    }
    for s in &ins.src {
        if s.modifier != SrcMod::None {
            out.push(format!("srcmod {:?} on {:?}", s.modifier, ins.op));
        }
    }
    match ins.op {
        Op::TexCoord if ins.src.is_empty() => out.push("texcoord without a source".to_owned()),
        Op::Nrm if ins.dst.mask & W != 0 => out.push("nrm writes .w".to_owned()),
        Op::TexCoord if ins.dst.mask & W != 0 => out.push("texcrd writes .w".to_owned()),
        Op::TexKill if ins.dst.mask & XYZ != XYZ => {
            out.push(format!("texkill mask {:#06b}", ins.dst.mask));
        }
        _ => {}
    }
    out
}

/// Whether `ins` reads a component `partner` writes: Direct3D 9 co-issue
/// reads both instructions' sources before either writes, so running them one
/// after the other differs only here.
fn reads_written(ins: &Instruction, partner: &Instruction) -> bool {
    /// A whole-vector read: `dp3`/`dp4` read their sources' first 3/4
    /// components whatever the write mask.
    const ALL: u8 = 0b1111;
    let wide = matches!(ins.op, Op::Dp3 | Op::Dp4);
    ins.src.iter().any(|s| {
        s.reg == partner.dst.reg
            && (0_u8..4).any(|i| {
                let used = if wide { ALL } else { ins.dst.mask };
                used >> i & 1 != 0
                    && s.swizzle
                        .get(usize::from(i))
                        .is_some_and(|&c| partner.dst.mask >> c & 1 != 0)
            })
    })
}

/// One program's features into the census.
fn tally_features(c: &mut Census, tokens: &[u32]) {
    let Ok(program) = decode(tokens) else {
        return;
    };
    let mut seen = std::collections::BTreeSet::new();
    let mut previous: Option<&Instruction> = None;
    for ins in &program.instructions {
        let mut keys = instruction_features(program.version, ins);
        if let Some(partner) = previous.filter(|_| ins.co_issue)
            && reads_written(ins, partner)
        {
            keys.push("co-issue reads its partner's write".to_owned());
        }
        previous = Some(ins);
        for key in keys {
            *c.features.entry(key.clone()).or_default() += 1;
            seen.insert(key);
        }
    }
    for key in seen {
        *c.feature_programs.entry(key).or_default() += 1;
    }
}

#[test]
#[ignore = "needs the 4.2 GB retail Gw.dat"]
#[allow(clippy::too_many_lines, reason = "one census pass, in order")]
fn dx9s_program_census_over_retail() {
    let Some(path) = eden_core::retail::game_dat_path() else {
        let required = std::env::var_os(REQUIRE_ENV).is_some_and(|v| v == "1");
        assert!(!required, "{REQUIRE_ENV}=1 but EDEN_GAME_DAT is not set");
        println!("SKIPPED -- NOT A PASS: EDEN_GAME_DAT not set");
        return;
    };
    let archive = File::open(&path)
        .ok()
        .and_then(|file| LegacyArchive::open(file).ok());
    let Some(mut archive) = archive else {
        let required = std::env::var_os(REQUIRE_ENV).is_some_and(|v| v == "1");
        assert!(
            !required,
            "{REQUIRE_ENV}=1 but {} is unusable",
            path.display()
        );
        println!("SKIPPED -- NOT A PASS: {} is unusable", path.display());
        return;
    };
    let ids: Vec<(u32, u16)> = archive
        .directory_records()
        .filter_map(|r| {
            archive
                .entry(r.mft_index)
                .map(|e| (r.file_id, u16::from(e.stream_index)))
        })
        .collect();
    let mut c = Census::default();
    for (file_id, stream) in ids {
        let Ok(raw) = archive.read_raw(SourceKey::Archive { file_id, stream }) else {
            continue;
        };
        let Some(bytes) = plaintext(raw) else {
            continue;
        };
        c.read += 1;
        let Some(sig) = bytes.get(..4).and_then(|s| <[u8; 4]>::try_from(s).ok()) else {
            continue;
        };
        *c.control.entry(sig).or_default() += 1;
        if file_id == AMET_FILE_ID {
            c.amet_decode_ratio = amet_decoded(&bytes).map(|n| ratio(n, bytes.len()));
            if let Err(e) = Amet::parse(&bytes) {
                *c.refused.entry(format!("AMET {e:?}")).or_default() += 1;
            }
        }
        if &sig != b"AMAT" {
            continue;
        }
        c.amat += 1;
        match read(&bytes) {
            Ok(None) => {}
            Err(e) => *c.refused.entry(format!("{e:?}")).or_default() += 1,
            Ok(Some(material)) => {
                if let Some(len) = dx9s_len(&bytes) {
                    let r = ratio(decoded(&material), len);
                    c.max_decode_ratio = c.max_decode_ratio.max(r);
                }
                tally(&mut c, &material);
            }
        }
    }
    println!("largest DX9S decode / chunk : {:.3}", c.max_decode_ratio);
    println!("AMET decode / file          : {:?}", c.amet_decode_ratio);
    println!("\n=== DX9S program census ({}) ===", path.display());
    println!("streams read        : {}", c.read);
    println!("AMAT files          : {}", c.amat);
    println!("  with a DX9S chunk : {}", c.with_dx9s);
    println!("  REFUSED           : {:?}", c.refused);
    println!("techniques by name  : {:?}", c.techniques);
    println!("technique needs     : {:?}", c.needs);
    println!("passes per technique: {:?}", c.passes);
    println!("stages per pass     : {:?}", c.stage_counts);
    println!("passes with a vs    : {}", c.vertex_programs);
    let versions: BTreeMap<String, usize> = c
        .pixel_versions
        .iter()
        .map(|(v, n)| (format!("{v:#010x}"), *n))
        .collect();
    println!("pixel versions      : {versions:?}");
    println!("picked at quality {DEFAULT_QUALITY}  : {:?}", c.picked);
    println!("pixel programs decoded (every pass)  : {:?}", c.decoded);
    println!(
        "pixel programs decoded (picked tech) : {:?}",
        c.decoded_picked
    );
    println!("instruction features (every pass), instructions / programs:");
    for (key, n) in &c.features {
        let programs = c.feature_programs.get(key).copied().unwrap_or(0);
        println!("  {key:<40} {n:6} / {programs:5}");
    }
    let ffna = c.control.get(b"ffna").copied().unwrap_or(0);
    let atex = c.control.get(b"ATEX").copied().unwrap_or(0);
    assert!(
        ffna > 0 && atex > 0,
        "control failed: ffna={ffna} ATEX={atex}"
    );
    // Every material read, every pixel program decoded.
    assert!(c.amat > 0, "no AMAT read");
    assert!(c.refused.is_empty(), "materials refused: {:?}", c.refused);
    assert!(
        c.decoded.keys().all(|k| k == "ok"),
        "pixel programs refused: {:?}",
        c.decoded
    );
}

/// One `DX9S` material into the census.
fn tally(c: &mut Census, material: &Dx9sMaterial) {
    let pixel = |pass: &Pass| {
        material
            .shaders
            .get(usize::try_from(pass.pixel_shader).unwrap_or(usize::MAX))
    };
    c.with_dx9s += 1;
    for tech in &material.techniques {
        *c.techniques
            .entry(String::from_utf8_lossy(&tech.name).into_owned())
            .or_default() += 1;
        *c.needs.entry(tech.needs).or_default() += 1;
        *c.passes.entry(tech.passes.len()).or_default() += 1;
        for pass in &tech.passes {
            *c.stage_counts.entry(pass.stage_keys.len()).or_default() += 1;
            c.vertex_programs += usize::from(pass.vertex_shader.is_some());
            if let Some(shader) = pixel(pass) {
                if let Some(version) = shader.tokens.first() {
                    *c.pixel_versions.entry(*version).or_default() += 1;
                }
                *c.decoded.entry(verdict(&shader.tokens)).or_default() += 1;
                tally_features(c, &shader.tokens);
            }
        }
    }
    let picked = choose_technique(&material.techniques, DEFAULT_QUALITY, CAPS)
        .and_then(|i| material.techniques.get(i));
    for shader in picked.iter().flat_map(|t| &t.passes).filter_map(pixel) {
        *c.decoded_picked.entry(verdict(&shader.tokens)).or_default() += 1;
    }
    let picked = picked.map_or_else(
        || "(none)".to_owned(),
        |t| String::from_utf8_lossy(&t.name).into_owned(),
    );
    *c.picked.entry(picked).or_default() += 1;
}

#[allow(clippy::cast_precision_loss, reason = "a printed ratio")]
fn ratio(decoded: usize, len: usize) -> f64 {
    decoded as f64 / len.max(1) as f64
}

/// Bytes `material` decoded to: 4 per table entry, array word and state
/// value, 1 per name byte.
fn decoded(m: &Dx9sMaterial) -> usize {
    let tables = m.samplers.len() + m.shaders.len() + m.techniques.len();
    let states: usize = m.samplers.iter().map(|s| s.states.len()).sum();
    let shaders: usize = m
        .shaders
        .iter()
        .map(|s| {
            let names: usize = s.constants.iter().map(|(n, _)| n.len()).sum();
            4 * (s.tokens.len() + s.constants.len()) + names
        })
        .sum();
    let techniques: usize = m
        .techniques
        .iter()
        .map(|t| {
            let passes: usize = t
                .passes
                .iter()
                .map(|p| {
                    p.render_states.len()
                        + p.samplers.len()
                        + p.stage_keys.len()
                        + p.stage_transforms.len()
                })
                .sum();
            t.name.len() + 4 * (t.passes.len() + passes)
        })
        .sum();
    4 * (tables + states) + shaders + techniques
}

/// The length of the first `DX9S` chunk of an `.amat`, header included.
fn dx9s_len(amat: &[u8]) -> Option<usize> {
    let mut at = 8;
    while let Some(head) = amat.get(at..at + 8) {
        let len = usize::try_from(u32::from_le_bytes(head.get(4..8)?.try_into().ok()?)).ok()? + 8;
        if head.get(..4)? == b"DX9S" {
            return Some(len);
        }
        at += len;
    }
    None
}

/// Bytes the model-effect table's parse decodes to: 4 per key, per table
/// entry, per colour, named texture and binary name, and per layer 5 words.
fn amet_decoded(f: &[u8]) -> Option<usize> {
    let word = |at: usize| -> Option<usize> {
        usize::try_from(u32::from_le_bytes(f.get(at..at + 4)?.try_into().ok()?)).ok()
    };
    let target = |at: usize| -> Option<usize> {
        let rel = i32::from_le_bytes(f.get(at..at + 4)?.try_into().ok()?);
        usize::try_from(i64::try_from(at).ok()? + i64::from(rel)).ok()
    };
    let keys = word(0x10)?;
    let table = target(0x1C)?;
    let mut layers = 0;
    for i in 0..keys {
        let effect = target(table + 4 * i)?;
        layers += word(effect + 4)?;
    }
    Some(4 * (3 * keys + word(0x3C)? + word(0x34)? + word(0x20)?) + 20 * layers)
}
