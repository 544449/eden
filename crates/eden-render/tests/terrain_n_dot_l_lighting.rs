//! The N·L terrain lighting (`sun * max(N·L, 0)` per vertex), measured on a
//! slope. Needs a GPU device.
//!
//! On flat ground `N·L` reduces to the sun's elevation (up is `-Z`), so a flat
//! fixture cannot tell whether the surface normal is used. The subject is
//! therefore a plane tilted along x, drawn under two suns that differ only in
//! the sign of `dir.x`: a composite that reads only the elevation draws two
//! identical frames; the N·L one is brighter for the sun the slope faces.
//!
//! Flat ground under one sun must come back at `albedo * saturate(ambient +
//! sun * dir.z)`, so flat maps keep their brightness.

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

use eden_render::light::{OmniLight, TerrainEnv, terrain_light};
use eden_render::terrain::pass::{CameraRelative, TerrainScene, TileLevels};
use eden_render::terrain::texture::{TerrainSurface, TerrainTextureLayout};
use eden_render::terrain::{GridPlacement, HeightGrid, build_textured};
use eden_render::{OffscreenTarget, RenderDevice, camera};

use crate::common;
use common::device_or_skip;

/// A column-major `projection * view`, as the terrain pass takes it.
type ViewProj = [[f32; 4]; 4];

const EXTENT: [u32; 2] = [640, 480];

/// Vertices a side. 33 gives 32x32 cells, which is exactly one lightmap chunk.
const SIDE: u32 = 33;

/// The game's cell size, the step `GridPlacement` is built with.
const CELL: f32 = 96.0;

/// World units of fall per cell along `+x`.
///
/// A stored height is a world `z` and up is `-Z`, so a height that grows with
/// the column is ground that drops away eastward. `dh/du = 24/96 = 0.25`, so the
/// normal is `normalize(0.25, 0, -1)` and `n.x` is clearly non-zero, which is
/// what the two suns act on.
const FALL_PER_CELL: f32 = 24.0;

/// A clear colour no lit tile can be mistaken for.
///
/// The debug albedo is `(0.55, 0.58, 0.48)` and every lit form of it is duller
/// still, so bright magenta separates covered from uncovered with no threshold
/// to tune.
const CLEAR: [f32; 4] = [1.0, 0.0, 1.0, 1.0];

/// `options.x = 0` draws the flat debug albedo instead of sampling tiles, so
/// every difference between two frames is the lighting term.
const FLAT_ALBEDO_OPTIONS: [f32; 4] = [0.0, 0.0, 0.0, 0.0];

/// The debug albedo `terrain.frag` draws when `options.x` is 0.
const DEBUG_ALBEDO: [f32; 3] = [0.55, 0.58, 0.48];

/// The sun's elevation term, `sin a` at `a = 45°`.
const SUN_SIN: f32 = std::f32::consts::FRAC_1_SQRT_2;
/// The sun's horizontal term, `cos a` at `a = 45°`.
const SUN_COS: f32 = std::f32::consts::FRAC_1_SQRT_2;

/// The sun's colour in storage order, BGR: red at full, green half, no blue.
///
/// Red is sun-only and blue is ambient-only (see `AMBIENT_BGR`), so the sun and
/// the ambient reaching a pixel are separately visible, and a channel swap
/// moves one of them.
const SUN_BGR: [u8; 3] = [0, 128, 255];
/// The ambient colour in storage order: **blue only**.
const AMBIENT_BGR: [u8; 3] = [255, 0, 0];
const SUN_INTENSITY: f32 = 1.0;
const AMBIENT_INTENSITY: f32 = 0.5;

/// One tile slice, mip chain included. Never sampled here -- `options.x` is 0 --
/// but the pass needs a non-empty array to build its descriptor set.
fn one_tile() -> TileLevels {
    let mut levels = Vec::with_capacity(9);
    let mut side = 256_u32;
    for _ in 0..9 {
        let count = (side as usize) * (side as usize) * 4;
        levels.push(vec![255_u8; count]);
        side = (side / 2).max(1);
    }
    TileLevels::new(levels).expect("the stand-in is well formed")
}

/// A single-tile surface over `cells x cells`, so `build_textured` has somewhere
/// to read a layer from.
fn flat_surface(cells: u32) -> TerrainSurface {
    let layout = TerrainTextureLayout::new(&[1_u32], &[0_u8]).expect("a one-tile layout");
    let count = (cells as usize) * (cells as usize);
    TerrainSurface::new(layout, &vec![0_u8; count], &vec![1_u8; count], cells, cells)
        .expect("a one-tile surface")
}

/// The game's own basis: `+x` east by one cell, grid rows toward `-y`, a stored height
/// is a world `z`.
fn placement() -> GridPlacement {
    GridPlacement::new(
        [0.0, 0.0, 0.0],
        [CELL, 0.0, 0.0],
        [0.0, -CELL, 0.0],
        [0.0, 0.0, 1.0],
    )
    .expect("a valid placement")
}

/// Renders one frame of a height field under one sun direction, with this
/// file's standard light.
fn frame(device: &RenderDevice, heights: &[f32], sun_direction: [f32; 3]) -> Vec<u8> {
    let light = terrain_light(
        SUN_BGR,
        SUN_INTENSITY,
        AMBIENT_BGR,
        AMBIENT_INTENSITY,
        sun_direction,
    );
    frame_with(device, heights, TerrainEnv::unfogged(light))
}

/// Renders one frame of a height field under a caller-supplied environment.
fn frame_with(device: &RenderDevice, heights: &[f32], env: TerrainEnv) -> Vec<u8> {
    frame_with_plate(device, heights, env, None)
}

/// The same, with an optional lightmap array bound at set 0 binding 2.
///
/// `None` leaves the pass's own 1x1 fully-lit fallback in place, which samples 255
/// everywhere — so it is the "no plate" picture and not a second code path.
///
/// Builds the scene by hand rather than through `render_terrain_offscreen`,
/// because that helper owns its `TerrainScene` and there is no seam to bind a
/// plate through. Same target, same `record`, same everything else.
fn frame_with_plate(
    device: &RenderDevice,
    heights: &[f32],
    env: TerrainEnv,
    plate: Option<&eden_render::terrain::lightmap::LightmapArray>,
) -> Vec<u8> {
    frame_at(device, heights, env, plate, 1.0)
}

/// The same, with the eye `away` times further out. See [`fixture_at`].
fn frame_at(
    device: &RenderDevice,
    heights: &[f32],
    env: TerrainEnv,
    plate: Option<&eden_render::terrain::lightmap::LightmapArray>,
    away: f32,
) -> Vec<u8> {
    frame_lit(device, heights, env, (plate, &[]), away)
}

/// [`frame_at`] with the map's lamps bound (`TerrainScene::set_map_lights`).
fn frame_lit(
    device: &RenderDevice,
    heights: &[f32],
    env: TerrainEnv,
    (plate, lamps): (
        Option<&eden_render::terrain::lightmap::LightmapArray>,
        &[OmniLight],
    ),
    away: f32,
) -> Vec<u8> {
    let (mesh, tiles, view_proj) = fixture_at(heights, away);
    let target = OffscreenTarget::with_depth(device, EXTENT).expect("a depth target");
    let mut scene =
        TerrainScene::new(device, target.subpass(), &mesh, &tiles).expect("build the scene");
    if let Some(plate) = plate {
        scene.set_lightmap(plate).expect("bind the lightmap");
    }
    scene.set_map_lights(lamps).expect("bind the lamps");
    let mut builder = target.begin_command_buffer().expect("a command buffer");
    target.begin(&mut builder, CLEAR).expect("begin the pass");
    scene
        .record(
            &mut builder,
            EXTENT,
            CameraRelative::folded(view_proj),
            FLAT_ALBEDO_OPTIONS,
            env,
        )
        .expect("record the terrain draw");
    target.finish(builder).expect("finish the pass")
}

/// The mesh, its one tile slice, and the camera matrix for a height field, with
/// the eye pushed `away` times further out than the standard framing.
///
/// `1.0` is what every test but the haze gradient uses, and `away` moves ONLY the
/// eye -- the mesh, the fog and the light are identical -- so a difference between
/// two frames is the distance and nothing else.
fn fixture_at(
    heights: &[f32],
    away: f32,
) -> (eden_render::terrain::TerrainMesh, [TileLevels; 1], ViewProj) {
    let grid = HeightGrid::new(heights, SIDE, SIDE).expect("a height grid");
    let place = placement();
    let surface = flat_surface(SIDE - 1);
    let mesh = build_textured(&grid, &place, &surface, 64).expect("a textured mesh");
    let tiles = [one_tile()];

    let (lo, hi) = mesh.bounds();
    let centre = [
        f32::midpoint(lo[0], hi[0]),
        f32::midpoint(lo[1], hi[1]),
        f32::midpoint(lo[2], hi[2]),
    ];
    let span = (hi[0] - lo[0]).max(hi[1] - lo[1]).max(1.0);
    // Mostly down the -Z axis, which is UP in the game, and offset south so the slope
    // is seen at an angle rather than edge-on.
    let eye = [
        centre[0],
        centre[1] - span * 0.30 * away,
        centre[2] - span * 0.80 * away,
    ];
    let aspect = EXTENT[0] as f32 / EXTENT[1] as f32;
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
    let mut view_proj = [[0.0_f32; 4]; 4];
    for (column, chunk) in view_proj
        .iter_mut()
        .zip(cam.to_col_major_array().as_chunks::<4>().0.iter())
    {
        column.copy_from_slice(chunk);
    }

    (mesh, tiles, view_proj)
}

fn clear8() -> [u8; 3] {
    [
        (CLEAR[0] * 255.0).round() as u8,
        (CLEAR[1] * 255.0).round() as u8,
        (CLEAR[2] * 255.0).round() as u8,
    ]
}

/// The mean of each channel over the texels the terrain actually covered, and
/// the count.
///
/// A mean over the WHOLE image would be dominated by the clear colour and would
/// move when the framing moved. Coverage is decided against the clear colour,
/// and the geometry and camera are identical in every frame here, so the mask is
/// the same one in each.
fn covered_mean(pixels: &[u8]) -> ([f32; 3], usize) {
    let clear = clear8();
    let mut sums = [0.0_f64; 3];
    let mut count = 0_usize;
    for texel in pixels.as_chunks::<4>().0 {
        let uncovered = (0..3).all(|i| (i32::from(texel[i]) - i32::from(clear[i])).abs() <= 2);
        if uncovered {
            continue;
        }
        count += 1;
        for (sum, byte) in sums.iter_mut().zip(texel) {
            *sum += f64::from(*byte);
        }
    }
    assert!(count > 0, "nothing drew, so the frame measured nothing");
    let n = count as f64;
    (
        [
            (sums[0] / n) as f32,
            (sums[1] / n) as f32,
            (sums[2] / n) as f32,
        ],
        count,
    )
}

/// A plane tilted along `+x`: constant in `y`, so the normal tilts only in the
/// axis the sun's `x` component can act on.
fn tilted_heights() -> Vec<f32> {
    let mut heights = Vec::with_capacity((SIDE * SIDE) as usize);
    for _row in 0..SIDE {
        for column in 0..SIDE {
            heights.push(column as f32 * FALL_PER_CELL);
        }
    }
    heights
}

#[test]
fn a_slope_is_lit_by_the_sun_it_faces_and_not_by_the_suns_elevation_alone() {
    let Some(device) = device_or_skip("terrain N.L lighting") else {
        return;
    };
    let heights = tilted_heights();

    // The two suns differ only in the sign of x: same elevation, colour and
    // intensity.
    let from_east = frame(&device, &heights, [SUN_COS, 0.0, SUN_SIN]);
    let from_west = frame(&device, &heights, [-SUN_COS, 0.0, SUN_SIN]);

    let (east_mean, east_count) = covered_mean(&from_east);
    let (west_mean, west_count) = covered_mean(&from_west);
    println!(
        "slope: sun from +x -> mean {east_mean:?} over {east_count} texels; \
         sun from -x -> mean {west_mean:?} over {west_count} texels"
    );
    assert_eq!(
        east_count, west_count,
        "the two frames must cover the same texels -- only the sun changed"
    );

    // (1) The frames must differ. Counted rather than compared with
    // `assert_ne!`, whose failure message would print both buffers.
    let differing = from_east
        .as_chunks::<4>()
        .0
        .iter()
        .zip(from_west.as_chunks::<4>().0.iter())
        .filter(|(east, west)| east != west)
        .count();
    println!("slope: {differing} of {east_count} covered texels differ between the two suns");
    assert!(
        differing > 0,
        "the two suns produced byte-identical frames, so the surface normal \
         never reached the light term -- `dir.z` alone is the OLD lerp"
    );

    // (2) And in the right direction. The ground falls away toward +x, so it
    // faces west and `ndl = sin a - n.x·cos a` is larger for the sun at `-x`.
    // `+L` instead of `-L`, or `abs`, would get this backwards.
    assert!(
        west_mean[0] > east_mean[0] + 8.0,
        "the slope faces -x, so the sun at -x must light it more: red {} vs {}",
        west_mean[0],
        east_mean[0]
    );

    // (3) The blue channel is ambient-only and must not move, within a
    // quantisation step.
    assert!(
        (west_mean[2] - east_mean[2]).abs() < 1.5,
        "the sun has no blue, so blue must not change with the sun's azimuth: \
         {} vs {}",
        west_mean[2],
        east_mean[2]
    );
}

/// The ground under an environment whose sun was turned is the ground of a map
/// with that sun, to the byte, and not the one it was turned from.
///
/// Fails when `TerrainEnv::with_sun_direction` keeps the old direction.
#[test]
fn a_turned_sun_lights_the_ground_from_its_new_side() {
    let Some(device) = device_or_skip("terrain under a turned sun") else {
        return;
    };
    let heights = tilted_heights();
    let (east, west) = ([SUN_COS, 0.0, SUN_SIN], [-SUN_COS, 0.0, SUN_SIN]);
    let light = terrain_light(SUN_BGR, SUN_INTENSITY, AMBIENT_BGR, AMBIENT_INTENSITY, east);
    let env = TerrainEnv::unfogged(light).with_sun_direction(west);
    let turned = frame_with(&device, &heights, env);
    assert!(
        turned == frame(&device, &heights, west),
        "not the map with that sun"
    );
    let (from_west, _) = covered_mean(&turned);
    let (from_east, _) = covered_mean(&frame(&device, &heights, east));
    assert!(
        from_west[0] > from_east[0] + 8.0,
        "{from_west:?} {from_east:?}"
    );
}

/// **Mod2x doubles the ground and drops one clamp.** `MapParameters::flags &
/// 0x20` selects the doubling terrain composite,
/// `saturate(m2x · albedo · (m2x > 1.5 ? s : saturate(s)))`: doubled, `s` goes
/// in raw; otherwise `s` is clamped first. Each half needs its own light:
///
/// * the factor shows only while `2·albedo·s < 1`, so it uses a dim light;
/// * the clamp shows only while `s > 1`, so it uses a bright one, and the
///   ground must then come back at the albedo.
#[test]
fn the_mod2x_latch_doubles_the_ground_and_the_unlatched_program_clamps_the_sum() {
    let Some(device) = device_or_skip("terrain N.L lighting") else {
        return;
    };
    let flat = vec![0.0_f32; (SIDE * SIDE) as usize];
    let up = [0.0_f32, 0.0, 1.0];

    // ---- (1) the factor of two ----------------------------------------
    //
    // A white sun straight up at 0.3 and a white ambient at 0.1: `ndl == 1` on
    // flat ground, so `s == 0.4` and `2 · 0.58 · 0.4 == 0.464` stays under 1 in
    // every channel.
    let dim = terrain_light([255; 3], 0.3, [255; 3], 0.1, up);
    let plain = frame_with(&device, &flat, TerrainEnv::unfogged(dim));
    let doubled = frame_with(&device, &flat, TerrainEnv::unfogged(dim).with_mod2x(true));
    let (plain_mean, _) = covered_mean(&plain);
    let (doubled_mean, _) = covered_mean(&doubled);
    println!("mod2x: s=0.4 -> x1 {plain_mean:?}, x2 {doubled_mean:?}");
    for channel in 0..3 {
        let want = plain_mean[channel] * 2.0;
        assert!(
            want < 250.0,
            "channel {channel}: the fixture must not saturate at x2, wanted {want}"
        );
        assert!(
            (doubled_mean[channel] - want).abs() < 2.0,
            "channel {channel}: the latch must double the ground -- x1 gave {}, \
             x2 gave {} and twice x1 is {want}",
            plain_mean[channel],
            doubled_mean[channel]
        );
    }

    // ---- (2) the clamp of the undoubled composite ---------------------
    //
    // A white sun at 2.0 clamps to 1.0 in the vertex stage, so `v0 == 1`; a
    // white ambient at 0.5 makes `s == 1.5`. At `m2x == 1` `saturate(s) == 1`
    // and the ground comes back at the albedo, not at `albedo · 1.5`.
    let bright = terrain_light([255; 3], 2.0, [255; 3], 0.5, up);
    let clamped = frame_with(&device, &flat, TerrainEnv::unfogged(bright));
    let (clamped_mean, _) = covered_mean(&clamped);
    println!("mod2x: s=1.5 at x1 -> {clamped_mean:?}, the albedo is {DEBUG_ALBEDO:?}");
    for channel in 0..3 {
        let want = DEBUG_ALBEDO[channel] * 255.0;
        assert!(
            (clamped_mean[channel] - want).abs() < 2.0,
            "channel {channel}: at m2x = 1 a sum of 1.5 must clamp to 1, leaving \
             the albedo {want} -- found {}. {} would be the sum reaching the \
             multiply unclamped",
            clamped_mean[channel],
            want * 1.5
        );
    }
}

/// **With mod2x the fog mixes the unclamped `2·T·s`; the clamp comes after.**
/// The doubled composite writes its product raw, the fog mixes that, and the
/// colour target clamps. A constant fog factor `f = 0.5` toward black over a
/// sum of `s = 1.5` gives `min(1, f·2·T·s)` = `0.5·3·T` per channel (210, 222,
/// 184), where clamping first gives `f·1` = 127.5 in every channel. Fails on a
/// clamp before the fog.
#[test]
fn the_mod2x_ground_is_fogged_before_it_is_clamped() {
    let Some(device) = device_or_skip("terrain N.L lighting") else {
        return;
    };
    let flat = vec![0.0_f32; (SIDE * SIDE) as usize];
    let bright = terrain_light([255; 3], 2.0, [255; 3], 0.5, [0.0, 0.0, 1.0]);
    let half = 0.5_f32;
    let fogged = TerrainEnv::new(bright, [0.0, half, 0.0, 0.0], [0.0; 3]).with_mod2x(true);
    let (mean, _) = covered_mean(&frame_with(&device, &flat, fogged));
    println!("mod2x under half fog: {mean:?}");
    for channel in 0..3 {
        let raw = 2.0 * DEBUG_ALBEDO[channel] * 1.5;
        assert!(
            raw > 1.0 && half * raw < 1.0,
            "the fixture must sit between the clamps"
        );
        let want = half * raw * 255.0;
        assert!(
            (mean[channel] - want).abs() < 3.0,
            "channel {channel}: wanted {want} (fogged, then clamped), found {}; \
             {} is the clamp before the fog",
            mean[channel],
            half * 255.0
        );
    }
}

/// **The haze thickens with distance.**
///
/// `terrain.vert` computes `v_fog = z_view * x + y` and `terrain.frag` mixes
/// `mix(fogColour, lit, clamp(v_fog, 0, 1))`, where 1 is clear. The same
/// geometry is drawn from two eye distances.
///
/// Fails on a constant fog factor, on the MAD operands swapped or negated (near
/// becomes the hazier end) and on the mix operands swapped. The unfogged control
/// separates the fog from other effects of distance (mip level, projection),
/// and compares means with a quantisation tolerance.
#[test]
fn the_haze_thickens_with_distance_and_not_the_other_way_round() {
    let Some(device) = device_or_skip("terrain N.L lighting") else {
        return;
    };
    let flat = vec![0.0_f32; (SIDE * SIDE) as usize];
    let light = terrain_light([255; 3], 0.4, [255; 3], 0.2, [0.0, 0.0, 1.0]);

    // Haze from 1,000 to 12,000 world units: `f = 1` at the near end, `0` at the
    // far. The fixture's eye sits ~2,500 units out at `away = 1.0`, so both
    // distances below land inside the ramp rather than pinned at either end.
    let (near, far) = (1_000.0_f32, 12_000.0_f32);
    let fog_params = [-1.0 / (far - near), far / (far - near), 0.0, 0.0];
    // Pure blue haze against grey-lit ground: "more hazed" is then a rise in blue
    // AND a fall in red, so a frame that merely got darker cannot pass.
    let haze = [0.0_f32, 0.0, 1.0];
    let fogged = TerrainEnv::new(light, fog_params, haze);

    let close = frame_at(&device, &flat, fogged, None, 1.0);
    let distant = frame_at(&device, &flat, fogged, None, 2.2);
    let (close_mean, _) = covered_mean(&close);
    let (distant_mean, _) = covered_mean(&distant);
    println!("haze: eye at 1.0x -> {close_mean:?}, at 2.2x -> {distant_mean:?}");

    assert!(
        distant_mean[2] > close_mean[2] + 8.0,
        "the far frame is not bluer, so the haze does not thicken with distance: \
         blue {} vs {}",
        distant_mean[2],
        close_mean[2]
    );
    assert!(
        distant_mean[0] + 8.0 < close_mean[0],
        "the far frame is not less red, so the ground is not being replaced by \
         the haze: red {} vs {}",
        distant_mean[0],
        close_mean[0]
    );

    // The control: `TerrainEnv::unfogged` has no haze, so `f == 1` everywhere
    // and distance must change nothing.
    let plain = TerrainEnv::unfogged(light);
    let (near_plain, _) = covered_mean(&frame_at(&device, &flat, plain, None, 1.0));
    let (far_plain, _) = covered_mean(&frame_at(&device, &flat, plain, None, 2.2));
    println!("no haze: eye at 1.0x -> {near_plain:?}, at 2.2x -> {far_plain:?}");
    for channel in 0..3 {
        assert!(
            (far_plain[channel] - near_plain[channel]).abs() < 2.0,
            "channel {channel}: moving the eye changed an UNFOGGED frame from {} \
             to {}, so the assertions above were measuring distance and not haze",
            near_plain[channel],
            far_plain[channel]
        );
    }
}

/// `TerrainEnv::fog_params` for a depth haze too thin to show at this fixture's
/// distances, plus a height band from elevation `height_1` (fully hazed) up to
/// `height_0` (clear) -- the `zw` `HazeRecord::fog_params` derives, written out:
/// `bottom = -height_0`, `top = -height_1`, `z = 1/(top - bottom)`, `w = top * z`.
fn height_haze(height_0: f32, height_1: f32) -> [f32; 4] {
    // Depth fog from 100,000 to 200,000: `f` is ~2 at a few thousand units, so
    // it clamps to clear and only the height term can move a pixel. It must
    // still be on: there is no height haze without depth haze.
    let (start, end) = (100_000.0_f32, 200_000.0_f32);
    let (bottom, top) = (-height_0, -height_1);
    let z = 1.0 / (top - bottom);
    [-1.0 / (end - start), end / (end - start), z, top * z]
}

/// **The height haze fills the band below `height_1`, and it is off near the
/// eye.**
///
/// `terrain.vert`'s height haze: `f = max(min(depth, (top - W.z)/d), 1 -
/// Zv/(2d))`. Flat ground at elevation 1,000 (world `z = -1000`; up is `-Z`),
/// the depth haze too thin to show, three bands:
///
/// 1. Below the ground (elevation 300..500): clear, the same frame as no fog.
/// 2. Above it (1,300..1,500), thin (`d = 200`, so the near ramp is spent by
///    `2d = 400` of view depth and the eye is ~2,600 out): fully hazed.
/// 3. The same but thick (`d = 2000`): the near ramp `1 - Zv/4000` holds `f`
///    well above 0 here, so the ground is only partly hazed.
///
/// Fails on `W.z` read with the wrong sign (row 1 fogs), the height term
/// ignored (row 2 clear), the near ramp dropped (row 3 as hazed as row 2) or
/// `min`/`max` swapped (row 2 clear).
#[test]
fn the_height_haze_fills_the_band_and_the_near_ramp_holds_it_off() {
    let Some(device) = device_or_skip("terrain N.L lighting") else {
        return;
    };
    // Elevation 1,000: world z = -1000 everywhere.
    let raised = vec![-1_000.0_f32; (SIDE * SIDE) as usize];
    let light = terrain_light([255; 3], 0.4, [255; 3], 0.2, [0.0, 0.0, 1.0]);
    // Pure blue haze against grey-lit ground, as in the distance test.
    let haze = [0.0_f32, 0.0, 1.0];
    let with = |params: [f32; 4]| {
        covered_mean(&frame_with(
            &device,
            &raised,
            TerrainEnv::new(light, params, haze),
        ))
        .0
    };

    let (plain, _) = covered_mean(&frame_with(&device, &raised, TerrainEnv::unfogged(light)));
    let below = with(height_haze(500.0, 300.0));
    let above = with(height_haze(1_500.0, 1_300.0));
    let ramped = with(height_haze(21_000.0, 19_000.0));
    println!("height haze: none {plain:?}, below {below:?}, above {above:?}, ramped {ramped:?}");

    for channel in 0..3 {
        assert!(
            (below[channel] - plain[channel]).abs() < 2.0,
            "channel {channel}: a band BELOW the ground must leave it clear -- {} \
             against unfogged {}",
            below[channel],
            plain[channel]
        );
    }
    assert!(
        above[2] > 252.0 && above[0] < 3.0,
        "a thin band ABOVE the ground must haze it completely: {above:?}"
    );
    assert!(
        ramped[2] < above[2] - 8.0 && ramped[0] > above[0] + 8.0,
        "the near ramp must hold a thick band's haze off at this distance: \
         ramped {ramped:?} against fully hazed {above:?}"
    );
    assert!(
        ramped[2] > plain[2] + 8.0,
        "and it must still haze some: ramped {ramped:?} against clear {plain:?}"
    );
}

/// **The lightmap plate attenuates the sun and nothing else.**
///
/// The composite is `plate * v0 + v1`: occlusion scales `v0`, the sun, and
/// `v1`, the ambient, is added whole. So a fully shadowed chunk under an
/// ambient-only light must come back unchanged, and under a sun-only light
/// black. Eden's plate stores intensity, so it is multiplied straight in.
///
/// Fails on the plate scaling the ambient as well as the sun; an inversion; the
/// sampler unbound (both frames identical); the slice index or UV wrong enough
/// to sample outside this one chunk.
#[test]
fn the_plate_attenuates_the_sun_and_leaves_the_ambient_whole() {
    let Some(device) = device_or_skip("terrain N.L lighting") else {
        return;
    };
    let flat = vec![0.0_f32; (SIDE * SIDE) as usize];
    let up = [0.0_f32, 0.0, 1.0];

    // One chunk, every cell shadowed (intensity 0), so `plate == 0` over the
    // whole fixture.
    let corners = vec![255_u8; 33 * 33];
    let all_shadowed = vec![0xff_u8; 128];
    let plate = eden_render::terrain::lightmap::bake_map(
        1,
        1,
        &[eden_render::terrain::lightmap::ChunkBake {
            corners: &corners,
            shadow: &all_shadowed,
        }],
    )
    .expect("bake a one-chunk shadowed plate");

    // The placement the mesh is built with, as the shader's one multiply-add:
    // origin at the grid's top-left, and chunks per world unit with the row
    // direction's own sign. One chunk across and down.
    let with_this_chunk = |env: TerrainEnv| {
        env.with_lightmap(
            [0.0, 0.0],
            [1.0 / (CELL * 32.0), -1.0 / (CELL * 32.0)],
            [1.0, 1.0],
        )
    };

    // ---- (1) ambient only: the plate must change nothing ----------------
    let ambient_only = terrain_light([0, 0, 0], 0.0, [255; 3], 0.5, up);
    let env = with_this_chunk(TerrainEnv::unfogged(ambient_only));
    let (lit_mean, _) = covered_mean(&frame_with_plate(&device, &flat, env, None));
    let (dark_mean, _) = covered_mean(&frame_with_plate(&device, &flat, env, Some(&plate)));
    println!("plate, ambient only: unbound {lit_mean:?}, fully shadowed {dark_mean:?}");
    for channel in 0..3 {
        assert!(
            (dark_mean[channel] - lit_mean[channel]).abs() < 2.0,
            "channel {channel}: a fully shadowed plate changed AMBIENT-only ground \
             from {} to {}. Occlusion must not touch the ambient -- it is by \
             definition the light that reaches a surface the sun does not",
            lit_mean[channel],
            dark_mean[channel]
        );
    }

    // ---- (2) sun only: the plate must take it all away ------------------
    let sun_only = terrain_light([255; 3], 1.0, [0, 0, 0], 0.0, up);
    let env = with_this_chunk(TerrainEnv::unfogged(sun_only));
    let (sunlit_mean, _) = covered_mean(&frame_with_plate(&device, &flat, env, None));
    let (shaded_mean, _) = covered_mean(&frame_with_plate(&device, &flat, env, Some(&plate)));
    println!("plate, sun only: unbound {sunlit_mean:?}, fully shadowed {shaded_mean:?}");
    assert!(
        sunlit_mean[0] > 100.0,
        "the sun-only fixture did not light the ground: {}",
        sunlit_mean[0]
    );
    for channel in 0..3 {
        assert!(
            shaded_mean[channel] < 2.0,
            "channel {channel}: a fully shadowed plate left {} of the SUN behind. \
             If this is unchanged from {}, the sampler is not reaching the shader",
            shaded_mean[channel],
            sunlit_mean[channel]
        );
    }
}

/// **A sun below the horizon contributes nothing; it does not subtract.**
///
/// The term is `max(N·L, 0)`. A sun under the ground gives a negative `N·L`,
/// and night-side ground must sit at its ambient, not below it. Eden carries the
/// sun vector unflipped (`GlobalRecord::sun_direction`), so a map with a sun
/// angle past 180° reaches this case.
///
/// `terrain.vert` also clamps `sun_colour * ndl` to `0..1`, so removing the
/// `max` alone does not fail this test. It fails on `abs` in place of the floor,
/// and on the vertex clamp moved to the fragment stage.
#[test]
fn a_sun_below_the_horizon_leaves_the_ambient_floor_alone() {
    let Some(device) = device_or_skip("terrain N.L lighting") else {
        return;
    };
    let flat = vec![0.0_f32; (SIDE * SIDE) as usize];

    // The reference: ambient only, no sun at all. This IS the floor.
    let ambient_only = terrain_light([0, 0, 0], 0.0, [255; 3], 0.5, [0.0, 0.0, 1.0]);
    let floor = frame_with(&device, &flat, TerrainEnv::unfogged(ambient_only));
    let (floor_mean, _) = covered_mean(&floor);

    // The same ambient, plus a bright sun pointing UP through the ground: `dir.z`
    // is negative, so `N·L` is negative before the `max`.
    let under = terrain_light([255; 3], 1.0, [255; 3], 0.5, [SUN_COS, 0.0, -SUN_SIN]);
    let night = frame_with(&device, &flat, TerrainEnv::unfogged(under));
    let (night_mean, _) = covered_mean(&night);

    println!("below-horizon sun: floor {floor_mean:?}, with the sun under it {night_mean:?}");
    for channel in 0..3 {
        assert!(
            (night_mean[channel] - floor_mean[channel]).abs() < 2.0,
            "channel {channel}: a sun below the horizon changed the ground from \
             {} to {}. Below {} the `max(N·L, 0)` floor is missing and the sun is \
             SUBTRACTING; above it the sun is lighting the ground it is beneath",
            floor_mean[channel],
            night_mean[channel],
            floor_mean[channel]
        );
    }

    // And the day-side sun on the same fixture IS brighter, so the assertion
    // above is not passing because the sun never reaches the ground at all.
    let over = terrain_light([255; 3], 1.0, [255; 3], 0.5, [SUN_COS, 0.0, SUN_SIN]);
    let day = frame_with(&device, &flat, TerrainEnv::unfogged(over));
    let (day_mean, _) = covered_mean(&day);
    assert!(
        day_mean[0] > floor_mean[0] + 8.0,
        "the same sun ABOVE the horizon must light the ground: {} vs the floor {}",
        day_mean[0],
        floor_mean[0]
    );
}

#[test]
fn flat_ground_still_comes_back_at_the_value_the_old_lerp_computed() {
    let Some(device) = device_or_skip("terrain N.L lighting") else {
        return;
    };
    // Flat: every normal is `(0, 0, -1)`, so `N·L` is exactly the elevation and
    // the two composites must agree.
    let flat = vec![0.0_f32; (SIDE * SIDE) as usize];
    let pixels = frame(&device, &flat, [SUN_COS, 0.0, SUN_SIN]);
    let (mean, count) = covered_mean(&pixels);

    // The OLD lerp's own expression, spelled out through `terrain_light`:
    // `albedo * saturate(ambient + sun·dir.z)`, per channel.
    let light = terrain_light(
        SUN_BGR,
        SUN_INTENSITY,
        AMBIENT_BGR,
        AMBIENT_INTENSITY,
        [SUN_COS, 0.0, SUN_SIN],
    );
    let want = [
        DEBUG_ALBEDO[0] * light.diffuse_plus_ambient[0] * 255.0,
        DEBUG_ALBEDO[1] * light.diffuse_plus_ambient[1] * 255.0,
        DEBUG_ALBEDO[2] * light.diffuse_plus_ambient[2] * 255.0,
    ];
    println!("flat: mean {mean:?} over {count} texels, old lerp wants {want:?}");
    for channel in 0..3 {
        assert!(
            (mean[channel] - want[channel]).abs() < 2.0,
            "channel {channel}: flat ground came back {} and the old lerp \
             computed {}. The N·L composite must not change a flat map -- if this is near \
             the ambient alone, `L` lost its negation and `N·L` clamps to 0",
            mean[channel],
            want[channel]
        );
    }
}

/// A white lamp 200 units above the middle of the one-chunk fixture, its range
/// covering the whole chunk.
fn lamp() -> OmniLight {
    OmniLight {
        position: [1536.0, -1536.0, -200.0],
        colour: [1.0; 3],
        intensity: 3.0,
        far: Some(4000.0),
    }
}

/// **The map's point lights reach the ground, in `v1`, and 8 of them draw
/// none.** Ambient only (dim, no sun), so `v1` is the only lit term and is not
/// saturated. Fails if the lamps never reach `terrain.vert` (one lamp == none),
/// if the chunk gather keeps 8 (eight == none fails) or drops below 7 (seven ==
/// one fails).
#[test]
fn the_maps_point_lights_light_the_ground_and_eight_draw_none() {
    let Some(device) = device_or_skip("terrain N.L lighting") else {
        return;
    };
    let flat = vec![0.0_f32; (SIDE * SIDE) as usize];
    let dim = terrain_light([0, 0, 0], 0.0, [255; 3], 0.25, [0.0, 0.0, 1.0]);
    let env = TerrainEnv::unfogged(dim);
    let mean =
        |lamps: &[OmniLight]| covered_mean(&frame_lit(&device, &flat, env, (None, lamps), 1.0)).0;
    let none = mean(&[]);
    let one = mean(&[lamp()]);
    let seven = mean(&[lamp(); 7]);
    let eight = mean(&[lamp(); 8]);
    println!("lamps: none {none:?}, one {one:?}, seven {seven:?}, eight {eight:?}");
    for channel in 0..3 {
        assert!(
            one[channel] > none[channel] + 4.0,
            "channel {channel}: one lamp over the chunk left the ground at {} (none: {})",
            one[channel],
            none[channel]
        );
        assert!(
            seven[channel] > one[channel] + 4.0,
            "channel {channel}: seven lamps {} are not brighter than one {}",
            seven[channel],
            one[channel]
        );
        assert!(
            (eight[channel] - none[channel]).abs() < 2.0,
            "channel {channel}: eight lamps drew {}, not the unlit {}; the gather \
             keeps 8 and the key's `& 7` makes that none",
            eight[channel],
            none[channel]
        );
    }
}

/// **A clip plane cuts the ground past it, and no other pass is cut.** The
/// slope's `z` runs from 0 to 768, so a plane at 384 keeps about half of what
/// the whole draw covers, pixel for pixel the same, in the same scene. Fails
/// with `TERRAIN_CLIP` left 0 in the clipped pipeline, or the wrong pipeline
/// picked.
#[test]
fn a_clip_plane_cuts_the_ground_past_it() {
    let Some(device) = device_or_skip("terrain clip plane") else {
        return;
    };
    let (mesh, tiles, view_proj) = fixture_at(&tilted_heights(), 1.0);
    let target = OffscreenTarget::with_depth(&device, EXTENT).expect("a depth target");
    let scene = TerrainScene::new(&device, target.subpass(), &mesh, &tiles).expect("a scene");
    let light = terrain_light(
        SUN_BGR,
        SUN_INTENSITY,
        AMBIENT_BGR,
        AMBIENT_INTENSITY,
        [SUN_COS, 0.0, SUN_SIN],
    );
    let draw = |clip_z: f32| {
        let mut builder = target.begin_command_buffer().expect("a command buffer");
        target.begin(&mut builder, CLEAR).expect("begin the pass");
        scene
            .record_clipped(
                &mut builder,
                EXTENT,
                CameraRelative::folded(view_proj),
                (FLAT_ALBEDO_OPTIONS, TerrainEnv::unfogged(light)),
                clip_z,
            )
            .expect("record the terrain draw");
        target.finish(builder).expect("finish the pass")
    };
    let whole = draw(f32::INFINITY);
    let half = draw(FALL_PER_CELL * (SIDE - 1) as f32 * 0.5);
    let (_, all) = covered_mean(&whole);
    let (_, kept) = covered_mean(&half);
    println!("clip plane: {kept} of {all} texels kept");
    assert!(
        kept * 10 > all * 3 && kept * 10 < all * 7,
        "{kept} of {all} kept"
    );
    let clear = clear8();
    let moved = whole
        .as_chunks::<4>()
        .0
        .iter()
        .zip(half.as_chunks::<4>().0)
        .filter(|(a, b)| a != b && b[..3] != clear)
        .count();
    assert_eq!(moved, 0, "a kept texel changed");
}
