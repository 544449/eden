use eden_client::weather::{FloorDecal, Precip, Precipitation, WeatherFrame};
use eden_render::scene::particles::SpriteShape;
use eden_render::{ScenePose, StageMaterial};

use eden_client::pick::MapPick;

use super::{
    DUST_STREAK, Materials, OcclusionHeights, PlaneGround, PrecipDraw, PrecipView, RAIN_UVS, RETRY,
    Reading, TEXTURES, UVS, landing,
};

fn precipitation(kind: Precip, tilt_degrees: f32) -> Precipitation {
    Precipitation {
        kind,
        density: 0.7,
        count: 600,
        drop_size: 10.0,
        fall_speed: 500.0,
        tilt_degrees,
        drift: 0.0,
        radius: 500.0,
        column_height: 1000.0,
        tint: [1.0, 1.0, 1.0, 0.5],
        floor_decal: FloorDecal::None,
        decal_chance: 0.0,
        center_on_camera: false,
    }
}

fn frame(p: Option<Precipitation>) -> WeatherFrame {
    WeatherFrame {
        precipitation: p,
        intensity: 1.0,
        ..WeatherFrame::CLEAR
    }
}

/// **A rain leans with the wind**. Heavy Rain (preset 0) falls straight in a
/// calm, leans more as the wind strengthens (strictly, to `RAIN_WIND_TILT_MAX`
/// at full), never steps more than the strength does (a 0.001 step moves it at
/// most 0.06 degrees), and a gust adds to it. A preset above the wind's keeps
/// its own. Sandstorm's dust streaks (rain-kind, dust) stay at their 85 and a
/// snow at its preset, whatever the wind.
///
/// Fails on the preset alone (Heavy Rain straight in a gale) or a lean on the
/// dust.
#[test]
#[allow(clippy::float_cmp, reason = "presets copied through")]
fn a_rain_leans_with_the_wind_and_the_dust_keeps_its_tilt() {
    let heavy = precipitation(Precip::Rain, 0.0);
    assert_eq!(super::wind_tilt(&heavy, false, 0.0, 0.0), 0.0, "calm");
    let mut last = 0.0;
    for k in 1..=1000_u16 {
        let s = f32::from(k) / 1000.0;
        let t = super::wind_tilt(&heavy, false, s, 0.0);
        assert!(t > last && t - last <= 0.06, "step at {s}: {last} -> {t}");
        last = t;
    }
    assert!((last - super::RAIN_WIND_TILT_MAX).abs() < 1e-4, "{last}");
    assert!(super::wind_tilt(&heavy, false, 0.5, 0.3) > super::wind_tilt(&heavy, false, 0.5, 0.0));
    let light = precipitation(Precip::Rain, 10.0);
    assert_eq!(super::wind_tilt(&light, false, 0.1, 0.0), 10.0, "its own");
    let sand = precipitation(Precip::Rain, 85.0);
    let snow = precipitation(Precip::Snow, 10.0);
    for s in [0.0, 0.5, 1.0] {
        assert_eq!(super::wind_tilt(&sand, true, s, 0.4), 85.0, "Sandstorm");
        assert_eq!(super::wind_tilt(&snow, false, s, 0.4), 10.0, "snow");
    }
}

/// Materials with no atlas: enough to build the batches.
fn materials() -> Materials {
    let m = StageMaterial {
        program: eden_render::StageProgram::LEGACY,
        textures: [None; eden_render::MAX_TSS_STAGES],
        tfactor: StageMaterial::WHITE,
        uv_transforms: StageMaterial::NO_UV_TRANSFORMS,
    };
    Materials {
        rain: m,
        snow: m,
        splash: m,
        puff: Some(m),
        dust: Some(m),
    }
}

/// Looking north (+y) from 600 south of the focus, level.
fn view() -> PrecipView {
    PrecipView {
        pose: ScenePose {
            eye: [0.0, -600.0, -200.0],
            target: [0.0, 0.0, -200.0],
        },
        aspect: 16.0 / 9.0,
        fov_y: 1.0,
    }
}

fn stepped(p: Precipitation) -> PrecipDraw {
    let mut d = PrecipDraw::default();
    let v = view();
    let input = PrecipDraw::step_input(&frame(Some(p)), None, 0.0, v);
    d.particles
        .step(&frame(Some(p)), &input, &mut |_| Some(0.0));
    d
}

/// Each condition keeps its own particles through
/// a switch: when one starts, the falling rain moves to the fading set as
/// it is (no reseed) and the incoming snow starts on a set of its own;
/// turned back, they trade again. A switch with only the outgoing
/// condition falling is not idle.
///
/// Fails when `follow` does not swap: the rain's drops stay in the incoming
/// set.
#[test]
fn a_switch_keeps_each_conditions_particles() {
    use eden_client::weather::Outgoing;
    let rain = precipitation(Precip::Rain, 0.0);
    let mut d = stepped(rain);
    let drops = d.particles.drops().to_vec();
    assert_ne!(drops.len(), 0, "the rain falls");
    d.follow(&WeatherFrame {
        condition: Some(0),
        ..frame(Some(rain))
    });
    let outgoing = |condition, precipitation| Outgoing {
        condition,
        intensity: 0.8,
        precipitation,
        fog_band: None,
    };
    let switch = WeatherFrame {
        condition: Some(2),
        intensity: 0.2,
        precipitation: None,
        outgoing: Some(outgoing(0, Some(rain))),
        ..WeatherFrame::CLEAR
    };
    d.follow(&switch);
    assert!(d.particles.is_empty(), "the incoming condition's own set");
    assert_eq!(d.fading.particles.drops(), &drops[..], "the rain as it was");
    assert!(!PrecipDraw::default().idle(&switch), "the rain still falls");
    d.follow(&WeatherFrame {
        condition: Some(0),
        precipitation: Some(rain),
        outgoing: Some(outgoing(2, None)),
        ..WeatherFrame::CLEAR
    });
    assert_eq!(d.particles.drops(), &drops[..], "turned back: the rain's");
    assert!(d.fading.particles.is_empty());
}

/// Weather off: idle (no step, no scene call) at the start and while no
/// precipitation shows; not idle once something falls.
///
/// Fails when `idle` does not test the precipitation: a raining frame is idle.
#[test]
fn weather_off_is_idle() {
    let d = PrecipDraw::default();
    assert!(d.idle(&WeatherFrame::CLEAR));
    assert!(d.idle(&frame(None)));
    assert!(!d.idle(&frame(Some(precipitation(Precip::Rain, 0.0)))));
    let raining = stepped(precipitation(Precip::Rain, 0.0));
    assert!(
        !raining.idle(&frame(None)),
        "drops alive: the next frame clears them"
    );
}

/// Rain: one streak per drop in the view, `drop_size` wide, along the
/// fall (`size / 2` down it, leaning with the tilt), V flipped; nothing
/// behind the eye. Snow: camera-facing billboards.
///
/// Fails when the axis comes from a zero tilt (rain never leans): the tilted
/// rain's axis has no x.
#[test]
#[allow(clippy::float_cmp, reason = "the sizes and UVs as set")]
fn rain_streaks_fall_along_the_wind_and_snow_faces_the_eye() {
    let rain = precipitation(Precip::Rain, 30.0);
    let d = stepped(rain);
    let batches = PrecipDraw::batches(
        &d.particles,
        &rain,
        (&frame(Some(rain)), None),
        &materials(),
        (view(), false),
    );
    let sprites = &batches.first().expect("a rain batch").sprites;
    assert!(
        !sprites.is_empty() && sprites.len() < 600,
        "culled to the view"
    );
    assert!(
        sprites.iter().all(|s| s.centre[1] > -600.0),
        "nothing behind the eye"
    );
    for s in sprites {
        assert_eq!((s.size, s.uvs), (10.0, RAIN_UVS));
        let SpriteShape::Streak([x, y, z]) = s.shape else {
            panic!("a streak: {:?}", s.shape);
        };
        // Heading 0 (east), tilt 30: (sin 30, 0, cos 30) × 5.
        assert!((x - 2.5).abs() < 1e-4 && y.abs() < 1e-4 && (z - 4.330_127).abs() < 1e-4);
    }
    let snow = precipitation(Precip::Snow, 0.0);
    let d = stepped(snow);
    let batches = PrecipDraw::batches(
        &d.particles,
        &snow,
        (&frame(Some(snow)), None),
        &materials(),
        (view(), false),
    );
    let flakes = &batches.first().expect("a snow batch").sprites;
    assert!(
        flakes
            .iter()
            .all(|s| s.shape == SpriteShape::Billboard && s.uvs == UVS)
    );
}

/// At night what falls and blows loses the hour's share of its colour, a
/// raindrop, its splash and a snowflake half of it, dust and ash all; its alpha
/// stays, and by day nothing changes. **Fails if** a kind of batch is left at its
/// daylight colour or takes another's share.
#[test]
fn the_hour_darkens_what_falls_and_blows() {
    let same = materials();
    let own = |material: StageMaterial, n: u8| StageMaterial {
        tfactor: [n; 4],
        ..material
    };
    let materials = Materials {
        rain: own(same.rain, 1),
        splash: own(same.splash, 2),
        snow: own(same.snow, 3),
        ..same
    };
    let with = |material: &StageMaterial, dim: f32, dust: bool| {
        let mut batches = Vec::new();
        let sprite = eden_render::scene::particles::Sprite {
            centre: [0.0; 3],
            size: 1.0,
            colour: [200, 100, 50, 80],
            uvs: UVS,
            shape: SpriteShape::Billboard,
        };
        super::push(&mut batches, material, vec![sprite]);
        super::by_hour(batches.iter_mut(), &materials, (dim, dust));
        batches[0].sprites[0].colour
    };
    let dust = [materials.puff, materials.dust].map(|m| m.expect("generated"));
    for dark in dust {
        assert_eq!(with(&dark, 0.6, true), [80, 40, 20, 80]);
        assert_eq!(with(&dark, 0.0, true), [200, 100, 50, 80]);
    }
    for half in [materials.rain, materials.splash] {
        assert_eq!(with(&half, 0.6, false), [140, 70, 35, 80]);
        assert_eq!(with(&half, 0.0, false), [200, 100, 50, 80]);
    }
    assert_eq!(with(&materials.snow, 0.6, false), [140, 70, 35, 80]);
    assert_eq!(with(&materials.snow, 0.6, true), [80, 40, 20, 80], "ash");
}

/// A dust condition's rain-kind drops draw as dust streaks,
/// `DUST_STREAK` times longer along the wind than a raindrop.
///
/// Fails when `batches` ignores `airborne_dust`: the axis stays a raindrop's.
#[test]
fn a_dust_condition_draws_long_streaks_on_the_wind() {
    let sand = precipitation(Precip::Rain, 90.0);
    let d = stepped(sand);
    let batches = PrecipDraw::batches(
        &d.particles,
        &sand,
        (&frame(Some(sand)), None),
        &materials(),
        (view(), true),
    );
    let sprites = &batches.first().expect("a dust batch").sprites;
    assert!(!sprites.is_empty(), "the precipitation draws");
    for s in sprites {
        let SpriteShape::Streak([x, y, z]) = s.shape else {
            panic!("a streak: {:?}", s.shape);
        };
        let length = (x * x + y * y + z * z).sqrt();
        assert!((length - 5.0 * DUST_STREAK).abs() < 1e-3, "{length}");
    }
}

/// The ground under a walkable prop plane is its deck when the deck is
/// higher than the terrain (GWToolbox's `RawGroundZAt`): rain over a
/// bridge splashes on the bridge, not on the ground below. A synthetic
/// pick (eden-client's `pick` test fixture's shape): flat terrain at
/// `z = 100` and a 200-wide deck at `z = 40` (higher: up is `−Z`) on
/// prop plane 2.
///
/// Fails when `highest` leaves out the prop planes (the terrain alone): the
/// splashes land at 100.
#[test]
#[allow(clippy::float_cmp, reason = "the fixture's exact heights")]
fn rain_over_a_prop_plane_stops_at_the_plane() {
    use eden_assets::model::collision::CollisionGeoset;
    use eden_client::weather::precip::Particles;

    const RECT: [f32; 4] = [0.0, 0.0, 3072.0, 3072.0];
    let mut pick = MapPick::new(RECT).with_terrain(vec![100.0; 33 * 33], 33, 33, RECT, false);
    let model = pick.add_model(vec![CollisionGeoset {
        indices: vec![0, 2, 1, 0, 3, 2],
        vertices: vec![
            [-1.0, -1.0, 0.0],
            [1.0, -1.0, 0.0],
            [1.0, 1.0, 0.0],
            [-1.0, 1.0, 0.0],
        ],
    }]);
    pick.add_prop(
        5,
        model,
        [1000.0, 1000.0, 40.0],
        [0.0, 1.0, 0.0],
        [0.0, 0.0, -1.0],
        100.0,
    );
    pick.bind_plane(5, 0, 2);
    let ground = PlaneGround::of(&pick);
    assert_eq!(ground.highest(&pick, [1000.0, 1000.0]), Some(40.0));
    assert_eq!(ground.highest(&pick, [1500.0, 1000.0]), Some(100.0));

    // A 50-radius bubble over the deck's middle; every drop lands.
    let rain = Precipitation {
        radius: 50.0,
        column_height: 100.0,
        decal_chance: 1.0,
        floor_decal: FloorDecal::Splash,
        count: 40,
        ..precipitation(Precip::Rain, 0.0)
    };
    let f = frame(Some(rain));
    let mut particles = Particles::default();
    let input = |dt| eden_client::weather::precip::StepInput {
        focus: [1000.0, 1000.0, 0.0],
        dt,
        wind_dir: [1.0, 0.0],
    };
    let mut highest = |point| ground.highest(&pick, point);
    particles.step(&f, &input(0.0), &mut highest);
    particles.step(&f, &input(0.3), &mut highest);
    assert_eq!(particles.splashes().len(), 40);
    assert!(
        particles.splashes().iter().all(|s| s.position[2] == 40.0),
        "the rain stops on the deck"
    );
}

/// Under a roof the occlusion map holds (one the pick planes do
/// not: flat terrain at `z = 100`, no prop plane), the rain lands on the
/// roof (`z = −80`, up is `−Z`); the higher of the two wins wherever both
/// answer, and either alone where the other has none.
///
/// Fails when `landing` prefers the CPU ground (`below.or(top)`): the splashes
/// land at 100.
#[test]
#[allow(clippy::float_cmp, reason = "the fixture's exact heights")]
fn rain_under_an_occluding_roof_stops_on_the_roof() {
    use eden_client::weather::precip::Particles;
    use eden_render::shadow::occlusion::fit_top_down;

    assert_eq!(landing(Some(-80.0), Some(100.0)), Some(-80.0));
    assert_eq!(landing(Some(105.0), Some(100.0)), Some(100.0));
    assert_eq!(landing(None, Some(100.0)), Some(100.0));
    assert_eq!(landing(Some(-80.0), None), Some(-80.0));
    assert_eq!(landing(None, None), None);

    // A 128-wide box of 4x4 texels around (1024, 1024); depth 0 at
    // z = -128, 1 at z = 64: 0.25 is a roof at -80 over all of it.
    let frame_box =
        fit_top_down([1024.0, 1024.0, 0.0], (64.0, 4, 32.0), 64.0, true).expect("a box");
    let roof = OcclusionHeights::from_depths(&frame_box, 4, &[0.25; 16]).expect("16 texels");
    assert_eq!(roof.height_at([1024.0, 1024.0]), Some(-80.0));
    // A 200 column (top at -200), so every drop seeded between the
    // top and the roof (120 units) lands once in the one 0.3 s step at
    // 500 units/s (150).
    let rain = Precipitation {
        radius: 50.0,
        column_height: 200.0,
        decal_chance: 1.0,
        floor_decal: FloorDecal::Splash,
        count: 40,
        ..precipitation(Precip::Rain, 0.0)
    };
    let f = frame(Some(rain));
    let mut particles = Particles::default();
    let input = |dt| eden_client::weather::precip::StepInput {
        focus: [1024.0, 1024.0, 0.0],
        dt,
        wind_dir: [1.0, 0.0],
    };
    let mut ground = |point| landing(roof.height_at(point), Some(100.0));
    particles.step(&f, &input(0.0), &mut ground);
    particles.step(&f, &input(0.3), &mut ground);
    assert_eq!(particles.splashes().len(), 40);
    assert!(
        particles.splashes().iter().all(|s| s.position[2] == -80.0),
        "the rain stops on the roof"
    );
}

/// The weather's textures: nothing while they are read, and none by halves;
/// after a read with one missing, no other before `RETRY`, then one that may
/// succeed.
///
/// Fails when a short read is handed out as it is, or `retry` never lets pass.
#[test]
fn textures_that_did_not_load_are_read_again() {
    let start = std::time::Instant::now();
    let mut textures = Reading::<u32>::default();

    let (go, held) = std::sync::mpsc::channel::<()>();
    let slow = move || {
        let _ = held.recv();
        TEXTURES[..2].to_vec()
    };
    assert_eq!(textures.poll(start, false, slow), None, "still read");
    go.send(()).expect("the reader waits");
    let not_again = || -> Vec<u32> { panic!("read twice") };
    assert_eq!(textures.poll(start, true, not_again), None, "one missing");

    let early = start + RETRY / 2;
    assert_eq!(textures.poll(early, true, || TEXTURES.to_vec()), None);
    assert_eq!(
        textures.poll(start + RETRY, true, || TEXTURES.to_vec()),
        Some(TEXTURES.to_vec())
    );
}
