#![allow(clippy::indexing_slicing, reason = "fixtures at fixed offsets")]
#![allow(clippy::arithmetic_side_effects, reason = "fixture offsets")]

use eden_assets::model::MeshDesc;

use eden_assets::model::{GroupIndex, GroupTable, TransformId};

use super::{SEAM_RECORD_LEN, regroup_seams, seam_records, weld_seams};
use crate::geometry::GeometryPart;

/// A `POSITION | GROUP | NORMAL` vertex block: 28 bytes per vertex.
fn part(vertices: &[([f32; 3], [f32; 3])], seams: Vec<[u32; 3]>) -> GeometryPart {
    let mut bytes = Vec::new();
    for (p, n) in vertices {
        for c in p {
            bytes.extend_from_slice(&c.to_le_bytes());
        }
        bytes.extend_from_slice(&0_u32.to_le_bytes());
        for c in n {
            bytes.extend_from_slice(&c.to_le_bytes());
        }
    }
    let desc = MeshDesc {
        group_offset: std::num::NonZeroU16::new(12),
        normal_offset: std::num::NonZeroU16::new(16),
        ..MeshDesc::bare(
            u32::try_from(vertices.len()).unwrap_or(0),
            std::num::NonZeroU16::new(28).expect("28 is not zero"),
            0,
        )
    };
    GeometryPart {
        desc,
        geoset: 0,
        atlas_slot: None,
        base_texture: None,
        blend: crate::geometry::BlendInputs::default(),
        stages: crate::part_stages::MaterialStages::default(),
        palette: None,
        vertices: bytes,
        seams,
        indices: Vec::new(),
        lods: None,
        min: [0.0; 3],
        max: [0.0; 3],
    }
}

fn vec3(part: &GeometryPart, vertex: usize, at: usize) -> [f32; 3] {
    let base = vertex * 28 + at;
    let f = |i: usize| {
        let at = base + i * 4;
        f32::from_le_bytes(part.vertices[at..at + 4].try_into().expect("4 bytes"))
    };
    [f(0), f(1), f(2)]
}

/// Two parts meeting at a seam: the second part's copy of the shared
/// vertex takes the first part's position AND normal exactly; a vertex with
/// another key, and a non-seam vertex, keep theirs; the box follows.
///
/// Fails on an average instead of first-wins, a weld of the position alone,
/// records read in another order (key in word 0), or a cursor that matches a
/// record against the wrong vertex.
#[test]
fn a_seam_vertex_takes_the_first_parts_position_and_normal() {
    let neck = ([0.0, 0.0, -60.0], [0.0, 0.0, -1.0]);
    let mut parts = vec![
        part(
            &[neck, ([1.0, 0.0, -50.0], [1.0, 0.0, 0.0])],
            vec![[0, 7, 9]],
        ),
        part(
            &[
                ([5.0, 5.0, 5.0], [0.0, 1.0, 0.0]),
                ([0.1, 0.0, -60.2], [0.0, 0.6, -0.8]),
                ([2.0, 0.0, -61.0], [1.0, 0.0, 0.0]),
            ],
            vec![[1, 7, 9], [2, 7, 10]],
        ),
    ];
    let weld = weld_seams(&mut parts);
    assert_eq!((weld.keys, weld.vertices, weld.moved), (2, 3, 1));
    assert!((weld.max_shift - (0.1f32 * 0.1 + 0.2 * 0.2).sqrt()).abs() < 1e-5);
    assert_eq!(vec3(&parts[1], 1, 0), neck.0, "position");
    assert_eq!(vec3(&parts[1], 1, 16), neck.1, "normal");
    assert_eq!(vec3(&parts[1], 0, 0), [5.0, 5.0, 5.0], "not a seam vertex");
    assert_eq!(vec3(&parts[1], 2, 0), [2.0, 0.0, -61.0], "another key");
    assert_eq!(parts[1].min, [0.0, 0.0, -61.0], "the box is recomputed");
}

/// The table is `{vertex, key_a, key_b}` little-endian; a short tail is
/// dropped. A record behind the cursor never matches (the client's walk).
#[test]
fn seam_records_decode_and_an_unsorted_record_is_skipped() {
    let mut bytes = Vec::new();
    for w in [1_u32, 2, 3, 0, 4, 5] {
        bytes.extend_from_slice(&w.to_le_bytes());
    }
    bytes.push(0xAA);
    assert_eq!(bytes.len(), 2 * SEAM_RECORD_LEN + 1);
    assert_eq!(seam_records(&bytes), [[1, 2, 3], [0, 4, 5]]);

    let v = ([0.0; 3], [0.0, 0.0, 1.0]);
    let mut parts = vec![
        part(&[v, v], vec![[1, 2, 3], [0, 4, 5]]),
        part(&[([9.0; 3], [1.0, 0.0, 0.0])], vec![[0, 4, 5]]),
    ];
    let weld = weld_seams(&mut parts);
    assert_eq!(
        weld.vertices, 2,
        "record [0, 4, 5] in part 0 was behind the cursor"
    );
    assert_eq!(
        vec3(&parts[1], 0, 0),
        [9.0; 3],
        "so key (4, 5) starts in part 1"
    );
}

/// **Retail:** the pregame body with no armour (a bare-skin
/// character): its parts carry seams, the weld moves some, and after it
/// every key's copies sit at one rest-posed point. Prints the pre-weld
/// spread (`max_shift`, `max_turn`) and the posed spread after.
///
/// Fails on no seams reaching the parts (the table skipped), or copies that
/// still part after the weld under the rest palette.
#[test]
#[ignore = "requires the real Gw.dat (4.2 GB)"]
fn the_bare_pregame_body_welds_its_seams() {
    let Some(path) = std::env::var_os("EDEN_GAME_DAT") else {
        assert!(
            std::env::var_os("EDEN_REQUIRE_GAME_DAT").is_none(),
            "EDEN_REQUIRE_GAME_DAT is set and EDEN_GAME_DAT is not"
        );
        println!("SKIPPED -- NOT A PASS: EDEN_GAME_DAT is not set");
        return;
    };
    let source = eden_store::LegacyArchiveSource::open(std::path::Path::new(&path))
        .expect("the archive opens");
    let geometry = crate::geometry::load_character(
        &source,
        crate::geometry::PREGAME_APPEARANCE_WORD,
        Vec::new(),
        crate::geometry::PREGAME_CTOR_FLAGS,
    )
    .expect("the pregame body decodes");
    let weld = geometry.seam_weld();
    println!("parts {}, weld {weld:?}", geometry.parts.len());
    assert!(weld.vertices > 0 && weld.moved > 0, "{weld:?}");

    // Every seam copy under its part's rest palette, by key.
    let mut by_key: std::collections::HashMap<(u32, u32), Vec<[f32; 3]>> =
        std::collections::HashMap::new();
    for part in &geometry.parts {
        let (Some(palette), Some(group_at)) = (part.palette.as_ref(), part.desc.group_offset)
        else {
            continue;
        };
        let stride = usize::from(part.desc.stride.get());
        for &[v, a, b] in &part.seams {
            let base = usize::try_from(v).expect("index") * stride;
            let Some(vertex) = part.vertices.get(base..base + stride) else {
                continue;
            };
            let p = |i: usize| f32::from_le_bytes(vertex[i * 4..i * 4 + 4].try_into().expect("4"));
            let g = usize::from(group_at.get());
            let group = u32::from_le_bytes(vertex[g..g + 4].try_into().expect("4"));
            let Some(m) = palette.get(usize::try_from(group).expect("group")) else {
                continue;
            };
            let at = [p(0), p(1), p(2)];
            let world = m.map(|row| row[0] * at[0] + row[1] * at[1] + row[2] * at[2] + row[3]);
            by_key.entry((a, b)).or_default().push(world);
        }
    }
    let spread = by_key
        .values()
        .flat_map(|points| {
            let first = points[0];
            points.iter().map(move |q| {
                ((q[0] - first[0]).powi(2) + (q[1] - first[1]).powi(2) + (q[2] - first[2]).powi(2))
                    .sqrt()
            })
        })
        .fold(0.0_f32, f32::max);
    let shared = by_key.values().filter(|points| points.len() > 1).count();
    println!("keys shared by two or more copies {shared}; posed spread after the weld {spread}");
    assert!(
        spread < 1e-3,
        "the welded copies part under the rest palette: {spread}"
    );
}

// The seam-group pass.

/// Sets vertex `vertex`'s group word (offset 12 in [`part`]'s layout).
fn with_group(mut part: GeometryPart, vertex: usize, group: u32) -> GeometryPart {
    let at = vertex * 28 + 12;
    part.vertices[at..at + 4].copy_from_slice(&group.to_le_bytes());
    part
}

fn group_of(part: &GeometryPart, vertex: usize) -> u32 {
    let at = vertex * 28 + 12;
    u32::from_le_bytes(part.vertices[at..at + 4].try_into().expect("4 bytes"))
}

fn ids(table: &GroupTable, group: u32) -> Vec<u32> {
    table
        .transforms_of(GroupIndex(group))
        .expect("the group exists")
        .iter()
        .map(|id: &TransformId| id.0)
        .collect()
}

/// A neck seam: part 0's copy on the neck `[48]`, part 1's on the head
/// `[49]` and `[49, 64]`. Every copy ends on one group `[48, 49]`, in walk
/// order; `64` names no non-seam vertex, so it is not `used` and stays out.
/// An existing group with the union's ids is reused; a key whose copies all
/// name one transform keeps its group; a union past four drops the rest.
///
/// Fails when copies keep their own groups (the cracks), when the union takes
/// an id no non-seam vertex names, or when it is built in another order or
/// without the four-transform cap.
#[test]
fn every_copy_of_a_seam_vertex_takes_the_union_of_its_copies_groups() {
    let v = ([0.0; 3], [0.0, 0.0, 1.0]);
    // Part 0: vertex 0 neck seam (group 0 = [48]), vertex 1 plain on [48],
    // vertex 2 a seam whose key's copies all name [48].
    let neck = with_group(part(&[v, v, v], vec![[0, 1, 1], [2, 3, 3]]), 1, 0);
    // Part 1: groups [49], [49, 64], [48, 49], [1], [2], [3], [4], [5].
    let head = part(
        &[v, v, v, v, v, v, v, v, v],
        vec![[0, 1, 1], [1, 1, 1], [8, 7, 7]],
    );
    let head = with_group(with_group(head, 1, 1), 2, 0);
    let head = (3_u32..8).fold(head, |p, g| {
        with_group(p, usize::try_from(g).expect("small"), g)
    });
    let head = with_group(head, 8, 0);
    // Part 2: two more copies of key (7, 7), on [1, 2] and [3, 4, 5]: with
    // part 1's [49] that is six used transforms.
    let wide = with_group(part(&[v, v, v], vec![[0, 7, 7], [1, 7, 7]]), 1, 1);
    let mut parts = vec![neck, head, wide];
    let mut groups = vec![
        GroupTable::from_parts(&[1], &[48]).expect("table"),
        GroupTable::from_parts(
            &[1, 2, 2, 1, 1, 1, 1, 1],
            &[49, 49, 64, 48, 49, 1, 2, 3, 4, 5],
        )
        .expect("table"),
        GroupTable::from_parts(&[2, 3], &[1, 2, 3, 4, 5]).expect("table"),
    ];
    let regroup = regroup_seams(&mut parts, &mut groups);

    assert_eq!(
        ids(&groups[0], group_of(&parts[0], 0)),
        [48, 49],
        "neck copy"
    );
    assert_eq!(group_of(&parts[1], 0), 2, "the head's [48, 49] is reused");
    assert_eq!(group_of(&parts[1], 1), 2, "[49, 64]: 64 is not used");
    assert_eq!(
        ids(&groups[0], group_of(&parts[0], 2)),
        [48],
        "one-transform key"
    );
    assert_eq!(
        ids(&groups[1], group_of(&parts[1], 8)),
        [49, 1, 2, 3],
        "key (7, 7) in walk order, capped at four"
    );
    assert_eq!(ids(&groups[2], group_of(&parts[2], 0)), [49, 1, 2, 3]);
    assert_eq!(
        group_of(&parts[2], 1),
        group_of(&parts[2], 0),
        "one group per key"
    );
    assert_eq!(group_of(&parts[1], 3), 3, "a plain vertex keeps its group");
    assert_eq!(
        regroup,
        super::SeamRegroup {
            keys: 3,
            regrouped: 6,
            added: 3,
            overflowed: 1,
        }
    );
}

/// A seam vertex whose union is empty marks the ids its copies name `used`, so
/// a later seam vertex's union takes them. Here key (1, 1) names only `64`,
/// which no plain vertex names: its union is empty, it keeps its group, and
/// `64` becomes used; key (2, 2) on `[48, 64]` then keeps both.
///
/// Fails when an empty union leaves `used` as it was (key (2, 2) would move to
/// `[48]`).
#[test]
fn an_empty_union_marks_its_ids_used_for_the_next_seam_vertex() {
    let v = ([0.0; 3], [0.0, 0.0, 1.0]);
    // Vertex 0 plain on [48]; vertex 1 seam (1, 1) on [64]; vertex 2 seam
    // (2, 2) on [48, 64].
    let mesh = part(&[v, v, v], vec![[1, 1, 1], [2, 2, 2]]);
    let mesh = with_group(with_group(mesh, 1, 1), 2, 2);
    let mut parts = vec![mesh];
    let mut groups = vec![GroupTable::from_parts(&[1, 1, 2], &[48, 64, 48, 64]).expect("table")];
    let regroup = regroup_seams(&mut parts, &mut groups);
    assert_eq!(group_of(&parts[0], 1), 1, "an empty union keeps its group");
    assert_eq!(ids(&groups[0], group_of(&parts[0], 2)), [48, 64]);
    assert_eq!(regroup.added, 0, "[48, 64] is the table's own group");
}
