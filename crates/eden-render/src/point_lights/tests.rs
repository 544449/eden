#![allow(clippy::expect_used, reason = "tests")]

use super::{
    Highlights, LightBinding, LightFade, MAX_POINT_LIGHTS, PointLight, PointLightUniform,
    PointLights,
};
use crate::terrain::pass::CameraRelative;

/// An eye at the origin that looks along +X.
fn camera() -> CameraRelative {
    let look = crate::camera::camera(
        [0.0; 3],
        [1.0, 0.0, 0.0],
        [0.0, 0.0, -1.0],
        1.0,
        1.0,
        48.0,
        30_000.0,
    )
    .expect("a camera");
    CameraRelative::new(look.view_projection().cols, [0.0; 3])
}

fn light(position: [f32; 3]) -> PointLight {
    PointLight {
        position,
        radius: 100.0,
        colour: [1.0, 0.5, 0.25],
        wrap: 0.3,
        share: 1.0,
        size: 0.0,
        narrow: false,
    }
}

/// **Only lights that reach something the camera sees are written**, in
/// their order, and no more than the shader's rows; one behind the eye whose
/// light reaches past it stays. A narrow one's reach is written below 0.
///
/// Fails without the `seen` filter: five rows, the one behind first.
#[test]
fn a_light_that_reaches_nothing_seen_is_not_written() {
    let near = light([1_000.0, 0.0, 0.0]);
    let around = light([-20.0, 0.0, 0.0]);
    let lights = PointLights {
        lights: vec![
            light([-1_000.0, 0.0, 0.0]),
            near,
            light([1_000.0, 5_000.0, 0.0]),
            PointLight {
                radius: 0.0,
                ..near
            },
            around,
        ],
        night: 1.0,
        ..PointLights::default()
    };
    let block = PointLightUniform::new(&lights, (&camera(), None), 1.0);
    let [count, fill, ..] = block.head;
    assert_eq!(count.to_bits(), 2.0_f32.to_bits());
    assert!((fill - 0.25).abs() < 1e-6, "by night: {fill}");
    let [first, second, third, ..] = block.rows;
    assert_eq!(first, [[1_000.0, 0.0, 0.0, 100.0], [1.0, 0.5, 0.25, 0.3]]);
    assert_eq!(second, [[-20.0, 0.0, 0.0, 100.0], [1.0, 0.5, 0.25, 0.3]]);
    assert_eq!(third, [[0.0; 4]; 2], "the rest is empty");
    let narrow = PointLights {
        lights: vec![PointLight {
            narrow: true,
            ..near
        }],
        ..PointLights::default()
    };
    let block = PointLightUniform::new(&narrow, (&camera(), None), 1.0);
    assert_eq!(block.rows[0][0], [1_000.0, 0.0, 0.0, -100.0]);

    let many = PointLights {
        lights: vec![near; MAX_POINT_LIGHTS.saturating_add(8)],
        ..PointLights::default()
    };
    let block = PointLightUniform::new(&many, (&camera(), None), 1.0);
    let [count, fill, ..] = block.head;
    assert_eq!(count.to_bits(), 32.0_f32.to_bits());
    assert!((fill - 2.0).abs() < 1e-6, "by day: {fill}");
}

/// **The sea's mirror keeps the lights it shows**: one above the picture's
/// top edge that the eye mirrored in the sea sees is written, after those the
/// eye itself sees; without a mirror it is not. Which ones those are is what
/// a camera at the mirrored eye says.
///
/// Fails when `mirrored` leaves out the sea (`-z` alone), as the two cameras
/// then disagree, or when `reflected` comes before `seen` in the chain (the
/// order).
#[test]
fn a_light_only_the_seas_mirror_shows_is_written_last() {
    // Far more than a light reaches: without it the image is elsewhere.
    const SEA: f32 = 600.0;
    // 150 over the sea (up is -Z), a little downward.
    let looking = |z: f32, down: f32| {
        let look = crate::camera::camera(
            [0.0; 3],
            [1.0, 0.0, down],
            [0.0, 0.0, -1.0],
            1.0,
            1.0,
            48.0,
            30_000.0,
        )
        .expect("a camera");
        CameraRelative::new(look.view_projection().cols, [0.0, 0.0, z])
    };
    let eye = looking(SEA - 150.0, 0.4);
    let mirrored = looking(SEA + 150.0, -0.4);
    let written = |lights: Vec<PointLight>, camera: &CameraRelative, sea| {
        let lights = PointLights {
            lights,
            night: 1.0,
            ..PointLights::default()
        };
        let block = PointLightUniform::new(&lights, (camera, sea), 1.0);
        let places = block.rows.map(|[[x, y, z, _], _]| [x, y, z]);
        let [count, ..] = block.head;
        (count, places)
    };
    let at = |x: f32, y: f32, over: f32| light([x, y, SEA - over]);
    let (high, near) = (at(1_000.0, 0.0, 740.0), at(1_000.0, 0.0, 40.0));
    let (count, [first, second, ..]) = written(vec![high, near], &eye, Some(SEA));
    assert_eq!(count.to_bits(), 2.0_f32.to_bits());
    assert_eq!([first, second], [near.position, high.position]);
    let (count, [first, ..]) = written(vec![high, near], &eye, None);
    assert_eq!(count.to_bits(), 1.0_f32.to_bits(), "no mirror");
    assert_eq!(first, near.position);

    let mut only_mirrored = 0_u32;
    for x in [-400.0, 300.0, 1_000.0, 2_500.0] {
        for y in [-1_500.0, -500.0, 0.0, 500.0, 1_500.0] {
            for over in [2_540.0, 1_240.0, 740.0, 340.0, 40.0] {
                let one = || vec![at(x, y, over)];
                let own = written(one(), &eye, None).0 > 0.0;
                let there = written(one(), &mirrored, None).0 > 0.0;
                let got = written(one(), &eye, Some(SEA)).0 > 0.0;
                assert_eq!(got, own || there, "{x} {y} {over}: {own} {there}");
                only_mirrored = only_mirrored.saturating_add(u32::from(there && !own));
            }
        }
    }
    assert!(only_mirrored > 3, "{only_mirrored} in the mirror alone");
}

/// A map that doubles its light has its fires as bright as another map's:
/// colour and fill are written halved. The highlights, which nothing doubles,
/// take that back.
///
/// Fails when `colour` is written undivided, or the highlights without the
/// doubling.
#[test]
fn a_map_that_doubles_its_light_does_not_double_the_fires() {
    let lights = PointLights {
        lights: vec![light([1_000.0, 0.0, 0.0])],
        night: 1.0,
        highlights: Highlights {
            strength: 0.5,
            sun: [1.0, 0.8, 0.4],
        },
        hour: None,
        shadows: false,
    };
    let block = PointLightUniform::new(&lights, (&camera(), None), 2.0);
    let [[_, colour], ..] = block.rows;
    assert_eq!(colour, [0.5, 0.25, 0.125, 0.3], "not the wrap");
    let [_, fill, undoubled, _] = block.head;
    assert!((fill - 0.125).abs() < 1e-6, "{fill}");
    assert!((undoubled - 2.0).abs() < 1e-6, "fog and wet: {undoubled}");
    for (got, want) in block.highlights.into_iter().zip([0.75, 0.6, 0.3, 6.0]) {
        assert!((got - want).abs() < 1e-6, "{:?}", block.highlights);
    }
}

/// **The translated parts' block holds none of the light while they move onto
/// the modules that take it**, then all of it a little later; the others' block
/// holds it whole. And the env probe's faces bind a block without a light,
/// though the picture's is filled: the modules ask the block alone.
///
/// Fails when `props` is written whole, or when `faces` is a plain clone.
#[test]
fn moving_parts_and_the_probes_faces_take_no_light() {
    let mut fade = LightFade::default();
    assert_eq!(fade.step(false).to_bits(), 1.0_f32.to_bits());
    assert_eq!(fade.step(true).to_bits(), 0.0_f32.to_bits(), "they move");
    assert!(fade.step(false) < 0.5, "from none");

    let Some(device) = crate::gpu_tests::device_or_skip("the lights' blocks") else {
        return;
    };
    let lights = PointLights {
        lights: vec![light([1_000.0, 0.0, 0.0])],
        night: 1.0,
        ..PointLights::default()
    };
    let block = PointLightUniform::new(&lights, (&camera(), None), 1.0);
    let binding = LightBinding::off(&device).expect("the blocks");
    let red = |block: &vulkano::buffer::Subbuffer<PointLightUniform>| {
        let [[_, [red, ..]], ..] = block.read().expect("a block").rows;
        red
    };
    for share in [0.0, 0.25, 1.0] {
        binding.fill(&device, &block, share).expect("written");
        assert_eq!(red(&binding.uniform).to_bits(), 1.0_f32.to_bits());
        assert_eq!(red(&binding.props).to_bits(), share.to_bits());
    }
    let faces = binding.faces();
    for held in [&faces.uniform, &faces.props] {
        assert_eq!(*held.read().expect("a block"), PointLightUniform::OFF);
    }
}

/// The block is the shader's: std140, 81 `vec4`s.
#[test]
fn the_block_has_the_shaders_size() {
    assert_eq!(std::mem::size_of::<PointLightUniform>(), 1_296);
}
