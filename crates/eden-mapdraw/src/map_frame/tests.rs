#![allow(
    clippy::float_cmp,
    reason = "the colours and fog operands are compared bit for bit on purpose: each is a copy of a literal, and an epsilon would hide the swap under test"
)]

use std::collections::BTreeMap;

use eden_client::map_content::sky::MapSky;
use eden_render::controls::Orbit;
use eden_render::light::{CLEAR_COLOUR, TerrainLight};
use eden_render::water::disc::PlanePlacement;

use crate::map_controls::FOV_Y;

use super::{
    ViewProj, chunk_corners, clear_colour, cut_out, error_chain, fog_environment, frame_views,
    part_atlas, scene_haze, water_disc,
};

/// **A chunk's corners are its own 33x33 window of the bordered grid, and past
/// the grid is lit.** Fails on: a chunk stride of 33 instead of 32 (chunk 1
/// starts one column late), row and column swapped, or 0 past the edge (a black
/// band along two sides of the map).
#[test]
fn a_plate_chunk_reads_its_own_window_and_past_the_grid_is_lit() {
    // A 40 x 35 bordered grid whose value is (x + 3y) mod 251.
    let (columns, rows) = (40_u32, 35_u32);
    let value = |x: u32, y: u32| u8::try_from((x + 3 * y) % 251).expect("< 251");
    let intensity: Vec<u8> = (0..rows)
        .flat_map(|y| (0..columns).map(move |x| value(x, y)))
        .collect();
    let first = chunk_corners(&intensity, columns, rows, [0, 0]);
    assert_eq!(first.len(), 33 * 33);
    assert_eq!(first[0], value(0, 0));
    assert_eq!(first[32], value(32, 0));
    assert_eq!(first[33 * 2 + 5], value(5, 2));
    let second = chunk_corners(&intensity, columns, rows, [1, 0]);
    assert_eq!(second[0], value(32, 0), "chunk 1 starts at column 32");
    assert_eq!(second[7], value(39, 0));
    assert_eq!(second[8], u8::MAX, "column 40 is past the grid: lit");
    let below = chunk_corners(&intensity, columns, rows, [0, 1]);
    assert_eq!(below[0], value(0, 32), "chunk row 1 starts at row 32");
    assert_eq!(below[33 * 2], value(0, 34));
    assert_eq!(below[33 * 3], u8::MAX, "row 35 is past the grid: lit");
}

/// The haze colour every test here uses: `color_bgr [51, 102, 204]` read
/// the client's way, so red 204, green 102, blue 51.
///
/// **Three distinct, non-grey channels**, so a red/blue swap on any one
/// consumer lands on a different value rather than cancelling.
const HAZE: [f32; 3] = [204.0 / 255.0, 102.0 / 255.0, 51.0 / 255.0];

/// A sky with the given haze colour and fog operands.
///
/// **Built as a literal, not through `MapSky::new`**, because this crate
/// has no `eden-assets` edge to name a `HazeRecord` with, and adding one
/// for a test is a dependency the crate rules refuse. The shell's
/// descriptor is borrowed from a water disc: nothing under test reads the
/// shell's geometry, only the scalars beside it.
fn sky(haze_color: [f32; 3], fog_params: [f32; 4]) -> MapSky {
    let placement = PlanePlacement::game_water(0.0).expect("a flat plane places");
    let disc = water_disc(&placement).expect("the disc builds");
    MapSky {
        desc: disc.desc(),
        vertices: Vec::new(),
        indices: Vec::new(),
        radius: 33_941.0,
        haze_color,
        fog_params,
        haze_scale: [4.0, -0.25],
        cloud_scroll_rate: 0.125,
        cloud_scroll_rate_2: 0.0,
        cloud_shell_scale: 0.5,
        cloud_shell: None,
        sky_zones: eden_client::map_content::sky::SkyZones::default(),
        volume_skies: Vec::new(),
        ramp: None,
        cloud: None,
        sun_direction: [0.0, 0.0, 1.0],
        sun_half_extent: 0.0,
        sun: None,
        sheets: Vec::new(),
        cloud_zones: eden_client::map_content::sky::CloudZones::default(),
        haze_zones: eden_client::map_content::sky::HazeZones::default(),
        haze_multiplier: eden_client::map_content::sky::MAX_DETAIL_HAZE_MULTIPLIER,
    }
}

/// The fog operands `HazeRecord::fog_params` yields for start 1000, end
/// 20000 and map 248's height band (0, -530): `[-1 / span, end / span, 1/d,
/// top/d]`. None is `0` or `1` except `top/d`, a swapped pair is two orders
/// of magnitude off, and the height half is live so a join that drops `zw`
/// shows.
const FOG_1000_20000: [f32; 4] = [-1.0 / 19_000.0, 20_000.0 / 19_000.0, 1.0 / 530.0, 1.0];

/// An orbit **far off the origin**: focus 41,000 east and 27,500 south of
/// it, above the ground, turned and pitched.
///
/// Off the origin because the terrain matrix is built with the camera AT
/// the origin and `Scene`'s is not: an eye at the origin makes the two
/// encodings identical whatever either does with the translation.
fn far_orbit() -> Orbit {
    Orbit::new(
        crate::map_controls::map_basis().expect("the map basis"),
        [41_000.0, -27_500.0, -3_200.0],
        0.7,
        0.5,
        1_500.0,
    )
    .expect("a valid orbit")
}

/// 21:9: non-square, and past the 16:9 clamp, so an aspect read from the
/// wrong axis cannot land on the same matrix.
const ASPECT_21_9: f32 = 21.0 / 9.0;

/// A map whose `MapParameters::flags` does **not** carry `0x20`.
///
/// Named rather than a bare `false` at the fog tests' call sites: those tests
/// are about the haze, and a positional `bool` beside an `Option<&MapSky>` is
/// exactly the argument a later reader transposes.
const NOT_DOUBLED: bool = false;

/// `m * v` for a column-major `ViewProj`.
fn apply(m: &ViewProj, v: [f32; 4]) -> [f32; 4] {
    let mut out = [0.0_f32; 4];
    for (row, slot) in out.iter_mut().enumerate() {
        *slot = (0..4).map(|column| m[column][row] * v[column]).sum();
    }
    out
}

/// **THE FOG, THE SKY'S RIM AND THE CLEAR ARE ONE COLOUR, FROM ONE FIELD.**
///
/// Two sources for that colour are the highest-risk detail
/// in the port: the shell's bottom rim IS the haze colour and distant
/// terrain fogs to it, so a second source is a seam at the horizon.
///
/// Fails on any one of the three consumers taking the colour reversed, from a
/// different field, or from a constant. The fixture's channels are distinct so
/// the reversal cannot cancel, and each consumer is compared against the
/// literal as well as against the others, so all three drifting together fails
/// too.
#[test]
fn the_fog_the_sky_rim_and_the_clear_are_one_colour() {
    let sky = sky(HAZE, FOG_1000_20000);

    let env = fog_environment(TerrainLight::UNLIT, Some(&sky), NOT_DOUBLED);
    let (_, sky_frame) =
        frame_views(&far_orbit(), ASPECT_21_9, FOV_Y, Some(&sky)).expect("the orbit is a camera");
    let sky_frame = sky_frame.expect("a map with a sky gets a sky frame");
    let clear = clear_colour(Some(&sky));

    assert_eq!(
        env.fog_colour,
        [HAZE[0], HAZE[1], HAZE[2], 0.0],
        "terrain fog"
    );
    assert_eq!(sky_frame.haze_color, HAZE, "sky rim");
    assert_eq!(clear, [HAZE[0], HAZE[1], HAZE[2], 1.0], "clear");

    // And a map with no sky: no fog, no sky frame, the renderer's clear.
    let bare = fog_environment(TerrainLight::UNLIT, None, NOT_DOUBLED);
    assert_eq!(bare.fog_params, [0.0, 1.0, 0.0, 0.0]);
    let (_, no_sky) = frame_views(&far_orbit(), ASPECT_21_9, FOV_Y, None).expect("a camera");
    assert!(no_sky.is_none());
    assert_eq!(clear_colour(None), CLEAR_COLOUR);
}

/// **THE PROPS AND THE WATER FOG TO THE SAME COLOUR AS THE GROUND AND THE
/// SKY, AND WITH THE SAME OPERANDS.**
///
/// Four consumers of one haze colour: `terrain.frag`, `mesh.frag`,
/// `water.frag` and the sky shell's rim. The client guarantees horizon continuity by
/// construction, so a second source is a visible seam —
/// `the_fog_the_sky_rim_and_the_clear_are_one_colour` covers the first and the
/// last; this covers the other two.
///
/// Fails on: `scene_haze` reading `MapSky` again rather than the chosen
/// `TerrainEnv` (which diverges on an interior, where `fog_environment` chooses
/// `unfogged` and `MapSky` is `None`); the operands swapped; the colour
/// reversed. The fixture's three channels are distinct so a reversal cannot
/// cancel, and the unfogged arm is checked too, because *that* is where a
/// second source and this one disagree.
#[test]
fn the_props_and_the_water_take_the_grounds_own_haze() {
    let lit = sky(HAZE, FOG_1000_20000);
    let env = fog_environment(TerrainLight::UNLIT, Some(&lit), NOT_DOUBLED);
    let (params, colour) = scene_haze(&env);
    assert_eq!(params, FOG_1000_20000, "the props' operands are the map's");
    assert_eq!(
        colour,
        [HAZE[0], HAZE[1], HAZE[2], 0.0],
        "the props' haze colour is the ground's"
    );

    // **THE INTERIOR IS THE CASE THAT SEPARATES THIS FROM READING `MapSky`.**
    // A map with no sky record draws unfogged, and `fog_environment` is what
    // decides that. A `scene_haze` that went back to the sky would have no
    // pair to read here at all.
    let bare = fog_environment(TerrainLight::UNLIT, None, NOT_DOUBLED);
    let (bare_params, _) = scene_haze(&bare);
    assert_eq!(
        bare_params,
        [0.0, 1.0, 0.0, 0.0],
        "an unfogged map must hand the props the client's own hazeMode-2 \
         pair, which is the no-op -- not the last map's fog"
    );
}

/// **THE MAP'S MOD2X LATCH REACHES THE SHADER, AND IT IS NOT A CONSTANT.**
///
/// `MapParameters::flags & 0x20` doubles the whole ground in the client
/// (`MapTerrain::mod2x` carries the client's rule). The flag is decoded in
/// `eden-client` and consumed in `terrain.frag`, and **this call is the only
/// thing between them** — so if it drops the argument, every doubled map draws
/// at half the client's brightness and nothing else in the workspace notices.
///
/// Fails on: `fog_environment` ignoring `mod2x`, hard-coding either verdict, or
/// inverting it. Each of the four (fogged, unfogged) x (doubled, not)
/// combinations is asserted, because the latch is applied AFTER the two
/// `TerrainEnv` constructors and a `.with_mod2x` attached to only one arm of
/// the `map_or_else` passes a test that checks one.
#[test]
fn the_maps_mod2x_latch_reaches_the_terrain_environment() {
    let lit = sky(HAZE, FOG_1000_20000);
    for (what, sky_arg) in [("fogged", Some(&lit)), ("unfogged", None)] {
        let doubled = fog_environment(TerrainLight::UNLIT, sky_arg, true);
        let plain = fog_environment(TerrainLight::UNLIT, sky_arg, NOT_DOUBLED);
        assert!(
            (doubled.sun_colour[3] - 2.0).abs() < f32::EPSILON,
            "{what}: a map with flags & 0x20 must reach the shader as x2, found {}",
            doubled.sun_colour[3]
        );
        assert!(
            (plain.sun_colour[3] - 1.0).abs() < f32::EPSILON,
            "{what}: a map without the flag must be x1, found {}",
            plain.sun_colour[3]
        );
        // And the latch is the ONLY difference: a `with_mod2x` that also
        // disturbed the fog would pass the two assertions above.
        let mut restored = doubled;
        restored.sun_colour[3] = plain.sun_colour[3];
        assert_eq!(restored, plain, "{what}: the latch changed a second field");
    }
}

/// **BOTH PASSES DRAW WITH THE CLIENT'S NEAR 46.875 AND FAR 48,000, AND A
/// 5,000-UNIT FOG DOES NOT MOVE THE FAR PLANE.**
///
/// The terrain matrix is camera-relative and `Scene`'s is not, so they are
/// compared the only way two encodings of one camera can be: every point
/// `p` must land on the same clip coordinates through `terrain * (p - eye)`
/// as through `scene * p`. The scene matrix is built here with
/// `eden_render::camera::camera` and **the literal planes** `46.875` and
/// `48000.0` -- the call `Scene::chosen_pose_camera` makes, with its
/// constants written out, because comparing against `CLIENT_NEAR_FAR`
/// would move with a wrong constant.
///
/// Fails when the terrain pass's far is set to 5,000 (which is also exactly
/// what coupling far to this sky's fog end looks like), or
/// `CLIENT_Z_FAR = 4800` on both passes: the point at view depth 48,000 no
/// longer lands on the far plane, and the points in between land at a
/// different depth from the scene matrix. The eye is 49,000 units off the
/// origin and the aspect is 21:9, so a translation applied twice or an aspect
/// read square cannot agree either. The tolerance, 1e-4 in NDC, is far above
/// `f32` rounding at these distances and far below the 8e-3 a 5,000 far moves
/// the depth by.
#[test]
fn both_passes_take_the_clients_planes_and_the_fog_does_not_move_them() {
    const NEAR: f32 = 46.875;
    const FAR: f32 = 48_000.0;
    // Fog from 1,000 to 5,000: the value a far plane coupled to fog would
    // take.
    let fog_5000 = [-1.0 / 4_000.0, 5_000.0 / 4_000.0, 0.0, 0.0];
    let sky = sky(HAZE, fog_5000);
    let orbit = far_orbit();
    let (terrain, sky_frame) =
        frame_views(&orbit, ASPECT_21_9, FOV_Y, Some(&sky)).expect("the orbit is a camera");
    assert_eq!(
        sky_frame.expect("a sky frame").view_proj,
        terrain,
        "the sky takes the terrain's matrix"
    );

    let eye = orbit.eye();
    let scene = eden_render::camera::camera(
        eye,
        orbit.focus(),
        [0.0, 0.0, -1.0],
        crate::map_controls::FOV_Y,
        ASPECT_21_9,
        NEAR,
        FAR,
    )
    .expect("the scene's camera");

    let focus = orbit.focus();
    let mut forward = [focus[0] - eye[0], focus[1] - eye[1], focus[2] - eye[2]];
    let length = forward.iter().map(|v| v * v).sum::<f32>().sqrt();
    for v in &mut forward {
        *v /= length;
    }

    let ndc = |offset: [f32; 3]| -> ([f32; 3], [f32; 3]) {
        let t = apply(&terrain, [offset[0], offset[1], offset[2], 1.0]);
        let s = scene.view_projection().mul_vec4([
            eye[0] + offset[0],
            eye[1] + offset[1],
            eye[2] + offset[2],
            1.0,
        ]);
        (
            [t[0] / t[3], t[1] / t[3], t[2] / t[3]],
            [s[0] / s[3], s[1] / s[3], s[2] / s[3]],
        )
    };

    // On the view axis, the two planes exactly: 0 at near, 1 at far.
    let at = |d: f32| [forward[0] * d, forward[1] * d, forward[2] * d];
    let near_ndc = ndc(at(NEAR)).0[2];
    let far_ndc = ndc(at(FAR)).0[2];
    assert!(near_ndc.abs() < 1e-4, "near plane at NDC z {near_ndc}");
    assert!((far_ndc - 1.0).abs() < 1e-4, "far plane at NDC z {far_ndc}");

    // And every point between, off the axis too, lands where the scene's
    // matrix puts it -- x and y as well as depth, so the aspect and the
    // view's orientation are held to the scene's too.
    for d in [60.0, 1_000.0, 4_999.0, 5_001.0, 20_000.0, 47_000.0] {
        let mut offset = at(d);
        offset[0] += 0.1 * d;
        offset[2] -= 0.05 * d;
        let (t, s) = ndc(offset);
        for axis in 0..3 {
            assert!(
                (t[axis] - s[axis]).abs() < 1e-4,
                "at depth {d} the terrain lands at NDC {t:?} and the scene at {s:?}"
            );
        }
    }
}

/// **THE WATER DISC IS BUILT AT THE CLIENT'S 33,941, NOT THE CONSTRUCTOR'S
/// 28,072.**
///
/// Fails on: `WATER_PLACEHOLDER_RADIUS` at the call site, the 17 % ocean. The rim is
/// asserted **absolutely**, in world units, where the outer ring's segment 0
/// lies (`+x`, `cos 0 = 1`, so exactly the radius); the other extents are
/// bounded by the radius and the `y` extents must be mirror images, so a disc
/// off its centre fails too. The plane sits at `z = -1200` rather than `0`, so
/// a disc built at the wrong height cannot pass either.
#[test]
fn the_water_disc_reaches_the_clients_radius() {
    const RADIUS: f32 = 33_941.0;
    const STEP: f32 = 0.004;
    let placement = PlanePlacement::game_water(-1_200.0).expect("the plane places");
    let disc = water_disc(&placement).expect("the disc builds");
    let (min, max) = disc.bounds();
    println!("water disc bounds {min:?} .. {max:?}");
    for (what, value, expected) in [
        ("max x", max[0], RADIUS),
        ("min z", min[2], -1_200.0),
        ("max z", max[2], -1_200.0),
        ("y symmetry", max[1] + min[1], 0.0),
    ] {
        assert!(
            (value - expected).abs() <= STEP,
            "{what} is {value}, expected {expected}"
        );
    }
    for (what, value) in [("min x", min[0]), ("max y", max[1]), ("min y", min[1])] {
        assert!(
            value.abs() <= RADIUS + STEP && value.abs() > 0.99 * RADIUS,
            "{what} is {value}, outside the rim of a {RADIUS} disc"
        );
    }
}

/// **A PART WEARS THE ATLAS UPLOADED FOR ITS OWN TEXTURE ID, AND NOTHING
/// ELSE.**
///
/// Fails on the lookup returning `None` (every prop draws `PROP_COLOUR`), keyed
/// on anything but the file id, or answering for an id that was named and never
/// uploaded -- which would bind an empty atlas and draw the part opaque black.
/// The ids are not small and not adjacent to the handles, so an index cannot
/// stand in for an id.
#[test]
fn a_part_wears_the_atlas_uploaded_for_its_own_texture_id() {
    let uploaded: BTreeMap<u32, u8> = [(70_011, 1), (70_257, 2)].into_iter().collect();
    assert_eq!(part_atlas(Some(70_011), &uploaded), Some(1));
    assert_eq!(part_atlas(Some(70_257), &uploaded), Some(2));
    assert_eq!(
        part_atlas(Some(99_999), &uploaded),
        None,
        "named, not uploaded"
    );
    assert_eq!(part_atlas(None, &uploaded), None, "names no texture");
}

/// An error with one cause beneath it, the shape `RenderError::Vulkan` is.
#[derive(Debug)]
struct Outer(Inner);

impl std::fmt::Display for Outer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("create the terrain descriptor set failed")
    }
}

impl std::error::Error for Outer {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.0)
    }
}

#[derive(Debug)]
struct Inner;

impl std::fmt::Display for Inner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("binding 2 is declared and nothing is written to it")
    }
}

impl std::error::Error for Inner {}

/// **The cut-out crosses the seam unchanged.**
///
/// `cut_out` is a rename and this test says so: the composition root must
/// not clamp, default, round or flip anything, because which reference a
/// material asks for is settled by the client's rule in
/// `eden_assets::material::alpha_test`.
///
/// Fails on a negated `greater_equal` (leaf and hole swap, and the picture
/// still looks like foliage); a reference scaled, clamped to 0.5, or rounded to
/// a byte; and a `None` turned into a default test, which would punch holes in
/// every untested surface.
#[test]
fn the_cut_out_crosses_the_seam_unchanged() {
    // The two references the game's data produces are 0x80 and 0x01, both
    // GEQUAL.
    for raw in [0x00_u8, 0x01, 0x80, 0xC0, 0xFF] {
        let reference = f32::from(raw) / 255.0;
        assert_eq!(
            cut_out(Some((true, reference))),
            Some(eden_render::AlphaTest {
                greater_equal: true,
                reference,
            }),
            "GEQUAL {raw:#04x}"
        );
        assert_eq!(
            cut_out(Some((false, reference))),
            Some(eden_render::AlphaTest {
                greater_equal: false,
                reference,
            }),
            "LESSEQUAL {raw:#04x}"
        );
    }
    assert_eq!(cut_out(None), None, "no test must stay no test");
}

/// **A MAP-FRAME FAILURE PRINTS THE CAUSE UNDER THE CONTEXT.**
///
/// Fails when the walk is skipped (`error.to_string()` alone); the order,
/// outermost first, is the property.
#[test]
fn a_frame_failure_prints_the_cause_beneath_the_context() {
    assert_eq!(
        error_chain(&Outer(Inner)),
        "create the terrain descriptor set failed -- caused by: binding 2 is declared \
         and nothing is written to it"
    );
    assert_eq!(
        error_chain(&Inner),
        "binding 2 is declared and nothing is written to it"
    );
}
