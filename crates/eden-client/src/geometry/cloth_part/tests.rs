#![allow(
    clippy::expect_used,
    clippy::float_cmp,
    clippy::arithmetic_side_effects,
    reason = "fixtures, whose offsets and values this module writes itself"
)]

use eden_assets::model::cloth_record::ClothRecord;

use super::{STRIDE, UV_AT, UV_LEN, UV_SETS, part};

/// One triangle whose vertices carry `sets` UV sets: set `k` of vertex `i`
/// is `[i, k]`.
fn triangle(sets: u8) -> ClothRecord {
    let uvs = (0..3_u8)
        .flat_map(|i| (0..sets.max(1)).map(move |k| [f32::from(i), f32::from(k)]))
        .collect();
    ClothRecord {
        material_index: 0,
        flags: 0,
        scale: 1.0,
        rigidness: 1,
        transforms: Vec::new(),
        table_b: Vec::new(),
        groups: Vec::new(),
        lock_count: 0,
        positions: vec![[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
        uvs,
        uv_sets: sets,
        indices: vec![0, 1, 2],
        obstacles: Vec::new(),
        soft_locks: Vec::new(),
        constraints: Vec::new(),
        lod: None,
    }
}

/// **A reduced piece's part carries its LOD 1 triangles after LOD 0's, both
/// sides for a double-sided piece, with LOD 2 drawing LOD 1** (the client's far
/// cloth is LOD 1 at both). Fails on the back side's reduced triangles not
/// reversed onto the second vertex block; LOD 2 left at LOD 0.
#[test]
fn a_reduced_piece_has_its_lod_1_window() {
    let mut record = triangle(1);
    record.positions.push([1.0, 1.0, 0.0]);
    record.uvs.push([3.0, 0.0]);
    record.indices = vec![0, 1, 2, 1, 3, 2];
    record.flags = super::CLOTH_DOUBLE_SIDED;
    record.lod = Some(Box::new(eden_assets::model::cloth_record::ClothLod {
        vertex_count: 3,
        indices: vec![0, 1, 2],
        constraints: Vec::new(),
        transitions: vec![([0.0, 1.0, 0.0], [0, 1, 2])],
    }));
    let mut p = part(&record).expect("a part");
    super::add_lod(&mut p, &record);
    let indices: Vec<u16> = p
        .indices
        .as_chunks::<2>()
        .0
        .iter()
        .map(|b| u16::from_le_bytes(*b))
        .collect();
    assert_eq!(&indices[12..], [0, 1, 2, 6, 5, 4]);
    assert_eq!(p.lods, Some([(0, 12), (12, 6), (12, 6)]));
    assert_eq!(p.desc.index_count, 18);
}

/// Vertex `vertex`'s UV set `set` as the part's bytes carry it.
fn uv_of(vertices: &[u8], vertex: usize, set: u16) -> [f32; 2] {
    let at = vertex * usize::from(STRIDE) + usize::from(UV_AT + set * UV_LEN);
    let word = |o: usize| {
        let bytes = vertices.get(at + o..at + o + 4).expect("in the vertex");
        f32::from_le_bytes(bytes.try_into().expect("four bytes"))
    };
    [word(0), word(4)]
}

/// **A cloth part carries all four UV sets, each at its own offset, and a set
/// the piece lacks repeats set 0** (the Lion's Arch sail decal's stage samples
/// set 2, and a program naming a set the vertex lacks is refused whole). Fails
/// on a part that declares set 0 only (the decal's program is refused), or a
/// declared set reads another set's bytes.
#[test]
fn a_cloth_part_carries_four_uv_sets_and_repeats_set_0() {
    let three = part(&triangle(3)).expect("a part");
    let desc = three.desc;
    let offsets = [
        desc.texcoord0_offset,
        desc.texcoord1_offset,
        desc.texcoord2_offset,
        desc.texcoord3_offset,
    ]
    .map(|o| o.map(std::num::NonZeroU16::get));
    assert_eq!(offsets, [0, 1, 2, 3].map(|k| Some(UV_AT + k * UV_LEN)));
    assert_eq!(desc.stride.get(), UV_AT + UV_SETS * UV_LEN);
    assert_eq!(three.vertices.len(), 3 * usize::from(STRIDE));
    assert_eq!(uv_of(&three.vertices, 2, 1), [2.0, 1.0]);
    assert_eq!(uv_of(&three.vertices, 1, 2), [1.0, 2.0]);
    assert_eq!(uv_of(&three.vertices, 1, 3), [1.0, 0.0]);
    let one = part(&triangle(1)).expect("a part");
    for set in 0..UV_SETS {
        assert_eq!(uv_of(&one.vertices, 2, set), [2.0, 0.0]);
    }
}

/// With the cloth off, each vertex takes its own
/// record group's matrix (a locked vertex's skin) and a vertex without one
/// takes the anchor (`palette[0]`), so the rest mesh follows the pose and no
/// vertex goes missing. Fails with identity for every vertex (the pose is
/// lost).
#[test]
fn a_cloth_switched_off_draws_its_rest_mesh_on_the_pose() {
    let shift = |x: f32| {
        [
            [1.0, 0.0, 0.0, x],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
        ]
    };
    let mut record = triangle(1);
    record.groups = vec![1, 2];
    let palette = [shift(10.0), shift(20.0), shift(30.0)];
    let rest = super::rest_palette(&record, &palette);
    assert_eq!(rest, vec![shift(20.0), shift(30.0), shift(10.0)]);
    assert_eq!(super::rest_palette(&record, &[]).len(), 3, "never missing");
}
