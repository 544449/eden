#![no_main]

use eden_assets::map::TerrainChunk;
use eden_assets::map::terrain::BLOCK_SHADOW_LEN;
use libfuzzer_sys::fuzz_target;

// The `Terrain` chunk (`baseId 2`) — the block-tiled heightmap.
//
// `TerrainChunk` borrows five slices out of the payload (`heights`,
// `tile_types`, `intensity`, `variation`, and the per-block bodies) and hands
// every read out through accessors that resolve the 32x32 block tiling. That
// resolution is the interesting surface: `cell_index` computes a block index,
// an in-block offset and a multiply, and an off-by-one anywhere in it is an
// out-of-bounds read into the borrowed payload. So this target does not stop
// at `parse` — it sweeps the accessors, including the bordered ring, which
// clamps `dim` and `dim + 1` back onto the last real row.
//
// The property asserted is the one the record-size checks exist to guarantee:
// **every in-grid coordinate resolves**. `parse` validates each array's
// declared size against the dimension formula exactly, so a `None` from an
// in-grid coordinate means a size check and an index disagree.
//
// The grid is capped at 2^20 cells, which is too many to sweep per input, so
// the sweep takes the four boundary rows and columns plus a strided interior
// sample — the boundaries being where a tiling bug lands.
fuzz_target!(|data: &[u8]| {
    let Ok(chunk) = TerrainChunk::parse(data) else {
        return;
    };

    let dim_x = chunk.dim_x.get();
    let dim_y = chunk.dim_y.get();
    assert!(dim_x > 0 && dim_y > 0);
    assert_eq!(chunk.blocks.len(), chunk.block_count());
    assert!(chunk.consumed_bytes <= data.len());

    for block in &chunk.blocks {
        assert_eq!(block.shadow.len(), BLOCK_SHADOW_LEN);
    }

    // Keep the sweep proportional to the input rather than to the grid: at
    // most ~4k probes whatever the declared dimensions.
    let stride_x = (dim_x / 32).max(1);
    let stride_y = (dim_y / 32).max(1);

    let xs = probes(dim_x, stride_x);
    let ys = probes(dim_y, stride_y);

    for &y in &ys {
        for &x in &xs {
            let inside = x < dim_x && y < dim_y;

            // In-grid reads must all resolve; outside the grid all four must
            // refuse rather than wrap onto another row.
            assert_eq!(chunk.height(x, y).is_some(), inside, "height {x},{y}");
            assert_eq!(chunk.tile_type(x, y).is_some(), inside, "tile {x},{y}");
            assert_eq!(chunk.intensity(x, y).is_some(), inside, "intensity {x},{y}");
            assert_eq!(chunk.variation(x, y).is_some(), inside, "variation {x},{y}");

            if let Some(code) = chunk.variation(x, y) {
                assert!(code <= 3, "variation code {code} is not 2 bits");
            }

            // The constructed ring: one row and one column past the file,
            // reproduced by clamping. `x <= dim_x` must resolve; `dim_x + 1`
            // must not.
            let bordered = x <= dim_x && y <= dim_y;
            assert_eq!(
                chunk.height_bordered(x, y).is_some(),
                bordered,
                "height_bordered {x},{y}"
            );
            assert_eq!(
                chunk.tile_type_bordered(x, y).is_some(),
                bordered,
                "tile_type_bordered {x},{y}"
            );
            assert_eq!(
                chunk.intensity_bordered(x, y).is_some(),
                bordered,
                "intensity_bordered {x},{y}"
            );

            // The format's one genuine index hazard: the tile-type byte is
            // attacker-controlled and indexes the two per-tile-type tables.
            // It must resolve or refuse, never read past them.
            if let Some(tile) = chunk.tile_type(x, y) {
                let in_table = usize::from(tile) < chunk.tile_type_count();
                assert_eq!(chunk.blend_priority(tile).is_some(), in_table);
                assert_eq!(chunk.tile_flags(tile).is_some(), in_table);
                assert_eq!(chunk.tile_flags_at(x, y).is_some(), in_table);
            }
        }
    }

    // Every tile-type index is reachable from a `u8`, so the tables' own
    // bounds are cheap to sweep exhaustively.
    for index in 0..=u8::MAX {
        let expected = usize::from(index) < chunk.tile_type_count();
        assert_eq!(chunk.blend_priority(index).is_some(), expected);
        assert_eq!(chunk.tile_flags(index).is_some(), expected);
    }
});

/// Boundary coordinates plus a strided interior sample, deduplicated.
fn probes(dim: u32, stride: u32) -> Vec<u32> {
    let mut out = vec![0, dim.saturating_sub(1), dim, dim.saturating_add(1)];
    let mut x = 0;
    while x < dim {
        out.push(x);
        x = x.saturating_add(stride);
    }
    out.sort_unstable();
    out.dedup();
    out
}
