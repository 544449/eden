//! Unit tests for the Sight filter.

#![allow(
    clippy::indexing_slicing,
    clippy::float_cmp,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    reason = "test fixtures of known sizes, compared exactly"
)]

use super::super::Records;
use super::super::model_collision::{ModelCollision, SightSolid};
use super::super::scatter::ZonePlacement;
use super::{
    MAX_DEPTH, MAX_SOLID_PLANES, NO_TAG, Node, SightBloatError, SightInputs, Tree, bloat_sight,
    gather, inverse, vertices,
};
use crate::map::WorldRect;

const RECT: WorldRect = WorldRect {
    min_x: -1000.0,
    min_y: -1000.0,
    max_x: 1000.0,
    max_y: 1000.0,
};

/// The stage-1 stub: `"THGS"`, version 2, `0xFF`.
const STUB: [u8; 9] = [0x54, 0x48, 0x47, 0x53, 2, 0, 0, 0, 0xFF];

/// A plane `(nx, ny, nz, d)` as the file's bits.
fn plane(p: [f32; 4]) -> [u32; 4] {
    p.map(f32::to_bits)
}

/// The cube `|x|, |y|, |z| <= 1`.
fn cube() -> SightSolid {
    SightSolid {
        kind: 0,
        planes: vec![
            plane([1.0, 0.0, 0.0, -1.0]),
            plane([-1.0, 0.0, 0.0, -1.0]),
            plane([0.0, 1.0, 0.0, -1.0]),
            plane([0.0, -1.0, 0.0, -1.0]),
            plane([0.0, 0.0, 1.0, -1.0]),
            plane([0.0, 0.0, -1.0, -1.0]),
        ],
    }
}

/// An empty stage-2 props chunk: a 5-byte header, no instances, the end.
fn no_props() -> Vec<u8> {
    vec![0, 0, 0, 0, 0, 0, 2, 0, 0, 0, 0, 0, 0xFF, 0, 0, 0, 0]
}

/// One upright zone placement of model 0 at `(x, y)`, scale 1.
fn zone(x: f32, y: f32) -> ZonePlacement {
    ZonePlacement {
        name: 0,
        x,
        y,
        z: 0.0,
        b: [0.0, 0.0, -1.0],
        flags: 0,
        radius: 1.0,
        scale: 1.0,
    }
}

/// Bloats Sight over `zones`, every model the cube.
fn bloat(
    stub: &[u8],
    props: Option<&[u8]>,
    zones: &[ZonePlacement],
) -> Result<Vec<u8>, SightBloatError> {
    // A file-id name (the path-to-id conversion: two units above 0xFF): id 1.
    let names = vec![vec![0x100_u16, 0x100]];
    let inputs = SightInputs {
        rect: RECT,
        props,
        prop_names: &[],
        zones,
        zone_names: &names,
    };
    let mut source = |_: u32| {
        Some(ModelCollision {
            solids: vec![cube()],
            ..ModelCollision::default()
        })
    };
    let mut out = Records::default();
    let mut missing = Vec::new();
    bloat_sight(stub, &inputs, &mut source, &mut missing, &mut out)?;
    Ok(out.bytes)
}

/// The output's `(tag, payload)` records after the 8-byte header.
fn records(bytes: &[u8]) -> Vec<(u8, &[u8])> {
    let mut out = Vec::new();
    let mut at = 8;
    while at + 5 <= bytes.len() {
        let size = u32::from_le_bytes(bytes[at + 1..at + 5].try_into().unwrap_or_default());
        let end = at + 5 + size as usize;
        out.push((bytes[at], &bytes[at + 5..end]));
        at = end;
    }
    out
}

fn u32_at(b: &[u8], i: usize) -> u32 {
    u32::from_le_bytes(b[i..i + 4].try_into().unwrap_or_default())
}

/// **The stub must be exact** (`"THGS"`, version 2, then `0xFF`), and an exact
/// stub without props is refused.
#[test]
fn sight_stub_is_exact() {
    assert_eq!(bloat(&STUB[..8], None, &[]), Err(SightBloatError::Stub));
    let mut v3 = STUB;
    v3[4] = 3;
    assert_eq!(bloat(&v3, None, &[]), Err(SightBloatError::Stub));
    assert_eq!(bloat(&STUB, None, &[]), Err(SightBloatError::NoProps));
}

/// **A unit cube has 8 vertices**: of the 20 plane triples, the 12 with a
/// parallel pair fail the `±0.01` determinant and the 8 corners pass the inside
/// test.
#[test]
fn sight_cube_has_eight_vertices() {
    let v = vertices(&[cube()]).expect("planes").expect("places");
    assert_eq!(v.len(), 8);
    assert!(v.iter().all(|p| p.iter().all(|c| c.abs() == 1.0)));
}

/// **A solid with no inside point never places**; fewer than two planes is
/// refused.
#[test]
fn sight_empty_solid_never_places() {
    let empty = SightSolid {
        kind: 0,
        planes: vec![
            plane([1.0, 0.0, 0.0, 1.0]),
            plane([-1.0, 0.0, 0.0, 1.0]),
            plane([0.0, 1.0, 0.0, 0.0]),
            plane([0.0, 0.0, 1.0, 0.0]),
        ],
    };
    assert_eq!(vertices(&[cube(), empty]), Ok(None));
    let thin = SightSolid {
        kind: 0,
        planes: vec![plane([1.0, 0.0, 0.0, 0.0])],
    };
    assert_eq!(vertices(&[thin]), Err(SightBloatError::SolidPlanes));
}

/// **the 3x4 inverse leaves the rows when `det <= 1e-8`, and a NaN
/// determinant proceeds**.
#[test]
fn sight_inverse_det_guard() {
    let singular = [[0.0; 4]; 3];
    assert_eq!(inverse(singular), singular);
    let nan = [
        [f32::NAN, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
    ];
    assert!(inverse(nan)[2][2].is_nan(), "proceeds to adjugate / det");
    let moved = [
        [1.0, 0.0, 0.0, 5.0],
        [0.0, 1.0, 0.0, 6.0],
        [0.0, 0.0, 1.0, 7.0],
    ];
    let back = inverse(moved);
    assert_eq!([back[0][3], back[1][3], back[2][3]], [-5.0, -6.0, -7.0]);
}

/// **The walk is the node, then child 1's subtree, then child 0's.**
#[test]
fn sight_walk_order() {
    let node = |children| Node {
        children,
        split: 0.0,
        bounds: [0.0; 4],
        items: Vec::new(),
        offset: 0,
    };
    let tree = Tree {
        nodes: vec![
            node(Some([1, 2])),
            node(None),
            node(Some([3, 4])),
            node(None),
            node(None),
        ],
        boxes: Vec::new(),
    };
    assert_eq!(tree.walk(), vec![0, 2, 4, 3, 1]);
}

/// **A leaf holds five; the sixth splits it; the depth is capped.**
#[test]
fn sight_leaf_splits_at_six() {
    let mut tree = Tree {
        nodes: vec![Node {
            children: None,
            split: 0.0,
            bounds: [RECT.min_x, RECT.min_y, RECT.max_x, RECT.max_y],
            items: Vec::new(),
            offset: 0,
        }],
        boxes: (0..6_u8)
            .map(|i| {
                let y = -500.0 + 100.0 * f32::from(i);
                [-501.0, y - 1.0, -499.0, y + 1.0]
            })
            .collect(),
    };
    for p in 0..5 {
        tree.insert(p, 0, 1, 0).expect("inserts");
    }
    assert!(tree.nodes[0].children.is_none());
    assert_eq!(tree.nodes[0].items.len(), 5);
    tree.insert(5, 0, 1, 0).expect("inserts");
    assert!(tree.nodes[0].children.is_some());
    assert_eq!(tree.nodes[0].items, Vec::<usize>::new());
    assert_eq!(
        tree.insert(0, 0, 1, MAX_DEPTH + 1),
        Err(SightBloatError::Depth)
    );
}

/// **Zone placements take `v1 = (0, 1, 0)`; a straddler is listed by both
/// leaves and exported once; placement indices are `len / 0x38`.** Five
/// cubes left of the root split and one on it: the stored inverse of an
/// upright zone placement is the identity, moved by `−pos`.
#[test]
fn sight_zone_placements_and_straddler() {
    let mut zones: Vec<ZonePlacement> = (0..5_u8)
        .map(|i| zone(-500.0, -500.0 + 100.0 * f32::from(i)))
        .collect();
    zones.push(zone(0.0, 500.0));
    let props = no_props();
    let bytes = bloat(&STUB, Some(&props), &zones).expect("bloats");
    let recs = records(&bytes);
    let tags: Vec<u8> = recs.iter().map(|r| r.0).collect();
    assert_eq!(tags, vec![0, 1, 2, 0xFF]);
    let placements = recs[1].1;
    assert_eq!(placements.len(), 6 * 0x38, "the straddler is exported once");
    for rec in placements.as_chunks::<0x38>().0 {
        let f =
            |i: usize| f32::from_le_bytes(rec[4 + 4 * i..8 + 4 * i].try_into().unwrap_or_default());
        assert_eq!([f(0), f(1), f(2)], [1.0, 0.0, 0.0]);
        assert_eq!([f(4), f(5), f(6)], [0.0, 1.0, 0.0], "v1 = (0, 1, 0)");
        assert_eq!([f(8), f(9), f(10)], [0.0, 0.0, 1.0]);
        assert_eq!(f(11), 0.0, "-z");
        assert_eq!(u32_at(rec, 0x34), u32::MAX, "no tag");
    }
    // Every node's index list: seven references to six placements.
    let nodes = recs[0].1;
    let (mut at, mut listed) = (0, Vec::new());
    while at < nodes.len() {
        let count = u32_at(nodes, at + 12) as usize;
        listed.extend((0..count).map(|i| u32_at(nodes, at + 16 + 4 * i)));
        at += 16 + 4 * count;
    }
    assert_eq!(listed.len(), 7);
    let mut seen = listed.clone();
    seen.sort_unstable();
    seen.dedup();
    assert_eq!(seen, (0..6).collect::<Vec<u32>>());
}

/// **A solid past the plane cap is refused before its vertex search.** Fails
/// on code without the cap: the search runs and returns the solid's vertices.
#[test]
fn sight_a_solid_past_the_plane_cap_is_refused() {
    let mut big = cube();
    let more = MAX_SOLID_PLANES + 1 - big.planes.len();
    big.planes
        .extend(std::iter::repeat_n(plane([1.0, 0.0, 0.0, -2.0]), more));
    assert_eq!(
        vertices(&[big]),
        Err(SightBloatError::SolidTooLarge(MAX_SOLID_PLANES + 1))
    );
    let mut at_cap = cube();
    let more = MAX_SOLID_PLANES - at_cap.planes.len();
    at_cap
        .planes
        .extend(std::iter::repeat_n(plane([1.0, 0.0, 0.0, -2.0]), more));
    assert!(vertices(&[at_cap]).is_ok());
}

/// **An instance's tag is the last `{tag, prop}` pair naming it; an instance
/// no pair names has none.**
#[test]
fn sight_the_last_tag_pair_for_an_instance_wins() {
    let instance = (0_u16, [0.0; 3], [0.0; 3], [0.0; 3], 1.0, 0_u8);
    let inputs = SightInputs {
        rect: RECT,
        props: None,
        prop_names: &[],
        zones: &[],
        zone_names: &[],
    };
    let tags = [(7, 1), (5, 0), (9, 1)];
    let (placements, _) = gather(&inputs, &[instance; 3], &tags);
    let got: Vec<u32> = placements.iter().map(|p| p.tag).collect();
    assert_eq!(got, [5, 9, NO_TAG]);
}

/// The most planes any retail model's sight solid has, against
/// [`MAX_SOLID_PLANES`]: the cap must not refuse retail data.
#[test]
#[ignore = "requires the real Gw.dat; set EDEN_REQUIRE_GAME_DAT=1 to make a skip a failure"]
fn sight_retail_solids_fit_the_plane_cap() {
    let required = std::env::var("EDEN_REQUIRE_GAME_DAT").is_ok_and(|v| v == "1");
    let Some(path) = eden_core::retail::game_dat_path() else {
        assert!(
            !required,
            "EDEN_REQUIRE_GAME_DAT=1 but EDEN_GAME_DAT is not set"
        );
        println!("SKIPPED -- NOT A PASS: EDEN_GAME_DAT not set");
        return;
    };
    let mut archive = match eden_container::legacy::LegacyArchive::open_path(&path) {
        Ok(archive) => archive,
        Err(error) => {
            assert!(!required, "{} would not open: {error}", path.display());
            println!(
                "SKIPPED -- NOT A PASS: {} would not open ({error})",
                path.display()
            );
            return;
        }
    };
    let ids: Vec<u32> = archive.directory_records().map(|r| r.file_id).collect();
    let (mut models, mut solids, mut most) = (0_usize, 0_usize, 0_usize);
    for id in ids {
        let Ok(bytes) = archive.read_plain_stream(id, 0) else {
            continue;
        };
        let read = ModelCollision::from_download_form(&bytes);
        if read.solids.is_empty() {
            continue;
        }
        models += 1;
        solids += read.solids.len();
        most = read
            .solids
            .iter()
            .map(|s| s.planes.len())
            .fold(most, usize::max);
    }
    println!("{models} models, {solids} solids, at most {most} planes in one solid");
    assert!(models > 0, "no model with sight solids was read");
    assert!(most <= MAX_SOLID_PLANES, "{most} planes");
}
