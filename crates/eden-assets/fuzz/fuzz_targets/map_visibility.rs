#![no_main]

use eden_assets::map::{OccludersChunk, SightChunk, VisDataChunk, VisGrid};
use libfuzzer_sys::fuzz_target;

// The three visibility chunks — `Sight`, `VisData` and `Occluders` — behind a
// selector byte, so each keeps its own corpus entries instead of competing for
// executions against two magics that cannot match.
//
// `Sight` is the substantial one: three size-framed blobs decoded into six
// parallel arenas, with k-d nodes, hull lists and hulls each naming a
// `(start, len)` run of an arena that is *not* the one they live in. The
// module states those runs are validated at parse and that `instances_of`,
// `hulls_of` and `planes_of` therefore never truncate — the empty slice stands
// only for a node belonging to some other chunk. That is asserted here by
// re-deriving each run's length from its owner's own count.
//
// `VisData` is the one parser in the crate whose bound is **not in the chunk**:
// the grid comes from the map's terrain, so it is taken from the input here
// rather than fixed, and both the in-grid and the off-grid arms of `cell` are
// exercised.
// and both the in-grid and the off-grid arms of `cell` are exercised.
fuzz_target!(|data: &[u8]| {
    let Some((&selector, rest)) = data.split_first() else {
        return;
    };

    match selector & 3 {
        0 | 3 => sight(rest),
        1 => vis_data(rest),
        _ => occluders(rest),
    }
});

fn sight(data: &[u8]) {
    let Ok(chunk) = SightChunk::parse(data) else {
        return;
    };

    assert!(chunk.consumed_bytes <= data.len());

    for node in &chunk.nodes {
        // "The range was validated at parse, so this never returns `None`."
        let run = chunk.instances_of(node);
        assert_eq!(
            run.len(),
            node.instance_count() as usize,
            "k-d node run truncated"
        );
        // "instance indices into `SightChunk::instances`, each range-checked
        // at parse".
        for &index in run {
            assert!(
                (index as usize) < chunk.instances.len(),
                "instance index {index} of {}",
                chunk.instances.len()
            );
        }
        for child in [node.low_child(), node.high_child()].into_iter().flatten() {
            assert!(
                (child as usize) < chunk.nodes.len(),
                "child {child} of {}",
                chunk.nodes.len()
            );
        }
    }

    assert_eq!(chunk.root().is_some(), !chunk.nodes.is_empty());

    for list in &chunk.hull_lists {
        let run = chunk.hulls_of(list);
        assert_eq!(run.len(), list.hull_count() as usize, "hull run truncated");
        for &index in run {
            assert!(
                (index as usize) < chunk.hulls.len(),
                "hull index {index} of {}",
                chunk.hulls.len()
            );
        }
    }

    for hull in &chunk.hulls {
        // No count accessor, so this is a totality check rather than an
        // equality: it must not panic and must stay inside the arena.
        let planes = chunk.planes_of(hull);
        assert!(planes.len() <= chunk.planes.len());
    }
}

fn vis_data(data: &[u8]) {
    // The grid is not in the chunk. Take it from the input so both the
    // rejected and the accepted shapes are reachable, and so a chunk can be
    // parsed against a grid that does not belong to it.
    let Some((dims, payload)) = data.split_at_checked(4) else {
        return;
    };
    let width = u32::from(u16::from_le_bytes([dims[0], dims[1]]));
    let height = u32::from(u16::from_le_bytes([dims[2], dims[3]]));

    let Ok(grid) = VisGrid::new(width, height) else {
        return;
    };
    let Ok(chunk) = VisDataChunk::parse(payload, grid) else {
        return;
    };

    assert_eq!(chunk.grid().cell_count(), (width as usize) * (height as usize));
    assert!(chunk.blob().len() >= chunk.grid().table_len());
    assert!(chunk.cells_with_data() as usize <= chunk.grid().cell_count());
    assert!(chunk.slack() <= chunk.blob().len());

    // Every cell of the grid, plus the first coordinate off each axis. The
    // grid is capped at 1024 cells, so this is exhaustive and still cheap.
    let mut with_data = 0_u32;
    for y in 0..height {
        for x in 0..width {
            let offset = chunk
                .cell_offset(x, y)
                .expect("an in-grid coordinate must not be refused");
            let cell = chunk
                .cell(x, y)
                .expect("parse decoded every cell, so this cannot fail");
            assert_eq!(offset.is_some(), cell.is_some());
            if let Some(cell) = cell {
                with_data = with_data.saturating_add(1);
                // A sample of `0` means "no value", so a `None` here is a
                // fact about the tile; what must hold is that the accessor
                // agrees with the array and refuses index 256.
                for i in 0..cell.samples.len() {
                    assert_eq!(cell.height(i).is_some(), cell.samples[i] != 0);
                }
                assert!(cell.height(256).is_none(), "sample 256 must not resolve");
                assert!(cell.height(usize::MAX).is_none());
            }
        }
    }
    assert_eq!(with_data, chunk.cells_with_data());

    // Off the grid on either axis must be refused, not wrapped onto a row.
    assert!(chunk.cell_offset(width, 0).is_err());
    assert!(chunk.cell_offset(0, height).is_err());
    assert!(chunk.cell(u32::MAX, u32::MAX).is_err());
}

fn occluders(data: &[u8]) {
    let Ok(chunk) = OccludersChunk::parse(data) else {
        return;
    };

    assert!(chunk.consumed_bytes <= data.len());
    for occluder in &chunk.occluders {
        // "never returns the empty slice for an occluder of this chunk that
        // has vertices".
        let vertices = chunk.vertices_of(occluder);
        assert_eq!(
            vertices.len(),
            occluder.vertex_count() as usize,
            "occluder vertex run truncated"
        );
    }
}
