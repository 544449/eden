//! What a missing or malformed part and table give, and the coverage reported.

use std::collections::BTreeMap;

use eden_assets::composite::COMPOSITE_DATA_FILE_ID;
use eden_assets::model::TEXTURE_TABLE_CHUNK_ID;

use super::super::{CharacterAtlas, GeometryError};
use super::character::load;
use super::fixtures::{
    FakeSource, PART_FILE_IDS, composite_data, ffna, full_source, model_file,
    resolvable_composite_data,
};

/// A part whose model file is not in the source is skipped, and the rest
/// still draw. *Drawing nothing* is a per-part outcome, not a whole-character
/// one.
#[test]
fn a_missing_part_is_skipped_and_the_others_still_decode() {
    let mut source =
        FakeSource::default().with(COMPOSITE_DATA_FILE_ID, resolvable_composite_data());
    for file_id in PART_FILE_IDS.iter().skip(1) {
        source = source.with(*file_id, model_file());
    }

    let geometry = load(&source).expect("a missing part is not a whole-character failure");
    assert_eq!(geometry.len(), 4);
    assert_eq!(geometry.skipped(), 1);
}

/// A part whose bytes are not an FFNA container is skipped for that
/// reason. Distinguished from the previous test because the two reasons
/// point at different subsystems.
#[test]
fn a_part_that_is_not_a_container_is_skipped() {
    let mut source = full_source();
    source = source.with(PART_FILE_IDS[0], b"not a container at all".to_vec());

    let geometry = load(&source).expect("a bad part is not a whole-character failure");
    assert_eq!(geometry.len(), 4);
    assert_eq!(geometry.skipped(), 1);
}

/// A container with no `0x0FA0` chunk is never an error: a body part is
/// skipped and counted; the skeleton file (`PART_FILE_IDS[0]`) is the
/// expected skeleton-only case, passed over uncounted (`skeleton_only`).
#[test]
fn a_container_with_no_geometry_chunk_is_skipped() {
    let no_geometry = || ffna(&[(TEXTURE_TABLE_CHUNK_ID, 0u32.to_le_bytes().to_vec())]);

    let source = full_source().with(PART_FILE_IDS[1], no_geometry());
    let geometry = load(&source).expect("no geometry chunk is a skip, not a failure");
    assert_eq!(geometry.len(), 4);
    assert_eq!(geometry.skipped(), 1, "a body part: counted");

    let source = full_source().with(PART_FILE_IDS[0], no_geometry());
    let geometry = load(&source).expect("a skeleton-only file is not a failure");
    assert_eq!(geometry.len(), 4);
    assert_eq!(geometry.skipped(), 0, "the skeleton: passed over");
}

/// Every part failing yields an **empty** geometry rather than an error.
/// The caller draws nothing, or falls back to something visibly synthetic.
#[test]
fn every_part_failing_is_an_empty_subject_and_not_an_error() {
    let source = FakeSource::default().with(COMPOSITE_DATA_FILE_ID, resolvable_composite_data());

    let geometry = load(&source).expect("no parts is not an error");
    assert!(geometry.is_empty());
    assert_eq!(geometry.len(), 0);
    assert_eq!(geometry.skipped(), 5);
    assert!(geometry.part(0).is_none());
}

/// No composite data file at all is a whole-character failure: nothing
/// about this character can be known, so there is nothing to degrade to.
#[test]
fn an_unreachable_composite_table_is_a_whole_character_failure() {
    let error = load(&FakeSource::default()).expect_err("nothing can be resolved");
    assert!(
        matches!(error, GeometryError::CompositeFetch { .. }),
        "{error:?}"
    );
}

/// A composite table that parses but names no ids for the appearance's
/// base parts fails at the resolver rather than producing an empty model.
#[test]
fn an_unresolvable_appearance_is_a_whole_character_failure() {
    let source =
        FakeSource::default().with(COMPOSITE_DATA_FILE_ID, composite_data(1, &[], &[(0, &[])]));

    let error = load(&source).expect_err("no ids for the skeleton");
    assert!(matches!(error, GeometryError::Resolve { .. }), "{error:?}");
}

/// Bytes that are not a composite data file are told apart from bytes that
/// are missing.
#[test]
fn a_malformed_composite_table_is_reported_as_a_parse_failure() {
    // One byte claiming 255 races, with no list section behind it.
    let source = FakeSource::default().with(COMPOSITE_DATA_FILE_ID, vec![0xFF]);

    let error = load(&source).expect_err("the list section is truncated");
    assert!(
        matches!(error, GeometryError::CompositeParse { .. }),
        "{error:?}"
    );
}

/// The compositor's coverage reaches the summary, so an atlas nobody filled is visible in it.
///
/// The row is `(slot, written, clipped, texels)`, looked up by the atlas's own slot and not by
/// position, since [`super::super::atlas::build_atlases_coloured`] filters slots 3-5 out.
///
/// Fails on coverage keyed by position, `pixels.len` in place of `width * height`, or a
/// dropped coverage join.
#[test]
fn an_atlas_no_blit_reached_reports_zero_written_against_its_full_size() {
    let filled = CharacterAtlas {
        slot: 1,
        width: 4,
        height: 2,
        pixels: vec![0u8; 4 * 4 * 2],
    };
    let empty = CharacterAtlas {
        slot: 0,
        width: 8,
        height: 8,
        pixels: vec![0u8; 4 * 8 * 8],
    };
    let coverage = BTreeMap::from([(1usize, (5u64, 2u64))]);

    assert_eq!(
        super::super::atlas::atlas_fill(&filled, &coverage),
        (1, 5, 2, 8),
        "a slot with coverage reports it against `width * height`, not against the byte length"
    );
    assert_eq!(
        super::super::atlas::atlas_fill(&empty, &coverage),
        (0, 0, 0, 64),
        "an atlas no blit reached reports zero written and its real size -- the black-character shape"
    );
}
