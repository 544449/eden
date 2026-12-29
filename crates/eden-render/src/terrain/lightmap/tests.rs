#![allow(
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::integer_division,
    clippy::naive_bytecount,
    clippy::useless_vec,
    reason = "test fixtures over constants this module defines"
)]

use super::{
    CHUNK_CELLS, CHUNK_CORNERS, CORNER_BYTES_PER_CHUNK, ChunkBake, LightmapArray, LightmapPlate,
    MAX_LEVEL, SHADOW_BYTES_PER_CHUNK, SHADOWED_FILL, bake_chunk, bake_map, texels_per_cell,
};

/// All corners `value`, nothing shadowed.
fn uniform(value: u8) -> (Vec<u8>, Vec<u8>) {
    (
        vec![value; CORNER_BYTES_PER_CHUNK],
        vec![0_u8; SHADOW_BYTES_PER_CHUNK],
    )
}

fn bake(corners: &[u8], shadow: &[u8]) -> LightmapPlate {
    bake_chunk(corners, shadow).expect("a well-formed chunk")
}

/// **A property of the arithmetic rather than of a picture.**
///
/// A cell whose four corners are all `c` must interpolate to `c` at every
/// one of its 64 texels: both ends and the middle of a byte. It needs no
/// reference plate, so it cannot be satisfied by agreeing with a wrong one.
///
/// Fails on a missing `* 8` or a wrong shift (the value comes back scaled), and
/// an unwritten quadrant (its texels stay at the initialised zero for every `c
/// != 0`).
#[test]
fn a_uniform_cell_round_trips_at_the_ends_and_middle_of_a_byte() {
    for value in [0, 1, 127, 128, 254, u8::MAX] {
        let (corners, shadow) = uniform(value);
        let plate = bake(&corners, &shadow);
        let wrong = plate.texels().iter().filter(|&&t| t != value).count();
        assert_eq!(
            wrong,
            0,
            "value {value}: {wrong} of {} texels are not {value}",
            plate.texels().len()
        );
    }
}

/// A gradient must actually vary, and vary in the right direction.
///
/// A bake that ignored three of its four corners would pass the uniform
/// round trip perfectly. This is the check that is not invariant under
/// that defect: with the intensity rising along `+x` only, every row of
/// the plate must be non-decreasing left to right, and the plate must span
/// the corner range rather than sitting at one value.
#[test]
fn a_gradient_varies_along_the_axis_it_is_given() {
    let mut corners = vec![0_u8; CORNER_BYTES_PER_CHUNK];
    for cy in 0..CHUNK_CORNERS as usize {
        for cx in 0..CHUNK_CORNERS as usize {
            corners[cy * CHUNK_CORNERS as usize + cx] = (cx * 7) as u8;
        }
    }
    let plate = bake(&corners, &vec![0_u8; SHADOW_BYTES_PER_CHUNK]);

    for y in 0..plate.side() {
        for x in 1..plate.side() {
            let (a, b) = (
                plate.texel(x - 1, y).expect("inside"),
                plate.texel(x, y).expect("inside"),
            );
            assert!(b >= a, "row {y} falls at x={x}: {a} then {b}");
        }
    }
    let lo = plate.texels().iter().copied().min().expect("non-empty");
    let hi = plate.texels().iter().copied().max().expect("non-empty");
    assert_eq!(lo, 0, "the near edge is corner 0");
    assert!(hi > 200, "the far edge must reach the far corner, got {hi}");

    // The transposition control: the SAME gradient laid along +y must
    // vary down instead of across. If `d_col` and `d_row` were swapped
    // both of these would still pass individually, so they are asserted
    // as a PAIR -- the plate transposed must equal the other plate.
    let mut down = vec![0_u8; CORNER_BYTES_PER_CHUNK];
    for cy in 0..CHUNK_CORNERS as usize {
        for cx in 0..CHUNK_CORNERS as usize {
            down[cy * CHUNK_CORNERS as usize + cx] = (cy * 7) as u8;
        }
    }
    let other = bake(&down, &vec![0_u8; SHADOW_BYTES_PER_CHUNK]);
    for y in 0..plate.side() {
        for x in 0..plate.side() {
            assert_eq!(
                plate.texel(x, y),
                other.texel(y, x),
                "the two gradients are not transposes at ({x},{y})"
            );
        }
    }
}

/// **The shadow bit order.**
///
/// The bits are most significant first, so setting bit `0x80` of byte 0
/// shadows cell `(0, 0)`. Under the LSB-first reading the same byte would
/// shadow cell `(7, 0)` -- each 8-cell run mirrored. This asserts both:
/// that the intended cell is filled AND that the mirrored one is not, so
/// the test fails under a flip rather than merely passing under the truth.
#[test]
fn the_shadow_bits_are_most_significant_first() {
    let corners = vec![200_u8; CORNER_BYTES_PER_CHUNK];
    let mut shadow = vec![0_u8; SHADOW_BYTES_PER_CHUNK];
    shadow[0] = 0x80;
    let plate = bake(&corners, &shadow);

    // Cell (0,0) occupies texels 0..8 square.
    assert_eq!(plate.texel(0, 0), Some(SHADOWED_FILL));
    assert_eq!(plate.texel(7, 7), Some(SHADOWED_FILL));
    // Cell (1,0) is its neighbour and must be untouched.
    assert_eq!(plate.texel(8, 0), Some(200));
    // Cell (7,0) is where an LSB-first reader would have put the shadow.
    assert_eq!(
        plate.texel(7 * 8, 0),
        Some(200),
        "cell (7,0) is shadowed only under an LSB-first read"
    );

    // And the mirror image: the LAST bit of byte 0, 0x01, must shadow cell
    // (7,0) and NOT cell (0,0).
    let mut shadow = vec![0_u8; SHADOW_BYTES_PER_CHUNK];
    shadow[0] = 0x01;
    let plate = bake(&corners, &shadow);
    assert_eq!(plate.texel(7 * 8, 0), Some(SHADOWED_FILL));
    assert_eq!(plate.texel(0, 0), Some(200));
}

/// The extent guard, and the proof it can fire.
#[test]
fn a_mismatched_chunk_is_refused_rather_than_clamped() {
    let (corners, shadow) = uniform(1);
    assert!(bake_chunk(&corners, &shadow).is_ok());
    // The exact way a caller gets this wrong: the UNBORDERED grid.
    let unbordered = vec![1_u8; (CHUNK_CELLS * CHUNK_CELLS) as usize];
    assert!(bake_chunk(&unbordered, &shadow).is_err());
    assert!(bake_chunk(&corners, &shadow[..127]).is_err());
}

#[test]
fn the_level_table_stops_where_the_client_asserts() {
    assert_eq!(texels_per_cell(0), Some(8));
    assert_eq!(texels_per_cell(MAX_LEVEL), Some(1));
    assert_eq!(texels_per_cell(MAX_LEVEL + 1), None);
}

/// **Rounding is to nearest, at every texel, from all four `+ 4` sites.**
///
/// The fixture's corners are `(100 + 5*cx + 3*cy) % 256`: deltas of 5 and
/// 3 are odd, so the exact planar value at most texels has a fractional
/// part and round-to-nearest and truncation disagree on a large share of
/// them. The wrap at `cx = 32` adds large negative deltas, so both signs
/// of the arithmetic shift are exercised.
///
/// The reference is **not** the client's running sums. It evaluates the
/// two planes as real numbers -- plane A through `c0`, plane B through
/// `c3`, split on the seam [`super::shade_cell_level0`] documents -- and
/// rounds half up with `floor(x + 0.5)`. The two agree only if every
/// accumulator start carries its `+ 4`.
///
/// Fails on a dropped `+ 4` at any of the four sites: `c0 * 8 + 4` (the
/// top-left quadrant), `c3 * 8 + 4` (the bottom-right), and the two `* 4 + 4`
/// bases feeding the straddling quadrants (plane A's and plane B's texels in
/// them respectively). Also a float `lerp` with a truncating cast, which is the
/// defect the module docs warn about.
#[test]
fn a_cell_with_odd_deltas_rounds_to_nearest_at_every_texel() {
    let corner = |cx: usize, cy: usize| ((100 + 5 * cx + 3 * cy) % 256) as u8;
    let mut corners = vec![0_u8; CORNER_BYTES_PER_CHUNK];
    for cy in 0..CHUNK_CORNERS as usize {
        for cx in 0..CHUNK_CORNERS as usize {
            corners[cy * CHUNK_CORNERS as usize + cx] = corner(cx, cy);
        }
    }
    let plate = bake(&corners, &vec![0_u8; SHADOW_BYTES_PER_CHUNK]);

    // Four regions, one per `+ 4` site, each counted separately so a
    // site the fixture never exercises cannot hide behind the others.
    let region = |col: i32, row: i32, plane_b: bool| match (col < 4, row < 4) {
        (true, true) => 0,   // `c0 * 8 + 4`
        (false, false) => 1, // `c3 * 8 + 4`
        _ if !plane_b => 2,  // `(c0 + c1) * 4 + 4`
        _ => 3,              // `(c1 + c3) * 4 + 4`
    };
    let mut wrong = [0_usize; 4];
    let mut rounding_matters = [0_usize; 4];
    for cy in 0..CHUNK_CELLS as usize {
        for cx in 0..CHUNK_CELLS as usize {
            let [c0, c1, c2, c3] = [
                corner(cx, cy),
                corner(cx + 1, cy),
                corner(cx, cy + 1),
                corner(cx + 1, cy + 1),
            ]
            .map(f64::from);
            for row in 0..8_i32 {
                for col in 0..8_i32 {
                    let plane_b = (col >= 4 && row >= 4) || col + row >= 9;
                    let exact = if plane_b {
                        c3 + (f64::from(col - 8) * (c3 - c2) + f64::from(row - 8) * (c3 - c1)) / 8.0
                    } else {
                        c0 + (f64::from(col) * (c1 - c0) + f64::from(row) * (c2 - c0)) / 8.0
                    };
                    let want = (exact + 0.5).floor() as u8;
                    let at = region(col, row, plane_b);
                    if exact.floor() as u8 != want {
                        rounding_matters[at] += 1;
                    }
                    let got = plate
                        .texel((cx * 8) as u32 + col as u32, (cy * 8) as u32 + row as u32)
                        .expect("inside");
                    if got != want {
                        wrong[at] += 1;
                    }
                }
            }
        }
    }
    assert!(
        rounding_matters.iter().all(|&n| n > 0),
        "the fixture must make rounding visible at every site: {rounding_matters:?}"
    );
    assert_eq!(
        wrong, [0; 4],
        "texels off the round-to-nearest reference, per site (c0, c3, base A, \
         base B), where rounding is visible at {rounding_matters:?}"
    );

    // Hand-checked anchors, after the sweep so a failure reports its per-site
    // count first. Row 0 is all plane A; row 7 crosses the seam at column 2.
    // Truncation would give 100,100,101,101,102,103,103,104 and
    // 102,103,103,104,105,105,106,107.
    let row = |y: u32| {
        (0..8)
            .map(|x| plate.texel(x, y).expect("inside"))
            .collect::<Vec<_>>()
    };
    assert_eq!(row(0), [100, 101, 101, 102, 103, 103, 104, 104]);
    assert_eq!(row(7), [103, 103, 104, 105, 105, 106, 106, 107]);
}

/// **The slice for chunk `(cx, cy)` is `cy * chunks_x + cx`.**
///
/// Six chunks, **3 x 2** so a transposition (`cx * chunks_y + cy`) lands
/// on different slices than row-major, each a uniform plate at a distinct
/// value, so a slice is identified by any one of its texels.
///
/// Fails on: Slices laid out reversed, transposed, or shifted by a short slice.
#[test]
fn the_slice_index_follows_the_world_grid() {
    const CHUNKS: [u32; 2] = [3, 2];
    let values = [10_u8, 50, 90, 130, 170, 210];
    let plates: Vec<_> = values.iter().map(|&v| uniform(v)).collect();
    let entries: Vec<_> = plates
        .iter()
        .map(|(corners, shadow)| ChunkBake { corners, shadow })
        .collect();
    let array = bake_map(CHUNKS[0], CHUNKS[1], &entries).expect("a well-formed map");

    assert_eq!(array.chunks(), CHUNKS);
    assert_eq!(array.slice_count(), 6);
    assert_eq!(array.side(), 256);
    assert!(array.slice(6).is_none(), "six slices and no seventh");
    for cy in 0..CHUNKS[1] {
        for cx in 0..CHUNKS[0] {
            let want = values[(cy * CHUNKS[0] + cx) as usize];
            let slice = array.slice(cy * CHUNKS[0] + cx).expect("in range");
            assert!(
                slice.iter().all(|&t| t == want),
                "chunk ({cx}, {cy}) must be slice {} holding {want}, found {}",
                cy * CHUNKS[0] + cx,
                slice[0]
            );
        }
    }
}

/// **The bake stores intensity; the one inversion is `occlusion`.**
///
/// Asserted against **literals**, not [`SHADOWED_FILL`]: every other test
/// here compares against the symbol, so changing its value could not
/// fail them.
///
/// Fails on: `SHADOWED_FILL = 255` (a shadowed cell stored as full light),
/// `fully_lit` holding `0` (every map with no plate inked black), and an
/// `occlusion` that forgets or doubles its `1 - x`.
#[test]
fn a_shadowed_texel_is_the_literal_zero_and_occlusion_is_its_one_inversion() {
    let shadowed = bake(
        &vec![200_u8; CORNER_BYTES_PER_CHUNK],
        &vec![0xFF_u8; SHADOW_BYTES_PER_CHUNK],
    );
    assert!(
        shadowed.texels().iter().all(|&t| t == 0),
        "a shadowed cell stores intensity 0 whatever its corners say"
    );
    assert_eq!(shadowed.occlusion(3, 5), Some(1.0));

    let (corners, shadow) = uniform(255);
    let lit = bake(&corners, &shadow);
    assert_eq!(lit.texel(3, 5), Some(255));
    assert_eq!(lit.occlusion(3, 5), Some(0.0));

    let fallback = LightmapArray::fully_lit();
    assert_eq!(fallback.chunks(), [1, 1]);
    assert_eq!(fallback.slice(0), Some(&[255_u8][..]));
}

/// The two chunk constants must not drift from the texture bake's.
#[test]
fn the_chunk_side_agrees_with_the_texture_bake() {
    assert_eq!(CHUNK_CELLS, crate::terrain::texture::CHUNK_CELLS);
    assert_eq!(
        SHADOW_BYTES_PER_CHUNK,
        (CHUNK_CELLS * CHUNK_CELLS / 8) as usize
    );
    assert_eq!(CHUNK_CORNERS, CHUNK_CELLS + 1);
}

/// One 256-texel slice, `fill(x, y)` per level-0 texel.
fn one_slice(fill: impl Fn(u32, u32) -> u8) -> LightmapArray {
    let mut texels = Vec::with_capacity(256 * 256);
    for y in 0..256 {
        for x in 0..256 {
            texels.push(fill(x, y));
        }
    }
    LightmapArray {
        side: 256,
        chunks: [1, 1],
        texels,
    }
}

/// Chunk origin `(0, 3072)`, `1/3072` a unit, `v` growing toward `-Y`:
/// the placement `map_frame::terrain_plate` hands the shader.
const PLACEMENT: [f32; 4] = [0.0, 3072.0, 1.0 / 3072.0, -1.0 / 3072.0];

/// World point at chunk-local cell coordinates (96 units a cell).
fn at(cell_x: f32, cell_y: f32) -> [f32; 2] {
    [cell_x * 96.0, 3072.0 - cell_y * 96.0]
}

/// The terrain shadow-map query as the client samples it. A shadowed cell
/// (intensity 0) answers `true` at its centre and its lit neighbour `false`;
/// off the plate is `false`.
///
/// **Each of these fails here:** (1) sampling `floor(u * 64)` instead of the
/// client's `floor(u * (64 - 1))` -- cell 31's west tenth then reads cell 31,
/// not cell 30; (2) reading level 0 instead of mip 2 -- a lone dark level-0
/// texel then counts, where the client's truncated 2x2 averages leave it at
/// 191; (3) testing the texel for exactly 0 instead of the DXT5 block's
/// rounding -- intensity 10 beside 0 and 255 then reads lit, where the client's
/// encoder rounds it onto the `255 - 0` endpoint; (4) dropping the
/// block-minimum test -- a texel of 5 in a block whose darkest is 5 then reads
/// shadowed, where its alpha is 250.
#[test]
fn the_terrain_shadow_query_reads_mip_2_through_the_dxt5_block() {
    // Cell (10, 20) shadowed: level-0 texels 80..88 x 160..168.
    let cell = one_slice(|x, y| {
        if (80..88).contains(&x) && (160..168).contains(&y) {
            0
        } else {
            255
        }
    });
    assert!(
        cell.shadow_query(PLACEMENT, at(10.5, 20.5)),
        "the shadowed cell"
    );
    assert!(
        !cell.shadow_query(PLACEMENT, at(11.5, 20.5)),
        "its lit neighbour"
    );
    assert!(
        !cell.shadow_query(PLACEMENT, [-1.0, 100.0]),
        "west of the plate"
    );
    assert!(
        !cell.shadow_query(PLACEMENT, at(0.5, 32.5)),
        "south of the plate"
    );

    // (1) Cell 31 shadowed: at 31.1 cells, floor(0.971875 * 63) = 61
    // reads level-0 244..248, cell 30; at 31.9, 62 reads cell 31.
    let east = one_slice(|x, _| if x >= 248 { 0 } else { 255 });
    assert!(
        !east.shadow_query(PLACEMENT, at(31.1, 5.5)),
        "dims - 1: the client reads cell 30 here"
    );
    assert!(
        east.shadow_query(PLACEMENT, at(31.9, 5.5)),
        "and cell 31 here"
    );

    // (2) One dark level-0 texel: mip 1 is (0 + 3 * 255) >> 2 = 191.
    let speck = one_slice(|x, y| if (x, y) == (84, 164) { 0 } else { 255 });
    assert!(
        !speck.shadow_query(PLACEMENT, at(10.5, 20.5)),
        "mip 2, not level 0"
    );

    // (3) Mip-2 texel 21 (level 0 84..88) at 10, texel 20 at 0, the rest
    // of the block 255: (10 * (0x70000 / 255) + 0x8000) >> 16 = 0.
    let near = one_slice(|x, y| {
        if !(160..176).contains(&y) {
            return 255;
        }
        match x {
            80..84 => 0,
            84..88 => 10,
            _ => 255,
        }
    });
    // u = 21.5 / 63 of the chunk: texel 21.
    let texel_21 = [21.5 / 63.0 * 3072.0, 3072.0 - 40.5 / 63.0 * 3072.0];
    assert!(
        near.shadow_query(PLACEMENT, texel_21),
        "the DXT5 index rounds 10 onto the 255 endpoint"
    );

    // (4) The block's darkest is 5: alpha0 = 250, never 0xFF.
    let dim = one_slice(|x, y| {
        if (80..96).contains(&x) && (160..176).contains(&y) {
            5
        } else {
            255
        }
    });
    assert!(
        !dim.shadow_query(PLACEMENT, at(10.5, 20.5)),
        "a block whose darkest texel is 5 decodes to 250 at best"
    );
}

// Fixtures over 33x33 and 128-byte arrays with known-small indices. The
// exactness is the claim in every assertion here: the bake is integer, so
// an epsilon would let a genuinely wrong rounding term pass, which is the
// one defect the round trip exists to catch.
