//! `idiom::skill_tables`: synthetic images for found / one missing / a
//! relocation-free check, and every retail build in one `#[ignore]` test
//! (set `EDEN_GAME_EXE_DIR`). No byte of a client table is in this file.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    reason = "test fixtures over a fixed synthetic geometry"
)]

use crate::idiom::{
    self, ATTRIB_TABLE, ENERGY_TABLE, IdiomError, SKILL_TABLE, TITLE_TABLE, skill_tables,
};
use crate::pe::PeImage;
use crate::synthetic::{IMAGE_BASE, PeBuilder, SCN_CODE_EXEC_READ, SCN_INIT_READ};

const TEXT_RVA: u32 = 0x1000;
const RDATA_RVA: u32 = 0x2000;
const DATA_RVA: u32 = 0x3000;
const DATA_LEN: usize = 0x800;

/// One made-up table user: a count check, the texts beside it, then the row address worked out
/// and returned.
fn accessor(count: u8, stride: u32, base: u32, file: u32, expr: u32) -> Vec<u8> {
    let mut out = vec![0x83, 0xFE, count, 0x72, 0x11, 0x68];
    out.extend_from_slice(&7_u32.to_le_bytes());
    out.push(0xBA);
    out.extend_from_slice(&file.to_le_bytes());
    out.push(0xB9);
    out.extend_from_slice(&expr.to_le_bytes());
    out.extend_from_slice(&[0xE8, 0, 0, 0, 0, 0x69, 0xC6]);
    out.extend_from_slice(&stride.to_le_bytes());
    out.push(0x05);
    out.extend_from_slice(&base.to_le_bytes());
    out.push(0xC3);
    out.extend_from_slice(&[0x90; 16]);
    out
}

/// `(name, count, stride, offset in .data)` per synthetic table: Eden's own
/// small shapes, not the client's.
const TABLES: [(&str, u8, u32, u32); 4] = [
    (SKILL_TABLE, 3, 0xa4, 0x000),
    (ENERGY_TABLE, 5, 4, 0x200),
    (ATTRIB_TABLE, 4, 0x14, 0x300),
    (TITLE_TABLE, 6, 0xc, 0x400),
];

/// An image with a table user for each of `names`.
fn image(names: &[&str]) -> Vec<u8> {
    image_with(names, 0)
}

/// [`image`], with the skill table's base moved by `skill_shift` bytes.
fn image_with(names: &[&str], skill_shift: u32) -> Vec<u8> {
    let mut strings = Vec::new();
    let mut code = vec![0x90; 32];
    let rdata = IMAGE_BASE + RDATA_RVA;
    for &(name, count, stride, offset) in TABLES.iter().filter(|t| names.contains(&t.0)) {
        let file = rdata + u32::try_from(strings.len()).unwrap();
        strings.extend_from_slice(b"P:\\Code\\Gw\\Const\\ConstSkill.cpp\0");
        let expr = rdata + u32::try_from(strings.len()).unwrap();
        strings.extend_from_slice(format!("index < arrsize({name})\0").as_bytes());
        let shift = if name == SKILL_TABLE { skill_shift } else { 0 };
        let base = IMAGE_BASE + DATA_RVA + offset + shift;
        code.extend_from_slice(&accessor(count, stride, base, file, expr));
    }
    let data = (0..DATA_LEN)
        .map(|i| u8::try_from(i % 7).unwrap())
        .collect();
    PeBuilder::new()
        .section(*b".text\0\0\0", TEXT_RVA, SCN_CODE_EXEC_READ, code)
        .section(*b".rdata\0\0", RDATA_RVA, SCN_INIT_READ, strings)
        .section(*b".data\0\0\0", DATA_RVA, SCN_INIT_READ, data)
        .build()
}

/// All four located in one call, each with its own count and row length.
#[test]
fn the_four_tables_are_located_by_their_anchors() {
    let bytes = image(&TABLES.map(|t| t.0));
    let pe = PeImage::parse(&bytes).unwrap();
    let tables = skill_tables(&pe).unwrap();
    for (table, (name, count, stride, offset)) in
        [&tables.skill, &tables.energy, &tables.attrib, &tables.title]
            .into_iter()
            .zip(TABLES)
    {
        assert_eq!(table.name, name);
        assert_eq!(table.count, u32::from(count), "{name}");
        assert_eq!(table.stride, stride, "{name}");
        assert_eq!(
            table.base_va,
            u64::from(IMAGE_BASE + DATA_RVA + offset),
            "{name}"
        );
        assert_eq!(table.bytes.len(), usize::from(count) * stride as usize);
        assert!(table.fixups.is_empty(), "{name}");
    }
}

/// Any one missing is that table's `NotFound`, never a partial result.
#[test]
fn a_missing_table_refuses_the_set() {
    for missing in TABLES.map(|t| t.0) {
        let names: Vec<&str> = TABLES
            .map(|t| t.0)
            .into_iter()
            .filter(|&n| n != missing)
            .collect();
        let bytes = image(&names);
        let pe = PeImage::parse(&bytes).unwrap();
        match skill_tables(&pe) {
            Err(IdiomError::NotFound { name, .. }) => assert_eq!(name, missing),
            other => panic!("{missing}: {other:?}"),
        }
    }
}

/// A table located but failing a required check (its extent runs past the
/// file's bytes) refuses the set, as `find` would.
#[test]
fn a_table_failing_a_required_check_refuses_the_set() {
    // The base stays inside `.data`; the 0x1ec-byte extent runs off its end.
    let past_the_data = u32::try_from(DATA_LEN).unwrap() - 0x100;
    let bytes = image_with(&TABLES.map(|t| t.0), past_the_data);
    let pe = PeImage::parse(&bytes).unwrap();
    let err = skill_tables(&pe).expect_err("s_skill's extent is not in the file");
    assert!(
        matches!(
            err,
            IdiomError::CheckFailed { ref name, .. } | IdiomError::Unreadable { ref name, .. }
                if name == SKILL_TABLE
        ),
        "{err:?}"
    );
}

/// The skill table's plausible row count: thousands of skills, not tens of
/// thousands.
const SKILL_ROWS: std::ops::Range<u32> = 3000..10_000;

/// Every retail executable (`crate::tests::retail`): where the skill table is located, exactly
/// one reading, row length 164, all four tables located and a plausible row count; where it is
/// not, the set refuses with `NotFound`. At least one executable locates it.
#[test]
#[ignore = "needs the retail executables; set EDEN_GAME_EXE_DIR"]
fn every_retail_build_has_one_skill_table() {
    let Some(files) = crate::tests::retail::executables() else {
        return;
    };
    let mut located = 0;
    for path in &files {
        let file = path.display();
        let bytes = crate::tests::retail::read(path);
        let pe = PeImage::parse(&bytes).unwrap();
        let mut readings: Vec<(u64, u32, u32)> = idiom::scan(&pe)
            .iter()
            .filter(|t| t.name == SKILL_TABLE)
            .map(|t| (t.base_va, t.count, t.stride))
            .collect();
        readings.dedup();
        if readings.is_empty() {
            assert!(
                matches!(skill_tables(&pe), Err(IdiomError::NotFound { ref name, .. }) if name == SKILL_TABLE),
                "{file}"
            );
            continue;
        }
        assert_eq!(readings.len(), 1, "{file}: {readings:?}");
        let tables = skill_tables(&pe).unwrap_or_else(|e| panic!("{file}: {e}"));
        assert_eq!(tables.skill.stride, 0xa4, "{file}");
        assert_eq!(tables.energy.stride, 4, "{file}");
        assert_eq!(tables.attrib.stride, 0x14, "{file}");
        assert!(
            SKILL_ROWS.contains(&tables.skill.count),
            "{file}: {}",
            tables.skill.count
        );
        located += 1;
    }
    assert!(located > 0, "no executable locates s_skill");
    println!("{located} of {} executables located s_skill", files.len());
}
