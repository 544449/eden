#![no_main]

use eden_assets::map::bloat::{
    BLOAT_STAGE, BloatLimits, CHUNK_ORDER, CollisionCylinder, CollisionPoint, MAP_CONTAINER_TYPE,
    ModelCollision, bloat_map,
};
use eden_assets::map::{ChunkTag, MapChunks, PathChunk};
use libfuzzer_sys::fuzz_target;

// The map download-form transform (`map::bloat`).
//
// A whole stage-1 container goes in, so the driver, the path-table rules and
// every filter are reachable; the heightfield codec is the deep surface (a bit
// reader with wrapping counters, Huffman tables built from input counts), the
// props gatherer the second (every model serves the same three points: a
// mergeable run, a material point and a portal), the zone BSPs the third
// (shuffled edge trees, segment splits), the path rebuild the fourth (the
// terrain flood and trace, the segment BSP and the trapezoid builder, whose
// asserts are typed errors). The limits are small so a declared grid costs at
// most 64K cells, a map at most 4K gathered points, 4K zone bitmap cells and 4K
// segments per path plane per execution.
//
// The property asserted is the transform's contract (and that its Path
// record parses back): whatever is accepted
// comes out as a well-formed map container whose every chunk is at the bloat
// stage, in the client's list order, each base at most once per variant.
fuzz_target!(|data: &[u8]| {
    let limits = BloatLimits {
        max_terrain_cells: 1 << 16,
        max_huffman_symbols: 1024,
        max_path_points: 1 << 12,
        max_zone_cells: 1 << 12,
        max_zone_vertices: 1 << 10,
        max_path_segments: 1 << 12,
        max_obstacle_cells: 1 << 12,
    };
    // The model every prop serves comes from the last 8 input bytes, so the
    // container bytes and the model mutate independently: 0-24 points of any
    // material, flag set and portal, and 0-3 cylinders. A fixed 3-point model
    // never reached the gatherer's merge, material renumbering or the path
    // builder's walls and portals.
    let split = data.len().saturating_sub(8);
    let (data, seed) = data.split_at(split);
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
    let model = ModelCollision {
        points,
        cylinders,
        solids: Vec::new(),
    };
    let Ok(out) = bloat_map(data, &mut |_| Some(model.clone()), &limits) else {
        return;
    };
    let chunks = MapChunks::parse(&out.bytes).expect("a bloated map is a container");
    assert_eq!(chunks.container_type, MAP_CONTAINER_TYPE);
    let mut last = None;
    for chunk in chunks.iter() {
        assert_eq!(chunk.id.stage, BLOAT_STAGE);
        let rank = CHUNK_ORDER
            .iter()
            .position(|&base| base == chunk.id.base.id())
            .expect("only listed bases are written");
        let key = (rank, chunk.id.variant);
        assert!(
            last < Some(key),
            "out of list order: {key:?} after {last:?}"
        );
        last = Some(key);
    }
    // The path record the bloat wrote reads back. The bloat refuses the
    // fast-save sequence word the parser refuses, so every accepted record
    // parses.
    for chunk in chunks
        .by_tag(ChunkTag::Path)
        .filter(|chunk| !chunk.id.is_path_table())
    {
        match PathChunk::parse(chunk.bytes) {
            Ok(parsed) => assert_eq!(parsed.consumed_bytes, chunk.bytes.len()),
            Err(e) => panic!("a bloated Path record does not parse: {e:?}"),
        }
    }
});
