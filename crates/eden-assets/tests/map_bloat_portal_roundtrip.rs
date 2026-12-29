//! The `map_bloat` fuzz target's round trip on its known reproducer
//! (trailer `[66, 5]`): a model whose portal material exceeds its points' own
//! materials makes the bloat write a portal naming a plane past the count, and
//! the Path record must still parse back.
//!
//! The model is the fuzz target's: derived from the input's last 8 bytes by
//! the same xorshift (`fuzz/fuzz_targets/map_bloat.rs`).

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::expect_used,
    reason = "the fuzz target's model generator, copied as is"
)]

use eden_assets::map::bloat::{
    BloatLimits, CollisionCylinder, CollisionPoint, ModelCollision, bloat_map,
};
use eden_assets::map::{ChunkTag, MapChunks, PathChunk};

// The committed reproducer. Its extension is not `.bin`, which is git-ignored.
const REPRO: &[u8] = include_bytes!("data/bloat-roundtrip-repro-66_5.fuzz");

/// The fuzz target's model for `seed` (its `next`, `coord`, points and
/// cylinders, in that order).
fn model(seed: &[u8]) -> ModelCollision {
    let mut state = seed.iter().fold(0x9E37_79B9_7F4A_7C15_u64, |a, &b| {
        (a ^ u64::from(b)).wrapping_mul(0x0100_0000_01B3)
    }) | 1;
    let mut next = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    let coord = |r: u64| ((r % 4001) as f32 - 2000.0) * 0.5;
    let points = (0..next() % 25)
        .map(|_| {
            let r = next();
            CollisionPoint {
                material: (r % 4) as u8,
                flags: ((r >> 8) % 0x20) as u8,
                portal: ((r >> 16) % 4) as u8,
                portal_material: ((r >> 24) % 4) as u8,
                position: [coord(next()), coord(next()), coord(next())],
            }
        })
        .collect();
    let cylinders = (0..next() % 4)
        .map(|_| CollisionCylinder {
            kind: (next() % 3) as u32,
            radius: coord(next()).abs(),
            top: coord(next()),
            bottom: coord(next()),
        })
        .collect();
    ModelCollision {
        points,
        cylinders,
        solids: Vec::new(),
    }
}

#[test]
fn a_bloated_portal_past_the_plane_count_parses_back() {
    let limits = BloatLimits {
        max_terrain_cells: 1 << 16,
        max_huffman_symbols: 1024,
        max_path_points: 1 << 12,
        max_zone_cells: 1 << 12,
        max_zone_vertices: 1 << 10,
        max_path_segments: 1 << 12,
        max_obstacle_cells: 1 << 12,
    };
    let (data, seed) = REPRO.split_at(REPRO.len() - 8);
    let model = model(seed);
    let out = bloat_map(data, &mut |_| Some(model.clone()), &limits).expect("the bloat accepts it");
    let chunks = MapChunks::parse(&out.bytes).expect("a bloated map is a container");
    let mut beyond = 0;
    for chunk in chunks
        .by_tag(ChunkTag::Path)
        .filter(|chunk| !chunk.id.is_path_table())
    {
        let parsed = PathChunk::parse(chunk.bytes).expect("the Path record parses back");
        assert_eq!(parsed.consumed_bytes, chunk.bytes.len());
        let planes = parsed.planes.len();
        beyond += parsed
            .planes
            .iter()
            .flat_map(|plane| &plane.portals)
            .filter(|portal| usize::from(portal.neighbour_plane) >= planes)
            .count();
    }
    assert!(
        beyond > 0,
        "the reproducer writes a portal past the plane count"
    );
}
