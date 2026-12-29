//! Malformed and empty input: each is a [`NavmeshError`], never a panic; and
//! the records a container's navmesh is taken from.

#![allow(
    clippy::expect_used,
    clippy::float_cmp,
    reason = "tests: exact rects and points"
)]

use eden_assets::map::{ChunkId, ChunkTag, MapChunks, WorldRect};

use super::{NavmeshError, path_map_from_container};
use crate::testing::{
    PATH_TABLE_VARIANT, bound_path, container, empty_path, parameters, path_id, tag_id,
};

mod blocking;

/// Two `Path` records: the **last** one is the navmesh, as the last record of
/// an id wins (`MapChunks` docs).
///
/// Fails when `.last` becomes `.next`: the first record's sequence.
#[test]
fn the_last_path_record_is_the_navmesh() {
    let (first, last) = (empty_path(1), empty_path(2));
    let bytes = container(&[
        (path_id(0), &first[..]),
        (path_id(0), &last[..]),
        (path_id(PATH_TABLE_VARIANT), &[0; 16][..]),
    ]);
    let map = path_map_from_container(&bytes).expect("a navmesh");
    assert_eq!(map.chunk().sequence, 2);
    assert_eq!(map.rect(), None, "no Map Parameters record");
}

/// The Map Parameters rect reaches the navmesh (the walk's final-point gate
/// and the obstacle query read it); with two records, the last.
///
/// Fails when the rect is not applied: `None`.
#[test]
fn the_map_parameters_rect_reaches_the_navmesh() {
    let (a, b) = (
        WorldRect {
            min_x: -100.0,
            min_y: -200.0,
            max_x: 300.0,
            max_y: 400.0,
        },
        WorldRect {
            min_x: -1.0,
            min_y: -2.0,
            max_x: 3.0,
            max_y: 4.0,
        },
    );
    let path = empty_path(1);
    let (pa, pb) = (parameters(a), parameters(b));
    let bytes = container(&[
        (tag_id(ChunkTag::MapParameters), &pa[..]),
        (path_id(0), &path[..]),
        (tag_id(ChunkTag::MapParameters), &pb[..]),
    ]);
    let map = path_map_from_container(&bytes).expect("a navmesh");
    assert_eq!(map.rect(), Some(b));
}

#[test]
fn empty_and_foreign_bytes_are_not_a_container() {
    for bytes in [
        &b""[..],
        b"ffn",
        b"RIFF\x03\0\0\0\0",
        b"ffna\x03\x08\0\0\0\xff\xff",
    ] {
        assert!(
            matches!(
                path_map_from_container(bytes),
                Err(NavmeshError::NotAContainer(_))
            ),
            "{bytes:?}"
        );
    }
}

/// No `Path` record, or only its path-table sibling: no navmesh.
#[test]
fn a_container_without_a_path_record_has_no_navmesh() {
    let terrain = ChunkId {
        base: ChunkTag::Terrain,
        variant: 0,
        stage: 0,
    };
    for bytes in [
        container(&[]),
        container(&[(terrain, &[1, 2, 3][..])]),
        container(&[(path_id(PATH_TABLE_VARIANT), &[0; 16][..])]),
    ] {
        assert!(matches!(
            path_map_from_container(&bytes),
            Err(NavmeshError::NoPathChunk)
        ));
    }
}

/// An empty or garbage `Path` payload is a decode error, and the path-table
/// sibling after it is not mistaken for it.
#[test]
fn a_malformed_path_record_is_a_decode_error() {
    for payload in [&[][..], &[0xff; 3][..], &[0; 64][..]] {
        let bytes = container(&[
            (path_id(0), payload),
            (path_id(PATH_TABLE_VARIANT), &[0; 16][..]),
        ]);
        assert!(
            matches!(
                path_map_from_container(&bytes),
                Err(NavmeshError::Decode(_))
            ),
            "{payload:?}"
        );
    }
}

/// The last record of an id is bound, and a last record that will not decode
/// gives nothing: no earlier record stands in for it.
///
/// Fails when the pick is the first record, or falls back to one that decodes.
#[test]
fn a_bad_last_record_gives_nothing() {
    let rect = |half: f32| WorldRect {
        min_x: -half,
        min_y: -half,
        max_x: half,
        max_y: half,
    };
    let (small, large) = (parameters(rect(100.0)), parameters(rect(200.0)));
    let bound = bound_path(1);
    let params = tag_id(ChunkTag::MapParameters);
    let bad: &[u8] = &[0xff; 3];
    let picked_rect = |last: &[u8]| {
        let bytes = container(&[
            (params, &small[..]),
            (path_id(0), &bound[..]),
            (params, last),
        ]);
        super::map_parameters(&MapChunks::parse(&bytes).expect("a container")).map(|p| p.rect)
    };
    assert_eq!(picked_rect(&large[..]), Some(rect(200.0)));
    assert_eq!(picked_rect(bad), None);

    let bytes = container(&[(path_id(0), &bound[..]), (path_id(0), bad)]);
    assert!(matches!(
        path_map_from_container(&bytes),
        Err(NavmeshError::Decode(_))
    ));
}
