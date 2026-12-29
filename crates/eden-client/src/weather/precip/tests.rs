//! Precipitation tests: the particles' bubble,
//! landings, ground memo, off, the held clock, the cull.

#![allow(clippy::float_cmp, reason = "bit-exact held-clock comparisons")]

use super::super::condition::{FloorDecal, Precip};
use super::super::{Precipitation, WeatherFrame};
use super::{
    Particles, SETTLE_DURATION, SPLASH_DURATION, Settled, Splash, StepInput, cone_tan_sq,
    fall_direction, in_front, in_view,
};

const RADIUS: f32 = 500.0;
const COLUMN: f32 = 2500.0;
/// The ground, 100 under the column's top (`−COLUMN`): every drop lands
/// within 0.2 s.
const GROUND: f32 = -2400.0;

fn rain(count: u32, decal_chance: f32) -> Precipitation {
    Precipitation {
        kind: Precip::Rain,
        density: 0.7,
        count,
        drop_size: 10.0,
        fall_speed: 500.0,
        tilt_degrees: 0.0,
        drift: 0.0,
        radius: RADIUS,
        column_height: COLUMN,
        tint: [1.0; 4],
        floor_decal: FloorDecal::Splash,
        decal_chance,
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

fn at(focus: [f32; 3], dt: f32) -> StepInput {
    StepInput {
        focus,
        dt,
        wind_dir: [1.0, 0.0],
    }
}

#[allow(clippy::unnecessary_wraps, reason = "the ground closure's signature")]
fn flat(_: [f32; 2]) -> Option<f32> {
    Some(GROUND)
}

fn inside(p: &Particles, [cx, cy, _]: [f32; 3]) -> bool {
    p.drops().iter().all(|d| {
        let [x, y, _] = d.position;
        (x - cx).abs() <= RADIUS && (y - cy).abs() <= RADIUS
    })
}

/// The bubble: the condition's count, every drop inside it, and still inside
/// after the focus jumps many diameters in one step (the wrap is a modulo).
///
/// Fails when `wrap` steps one diameter once, as GWToolbox's does.
#[test]
fn the_bubble_holds_its_count_and_follows_a_jump() {
    let mut p = Particles::default();
    let f = frame(Some(rain(400, 0.0)));
    p.step(&f, &at([0.0; 3], 0.0), &mut flat);
    assert_eq!(p.drops().len(), 400);
    assert!(inside(&p, [0.0; 3]));
    let far = [10.0 * RADIUS + 37.0, -7.0 * RADIUS, 0.0];
    p.step(&f, &at(far, 0.01), &mut flat);
    assert_eq!(p.drops().len(), 400);
    assert!(inside(&p, far));
}

/// A landing: every drop that reaches its ground recycles to the column top
/// (within one tick's fall), and with chance 1 each leaves a splash at the
/// ground's height, aged by the tick it landed in; a splash lives
/// `SPLASH_DURATION`.
///
/// Fails when a landed drop is not recycled.
#[test]
fn a_landed_drop_recycles_and_splashes() {
    let mut p = Particles::default();
    let f = frame(Some(rain(50, 1.0)));
    let focus = [0.0, 0.0, 0.0];
    p.step(&f, &at(focus, 0.0), &mut flat);
    // 500 units/s for 0.25 s: 125 down, past the ground 100 under the top.
    let dt = 0.25;
    p.step(&f, &at(focus, dt), &mut flat);
    let top = -COLUMN;
    for d in p.drops() {
        let z = d.position[2];
        assert!(z >= top && z < top + 500.0 * dt, "recycled to the top: {z}");
    }
    assert_eq!(p.splashes().len(), 50);
    assert!(
        p.splashes()
            .iter()
            .all(|s| s.position[2] == GROUND && s.age == dt)
    );
    p.step(&f, &at(focus, 0.3), &mut flat);
    assert!(
        p.splashes().iter().all(|s| s.age == 0.3),
        "the first wave (0.55 s old) aged out"
    );
}

/// The landing height comes from `ground` once per 64-unit cell.
///
/// Fails when the memo is never filled.
#[test]
fn the_ground_is_asked_once_per_cell() {
    let mut p = Particles::default();
    let mut calls = 0_u32;
    let mut visited = std::collections::BTreeSet::new();
    let mut ground = |[x, y]: [f32; 2]| {
        calls += 1;
        #[allow(clippy::cast_possible_truncation, reason = "test coordinates")]
        visited.insert(((x / 64.0).floor() as i32, (y / 64.0).floor() as i32));
        Some(GROUND)
    };
    p.step(
        &frame(Some(rain(2000, 0.0))),
        &at([0.0; 3], 0.0),
        &mut ground,
    );
    let distinct = u32::try_from(visited.len()).expect("few visited");
    assert_eq!(calls, distinct);
    // A 1000-wide bubble covers at most 17 × 17 visited.
    assert!(calls <= 17 * 17);
}

/// No precipitation (weather off, or a condition without particles): the
/// step empties everything and stays empty.
///
/// Fails when the step returns without clearing.
#[test]
fn no_precipitation_empties_the_state() {
    let mut p = Particles::default();
    let f = frame(Some(rain(100, 1.0)));
    p.step(&f, &at([0.0; 3], 0.0), &mut flat);
    p.step(&f, &at([0.0; 3], 10.0), &mut flat);
    assert!(!p.is_empty());
    p.step(&frame(None), &at([0.0; 3], 0.016), &mut flat);
    assert!(p.is_empty());
    p.step(&WeatherFrame::CLEAR, &at([0.0; 3], 0.016), &mut flat);
    assert!(p.is_empty());
}

/// A held clock (`dt` 0, a headless shot): a second step changes nothing,
/// and two fresh states seed the same field (the module's own seeded draws).
///
/// Fails when every step reseeds.
#[test]
fn a_held_clock_steps_to_the_same_drops() {
    let f = frame(Some(rain(300, 0.3)));
    let focus = [120.0, -40.0, 15.0];
    let mut a = Particles::default();
    a.step(&f, &at(focus, 0.0), &mut flat);
    let first = a.drops().to_vec();
    a.step(&f, &at(focus, 0.0), &mut flat);
    assert_eq!(a.drops(), &first[..]);
    let mut b = Particles::default();
    b.step(&f, &at(focus, 0.0), &mut flat);
    assert_eq!(b.drops(), &first[..]);
}

/// The cull: a point ahead inside the cone is kept, one behind the eye or
/// off to the side is not.
///
/// Fails when `in_view` takes the depth's absolute value.
#[test]
fn the_view_cone_keeps_what_is_ahead() {
    let eye = [0.0, 0.0, 0.0];
    let forward = [1.0, 0.0, 0.0];
    let cone = cone_tan_sq(1.0, 16.0 / 9.0);
    assert!(in_view([100.0, 10.0, 0.0], eye, forward, cone));
    assert!(!in_view([-100.0, 0.0, 0.0], eye, forward, cone));
    assert!(!in_view([100.0, 1000.0, 0.0], eye, forward, cone));
    assert!(in_front([2.0, 0.0, 0.0], eye, forward));
    assert!(!in_front([0.5, 0.0, 0.0], eye, forward));
}

/// `WindDir`: straight down is `+z` (the game's up is `−Z`); a tilt leans toward
/// the heading.
#[test]
fn the_fall_direction() {
    let down = fall_direction(123.0, 0.0);
    assert!((down[2] - 1.0).abs() < 1e-6 && down[0].abs() < 1e-6);
    let east = fall_direction(0.0, 90.0);
    assert!((east[0] - 1.0).abs() < 1e-6 && east[2].abs() < 1e-6);
}

/// The splash sheet frame runs 0..16 over `SPLASH_DURATION`; a settled flake
/// holds its alpha, then fades to 0 over the last 40 % of its life.
///
/// Fails when `frame` drops `/ SPLASH_DURATION`.
#[test]
fn splash_frames_and_settled_fade() {
    let s = |age| Splash {
        position: [0.0; 3],
        age,
    };
    assert_eq!(s(0.0).frame(), 0);
    assert_eq!(s(SPLASH_DURATION * 0.5).frame(), 8);
    assert_eq!(s(SPLASH_DURATION * 2.0).frame(), 15);
    assert_eq!(s(0.0).uv_rect(), [0.0, 0.0, 0.25, 0.25]);
    let f = |age| {
        Settled {
            position: [0.0; 3],
            age,
        }
        .alpha()
    };
    assert_eq!(f(0.0), 1.0);
    assert_eq!(f(SETTLE_DURATION * 0.5), 1.0);
    assert!((f(SETTLE_DURATION * 0.8) - 0.5).abs() < 1e-5);
    assert_eq!(f(SETTLE_DURATION), 0.0);
}
