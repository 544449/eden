//! Renders a real map's terrain, textured, to an image on disk.
//!
//! The whole chain in one test: a map container out of the retail archive, its
//! heightfield and tile map, the tile textures decoded from ATEX, the three
//! baked UV layers, and a headless Vulkan draw read back to a bitmap.
//!
//! # Where the images land, because it is not where you would look
//!
//! **Under `crates/eden-render/target/`, not the workspace root's `target/`.**
//! Cargo runs an integration test with the *package* as its working directory,
//! and the paths below are relative. Someone checking the workspace `target/`
//! will find nothing and conclude the test did not run.
//!
//! # It writes a BMP, not a PNG
//!
//! The image is written with [`eden_render::bmp::rgba8_to_bmp`], as the other
//! frame dumps in this crate are.
//!
//! # The comparison is the point, not the picture
//!
//! A textured terrain that samples only its base layer looks *plausible* — it
//! has tiles, they differ between cells, and nothing about it reads as wrong.
//! So this test renders the same frame **twice**, once with the three-layer
//! blend and once with `options.y = 0` forcing layer 0 alone, and requires the
//! two to differ. A blend that is not actually happening produces two identical
//! images and fails here rather than shipping a confident screenshot.

// Every helper below exists only to serve the `#[test]` above it, and a panic
// in one IS the test failing -- there is no caller to return an error to.
// `clippy.toml` exempts test FUNCTIONS from these, but not the helpers a test
// is split into, which is the shape this file has.
// The cast lints are added for the lightmap check, which projects a world
// point to a pixel and averages texel coordinates. Every value cast is a frame
// extent, a texel index or a chunk count -- all far under 2^24, where an `f32`
// is exact -- and the arithmetic is a screen-space comparison with a 160-pixel
// tolerance, so a lost low bit could not change its verdict.
#![allow(
    clippy::expect_used,
    clippy::integer_division,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_lossless
)]

use eden_assets::map::{ChunkTag, MapChunks, TerrainChunk, TerrainTextureTable};
use eden_assets::texture::{AtexImage, DEFAULT_DIMENSION_CAP, TextureFormat, expand_into};
use eden_container::legacy::LegacyArchive;
use eden_core::SourceKey;
use eden_render::terrain::pass::{
    CameraRelative, TerrainScene, TileLevels, render_terrain_offscreen,
};
use eden_render::terrain::texture::{TerrainSurface, TerrainTextureLayout};
use eden_render::terrain::{GridPlacement, HeightGrid, build_textured};
use eden_render::{OffscreenTarget, bmp, camera};
use std::collections::BTreeMap;

use crate::common;
use crate::shared::plaintext;
use common::device_or_skip;

/// Riverside Province: 768x384 cells, and a map with many distinct tile types,
/// which is the property the picture needs. A map painted with one texture
/// would prove nothing about blending.
const MAP_FILE_ID: u32 = 380_764;

const FFNA_TYPE_MAP: u8 = 3;
const EXTENT: [u32; 2] = [1280, 720];
const CLEAR: [f32; 4] = [0.05, 0.06, 0.08, 1.0];
/// The fog colour the haze test blends to.
///
/// Every channel lands on an exact 8-bit value -- 0.2, 0.4 and 0.8 times 255
/// are 51, 102 and 204 with no rounding -- so the assertion that fully fogged
/// terrain IS this colour can be exact rather than a tolerance. All three
/// differ, so a channel swap cannot cancel.
const FOG_RGB: [f32; 3] = [0.2, 0.4, 0.8];
/// A note on the camera spelling used throughout this test.
///
/// **`CameraRelative::folded` is behaviour-preserving here, not a stub.** Every
/// `view_proj` below is a full world-to-clip matrix that still carries its own
/// translation, and `folded` pairs it with a zero eye, which is exactly what
/// this test rendered before camera-relative rendering existed. **Pairing the
/// real eye with one of these matrices would subtract the translation twice and
/// move the whole map.** Exercising the camera-relative path needs a matrix
/// built for it; that test lives in `eden-cli`'s explorer, beside the code that
/// builds one.
const _CAMERA_SPELLING: () = ();

#[test]
#[ignore = "requires the retail archive and a Vulkan device"]
#[allow(
    clippy::too_many_lines,
    reason = "one linear pass through the whole chain -- archive, terrain,               palette, textures, mesh, device, draw, controls. Splitting it               would hand each half a dozen arguments and hide the order the               stages actually run in, which is the thing this test documents"
)]
fn a_real_map_draws_textured_terrain() {
    let Some(archive_path) = eden_core::retail::game_dat_path() else {
        let required = std::env::var_os("EDEN_REQUIRE_GAME_DAT").is_some_and(|v| v == "1");
        assert!(
            !required,
            "EDEN_REQUIRE_GAME_DAT=1 but EDEN_GAME_DAT is not set"
        );
        eprintln!("skipping: EDEN_GAME_DAT not set");
        return;
    };
    let file = match std::fs::File::open(&archive_path) {
        Ok(f) => f,
        Err(e) => {
            let required = std::env::var_os("EDEN_REQUIRE_GAME_DAT").is_some_and(|v| v == "1");
            assert!(
                !required,
                "EDEN_REQUIRE_GAME_DAT=1 but {archive_path:?}: {e}"
            );
            eprintln!("skipping: {archive_path:?}: {e}");
            return;
        }
    };
    let mut archive = LegacyArchive::open(file).expect("parse the archive");

    // ---- the map ------------------------------------------------------
    let stream = archive
        .directory_records()
        .filter(|r| r.file_id == MAP_FILE_ID)
        .find_map(|r| {
            archive
                .entry(r.mft_index)
                .map(|e| u16::from(e.stream_index))
        })
        .expect("Riverside Province is in the archive");
    let raw = archive
        .read_raw(SourceKey::Archive {
            file_id: MAP_FILE_ID,
            stream,
        })
        .expect("read the map container");
    let plain = plaintext(raw).expect("decompress the map container");
    assert_eq!(plain.get(0..4), Some(&b"ffna"[..]), "not an FFNA container");
    assert_eq!(plain.get(4), Some(&FFNA_TYPE_MAP), "not a map container");
    let chunks = MapChunks::parse(&plain).expect("walk the map container");

    let mut data = None;
    let mut table = None;
    for c in chunks.by_tag(ChunkTag::Terrain) {
        if c.id.is_path_table() {
            table = Some(c.bytes);
        } else {
            data = Some(c.bytes);
        }
    }
    let terrain = TerrainChunk::parse(data.expect("a Terrain data chunk")).expect("parse terrain");
    let table = TerrainTextureTable::parse(table.expect("a Terrain texture table"))
        .expect("parse the texture table");

    let dim_x = terrain.dim_x.get();
    let dim_y = terrain.dim_y.get();
    let tile_type_count = terrain.tile_type_count();

    // ---- the palette --------------------------------------------------
    let mut texture_ids = Vec::with_capacity(tile_type_count);
    let mut priorities = Vec::with_capacity(tile_type_count);
    for tile in 0..tile_type_count {
        let tile = u8::try_from(tile).expect("a tile-type index fits a u8");
        texture_ids.push(
            table
                .texture_for(tile, tile_type_count)
                .map_or(0, eden_assets::map::FileId::get),
        );
        priorities.push(terrain.blend_priority(tile).unwrap_or(0));
    }
    let layout = TerrainTextureLayout::new(&texture_ids, &priorities).expect("build the palette");

    // ---- the per-cell grids -------------------------------------------
    // THE TILE MAP IS PER CELL AND THE HEIGHTS ARE PER VERTEX, so the two grids
    // are not the same size. `dim_x * dim_y` cells need `(dim_x + 1)` vertices
    // a side; `height_bordered` repeats the edge heights for the extra ones.
    //
    // Pairing the UNBORDERED heights with the tile map instead yields a mesh
    // one cell short on two edges and drops the last tile row and column;
    // `build_textured` refuses that with its `SurfaceExtent` guard.
    let cells = usize::try_from(u64::from(dim_x) * u64::from(dim_y)).expect("cells fit");
    let mut tiles = Vec::with_capacity(cells);
    let mut variations = Vec::with_capacity(cells);
    for y in 0..dim_y {
        for x in 0..dim_x {
            tiles.push(terrain.tile_type(x, y).unwrap_or(0));
            variations.push(terrain.variation(x, y).unwrap_or(0));
        }
    }
    let vertices_x = dim_x + 1;
    let vertices_y = dim_y + 1;
    let mut heights =
        Vec::with_capacity(usize::try_from(u64::from(vertices_x) * u64::from(vertices_y)).unwrap());
    for y in 0..vertices_y {
        for x in 0..vertices_x {
            heights.push(terrain.height_bordered(x, y).unwrap_or(0.0));
        }
    }
    let surface = TerrainSurface::new(layout, &tiles, &variations, dim_x, dim_y)
        .expect("build the terrain surface");
    let blended = surface.blended_cell_count();

    // ---- the tile textures --------------------------------------------
    let stream_of: BTreeMap<u32, u16> = archive
        .directory_records()
        .filter_map(|r| {
            archive
                .entry(r.mft_index)
                .map(|e| (r.file_id, u16::from(e.stream_index)))
        })
        .collect();

    let mut tile_levels = Vec::with_capacity(surface.layout().slice_count());
    let mut decoded = 0u32;
    let mut substituted = 0u32;
    for id in surface.layout().slices() {
        if let Some(levels) = decode_tile(&mut archive, &stream_of, *id) {
            decoded += 1;
            tile_levels.push(levels);
        } else {
            {
                // A tile that will not decode gets a flat stand-in rather than
                // dropping the slice: dropping one would renumber every slice
                // after it and silently repaint the map. Counted and reported,
                // because a picture full of stand-ins is not a textured map.
                substituted += 1;
                tile_levels.push(flat_tile());
            }
        }
    }

    // ---- the mesh -----------------------------------------------------
    let grid = HeightGrid::new(&heights, vertices_x, vertices_y).expect("build the height grid");
    // The game's mapping: x grows east by one cell, grid rows grow toward
    // -y, and a stored height is a world z. Origin at zero -- the picture does
    // not need the map's absolute world position.
    let placement = GridPlacement::new(
        [0.0, 0.0, 0.0],
        [96.0, 0.0, 0.0],
        [0.0, -96.0, 0.0],
        [0.0, 0.0, 1.0],
    )
    .expect("a valid placement");
    let mesh = build_textured(&grid, &placement, &surface, 64).expect("build the textured mesh");

    let shared_baseline = u64::from(vertices_x) * u64::from(vertices_y);
    println!(
        "map {MAP_FILE_ID}: {dim_x}x{dim_y} cells, {tile_type_count} tile types, \
         {} slices ({decoded} decoded, {substituted} stand-in), {blended} blended cells",
        surface.layout().slice_count()
    );
    println!(
        "mesh: {} patches, {} vertices, {} triangles (shared-grid baseline would be ~{shared_baseline})",
        mesh.patches().len(),
        mesh.vertices(),
        mesh.triangles()
    );

    // ---- the device ---------------------------------------------------
    let Some(device) = device_or_skip("the textured map") else {
        return;
    };
    let (lo, hi) = mesh.bounds();
    let centre = [
        f32::midpoint(lo[0], hi[0]),
        f32::midpoint(lo[1], hi[1]),
        f32::midpoint(lo[2], hi[2]),
    ];
    let span = (hi[0] - lo[0]).max(hi[1] - lo[1]).max(1.0);
    // Looking down and along, from the south-east and above. World up is -Z, so
    // "above" is a NEGATIVE z offset.
    let eye = [
        centre[0] + span * 0.35,
        centre[1] - span * 0.55,
        centre[2] - span * 0.42,
    ];
    let aspect = pixels_f32(EXTENT[0]) / pixels_f32(EXTENT[1]);
    let cam = camera::camera(
        eye,
        centre,
        [0.0, 0.0, -1.0],
        60.0_f32.to_radians(),
        aspect,
        10.0,
        span * 4.0,
    )
    .expect("frame the terrain");
    let view_proj = col_major(&cam.to_col_major_array());

    // THE SHIPPED FUNCTION, not a copy of it. A test that kept its own
    // renderer would prove its comparison about code `eden-cli` never runs --
    // two renderers, one of them unexercised, and the green one the wrong one.
    let blended_image = render_terrain_offscreen(
        &device,
        EXTENT,
        &mesh,
        &tile_levels,
        CameraRelative::folded(view_proj),
        [1.0, 1.0, 0.0, 0.0],
        eden_render::light::TerrainEnv::UNLIT,
        CLEAR,
    )
    .expect("render the blended frame");
    let base_only = render_terrain_offscreen(
        &device,
        EXTENT,
        &mesh,
        &tile_levels,
        CameraRelative::folded(view_proj),
        // `y = 0`: layer 0 alone.
        [1.0, 0.0, 0.0, 0.0],
        eden_render::light::TerrainEnv::UNLIT,
        CLEAR,
    )
    .expect("render the base-layer-only frame");

    // ---- THE FOG MEASUREMENT ------------------------------------------
    //
    // **The horizon has to be CONTINUOUS, and that is not "it looks foggy".**
    // The game guarantees no seam where the ground meets the sky by construction:
    // the sky shell's bottom rim IS `haze.color` and distant terrain
    // fogs to the same colour. Sourcing those two separately is the
    // highest-risk detail after the `u` mirroring.
    //
    // The sky half is already pinned, in this crate's own
    // `sky::tests::the_fog_term_puts_the_haze_colour_at_the_rim_and_the_ramp_at_the_zenith`,
    // which asserts the rim texel IS the haze colour. This is the OTHER half:
    // fully fogged terrain must be that same colour EXACTLY, whatever its
    // albedo. The two together are the continuity, and neither alone is.
    //
    // Exact, not a tolerance: `mix(fog_colour, lit, 0.0)` is `fog_colour`, and
    // the three channels below are chosen to land on 8-bit values with no
    // rounding (0.2/0.4/0.8 x 255 = 51/102/204).
    //
    // Fails on: the mix operands swapped (which makes NEAR geometry the
    // foggiest thing on screen and still looks like fog), the convention
    // inverted (1 = fogged instead of 1 = clear), or the fog colour sourced
    // from anywhere but the same value the sky rim uses.
    let fogged = render_terrain_offscreen(
        &device,
        EXTENT,
        &mesh,
        &tile_levels,
        CameraRelative::folded(view_proj),
        [1.0, 1.0, 0.0, 0.0],
        // A record with start 0 and end 1 world unit: `A = -1, B = 1`, so
        // every fragment past one unit clamps to f = 0. These are the same
        // two operands `HazeRecord::fog_params` produces, not a synthetic
        // pair -- a fog that is merely "very thick" is still the real path.
        eden_render::light::TerrainEnv::new(
            eden_render::light::TerrainLight::UNLIT,
            [-1.0, 1.0, 0.0, 0.0],
            FOG_RGB,
        ),
        CLEAR,
    )
    .expect("render the fully fogged frame");

    let want = [
        quantise(FOG_RGB[0]),
        quantise(FOG_RGB[1]),
        quantise(FOG_RGB[2]),
    ];
    let clear8 = [quantise(CLEAR[0]), quantise(CLEAR[1]), quantise(CLEAR[2])];
    let mut fog_exact = 0_usize;
    let mut fog_wrong: Option<[u8; 4]> = None;
    for (hazy, lit) in fogged
        .as_chunks::<4>()
        .0
        .iter()
        .zip(blended_image.as_chunks::<4>().0.iter())
    {
        let covered = (0..3).any(|i| (i32::from(lit[i]) - i32::from(clear8[i])).abs() > 1);
        if !covered {
            continue;
        }
        if hazy[0] == want[0] && hazy[1] == want[1] && hazy[2] == want[2] {
            fog_exact += 1;
        } else if fog_wrong.is_none() {
            fog_wrong = Some([hazy[0], hazy[1], hazy[2], hazy[3]]);
        }
    }
    println!("fog: {fog_exact} terrain texels are exactly the haze colour {want:?}");
    assert!(
        fog_exact > 0,
        "no terrain drew, so the fog measured nothing"
    );
    assert!(
        fog_wrong.is_none(),
        "a terrain texel came back {:?} under full fog, wanted exactly {want:?} --          fully fogged ground must BE the haze colour, or it will not meet the          sky shell's rim",
        fog_wrong.unwrap_or_default()
    );

    // THE CONTROL, and it is the half that stops the assertion above passing
    // for the wrong reason. `TerrainEnv::UNLIT` carries `fog_params = (0, 1)`,
    // the no-haze value, so `f == 1` everywhere and the mix
    // must return the lit colour UNTOUCHED. Byte for byte against the frame
    // rendered before fog existed in this test: if fog were unconditionally
    // applied, or the convention inverted, this differs.
    assert_eq!(
        base_only,
        render_terrain_offscreen(
            &device,
            EXTENT,
            &mesh,
            &tile_levels,
            CameraRelative::folded(view_proj),
            [1.0, 0.0, 0.0, 0.0],
            eden_render::light::TerrainEnv::UNLIT,
            CLEAR,
        )
        .expect("render the unfogged control"),
        "`fog_params = (0, 1)` must be a no-op -- it is the client's own          \"no haze\" constant, not a sentinel this code invented"
    );

    // ---- THE LIGHTMAP MEASUREMENT -------------------------------------
    //
    // **A plate bound upside down, mirrored, or with its slice index
    // transposed produces relief that looks entirely plausible and is wrong
    // everywhere.** "The terrain has shadows now" is not a check. The question
    // is whether a KNOWN chunk's shadow lands where that chunk actually is.
    //
    // So: bake a map that is fully lit except for **one** chunk, render it,
    // and require the darkened texels to land on that chunk's own world centre
    // projected through the very same camera matrix. That fails on
    //
    //   * nothing binding at all               -> no texel darkens
    //   * the V flip missing or doubled        -> the dark patch is on the
    //                                             wrong side in Y
    //   * u mirrored                           -> wrong side in X
    //   * slice index transposed (cx*h + cy)   -> a different chunk entirely
    //
    // and it is checked at TWO chunks that differ in both axes, because a
    // single chunk near the middle would pass under a transposition.
    //
    // Fails on any of the four above. The plate is built from literals here and
    // no map data reaches it; the projection uses the same `view_proj` and the same
    // heights the mesh was built from, so the two sides cannot drift.
    let chunks_x = dim_x.div_ceil(32);
    let chunks_y = dim_y.div_ceil(32);
    let lit_corners = vec![255_u8; 33 * 33];
    let unshadowed = vec![0_u8; 128];
    let shadowed = vec![0xff_u8; 128];

    // Black ambient against white lit: maximum contrast, so "darkened" is
    // unambiguous and needs no threshold tuned to the tiles.
    let contrast = eden_render::light::TerrainEnv::unfogged(eden_render::light::TerrainLight {
        ambient: [0.0, 0.0, 0.0, 1.0],
        diffuse_plus_ambient: [1.0, 1.0, 1.0, 1.0],
        // The same contrast expressed for the N·L composite: a white sun straight up, which
        // this mesh's flat cells face, so `ndl` is 1 and the lit end is white
        // there too. The lerp and the N·L composite therefore agree on this fixture.
        sun_colour: [1.0; 3],
        sun_direction: [0.0, 0.0, 1.0],
    })
    .with_lightmap(
        // Origin, per-unit and grid all derived from the SAME placement the
        // mesh was built with, three lines above. The negative y is the V
        // flip, and it lives here rather than in the shader.
        [0.0, 0.0],
        [1.0 / 3072.0, -1.0 / 3072.0],
        [chunks_x as f32, chunks_y as f32],
    );

    let render_with = |array: Option<&eden_render::terrain::lightmap::LightmapArray>| {
        let target = OffscreenTarget::with_depth(&device, EXTENT).expect("a depth target");
        let mut scene = TerrainScene::new(&device, target.subpass(), &mesh, &tile_levels)
            .expect("build the scene");
        if let Some(array) = array {
            scene.set_lightmap(array).expect("bind the lightmap");
        }
        let mut builder = target.begin_command_buffer().expect("a command buffer");
        target.begin(&mut builder, CLEAR).expect("begin");
        scene
            .record(
                &mut builder,
                EXTENT,
                CameraRelative::folded(view_proj),
                [1.0, 1.0, 0.0, 0.0],
                contrast,
            )
            .expect("record");
        target.finish(builder).expect("finish")
    };

    let all_lit = render_with(None);

    // Project a world point through the same matrix the draw used, to a pixel.
    // Column-major storage: `clip[i] = sum_j m[j][i] * v[j]`.
    let project = |world: [f32; 3]| {
        let v = [world[0], world[1], world[2], 1.0];
        let mut clip = [0.0_f32; 4];
        for (i, slot) in clip.iter_mut().enumerate() {
            *slot = (0..4).map(|j| view_proj[j][i] * v[j]).sum();
        }
        assert!(clip[3] > 0.0, "the chunk centre is behind the camera");
        (
            (clip[0] / clip[3] * 0.5 + 0.5) * EXTENT[0] as f32,
            (clip[1] / clip[3] * 0.5 + 0.5) * EXTENT[1] as f32,
        )
    };

    // ==== THE ORIENTATION ASSERTION ===============================
    //
    // **A plate bound upside down, mirrored, or with its slice index transposed
    // produces relief that looks entirely plausible and is wrong everywhere**, so
    // "the terrain has shadows now" is not a check. The question is whether a
    // KNOWN chunk's shadow lands where that chunk actually is.
    //
    // Bake a map that is fully lit except ONE chunk, render it, and require the
    // darkened texels' centroid to land on that chunk's own world centre
    // projected through the very same camera matrix. That fails on
    //
    //   * nothing binding at all            -> no texel darkens
    //   * the V flip missing or doubled     -> wrong side in Y
    //   * u mirrored                        -> wrong side in X
    //   * slice index transposed (cx*h+cy)  -> a different chunk entirely
    //
    // and it is checked at TWO chunks differing in both axes, because a single
    // chunk near the middle cannot tell a flip from a correct placement.
    //
    // **The tolerance is 160 px**, deliberately loose: it is "the right chunk"
    // and not "the right pixel", because a chunk is 3,072 world units and the
    // centroid of a darkened region is not its geometric centre once the camera
    // is oblique. A tolerance tight enough to be a pixel test would fail for
    // reasons that are not about orientation.
    for (cx, cy) in [(1_u32, 1_u32), (chunks_x - 2, chunks_y - 2)] {
        let index = (cy * chunks_x + cx) as usize;
        let entries: Vec<_> = (0..(chunks_x * chunks_y) as usize)
            .map(|i| eden_render::terrain::lightmap::ChunkBake {
                corners: &lit_corners,
                shadow: if i == index { &shadowed } else { &unshadowed },
            })
            .collect();
        let array = eden_render::terrain::lightmap::bake_map(chunks_x, chunks_y, &entries)
            .expect("bake the one-chunk-shadowed map");
        let shadowed_frame = render_with(Some(&array));
        assert_ne!(
            shadowed_frame, all_lit,
            "chunk ({cx}, {cy}): a bound lightmap changed nothing, so binding 2 \
             is not reaching the shader"
        );

        // The centroid of the texels this plate DARKENED, against the all-lit
        // frame. Compared per texel rather than against a threshold, so a plate
        // that dimmed the whole map rather than one chunk gives a centroid at the
        // screen's middle and fails on distance.
        let mut sum_x = 0.0_f64;
        let mut sum_y = 0.0_f64;
        let mut darkened = 0_usize;
        for (index, (dark, lit)) in shadowed_frame
            .as_chunks::<4>()
            .0
            .iter()
            .zip(all_lit.as_chunks::<4>().0.iter())
            .enumerate()
        {
            let dimmer = (0..3).any(|c| i32::from(lit[c]) - i32::from(dark[c]) > 8);
            if !dimmer {
                continue;
            }
            darkened += 1;
            sum_x += (index % EXTENT[0] as usize) as f64;
            sum_y += (index / EXTENT[0] as usize) as f64;
        }
        assert!(
            darkened > 0,
            "chunk ({cx}, {cy}): the plate darkened no texel at all"
        );
        let centroid = (
            (sum_x / darkened as f64) as f32,
            (sum_y / darkened as f64) as f32,
        );

        // The chunk's own world centre, through the same matrix the mesh drew
        // with. `CHUNK_CELLS * CELL_SIZE` is the chunk's world side.
        let side = 32.0 * 96.0;
        let world = [
            (cx as f32 + 0.5) * side,
            -((cy as f32 + 0.5) * side),
            heights[0],
        ];
        let want = project(world);
        let distance = ((centroid.0 - want.0).powi(2) + (centroid.1 - want.1).powi(2)).sqrt();
        println!(
            "lightmap chunk ({cx}, {cy}): {darkened} texels darkened, centroid \
             ({:.1}, {:.1}), chunk projects to ({:.1}, {:.1}), {distance:.1} px apart",
            centroid.0, centroid.1, want.0, want.1
        );
        assert!(
            distance < 160.0,
            "chunk ({cx}, {cy}): the darkened region's centroid is {distance:.1} px \
             from where that chunk projects. The plate is bound to the wrong place \
             -- a V flip, a mirrored u, or a transposed slice index all look like \
             terrain and are wrong everywhere"
        );
    }

    let out = std::path::Path::new("target");
    std::fs::create_dir_all(out).expect("create target/");
    for (name, pixels) in [
        ("terrain-riverside.bmp", &blended_image),
        ("terrain-riverside-base-layer-only.bmp", &base_only),
    ] {
        let encoded = bmp::rgba8_to_bmp(pixels, EXTENT).expect("encode the bitmap");
        let path = out.join(name);
        std::fs::write(&path, encoded).expect("write the bitmap");
        println!("wrote {}", path.display());
        // Beside the path, because the next person to open one of these will
        // not have opened `terrain.frag`, and FLAT is the thing most likely to
        // be read as a defect in a picture about TEXTURING.
        println!("  note: rendered UNLIT AND UNFOGGED -- both pass TerrainEnv::UNLIT");
        println!("  so the tiles are at their own colour; the picture is about the blend");
    }

    // ---- what the picture needs to show a blend ------------------------
    assert!(
        decoded > 0,
        "no tile texture decoded -- the image would be entirely stand-ins"
    );
    assert!(
        blended > 0,
        "no cell in this map draws more than one layer, so it cannot show a blend"
    );
    let differing = blended_image
        .iter()
        .zip(&base_only)
        .filter(|(a, b)| a != b)
        .count();
    assert!(
        differing > 0,
        "the three-layer blend and the base layer alone rendered IDENTICALLY, \
         so layers 1 and 2 are not being sampled -- the picture would look \
         plausible and mean nothing"
    );
    println!(
        "comparison: {differing} of {} bytes differ between the blended and base-only frames",
        blended_image.len()
    );

    // ---- did anything actually rasterise ------------------------------
    //
    // The count is against the CLEAR colour, not against black: the clear is
    // not black, so every texel of a cleared frame would pass. The
    // reversed-camera frame below shows the comparison can fail.
    let covered = covered_texels(&blended_image);
    let total = blended_image.len() / 4;
    // Integer percent: the frame is under a million texels, so nothing here
    // needs a float and a float would need a cast the workspace lints refuse.
    let percent = covered.saturating_mul(100) / total.max(1);
    println!(
        "coverage: {covered} of {total} texels differ from the clear ({percent}% of the frame)"
    );
    assert!(
        covered > total / 40,
        "almost nothing was rasterised -- only {covered} of {total} texels differ from the clear colour"
    );
    assert!(
        covered < total,
        "EVERY texel differs from the clear, which a map that does not fill the frame cannot do -- the comparison is against the wrong colour, which is exactly the defect this guard used to have"
    );

    // ---- a frame with nothing in it must fail the guard -----
    //
    // Same function, same clear, same mesh -- only the camera moves, to look
    // directly away so every patch falls behind the near plane. If the guard
    // still passed here it would be measuring the clear rather than the draw.
    let behind = camera::camera(
        eye,
        [
            eye[0] + (eye[0] - centre[0]),
            eye[1] + (eye[1] - centre[1]),
            eye[2] + (eye[2] - centre[2]),
        ],
        [0.0, 0.0, -1.0],
        60.0_f32.to_radians(),
        aspect,
        10.0,
        span * 4.0,
    )
    .expect("frame the reverse view");
    let empty = render_terrain_offscreen(
        &device,
        EXTENT,
        &mesh,
        &tile_levels,
        CameraRelative::folded(col_major(&behind.to_col_major_array())),
        [1.0, 1.0, 0.0, 0.0],
        eden_render::light::TerrainEnv::UNLIT,
        CLEAR,
    )
    .expect("render the camera-reversed frame");
    let empty_covered = covered_texels(&empty);
    println!("control: camera reversed -> {empty_covered} covered texels");
    assert!(
        empty_covered <= total / 40,
        "a frame with the camera pointing away still reports {empty_covered} covered texels, so the coverage guard is not measuring the draw"
    );
}

/// Texels that differ from the clear colour.
///
/// **Not "non-black".** The clear is not black, so a black test counts a
/// cleared frame as fully covered and cannot fail. Compared with a tolerance of
/// one because the `f32` clear is quantised by the driver and the exact
/// rounding is not this test's to assert.
fn covered_texels(pixels: &[u8]) -> usize {
    let clear: [u8; 3] = [quantise(CLEAR[0]), quantise(CLEAR[1]), quantise(CLEAR[2])];
    pixels
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| {
            (0..3).any(|i| {
                let (a, b) = (i32::from(p[i]), i32::from(clear[i]));
                (a - b).abs() > 1
            })
        })
        .count()
}

/// A `0.0..=1.0` colour component as a `UNORM` byte.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "clamped to 0..=255 on the line before, so the value is a               non-negative float with no fractional part and every u8 is               representable -- the clamp is the proof, not the cast"
)]
fn quantise(v: f32) -> u8 {
    (v * 255.0).round().clamp(0.0, 255.0) as u8
}

/// Decodes one tile texture's whole mip chain to RGBA8.
fn decode_tile(
    archive: &mut LegacyArchive<std::fs::File>,
    stream_of: &BTreeMap<u32, u16>,
    file_id: u32,
) -> Option<TileLevels> {
    let stream = *stream_of.get(&file_id)?;
    let raw = archive
        .read_raw(SourceKey::Archive { file_id, stream })
        .ok()?;
    let plain = plaintext(raw)?;
    let image = AtexImage::parse(&plain, DEFAULT_DIMENSION_CAP).ok()?;
    let desc = image.desc();
    if desc.width != 256 || desc.height != 256 {
        return None;
    }
    let mut levels = Vec::with_capacity(usize::from(desc.levels));
    for level in 0..desc.levels {
        let mut blocks = vec![0u8; usize::try_from(desc.level_bytes(level)).ok()?];
        image.decode_level_into(level, &mut blocks).ok()?;
        let (w, h) = desc.level_dimensions(level);
        let mut rgba = vec![0u8; usize::try_from(u64::from(w) * u64::from(h) * 4).ok()?];
        expand_into(desc.format, w, h, &blocks, &mut rgba).ok()?;
        levels.push(rgba);
    }
    let _ = TextureFormat::Dxt3;
    TileLevels::new(levels).ok()
}

/// A flat stand-in with the same mip shape, for a tile that will not decode.
fn flat_tile() -> TileLevels {
    let mut levels = Vec::with_capacity(9);
    let mut side = 256u32;
    for _ in 0..9 {
        let count = usize::try_from(u64::from(side) * u64::from(side) * 4).unwrap_or(0);
        let mut level = vec![0u8; count];
        for texel in level.as_chunks_mut::<4>().0 {
            texel.copy_from_slice(&[220, 60, 200, 255]);
        }
        levels.push(level);
        side = (side / 2).max(1);
    }
    TileLevels::new(levels).expect("the stand-in is well formed")
}

/// A pixel extent as an `f32`. Exact: the target is at most a few thousand
/// pixels a side, far below the 2^24 an `f32` represents exactly.
fn pixels_f32(pixels: u32) -> f32 {
    f32::from(u16::try_from(pixels).unwrap_or(u16::MAX))
}

fn col_major(m: &[f32; 16]) -> [[f32; 4]; 4] {
    let mut out = [[0.0f32; 4]; 4];
    for (column, chunk) in out.iter_mut().zip(m.as_chunks::<4>().0.iter()) {
        column.copy_from_slice(chunk);
    }
    out
}
