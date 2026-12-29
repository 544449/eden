//! The stage builder (`eden_assets::material::stages`) over **every retail
//! material**: every layered model material and every `.amat` with a `GRSN`
//! chunk either yields a stage program or a named refusal, residual zero.
//!
//! ```text
//! EDEN_GAME_DAT=<archive> cargo test -p eden-assets --test all -- real_material_stages:: --ignored --nocapture
//! ```
//!
//! `#[ignore]`d for the 4.2 GB archive; `EDEN_REQUIRE_GAME_DAT=1` turns a skip
//! into a failure. Counts only, never content (`.gitignore`).

#![allow(
    clippy::expect_used,
    // Census counters over a bounded set of files.
    clippy::arithmetic_side_effects
)]

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;

use eden_assets::map::MapChunks;
use eden_assets::material::stages::{
    MAX_STAGE_BUDGET, StageError, StagePass, binary_layers, build_program, layered_layers,
};
use eden_assets::material::{AmatFile, MaterialSection};
use eden_container::legacy::LegacyArchive;
use eden_core::SourceKey;

use crate::common::{announce_skip, ffna_type, leading_u32, plaintext, skip_reason};

const FFNA_TYPES_MODEL: [u8; 2] = [0x02, 0x08];
const GEOMETRY_CHUNK_ID: u32 = 0x0000_0FA0;
const TEXTURE_TABLE_CHUNK_ID: u32 = 0x0000_0FA5;

#[derive(Default)]
struct Tally {
    materials: usize,
    built: usize,
    refused: BTreeMap<String, usize>,
    passes: BTreeMap<usize, usize>,
    stages_per_pass: BTreeMap<usize, usize>,
    trapped_programs: usize,
    /// Pass 0's blend op against the layer-0 op Eden draws with.
    pass0_differs_from_op0: usize,
    pass0_blend: BTreeMap<u32, usize>,
}

impl Tally {
    fn absorb(&mut self, op0: u32, result: Result<Vec<StagePass>, StageError>) {
        self.materials += 1;
        match result {
            Ok(program) => {
                self.built += 1;
                *self.passes.entry(program.len()).or_default() += 1;
                for pass in &program {
                    *self.stages_per_pass.entry(pass.stages.len()).or_default() += 1;
                }
                if program.iter().any(StagePass::is_trapped) {
                    self.trapped_programs += 1;
                }
                let blend = program.first().and_then(StagePass::blend_op);
                if let Some(b) = blend {
                    *self.pass0_blend.entry(b).or_default() += 1;
                }
                if blend != Some(op0) {
                    self.pass0_differs_from_op0 += 1;
                }
            }
            Err(e) => *self.refused.entry(format!("{e:?}")).or_default() += 1,
        }
    }

    fn print(&self, title: &str) {
        println!("--- {title} ---");
        println!(
            "materials {}: built {}, refused {:?}",
            self.materials, self.built, self.refused
        );
        println!("passes per material: {:?}", self.passes);
        println!("stages per pass (incl. final): {:?}", self.stages_per_pass);
        println!("programs with a trapped pass: {}", self.trapped_programs);
        println!(
            "pass-0 blend op != texOps[0]: {}; pass-0 blend ops {:?}",
            self.pass0_differs_from_op0, self.pass0_blend
        );
    }

    fn residual(&self) -> usize {
        let refused: usize = self.refused.values().sum();
        self.materials - self.built - refused
    }
}

#[test]
#[ignore = "requires the real Gw.dat (4.2 GB), not present in CI or on a machine without the game"]
fn every_retail_material_builds_a_stage_program_or_a_named_refusal() {
    let Some(path) = eden_core::retail::game_dat_path() else {
        announce_skip("EDEN_GAME_DAT not set");
        return;
    };
    let file = match File::open(&path) {
        Ok(f) => f,
        Err(e) => {
            if let Some(reason) = skip_reason(&path, &e) {
                announce_skip(&reason);
                return;
            }
            panic!("open {}: {e}", path.display());
        }
    };
    let mut archive = LegacyArchive::open(file).expect("parse Gw.dat header/mft/directory");
    let ids: Vec<(u32, u16)> = archive
        .directory_records()
        .filter_map(|r| {
            archive
                .entry(r.mft_index)
                .map(|e| (r.file_id, u16::from(e.stream_index)))
        })
        .collect();

    let mut layered = Tally::default();
    let mut binary = Tally::default();
    let mut amat_seen = BTreeSet::new();
    let mut grsn_ops_disagree = 0usize;
    for (file_id, stream) in ids {
        let Ok(raw) = archive.read_raw(SourceKey::Archive { file_id, stream }) else {
            continue;
        };
        let Some(plain) = plaintext(raw) else {
            continue;
        };
        if plain.starts_with(b"AMAT") {
            if !amat_seen.insert(file_id) {
                continue;
            }
            let Ok(layers) = binary_layers(&plain) else {
                continue; // DX9S-only: no stage program by construction
            };
            // Cross-check against the committed op reader.
            let ops: Vec<u32> = layers.iter().map(|l| l.op).collect();
            if AmatFile::parse(&plain).ok().and_then(|a| a.tex_ops()) != Some(ops) {
                grsn_ops_disagree += 1;
            }
            let op0 = layers.first().map_or(0, |l| l.op);
            binary.absorb(op0, build_program(&layers, MAX_STAGE_BUDGET));
        } else if ffna_type(&plain).is_some_and(|t| FFNA_TYPES_MODEL.contains(&t)) {
            let Ok(chunks) = MapChunks::parse(&plain) else {
                continue;
            };
            let (mut geometry, mut names) = (None, 0u32);
            for c in chunks.iter() {
                match c.id.raw() {
                    GEOMETRY_CHUNK_ID => geometry = Some(c.bytes),
                    TEXTURE_TABLE_CHUNK_ID => names = leading_u32(c.bytes).unwrap_or(0),
                    _ => {}
                }
            }
            let Some(section) = geometry.and_then(|g| MaterialSection::parse(g, names).ok()) else {
                continue;
            };
            for material in &section.layered.materials {
                let layers = layered_layers(&section.layered, material, 0);
                let op0 = layers.first().map_or(0, |l| l.op);
                layered.absorb(op0, build_program(&layers, MAX_STAGE_BUDGET));
            }
        }
    }
    layered.print("LAYERED MODEL MATERIALS");
    binary.print("GRSN AMAT FILES");
    println!("GRSN ops disagreeing with AmatFile::tex_ops: {grsn_ops_disagree}");

    assert!(
        layered.materials > 0 && binary.materials > 0,
        "one kind of material was not found"
    );
    assert_eq!(layered.residual(), 0);
    assert_eq!(binary.residual(), 0);
    assert_eq!(
        grsn_ops_disagree, 0,
        "two readers of one GRSN array disagree"
    );
    // A builder that stopped moving is Eden's bug, not the data's.
    for tally in [&layered, &binary] {
        assert!(
            !tally.refused.keys().any(|k| k.contains("NoProgress")),
            "{:?}",
            tally.refused
        );
    }
}
