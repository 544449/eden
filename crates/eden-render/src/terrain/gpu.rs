// Test scaffolding: fixture packing and pixel arithmetic over literal
// extents, where an overflow or a truncating divide would be a bug in the
// TEST rather than a parse hazard. `clippy.toml` grants
// unwrap/expect/indexing inside `#[test]` functions and scopes that grant
// to the functions themselves, so the helpers they call need this. The same
// allow and the same reasoning as this crate's `mesh_picture_tests.rs`.
#![allow(
    clippy::arithmetic_side_effects,
    clippy::integer_division,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::indexing_slicing,
    clippy::float_cmp,
    clippy::similar_names,
    clippy::too_many_lines,
    reason = "test scaffolding over literal extents; see the note above"
)]

//! Terrain drawn on a real device, into an offscreen target, and measured.
//!
//! **A screenshot is not a test**, so every picture here is written beside an
//! assertion of what it shows, and every assertion has a control: the same
//! pipeline fed a heightfield that must produce a
//! *different* picture. Without that pair, "there are pixels" is satisfied by a
//! mesh whose every vertex is at the origin.
//!
//! These skip with no Vulkan device. **A skip is not a pass**:
//! `EDEN_REQUIRE_VULKAN=1` makes a missing device a failure, which is what
//! CI and a workstation run should both set.

use crate::gpu_tests::write_bmp;

use super::{DEFAULT_PATCH_CELLS, GridPlacement, HeightGrid, TerrainMesh, build};
use crate::camera::{Camera, camera};
use crate::light::{CLEAR_COLOUR, rig_uniform};
use crate::mesh::{MeshDraw, MeshPass};
use crate::{OffscreenTarget, RenderDevice};

/// The offscreen frame size. Square, so an aspect mistake cannot hide in a
/// stretched picture.
const EXTENT: [u32; 2] = [512, 512];

/// A mid grey, so **every** luminance difference in a picture is shading
/// and none of it is the base colour. `PART_COLOURS` cycles per part, which
/// would put six hues into a terrain of seventy patches and make a
/// luminance spread meaningless.
const BASE: [f32; 3] = [0.55, 0.55, 0.55];

/// The game's own placement.
fn game_placement(origin: [f32; 3]) -> GridPlacement {
    GridPlacement::new(origin, [96.0, 0.0, 0.0], [0.0, -96.0, 0.0], [0.0, 0.0, 1.0])
        .expect("The game's own placement is valid")
}

/// A top-down camera framing `mesh`, north up — the map window's own view.
///
/// Built here rather than through `frame_bounding_box` so the test owns the
/// distance: the derived one is fine for a subject of unknown size and this
/// is a fixture whose size is a literal.
fn top_down(mesh: &TerrainMesh) -> Camera {
    let (min, max) = mesh.bounds();
    let centre = [
        f32::midpoint(min[0], max[0]),
        f32::midpoint(min[1], max[1]),
        f32::midpoint(min[2], max[2]),
    ];
    let span = (max[0] - min[0]).max(max[1] - min[1]).max(1.0);
    // Up is -Z, so "above" is -z. Far enough that a 30-degree frustum
    // covers the whole span with room to spare.
    let distance = span * 2.0;
    camera(
        [centre[0], centre[1], centre[2] - distance],
        centre,
        // Screen-up is game north. It cannot be the world up here: that is
        // the view direction, and `look_at` needs the two to differ.
        [0.0, 1.0, 0.0],
        std::f32::consts::FRAC_PI_6,
        1.0,
        distance * 0.01,
        distance * 4.0,
    )
    .expect("a top-down camera over a finite box")
}

/// Uploads every patch and renders one frame, returning the readback.
fn render(device: &RenderDevice, mesh: &TerrainMesh, camera: &Camera) -> Vec<u8> {
    render_culled(device, mesh, camera, crate::FaceCull::None)
}

/// [`render`] at a face-cull mode.
fn render_culled(
    device: &RenderDevice,
    mesh: &TerrainMesh,
    camera: &Camera,
    cull: crate::FaceCull,
) -> Vec<u8> {
    let target = OffscreenTarget::with_depth(device, EXTENT).expect("a target with depth");
    let mut pass =
        MeshPass::with_rig(device, target.subpass(), rig_uniform()).expect("the mesh pass builds");
    let meshes: Vec<_> = mesh
        .patches()
        .iter()
        .map(|patch| {
            pass.upload_mesh(patch.desc(), patch.vertices(), patch.indices())
                .expect("a terrain patch uploads")
        })
        .collect();
    let draws: Vec<MeshDraw<'_>> = meshes
        .iter()
        .map(|mesh| MeshDraw {
            cull,
            mesh,
            // A terrain patch's vertices leave `eden-assets` in game world
            // space, so there is nothing to place. Written rather than
            // defaulted: `Transform` has no `Default`, deliberately.
            transform: crate::mesh::Transform::IDENTITY,
            base_colour: BASE,
            atlas: None,
            blend: None,
            alpha_test: None,
            // Terrain has no vertex groups and no skeleton, so it takes
            // the `pc.model` branch -- which is exactly what it did before
            // the palette existed.
            palette: None,
            stages: None,
            depth: crate::DepthRule::OPAQUE,
            band: crate::DrawBand::OPAQUE,
            pass: 0,
            alpha: crate::DrawAlpha::FULL,
            lights: crate::NO_LIGHTS,
        })
        .collect();

    let mut builder = target
        .begin_command_buffer()
        .expect("begin the command buffer");
    target
        .begin(&mut builder, CLEAR_COLOUR)
        .expect("begin the render pass");
    pass.record(&mut builder, target.extent(), camera, &draws)
        .expect("record the terrain draws");
    target.finish(builder).expect("submit and read back")
}

/// What a frame contains, as the four numbers every assertion below reads.
#[derive(Debug, Clone, Copy)]
struct Ink {
    /// Texels that are not the clear colour, as a fraction of the frame.
    covered: f64,
    /// Distinct luminance values among those texels.
    shades: usize,
    /// Distinct luminances in the left half of the frame.
    ///
    /// **Counts, not means, and the difference decided the test.** A
    /// half-ridge shifts a half's *mean* luminance by about 3 parts in 150,
    /// which is a real signal with an uncomfortably thin margin; it changes
    /// that half's *shade count* from 1 to about 20. The mean measures how
    /// bright the relief happens to be, the count measures whether there is
    /// any.
    left_shades: usize,
    /// Distinct luminances in the right half.
    right_shades: usize,
}

/// The clear colour is dark magenta with a **zero green channel**, which no
/// shader output can reach — so "nothing drew" is a hue, not a darkness.
fn is_ink(texel: [u8; 4]) -> bool {
    texel[1] > 8
}

fn measure(pixels: &[u8]) -> Ink {
    let mut shades = std::collections::BTreeSet::new();
    let mut left = std::collections::BTreeSet::new();
    let mut right = std::collections::BTreeSet::new();
    let mut inked = 0_u64;
    let middle = EXTENT[0] / 2;
    for y in 0..EXTENT[1] {
        for x in 0..EXTENT[0] {
            let texel = crate::gpu_tests::texel(pixels, EXTENT, x, y);
            if !is_ink(texel) {
                continue;
            }
            inked += 1;
            let luminance = u32::from(texel[0]) + u32::from(texel[1]) + u32::from(texel[2]);
            shades.insert(luminance);
            if x < middle {
                left.insert(luminance);
            } else {
                right.insert(luminance);
            }
        }
    }
    Ink {
        covered: inked as f64 / f64::from(EXTENT[0] * EXTENT[1]),
        shades: shades.len(),
        left_shades: left.len(),
        right_shades: right.len(),
    }
}

/// A `columns x rows` grid whose height at `(column, row)` is `f`.
fn field(columns: u32, rows: u32, f: impl Fn(u32, u32) -> f32) -> Vec<f32> {
    let mut out = Vec::with_capacity((columns as usize) * (rows as usize));
    for row in 0..rows {
        for column in 0..columns {
            out.push(f(column, row));
        }
    }
    out
}

fn mesh_of(heights: &[f32], columns: u32, rows: u32) -> TerrainMesh {
    let grid = HeightGrid::new(heights, columns, rows).expect("a valid grid");
    build(&grid, &game_placement([0.0, 0.0, 0.0]), DEFAULT_PATCH_CELLS).expect("it builds")
}

/// **The winding convention** (`face_cull.rs`).
///
/// The terrain is visible from above. So under `Ccw` it draws from above and
/// vanishes from below, and `Cw` must be the exact complement.
///
/// Fails if `FaceCull::rasterization` picks the wrong front face or swaps
/// `Back`/`Front` (terrain vanishes from above — the "missing walls" failure),
/// or if the key drops the cull (both views draw).
#[test]
fn ccw_keeps_the_face_game_shows_and_culls_the_back() {
    let Some(device) = crate::gpu_tests::device_or_skip("the terrain cull picture") else {
        return;
    };
    let (columns, rows) = (65, 65);
    let mesh = mesh_of(&field(columns, rows, |_, _| 0.0), columns, rows);
    let above = top_down(&mesh);
    let (min, max) = mesh.bounds();
    let centre = [
        f32::midpoint(min[0], max[0]),
        f32::midpoint(min[1], max[1]),
        0.0,
    ];
    let distance = (max[0] - min[0]).max(max[1] - min[1]) * 2.0;
    // Below: +z is down in the game.
    let below = camera(
        [centre[0], centre[1], distance],
        centre,
        [0.0, 1.0, 0.0],
        std::f32::consts::FRAC_PI_6,
        1.0,
        distance * 0.01,
        distance * 4.0,
    )
    .expect("a camera under the plane");

    let covered = |view: &Camera, cull| measure(&render_culled(&device, &mesh, view, cull)).covered;
    for (cull, from_above, from_below) in [
        (crate::FaceCull::None, true, true),
        (crate::FaceCull::Ccw, true, false),
        (crate::FaceCull::Cw, false, true),
    ] {
        for (view, want, side) in [(&above, from_above, "above"), (&below, from_below, "below")] {
            let got = covered(view, cull);
            assert_eq!(
                got > 0.3,
                want,
                "{cull:?} from {side}: covered {got:.3}, expected it to {}",
                if want { "draw" } else { "be culled" }
            );
            if !want {
                assert!(
                    got < 0.001,
                    "{cull:?} from {side}: {got:.4} left after culling"
                );
            }
        }
    }
}

/// Terrain draws, and its **shading carries the heightfield**.
///
/// Three pictures from one pipeline, differing only in the heights:
/// a flat plane, a ridge running north-south, and the same ridge confined
/// to one half of the map.
///
/// Fails on: Four defects at once, and each is caught by a different pair: a
/// mesh that draws nothing (`covered`); a mesh whose vertices all collapse to
/// one point (`covered` on any of the three); **normals that ignore the
/// heightfield** — a constant normal, a normal read from the wrong offset, a
/// `cross` of the two step vectors alone — which makes the ridge picture
/// identical to the flat one (`shades`); and a **placement that ignores the
/// column index**, which makes the half-ridge picture symmetric (`left` vs
/// `right`).
///
/// The flat arm asserts **few** shades and the ridge arm **many**: every vertex
/// normal of a flat heightfield is the same vector, and the shader has no
/// position term. Neither arm names a screen side.
#[test]
fn a_terrain_draws_and_its_shading_follows_the_heightfield() {
    let Some(device) = crate::gpu_tests::device_or_skip("the terrain picture") else {
        return;
    };

    // 129x129 vertices = 128x128 cells: four patches at the default side,
    // so the picture also exercises the patch seam.
    let (columns, rows) = (129, 129);
    let flat = field(columns, rows, |_, _| 0.0);
    // A north-south ridge: height varies with the COLUMN. Amplitude 600
    // against a 12,288-unit map, which is a hill and not a wall.
    let ridge = field(columns, rows, |column, _| {
        let t = f32::from(u16::try_from(column).unwrap_or(0)) / 128.0;
        -600.0 * (t * std::f32::consts::PI * 3.0).sin()
    });
    // Relief in the western THIRD only, and exactly flat from column 48 on.
    //
    // A raised cosine rather than a sine: `(1 - cos 2*pi*t) / 2` has value AND
    // first derivative zero at both ends, so the central difference at column 48
    // is zero and the flat region is flat.
    let half = field(columns, rows, |column, _| {
        if column < 48 {
            let t = f32::from(u16::try_from(column).unwrap_or(0)) / 48.0;
            -600.0 * (1.0 - (t * std::f32::consts::PI * 2.0).cos()) / 2.0
        } else {
            0.0
        }
    });

    let flat_mesh = mesh_of(&flat, columns, rows);
    let ridge_mesh = mesh_of(&ridge, columns, rows);
    let half_mesh = mesh_of(&half, columns, rows);
    assert_eq!(
        flat_mesh.patches().len(),
        4,
        "128 cells at 64 is 2x2 patches"
    );

    // One camera for all three, framed on the flat mesh so the ridge cannot
    // change the framing and take the credit for a difference.
    let view = top_down(&flat_mesh);
    let flat_pixels = render(&device, &flat_mesh, &view);
    let ridge_pixels = render(&device, &ridge_mesh, &view);
    let half_pixels = render(&device, &half_mesh, &view);

    let flat_ink = measure(&flat_pixels);
    let ridge_ink = measure(&ridge_pixels);
    let half_ink = measure(&half_pixels);
    let flat_path = write_bmp(&flat_pixels, EXTENT, "terrain-flat");
    let ridge_path = write_bmp(&ridge_pixels, EXTENT, "terrain-ridge");
    let half_path = write_bmp(&half_pixels, EXTENT, "terrain-half-ridge");
    println!("flat  {flat_ink:?} -> {}", flat_path.display());
    println!("ridge {ridge_ink:?} -> {}", ridge_path.display());
    println!("half  {half_ink:?} -> {}", half_path.display());

    for (what, ink) in [("flat", flat_ink), ("ridge", ridge_ink), ("half", half_ink)] {
        assert!(
            ink.covered > 0.3,
            "the {what} terrain covers {:.3} of the frame; a top-down camera \
             framed on the mesh should see most of it, and a near-zero \
             figure is a mesh that did not draw",
            ink.covered
        );
    }

    // The control. A flat heightfield has one normal everywhere, so one shade;
    // a ridge has many. If the normals ignored the heights these two numbers
    // would be equal, and every other assertion here would still pass.
    assert!(
        flat_ink.shades <= 3,
        "a flat heightfield has a single normal everywhere, so it must draw \
         at essentially one shade; {} distinct luminances means something \
         other than the surface is varying",
        flat_ink.shades
    );
    assert!(
        ridge_ink.shades > 10 * flat_ink.shades.max(1),
        "the ridge draws {} shades against the flat plane's {}. Without a \
         gap here the normals are not reading the heightfield",
        ridge_ink.shades,
        flat_ink.shades
    );

    // The placement. A heightfield with relief in one half only must make
    // the two halves of the IMAGE differ; a flat plane must not. **Which
    // half is which is deliberately not asserted** -- see the note
    // below for what the picture nonetheless shows.
    assert_eq!(
        flat_ink.left_shades, flat_ink.right_shades,
        "a flat plane must draw the same way on both sides of the frame"
    );
    let (busy, quiet) = (
        half_ink.left_shades.max(half_ink.right_shades),
        half_ink.left_shades.min(half_ink.right_shades),
    );
    assert!(
        busy > 5 * quiet.max(1),
        "a heightfield with relief in one half only must draw one half in \
         many shades and the other in one: got {busy} and {quiet}. Equal \
         halves mean the placement is not reading the column index"
    );
    assert_eq!(
        quiet, 1,
        "the flat half of the half-ridge must draw at exactly one shade, \
         as the flat plane does; {quiet} means the fixture's relief did not \
         end where it says it does"
    );

    // Recorded rather than asserted. The fixture's relief is in grid columns
    // 0..48, i.e. the WEST third of the map, and it lands in the LEFT part of
    // the frame under a north-up camera -- so game `+x` (east) is screen right
    // here.
    println!(
        "relief authored in map columns 0..48 appears in the \
         {} half of the frame (left_shades {} vs right_shades {})",
        if half_ink.left_shades > half_ink.right_shades {
            "LEFT"
        } else {
            "RIGHT"
        },
        half_ink.left_shades,
        half_ink.right_shades
    );
}

/// The **window's own path**: a [`Scene`](crate::Scene) with the map
/// view's `SceneCamera`, framed by `frame_bounding_box` rather than by this
/// module's test camera.
///
/// # Why this exists when the test above already draws terrain
///
/// The two paths differ in the one place a terrain camera can go wrong.
/// The test above builds its camera from literals; `eden-cli`'s map window
/// hands `Scene` a `SceneCamera` and lets `frame_bounding_box` **derive**
/// the eye, the near plane and the far plane from the mesh's bounding box.
/// So a green run of the test above is compatible with a window that shows
/// nothing at all -- the derivation is where a real map's numbers bite: its
/// box is 73,728 x 36,864 x 7,722 units, and a near plane derived slightly
/// wrong clips the whole surface away.
///
/// Fails on: a derived near/far pair that excludes the terrain, and a
/// `SceneCamera` whose `axis` and `up` are not perpendicular --
/// `frame_bounding_box` refuses that pair with `RenderError::Framing`, which on
/// the window path is a frame that silently draws nothing. The `up`/`axis` pair
/// here is **copied from `eden-cli`'s constants**, so a change there that stops
/// framing has a failing test rather than a black window.
#[test]
fn the_map_windows_scene_and_derived_camera_draw_the_terrain() {
    let Some(device) = crate::gpu_tests::device_or_skip("the map window's scene") else {
        return;
    };

    let (columns, rows) = (129, 129);
    let ridge = field(columns, rows, |column, _| {
        let t = f32::from(u16::try_from(column).unwrap_or(0)) / 128.0;
        -600.0 * (t * std::f32::consts::PI * 3.0).sin()
    });
    let mesh = mesh_of(&ridge, columns, rows);

    let target = OffscreenTarget::with_depth(&device, EXTENT).expect("a target with depth");
    let depth = crate::DepthAttachment::new(&device).expect("a depth attachment");
    // `eden-cli`'s `MAP_SCREEN_UP`, `MAP_VIEW_AXIS` and
    // `MAP_FOV_Y_RADIANS`, copied. They cannot be imported: this crate
    // is below that one in the graph.
    let mut scene = crate::Scene::new(
        &device,
        target.subpass(),
        depth,
        crate::SceneCamera {
            up: [0.0, 1.0, 0.0],
            axis: [0.0, 0.0, -1.0],
            fov_y_radians: std::f32::consts::FRAC_PI_6,
        },
        rig_uniform(),
    )
    .expect("the scene builds");

    for patch in mesh.patches() {
        let (min, max) = patch.bounds();
        scene
            .load(
                crate::Subject::Environment,
                crate::PartGeometry {
                    desc: patch.desc(),
                    vertices: patch.vertices(),
                    indices: patch.indices(),
                    min,
                    max,
                },
                crate::mesh::Transform::IDENTITY,
                crate::PartAppearance {
                    base_colour: BASE,
                    atlas: None,
                    blend: None,
                    alpha_test: None,
                },
            )
            .expect("a terrain patch loads into the scene");
    }
    assert_eq!(scene.subject_len(crate::Subject::Environment), 4);

    let mut builder = target
        .begin_command_buffer()
        .expect("begin the command buffer");
    target
        .begin(&mut builder, CLEAR_COLOUR)
        .expect("begin the render pass");
    scene
        .record(&mut builder, target.extent())
        .expect("the scene records; a Framing error here is a refused camera");
    let pixels = target.finish(builder).expect("submit and read back");

    let ink = measure(&pixels);
    let path = write_bmp(&pixels, EXTENT, "terrain-window-scene");
    println!("window scene {ink:?} -> {}", path.display());
    assert!(
        ink.covered > 0.3,
        "the map window's own camera derivation shows {:.3} of the frame; \
         a near-zero figure is a derived frustum that excludes the terrain, \
         which on the window path is a black window and no error",
        ink.covered
    );
    assert!(
        ink.shades > 5,
        "the surface must still be shaded through this path, not drawn flat: \
         {} shades",
        ink.shades
    );
}

/// A **real** map's terrain, out of a retail archive, drawn.
///
/// The whole chain in one test: archive -> container -> Terrain chunk ->
/// bordered grid -> patches -> GPU -> picture. It is the only thing here
/// that exercises a heightfield nobody in this repository wrote.
///
/// Fails on everything the synthetic test catches, plus what a fixture cannot
/// reach: a map whose dimensions are not equal, whose grid needs more patches
/// than a `u16` index allows in one draw, whose relief is four orders of
/// magnitude larger than a fixture's, and whose heights are negative (the
/// game's are, mostly — up is `−Z`). It asserts nothing about a particular
/// map's shape, so a game patch cannot redden it — only the id disappearing
/// can, and that is a loud failure with its own message.
///
/// `#[ignore]`d: it needs the 4.2 GB archive and a Vulkan device. **A skip
/// is not a pass** — `EDEN_REQUIRE_GAME_DAT=1` makes an unreachable archive a
/// failure, and `EDEN_REQUIRE_VULKAN=1` a missing device.
#[test]
#[ignore = "requires the retail archive (4.2 GB) and a Vulkan device; set EDEN_REQUIRE_GAME_DAT=1 and EDEN_REQUIRE_VULKAN=1 to make a skip a failure"]
fn a_retail_maps_terrain_draws() {
    let Some(device) = crate::gpu_tests::device_or_skip("the retail terrain picture") else {
        return;
    };
    let Some(mut archive) = open_archive() else {
        return;
    };

    // 10682: the largest grid of the retail maps, 768 x 384 cells, 2:1 rather
    // than square.
    let file_id: u32 = std::env::var("EDEN_MAP")
        .ok()
        .and_then(|text| text.trim().parse().ok())
        .unwrap_or(10_682);
    let bytes = archive
        .read_plain(file_id)
        .unwrap_or_else(|error| panic!("map {file_id} would not read: {error}"));
    let container = eden_assets::map::MapChunks::parse(&bytes).expect("the map container walks");
    let chunk = container
        .by_tag(eden_assets::map::ChunkTag::Terrain)
        .filter(|chunk| !chunk.id.is_path_table())
        .last()
        .expect("the map carries a Terrain chunk");
    let terrain =
        eden_assets::map::terrain::TerrainChunk::parse(chunk.bytes).expect("terrain decodes");

    // The client's bordered grid. This is `height_bordered`'s read rule and
    // not a second copy of the replication -- `eden-client`'s
    // `map_content::geometry` calls the same accessor, which is what makes the
    // picture here and the one the app draws the same surface.
    let columns = terrain.dim_x.get() + 1;
    let rows = terrain.dim_y.get() + 1;
    let mut heights = Vec::with_capacity((columns as usize) * (rows as usize));
    for row in 0..rows {
        for column in 0..columns {
            heights.push(terrain.height_bordered(column, row).unwrap_or(0.0));
        }
    }

    let grid = HeightGrid::new(&heights, columns, rows).expect("a real grid");
    let mesh = build(&grid, &game_placement([0.0, 0.0, 0.0]), DEFAULT_PATCH_CELLS)
        .expect("real terrain builds");
    assert_eq!(
        mesh.non_finite_heights(),
        0,
        "no retail map carries a non-finite height"
    );

    let view = top_down(&mesh);
    let pixels = render(&device, &mesh, &view);
    let ink = measure(&pixels);
    let path = write_bmp(&pixels, EXTENT, &format!("terrain-map-{file_id}"));
    let (min, max) = mesh.bounds();
    println!(
        "map {file_id}: {}x{} cells, {} patches, {} triangles, bounds \
         {min:?}..{max:?}, {ink:?} -> {}",
        terrain.dim_x.get(),
        terrain.dim_y.get(),
        mesh.patches().len(),
        mesh.triangles(),
        path.display()
    );

    assert!(
        ink.covered > 0.3,
        "map {file_id} covers {:.3} of the frame under a camera framed on \
         its own bounding box",
        ink.covered
    );
    assert!(
        ink.shades > 50,
        "map {file_id} draws in {} shades; a real landscape under a \
         directional rig is not a flat plane, so this is normals that are \
         not reading the heightfield",
        ink.shades
    );
}

/// Opens the retail archive, or explains the skip.
///
/// `EDEN_GAME_DAT` names the archive; `EDEN_REQUIRE_GAME_DAT=1` turns a skip
/// into a failure. The same contract `eden-client`'s retail tests use, so
/// one export serves both.
fn open_archive() -> Option<eden_container::legacy::LegacyArchive<std::fs::File>> {
    let required = std::env::var("EDEN_REQUIRE_GAME_DAT").is_ok_and(|value| value == "1");
    let Some(path) = eden_core::retail::game_dat_path() else {
        assert!(
            !required,
            "EDEN_REQUIRE_GAME_DAT=1 but EDEN_GAME_DAT is not set"
        );
        println!("SKIPPED -- NOT A PASS: EDEN_GAME_DAT not set");
        return None;
    };
    match eden_container::legacy::LegacyArchive::open_path(&path) {
        Ok(archive) => Some(archive),
        Err(error) => {
            assert!(
                !required,
                "EDEN_REQUIRE_GAME_DAT=1 and the archive would not open: {error}"
            );
            println!(
                "SKIPPED -- NOT A PASS: the retail archive would not open ({error}). \
                 Point EDEN_GAME_DAT at a copy if the game is running; set \
                 EDEN_REQUIRE_GAME_DAT=1 to make this a failure."
            );
            None
        }
    }
}
