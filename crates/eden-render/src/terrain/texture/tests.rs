// Fixture construction over known-small constants: the grid offsets and the
// `MAX_TILE_TYPES` range below are exact by construction, and the checked
// forms the module itself uses would only obscure what the fixture is.
// The UV comparisons are exact ON PURPOSE: both sides are the same
// arithmetic over the same constants, so equality is the claim being made
// and an epsilon would let a genuinely wrong corner pass.
#![allow(
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    clippy::float_cmp
)]

use super::{
    IndexMap, Layer, LayoutError, MAX_TILE_TYPES, Shape, TILE_TEXELS, TerrainSurface,
    TerrainTextureLayout, TileIndex, VariationRng, resolve_variations,
};

#[test]
fn pack_and_unpack_are_exact_inverses_across_every_field_boundary() {
    // Each case sits ON a boundary rather than inside one: the widest
    // slice, the widest priority, the widest variation, and all at once.
    // A layout that overlapped two fields would pass for small values.
    for index in [
        TileIndex::default(),
        TileIndex {
            slice: u16::MAX,
            priority: 0,
            variation: 0,
        },
        TileIndex {
            slice: 0,
            priority: u8::MAX,
            variation: 0,
        },
        TileIndex {
            slice: 0,
            priority: 0,
            variation: 3,
        },
        TileIndex {
            slice: u16::MAX,
            priority: u8::MAX,
            variation: 3,
        },
        TileIndex {
            slice: 0x1234,
            priority: 0x56,
            variation: 2,
        },
    ] {
        assert_eq!(TileIndex::unpack(index.pack()), index, "{index:?}");
    }
}

#[test]
fn the_fields_do_not_overlap_in_the_packed_word() {
    // The inverse test above passes for any injective packing; this pins
    // the actual bit positions, so a re-layout is a deliberate change and
    // not a silent one a shader would then read wrongly.
    let index = TileIndex {
        slice: 0xabcd,
        priority: 0x12,
        variation: 3,
    };
    assert_eq!(index.pack(), 0x0312_abcd);
}

#[test]
fn distinct_tile_types_sharing_a_texture_share_a_slice() {
    // The whole reason the palette deduplicates: uploading one slice per
    // tile type would upload the same 256x256 image twice.
    let layout = TerrainTextureLayout::new(&[70, 71, 70, 72], &[0, 1, 2, 3]).expect("build");
    assert_eq!(layout.slice_count(), 3);
    assert_eq!(layout.slices(), &[70, 71, 72]);
    assert_eq!(layout.tile(0, 0).unwrap().slice, 0);
    assert_eq!(layout.tile(1, 0).unwrap().slice, 1);
    assert_eq!(
        layout.tile(2, 0).unwrap().slice,
        0,
        "tile type 2 names the same texture as tile type 0"
    );
    assert_eq!(layout.tile(3, 0).unwrap().slice, 2);
}

#[test]
fn slice_order_is_first_seen_and_therefore_deterministic() {
    // Ordering by first appearance rather than by id keeps the slice index
    // a function of the map. Ordering by a hash would upload the same map
    // to different slices on different runs.
    let layout = TerrainTextureLayout::new(&[99, 12, 50], &[0, 0, 0]).expect("build");
    assert_eq!(layout.slices(), &[99, 12, 50]);
}

#[test]
fn a_tile_type_the_map_does_not_have_resolves_to_nothing() {
    let layout = TerrainTextureLayout::new(&[70, 71], &[0, 1]).expect("build");
    assert!(layout.tile(0, 0).is_some());
    assert!(layout.tile(1, 0).is_some());
    assert_eq!(layout.tile(2, 0), None, "one past the last tile type");
    assert_eq!(layout.tile(u8::MAX, 0), None);
}

#[test]
fn the_variation_is_masked_to_the_two_bits_the_file_stores() {
    let layout = TerrainTextureLayout::new(&[70], &[0]).expect("build");
    for raw in 0u8..=u8::MAX {
        assert_eq!(layout.tile(0, raw).unwrap().variation, raw & 3);
    }
}

#[test]
fn non_parallel_tables_are_refused_rather_than_zipped_short() {
    // `zip` would silently truncate to the shorter, which is the failure
    // this refuses: a map would render with the wrong priorities and
    // nothing would say so.
    assert_eq!(
        TerrainTextureLayout::new(&[70, 71], &[0]).unwrap_err(),
        LayoutError::MismatchedTables {
            textures: 2,
            priorities: 1
        }
    );
}

#[test]
fn the_tile_type_cap_is_the_largest_valid_value_not_a_safe_one() {
    // 256 is what a u8 cell byte can name, and it must be ACCEPTED; 257
    // must not. A cap set at the retail maximum of 63 would pass a test
    // that only checked that some cap works.
    let textures: Vec<u32> = (0..MAX_TILE_TYPES as u32).collect();
    let priorities = vec![0u8; MAX_TILE_TYPES];
    let layout = TerrainTextureLayout::new(&textures, &priorities).expect("256 is valid");
    assert_eq!(layout.tile_type_count(), MAX_TILE_TYPES);
    assert_eq!(layout.slice_count(), MAX_TILE_TYPES);

    let textures: Vec<u32> = (0..=MAX_TILE_TYPES as u32).collect();
    let priorities = vec![0u8; MAX_TILE_TYPES + 1];
    assert_eq!(
        TerrainTextureLayout::new(&textures, &priorities).unwrap_err(),
        LayoutError::TooManyTileTypes {
            count: MAX_TILE_TYPES + 1
        }
    );
}

#[test]
fn the_index_map_is_row_major_and_a_non_square_grid_proves_it() {
    // Deliberately 4x2, not square. A transposition is invisible on a
    // square grid, and many retail maps are square -- so a square fixture would
    // hide it.
    let layout = TerrainTextureLayout::new(&[70, 71, 72], &[9, 8, 7]).expect("build");
    // The two cells compared below must DIFFER, or the test proves nothing.
    let tiles = [0u8, 1, 2, 0, 2, 0, 1, 1];
    let variations = [0u8, 1, 2, 3, 3, 2, 1, 0];
    let map = layout
        .index_map(&tiles, &variations, 4, 2)
        .expect("index map");

    assert_eq!(map.width(), 4);
    assert_eq!(map.height(), 2);
    assert_eq!(map.words().len(), 8);
    assert_eq!(map.out_of_range(), 0);

    // Row 0 then row 1, so (1, 1) is index 1 * 4 + 1 == 5: tile type 0
    // (slice 0, priority 9) with variation 2.
    let at = map.get(1, 1).expect("in range");
    assert_eq!(at.slice, 0, "tiles[5] is tile type 0 -> slice 0");
    assert_eq!(at.priority, 9);
    assert_eq!(at.variation, 2);

    // Indexing agrees with the flat word order, for every cell.
    for y in 0..2 {
        for x in 0..4 {
            let offset = (y * 4 + x) as usize;
            assert_eq!(
                map.get(x, y).map(TileIndex::pack),
                Some(map.words()[offset]),
                "({x}, {y}) must be word {offset}"
            );
        }
    }

    // The transposed read must NOT agree, or the test proves nothing.
    let transposed = map.get(1, 0).expect("in range");
    assert_ne!(
        (at.slice, at.variation),
        (transposed.slice, transposed.variation),
        "the fixture must distinguish (1,1) from (1,0) or it cannot detect \
         a transposition"
    );
}

#[test]
fn out_of_range_cells_are_counted_and_the_map_still_builds() {
    let layout = TerrainTextureLayout::new(&[70], &[0]).expect("build");
    let tiles = [0u8, 5, 0, 9];
    let variations = [0u8; 4];
    let map = layout.index_map(&tiles, &variations, 4, 1).expect("build");
    assert_eq!(map.out_of_range(), 2);
    assert_eq!(map.get(1, 0), Some(TileIndex::default()));
    assert_eq!(map.get(0, 0).unwrap().slice, 0);
}

#[test]
fn a_grid_whose_inputs_do_not_match_its_dimensions_is_refused() {
    let layout = TerrainTextureLayout::new(&[70], &[0]).expect("build");
    assert_eq!(
        layout.index_map(&[0, 0, 0], &[0, 0, 0], 2, 2).unwrap_err(),
        LayoutError::WrongGridLength {
            what: "tiles",
            found: 3,
            expected: 4
        }
    );
    assert_eq!(
        layout.index_map(&[0, 0, 0, 0], &[0, 0], 2, 2).unwrap_err(),
        LayoutError::WrongGridLength {
            what: "variations",
            found: 2,
            expected: 4
        }
    );
}

#[test]
fn a_one_cell_grid_and_an_empty_palette_are_both_handled() {
    // The degenerate shapes a hand-written fixture never has.
    let layout = TerrainTextureLayout::new(&[70], &[3]).expect("build");
    let map = layout.index_map(&[0], &[2], 1, 1).expect("1x1");
    assert_eq!(map.words().len(), 1);
    assert_eq!(map.get(0, 0).unwrap().priority, 3);
    assert_eq!(map.get(1, 0), None);
    assert_eq!(map.get(0, 1), None);

    let empty = TerrainTextureLayout::new(&[], &[]).expect("an empty palette is valid");
    assert!(empty.is_empty());
    assert_eq!(empty.slice_count(), 0);
    let map = empty.index_map(&[], &[], 0, 0).expect("0x0");
    assert_eq!(map.words(), []);
}

#[test]
fn the_generator_reproduces_the_clients_own_sequence() {
    // Reference values fixed in advance, not read back out of this
    // implementation. Chunk (0, 0) seeds to zero, which starts at 123,459,876:
    // its first draw is that state's successor.
    for (cx, cy, expected) in [
        (
            0,
            0,
            [264_553_971_u32, 1_346_969_079, 182_032_190, 1_520_243_613],
        ),
        (
            5,
            3,
            [785_200_564, 1_477_538_941, 55_336_847, 1_842_768_316],
        ),
    ] {
        let mut rng = VariationRng::for_chunk(cx, cy);
        for (i, want) in expected.into_iter().enumerate() {
            assert_eq!(rng.next_u32(), want, "draw {i} of chunk ({cx}, {cy})");
        }
    }

    let mut rng = VariationRng::for_chunk(1, 0);
    let expected: [u32; 3] = [0x3c8f_0001, 0x57e2_15c4, 0x1f46_99f2];
    for (i, want) in expected.into_iter().enumerate() {
        assert_eq!(rng.next_u32(), want, "draw {i} of chunk (1, 0)");
    }
}

#[test]
fn every_draw_is_a_quadrant_and_the_seed_is_per_chunk() {
    for (cx, cy, want) in [
        (1u32, 0u32, [1u8, 0, 2, 0, 3, 3]),
        (0, 1, [3, 2, 2, 1, 2, 2]),
    ] {
        let mut rng = VariationRng::for_chunk(cx, cy);
        let got: Vec<u8> = (0..6).map(|_| rng.next_variation()).collect();
        assert_eq!(got, want.to_vec(), "chunk ({cx}, {cy})");
        assert!(got.iter().all(|&v| v < 4));
    }

    // `(cx << 16) ^ cy` must actually separate neighbours, or a whole map
    // gets one sequence and the tiling repeats chunk to chunk.
    assert_ne!(VariationRng::for_chunk(0, 0), VariationRng::for_chunk(1, 0));
    assert_ne!(VariationRng::for_chunk(0, 0), VariationRng::for_chunk(0, 1));
}

#[test]
fn a_zero_code_is_randomised_and_a_non_zero_code_is_kept() {
    // The defect this exists to prevent: treating 0 as quadrant 0 freezes
    // almost the whole world onto one quadrant.
    let raw = vec![0u8; 64];
    let resolved = resolve_variations(&raw, 8, 8).expect("8x8");
    assert_eq!(resolved.len(), 64);
    assert!(
        resolved.iter().any(|&v| v != 0),
        "an all-zero `VariationMap` must NOT resolve to all-zero -- that is the frozen-quadrant defect"
    );
    assert!(resolved.iter().all(|&v| v < 4));

    // A non-zero code is authored data and must survive untouched.
    let mut raw = vec![0u8; 64];
    raw[9] = 2;
    raw[10] = 1;
    let resolved = resolve_variations(&raw, 8, 8).expect("8x8");
    assert_eq!(resolved[9], 2);
    assert_eq!(resolved[10], 1);
}

#[test]
fn a_cells_draw_depends_on_its_position_not_on_its_neighbours_codes() {
    // The client advances once per cell whether or not the cell needed a
    // draw, so authoring a neighbour must not shift this cell's quadrant.
    // A generator advanced only on zero cells would fail exactly here.
    let base = resolve_variations(&[0u8; 64], 8, 8).expect("8x8");

    let mut raw = vec![0u8; 64];
    raw[0] = 3;
    let perturbed = resolve_variations(&raw, 8, 8).expect("8x8");

    for i in 1..64 {
        assert_eq!(
            base[i], perturbed[i],
            "cell {i} moved when cell 0 was authored"
        );
    }
}

#[test]
fn resolution_is_deterministic_and_refuses_a_mismatched_grid() {
    let raw = vec![0u8; 12];
    assert_eq!(
        resolve_variations(&raw, 4, 3),
        resolve_variations(&raw, 4, 3)
    );
    assert_eq!(resolve_variations(&raw, 4, 4), None, "12 cells is not 4x4");
    assert_eq!(resolve_variations(&[], 0, 0), Some(Vec::new()));
}

#[test]
fn a_partial_chunk_still_consumes_a_draw_per_cell_of_the_full_chunk() {
    // The client walks whole 32x32 chunks, so a cell at (0, 1) of a 3-wide
    // grid takes the draw at index 32, not at index 3. Reading the sequence
    // densely instead would misplace every row after the first.
    let resolved = resolve_variations(&[0u8; 6], 3, 2).expect("3x2");
    let mut rng = VariationRng::for_chunk(0, 0);
    let draws: Vec<u8> = (0..64).map(|_| rng.next_variation()).collect();
    assert_eq!(resolved[0], draws[0]);
    assert_eq!(resolved[1], draws[1]);
    assert_eq!(resolved[2], draws[2]);
    assert_eq!(resolved[3], draws[32], "row 1 starts at draw 32, not 3");
    assert_eq!(resolved[4], draws[33]);
    assert_eq!(resolved[5], draws[34]);
}

#[test]
fn the_priority_precondition_is_checkable() {
    let ok = TerrainTextureLayout::new(&[70, 71, 72], &[0, 1, 1]).expect("build");
    assert!(ok.priorities_are_non_decreasing());
    let bad = TerrainTextureLayout::new(&[70, 71, 72], &[2, 1, 0]).expect("build");
    assert!(
        !bad.priorities_are_non_decreasing(),
        "a decreasing tag 4 must be detectable"
    );
}

#[test]
fn index_map_get_is_none_everywhere_outside_the_grid() {
    let layout = TerrainTextureLayout::new(&[70], &[0]).expect("build");
    let map: IndexMap = layout.index_map(&[0; 6], &[0; 6], 3, 2).expect("3x2");
    for (x, y) in [(3, 0), (0, 2), (3, 2), (u32::MAX, 0), (0, u32::MAX)] {
        assert_eq!(map.get(x, y), None, "({x}, {y}) is outside a 3x2 grid");
    }
}

/// A shape, written `q` or `Rq`.
const fn plain(quarter: u8) -> Shape {
    Shape {
        quarter,
        turned: false,
    }
}

const fn turned(quarter: u8) -> Shape {
    Shape {
        quarter,
        turned: true,
    }
}

/// A palette whose tile type `t` is its own slice and has priority
/// `priorities[t]`.
fn palette(priorities: &[u8]) -> TerrainTextureLayout {
    let textures: Vec<u32> = (0..priorities.len() as u32).map(|t| 1000 + t).collect();
    TerrainTextureLayout::new(&textures, priorities).expect("palette")
}

/// One expected layer: tile type, shape, and its corners 0 and 3 in texels
/// of the tile.
type Want = (u8, Shape, [f32; 2], [f32; 2]);

/// The seven test cells.
///
/// Each: the chunk, the draw index in it (`row * 32 + column`), the random
/// number there, the stored variation, the four corners' tile types with
/// their priorities, and the three layers (`None` = unused).
#[allow(clippy::type_complexity, reason = "a test-vector table")]
const CELLS: [((u32, u32), usize, u32, u8, [(u8, u8); 4], [Option<Want>; 3]); 7] = [
    // 1: map 165811, one tile.
    (
        (4, 0),
        41,
        1_779_214_744,
        0,
        [(1, 1), (1, 1), (1, 1), (1, 1)],
        [Some((1, plain(0), [8.5, 8.5], [119.5, 119.5])), None, None],
    ),
    // 2: one corner of a higher tile.
    (
        (4, 0),
        525,
        309_841_923,
        0,
        [(1, 1), (1, 1), (1, 1), (17, 17)],
        [
            Some((1, plain(3), [136.5, 136.5], [247.5, 247.5])),
            Some((17, plain(3), [136.5, 136.5], [247.5, 247.5])),
            None,
        ],
    ),
    // 3: three corners of a higher tile: two shapes.
    (
        (4, 0),
        557,
        1_320_801_565,
        0,
        [(1, 1), (17, 17), (17, 17), (17, 17)],
        [
            Some((1, plain(1), [136.5, 8.5], [247.5, 119.5])),
            Some((17, plain(0), [8.5, 8.5], [119.5, 119.5])),
            Some((17, plain(1), [136.5, 8.5], [247.5, 119.5])),
        ],
    ),
    // 4: three priorities, sorted 0 1 3 2.
    (
        (4, 0),
        729,
        1_918_367_033,
        0,
        [(1, 1), (1, 1), (27, 27), (23, 23)],
        [
            Some((1, plain(1), [136.5, 8.5], [247.5, 119.5])),
            Some((23, plain(3), [136.5, 136.5], [247.5, 247.5])),
            Some((27, turned(1), [247.5, 119.5], [136.5, 8.5])),
        ],
    ),
    // 5: map 325404, types 20 and 21 share priority 20: one group, type 21.
    (
        (2, 3),
        1023,
        776_766_139,
        0,
        [(21, 20), (21, 20), (8, 8), (20, 20)],
        [
            Some((8, plain(3), [136.5, 136.5], [247.5, 247.5])),
            Some((21, turned(0), [119.5, 119.5], [8.5, 8.5])),
            Some((21, plain(3), [136.5, 136.5], [247.5, 247.5])),
        ],
    ),
    // 6: map 292251, sorted 2 0 1 3.
    (
        (6, 0),
        639,
        319_621_262,
        0,
        [(7, 7), (26, 26), (4, 4), (26, 26)],
        [
            Some((4, plain(2), [8.5, 136.5], [119.5, 247.5])),
            Some((7, turned(3), [247.5, 247.5], [136.5, 136.5])),
            Some((26, turned(2), [119.5, 247.5], [8.5, 136.5])),
        ],
    ),
    // 7: map 113021, a stored variation of 3.
    (
        (8, 7),
        776,
        473_398_689,
        3,
        [(12, 12), (12, 12), (19, 19), (15, 15)],
        [
            Some((12, plain(3), [136.5, 136.5], [247.5, 247.5])),
            Some((15, plain(3), [136.5, 136.5], [247.5, 247.5])),
            Some((19, turned(1), [247.5, 119.5], [136.5, 8.5])),
        ],
    ),
];

/// **The seven cells: the random number, the layers and their coordinates
/// inside the tile.** Corners 1 and 2 take one axis of corner 0 and the other
/// of corner 3, turned or not.
#[test]
fn the_seven_cells_choose_the_clients_layers_and_coordinates() {
    for (n, ((cx, cy), draw, random, stored, corners, want)) in CELLS.into_iter().enumerate() {
        let mut rng = VariationRng::for_chunk(cx, cy);
        let got = (0..=draw).map(|_| rng.next_u32()).last();
        assert_eq!(got, Some(random), "case {}: random number", n + 1);
        let variation = if stored == 0 {
            (random & 3) as u8
        } else {
            stored
        };

        let mut priorities = vec![0_u8; 64];
        for (tile, priority) in corners {
            priorities[usize::from(tile)] = priority;
        }
        let layers = palette(&priorities).cell_layers(corners.map(|c| c.0), variation);
        for (slot, (layer, want)) in layers.into_iter().zip(want).enumerate() {
            let case = format!("case {} slot {slot}", n + 1);
            let Some((tile, shape, c0, c3)) = want else {
                assert_eq!(layer, None, "{case}: unused");
                continue;
            };
            let layer = layer.expect(&case);
            assert_eq!(
                (layer.tile, layer.slice, layer.shape),
                (tile, u16::from(tile), shape),
                "{case}"
            );
            let texels = [c0, [c3[0], c0[1]], [c0[0], c3[1]], c3];
            for (corner, texel) in texels.into_iter().enumerate() {
                assert_eq!(
                    layer.shape.corner_texel(corner as u8),
                    texel,
                    "{case} corner {corner}"
                );
                let uv = texel.map(|t| t / TILE_TEXELS);
                assert_eq!(
                    layer.corner_uv(corner as u8),
                    uv,
                    "{case} corner {corner} uv"
                );
            }
        }
    }
}

/// **Two tile types that use the same file keep their own priority.** Types 0
/// and 1 share a slice; type 1 is lower, so it is the base and type 0 lies
/// over it in corner 0 alone (`R3`).
#[test]
fn tile_types_sharing_a_file_keep_their_own_priorities() {
    let layout = TerrainTextureLayout::new(&[70, 70, 71], &[5, 1, 3]).expect("palette");
    let layers = layout.cell_layers([0, 1, 1, 1], 2);
    let base = Layer {
        tile: 1,
        slice: 0,
        shape: plain(2),
    };
    let over = Layer {
        tile: 0,
        slice: 0,
        shape: turned(3),
    };
    assert_eq!(layers, [Some(base), Some(over), None]);
}

/// **Equal priorities are one group, and four priorities keep three slots.**
/// Types 1 and 2 share a priority: one group over corners 1 and 2 (`R1, 1`),
/// drawn with the type of its first corner in sorted order (corner 2, type 1:
/// the sort moved corner 3 ahead of corner 1). A fourth priority's shape is
/// dropped.
#[test]
fn equal_priorities_are_one_layer_and_excess_shapes_are_dropped() {
    let layers = palette(&[0, 4, 4, 9]).cell_layers([0, 2, 1, 0], 0);
    let shapes = layers.map(|l| l.map(|l| (l.tile, l.shape)));
    assert_eq!(
        shapes,
        [
            Some((0, plain(0))),
            Some((1, turned(1))),
            Some((1, plain(1)))
        ]
    );

    let layers = palette(&[0, 1, 2, 3]).cell_layers([0, 1, 2, 3], 1);
    let shapes = layers.map(|l| l.map(|l| (l.tile, l.shape)));
    assert_eq!(
        shapes,
        [
            Some((0, plain(1))),
            Some((1, plain(1))),
            Some((2, turned(1)))
        ]
    );
}

/// **A one-tile surface has no layer above its base**, and an unmapped tile
/// byte reads as tile type 0; with no tile types the cell has no layer.
#[test]
fn unused_layers_are_none() {
    let surface =
        TerrainSurface::new(palette(&[3]), &[0, 0, 7, 0], &[1, 1, 1, 1], 2, 2).expect("surface");
    for (x, y) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
        let layers = surface.layers_at(x, y);
        assert_eq!(layers[0].map(|l| l.tile), Some(0), "({x}, {y})");
        assert_eq!(layers[1..], [None, None], "({x}, {y})");
    }
    assert_eq!(surface.blended_cell_count(), 0);
    assert_eq!(palette(&[]).cell_layers([0; 4], 0), [None; 3]);
}
