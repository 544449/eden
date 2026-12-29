//! From `map_surface/markers/tests.rs`.

#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]

use eden_client::char_bar::{
    BAR_LIFT, BAR_WIDTH, BarSize, BarState, MarkerMesh, arrow_mesh, bar_mesh, camera_direction_2d,
};
use eden_render::offscreen_map::OffscreenMap;
use eden_render::terrain::pass::CameraRelative;

use crate::map_surface::markers::{set_images, set_markers};
use eden_render::WorldFrame as _;

const EXTENT: [u32; 2] = [320, 240];
/// Mid blue: the dark glass darkens it, and it is neither red, gold nor grey.
const CLEAR: [f32; 4] = [0.0, 0.0, 0.5, 1.0];
/// The agent's cylinder top.
const TOP: [f32; 3] = [0.0, 0.0, -100.0];
/// The bar's centre height.
const BAR_Z: f32 = TOP[2] - BAR_LIFT;
/// Level with the bar, 60 south of it.
const EYE: [f32; 3] = [0.0, -60.0, BAR_Z];
/// A foe's consider colour.
const FOE: u32 = 0xFFFF_0000;

fn look_at() -> [f32; 3] {
    [TOP[0], TOP[1], BAR_Z]
}

fn view() -> CameraRelative {
    let target = look_at();
    let toward = [target[0] - EYE[0], target[1] - EYE[1], target[2] - EYE[2]];
    let cam = eden_render::camera::camera(
        [0.0; 3],
        toward,
        [0.0, 0.0, -1.0],
        60.0_f32.to_radians(),
        EXTENT[0] as f32 / EXTENT[1] as f32,
        1.0,
        1_000.0,
    )
    .expect("a camera");
    let mut view_proj = [[0.0_f32; 4]; 4];
    for (column, chunk) in view_proj
        .iter_mut()
        .zip(cam.to_col_major_array().as_chunks::<4>().0.iter())
    {
        column.copy_from_slice(chunk);
    }
    CameraRelative::new(view_proj, EYE)
}

fn pixel_of(world: [f32; 3]) -> (u32, u32) {
    let c = view();
    let v = [
        world[0] - c.camera_pos[0],
        world[1] - c.camera_pos[1],
        world[2] - c.camera_pos[2],
        1.0,
    ];
    let mut clip = [0.0_f32; 4];
    for (i, slot) in clip.iter_mut().enumerate() {
        *slot = (0..4).map(|j| c.view_proj[j][i] * v[j]).sum();
    }
    let x = (clip[0] / clip[3] * 0.5 + 0.5) * EXTENT[0] as f32;
    let y = (clip[1] / clip[3] * 0.5 + 0.5) * EXTENT[1] as f32;
    (x as u32, y as u32)
}

fn texel(pixels: &[u8], (x, y): (u32, u32)) -> [u8; 3] {
    let at = ((y * EXTENT[0] + x) * 4) as usize;
    [pixels[at], pixels[at + 1], pixels[at + 2]]
}

/// The bar's mid line at `t` of its width (0 the fill's start), scale `k`.
fn along_bar(t: f32, k: f32) -> [f32; 3] {
    let d = camera_direction_2d(EYE, look_at());
    let y = k * (t * BAR_WIDTH - BAR_WIDTH * 0.5);
    [TOP[0] + d[1] * y, TOP[1] - d[0] * y, BAR_Z]
}

fn red(t: [u8; 3]) -> bool {
    i32::from(t[0]) > i32::from(t[1]) + 40 && i32::from(t[0]) > i32::from(t[2]) + 40
}

fn gold(t: [u8; 3]) -> bool {
    t[0] > 120 && t[1] > 90 && i32::from(t[2]) + 30 < i32::from(t[1])
}

/// Within a few levels of [`CLEAR`].
fn cleared(t: [u8; 3]) -> bool {
    let clear = CLEAR.map(|c| (c * 255.0).round() as u8);
    t.iter()
        .zip(clear)
        .all(|(have, want)| have.abs_diff(want) <= 6)
}

/// Non-clear texels on the row through `world`.
fn row_extent(pixels: &[u8], world: [f32; 3]) -> usize {
    let (_, y) = pixel_of(world);
    (0..EXTENT[0])
        .filter(|&x| !cleared(texel(pixels, (x, y))))
        .count()
}

/// The archive's bar and arrow images on a headless map, the camera on the
/// bar; `None` (after a skip line) without the archive.
fn surface() -> Option<OffscreenMap> {
    let Some(game_dat) = std::env::var_os("EDEN_GAME_DAT") else {
        assert!(
            std::env::var("EDEN_REQUIRE_GAME_DAT").as_deref() != Ok("1"),
            "EDEN_REQUIRE_GAME_DAT=1 and EDEN_GAME_DAT is not set"
        );
        println!("SKIPPED -- NOT A PASS: set EDEN_GAME_DAT");
        return None;
    };
    let loader =
        eden_client::agent_model::AgentLoader::open_legacy_archive(std::path::Path::new(&game_dat))
            .expect("the archive opens");
    let mut map = OffscreenMap::headless(
        EXTENT,
        crate::map_controls::map_scene_camera(),
        eden_render::light::rig_uniform(),
    )
    .expect("an offscreen map");
    assert_eq!(
        set_images(&mut map, |id| loader.load_texture(id)),
        Vec::<u32>::new(),
        "both images decode"
    );
    map.set_terrain_view(view(), [1.0, 1.0, 0.0, 0.0]);
    Some(map)
}

fn shoot(map: &mut OffscreenMap, meshes: &[MarkerMesh], name: &str) -> Vec<u8> {
    assert_eq!(set_markers(map, meshes), 0);
    let pixels = map.render(CLEAR).expect("a frame");
    assert_eq!(
        map.marker_stats().drawn,
        meshes.len(),
        "{:?}",
        map.marker_stats()
    );
    let bmp = eden_render::bmp::rgba8_to_bmp(&pixels, EXTENT).expect("encode");
    std::fs::write(
        std::env::temp_dir().join(format!("eden-char-bar-{name}.bmp")),
        bmp,
    )
    .expect("write the picture");
    pixels
}

fn bar(fraction: f32, highlighted: bool) -> MarkerMesh {
    let d = camera_direction_2d(EYE, look_at());
    bar_mesh(
        1,
        &BarState {
            fraction,
            highlighted,
        },
        BarSize::default(),
        TOP,
        d,
        FOE,
    )
}

/// On the real images, a full bar is the consider colour left to right; at 0.5
/// the right half is the frame alone (quad D's transparent rows) and the fill
/// starts on the screen's left; highlighted is 2.25× as wide with a gold frame
/// where the plain one has none; the arrow is a grey body with a gold rim.
///
/// Fails if the colour does not modulate pass 0, pass 1 is not over it, quad D
/// samples the fill, the basis is mirrored, the frame row is wrong or the
/// arrow's layers are swapped. An archive whose 95099 / 104587 differ could
/// also fail it (the thresholds are loose).
#[test]
#[ignore = "requires the real Gw.dat (4.2 GB) and a Vulkan device"]
fn the_bar_and_arrow_draw_as_the_client_draws_them() {
    let Some(mut map) = surface() else {
        return;
    };
    let full = shoot(&mut map, &[bar(1.0, false)], "full");
    for t in [0.15, 0.35, 0.65, 0.85] {
        let at = texel(&full, pixel_of(along_bar(t, 1.0)));
        assert!(red(at), "a full bar is the consider colour at {t}: {at:?}");
    }

    let half = shoot(&mut map, &[bar(0.5, false)], "half");
    for t in [0.15, 0.35] {
        let at = texel(&half, pixel_of(along_bar(t, 1.0)));
        assert!(red(at), "filled at {t}: {at:?}");
    }
    for t in [0.65, 0.85] {
        let at = texel(&half, pixel_of(along_bar(t, 1.0)));
        assert!(!red(at), "empty at {t}: {at:?}");
        assert!(!cleared(at), "the frame's glass at {t}: {at:?}");
    }
    assert!(
        pixel_of(along_bar(0.15, 1.0)).0 < pixel_of(along_bar(0.85, 1.0)).0,
        "the fill runs left to right on the screen"
    );

    let plain = shoot(&mut map, &[bar(0.0, false)], "plain");
    let lit = shoot(&mut map, &[bar(0.0, true)], "highlighted");
    let ratio = row_extent(&lit, along_bar(0.5, 1.0)) as f32
        / row_extent(&plain, along_bar(0.5, 1.0)) as f32;
    assert!((2.1..=2.4).contains(&ratio), "2.25× as wide: {ratio}");
    let golds = |pixels: &[u8]| {
        pixels
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|t| gold([t[0], t[1], t[2]]))
            .count()
    };
    assert_eq!(golds(&plain), 0, "the plain frame is dark");
    assert!(
        golds(&lit) > 50,
        "the highlighted frame is gold: {}",
        golds(&lit)
    );

    let d = camera_direction_2d(EYE, look_at());
    let arrow = shoot(
        &mut map,
        &[arrow_mesh(1, TOP, d, 0.0, 0xFFFF_FFFF)],
        "arrow",
    );
    let greys = arrow
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|t| {
            let [r, g, b] = [t[0], t[1], t[2]].map(i32::from);
            (60..=230).contains(&r) && (r - g).abs() < 16 && (g - b).abs() < 16
        })
        .count();
    assert!(greys > 100, "a grey body: {greys}");
    assert!(golds(&arrow) > 10, "a gold rim: {}", golds(&arrow));
}
