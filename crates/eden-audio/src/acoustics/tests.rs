use std::time::{Duration, Instant};

use eden_assets::sound::Reverb;
use eden_math::Vec3;

use super::{Acoustics, Job, Material, Strength, Surface, Take, Tracer, reverb_of, taps_of};
use crate::engine::SoundHandle;
use crate::listener::{Listener, pan_toward};
use crate::occlusion::SightRay;
use crate::reverb_dsp::{TAPS_MS, Taps};

/// The quad `a b c d` as two wall triangles.
fn quad([a, b, c, d]: [[f32; 3]; 4]) -> [Surface; 2] {
    [[a, b, c], [a, c, d]].map(|corners| Surface {
        corners,
        material: Material::Wall,
    })
}

/// A wall across `x`, `y` and `z` to `±half`.
fn wall(x: f32, half: f32) -> [Surface; 2] {
    quad([
        [x, -half, -half],
        [x, half, -half],
        [x, half, half],
        [x, -half, half],
    ])
}

/// A closed room, `±half` on every axis.
fn room(half: f32) -> Vec<Surface> {
    let mut out = Vec::new();
    for s in [-half, half] {
        out.extend(wall(s, half));
        out.extend(quad([
            [-half, s, -half],
            [half, s, -half],
            [half, s, half],
            [-half, s, half],
        ]));
        out.extend(quad([
            [-half, -half, s],
            [half, -half, s],
            [half, half, s],
            [-half, half, s],
        ]));
    }
    out
}

fn ask(surfaces: Vec<Surface>, at: Vec3) -> super::Answer {
    Tracer::default().run(Job {
        surfaces: Some(Take(Box::new(|| surfaces))),
        listener: Vec3::ZERO,
        voices: vec![at],
    })
}

/// A voice behind a wall is muffled, the highs more than the lows, and not
/// silent; the same voice with nothing between is untouched.
#[test]
fn a_wall_muffles_the_highs_most() {
    let at = Vec3::new(1000.0, 0.0, 0.0);
    let gains = |s| ask(s, at).voices.first().copied();
    assert_eq!(gains(Vec::new()), Some((1.0, 1.0)));
    let (low, high) = gains(wall(500.0, 3000.0).to_vec()).expect("an answer");
    assert!(high < low && low < 0.8 && high > 0.0, "{low} {high}");
}

/// A closed room rings, a larger one for longer, and the open does not.
/// **Fails if** the units reach the tracer as metres.
#[test]
fn a_larger_room_rings_longer_and_the_open_is_dry() {
    let of = |s| reverb_of(&ask(s, Vec3::new(50.0, 0.0, 0.0)).room.expect("a room"));
    let (small, large, open) = (of(room(150.0)), of(room(600.0)), of(Vec::new()));
    assert!(large.decay_time > small.decay_time * 2.0);
    assert!(
        (0.1..3.0).contains(&small.decay_time),
        "{}",
        small.decay_time
    );
    assert!(small.reverb > Reverb::DEFAULT.reverb - 2000);
    assert!(open.reverb <= -9000);
}

/// Triangles with no area or no number are left out; a listener that is not
/// a number gets no answer rather than a panic.
#[test]
fn broken_input_is_left_out() {
    let mut tracer = Tracer::default();
    let flat = Surface {
        corners: [[0.0; 3]; 3],
        material: Material::Mixed,
    };
    let nan = Surface {
        corners: [[f32::NAN; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
        material: Material::Mixed,
    };
    let answer = tracer.run(Job {
        surfaces: Some(Take(Box::new(move || vec![flat, nan]))),
        listener: Vec3::new(f32::NAN, 0.0, 0.0),
        voices: vec![Vec3::ZERO],
    });
    assert_eq!(tracer.triangles(), 0);
    assert!(answer.voices.is_empty() && answer.room.is_none());
}

/// A wall that is there for version 1 only.
struct Door(u64);

impl SightRay for Door {
    fn hit_fraction(&mut self, _: Vec3, _: Vec3, _: u32) -> Option<f32> {
        None
    }
    fn surfaces(&self, _: Vec3, _: f32) -> Take {
        let there = self.0 == 1;
        Take(Box::new(move || {
            if there {
                wall(500.0, 3000.0).to_vec()
            } else {
                Vec::new()
            }
        }))
    }
    fn surfaces_version(&self) -> u64 {
        self.0
    }
}

/// The worker's round trip: the voice has no gains before the first answer,
/// is muffled by the wall, clears after the map's version changes without
/// it, and a voice that ended is forgotten.
#[test]
fn a_changed_map_is_traced_again() {
    let mut a = Acoustics::spawn().expect("the worker starts");
    let voice = (SoundHandle::from_raw(1), Vec3::new(1000.0, 0.0, 0.0));
    assert_eq!(a.gains(voice.0), None);
    let mut now = 0;
    let mut until = |a: &mut Acoustics, door: &Door, done: fn(f32) -> bool| {
        let began = Instant::now();
        while began.elapsed() < Duration::from_secs(5) {
            now += 20;
            a.update(door, Vec3::ZERO, vec![voice], (now, 20));
            if a.gains(voice.0).is_some_and(|g| done(g.1)) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        false
    };
    assert!(until(&mut a, &Door(1), |high| high < 0.5), "muffled");
    assert!(until(&mut a, &Door(2), |high| high > 0.95), "clear again");
    a.update(&Door(2), Vec3::ZERO, Vec::new(), (100_000, 20));
    assert_eq!(a.gains(voice.0), None);
}

/// The same room with another floor: stone rings the longest, then grass,
/// then snow. **Fails if** the ground's material does not reach the tracer.
#[test]
fn a_soft_floor_rings_shorter() {
    let with = |land| {
        let floor = |s: Surface| s.corners.iter().all(|c| c[2] > 299.0);
        let surfaces = room(300.0)
            .into_iter()
            .map(|s| Surface {
                material: if floor(s) {
                    Material::of_land(land)
                } else {
                    s.material
                },
                ..s
            })
            .collect();
        let room = ask(surfaces, Vec3::new(50.0, 0.0, 0.0)).room;
        reverb_of(&room.expect("a room")).decay_time
    };
    let (rock, grass, snow) = (with(3), with(4), with(11));
    assert!(rock > grass && grass > snow, "{rock} {grass} {snow}");
}

/// Coming out of a cave is heard: its reverb is within 10 dB of the client's
/// default room, and lower, duller and shorter under the open sky,
/// over the same floor, which still gives a little back.
/// **Fails if** the two are brought near each other again.
#[test]
fn a_cave_and_the_open_differ() {
    let of = |s| reverb_of(&ask(s, Vec3::new(50.0, 0.0, 0.0)).room.expect("a room"));
    let cave = of(room(600.0));
    let floor = room(600.0)
        .into_iter()
        .filter(|s| s.corners.iter().all(|c| c[2] > 599.0))
        .collect();
    let open = of(floor);
    assert!(cave.reverb > Reverb::DEFAULT.reverb - 1000, "{cave:?}");
    assert!(
        (-1000..cave.reverb - 200).contains(&open.reverb),
        "{open:?}"
    );
    assert!(open.room_hf <= cave.room_hf - 1000, "{open:?}");
    assert!(open.decay_time < cave.decay_time * 0.7, "{open:?} {cave:?}");
}

/// Something solid muffles a voice and never silences it; the two strengths
/// turn their half off at 0 and deepen it past 1.
#[test]
fn the_strengths_scale_and_the_floor_holds() {
    let muffled = |muffle| {
        let strength = Strength {
            muffle,
            ..Strength::FULL
        };
        strength.muffled((0.0, 0.0))
    };
    assert_eq!(muffled(1.0), (0.65, 0.2));
    assert_eq!(muffled(0.0), (1.0, 1.0));
    assert!(muffled(2.0).1 < 0.2);
    let room = |echo| {
        let strength = Strength {
            echo,
            ..Strength::FULL
        };
        let base = Reverb {
            reverb: -700,
            ..Reverb::DEFAULT
        };
        strength.roomed(base).reverb
    };
    assert_eq!(room(1.0), -700);
    assert_eq!(room(0.0), -10_000);
    assert!((-110..=-90).contains(&room(2.0)), "{}", room(2.0));
}

/// A wall to one side is heard from that side, at the time its distance
/// asks for (3 m: 17.8 ms, the tap at 16), and louder than one further off.
/// **Fails if** the sides are swapped against the voices' own panning.
#[test]
fn a_wall_answers_from_its_side() {
    let listener = Listener {
        position: Vec3::ZERO,
        direction: Vec3::new(0.0, 1.0, 0.0),
    };
    let sides = |x: f32| {
        let answer = ask(wall(x, 3000.0).to_vec(), Vec3::new(0.0, 50.0, 0.0));
        taps_of(&answer.returns, &listener)
    };
    let sum = |taps: Taps, side: usize| -> f32 { taps.iter().filter_map(|t| t.get(side)).sum() };
    let near = sides(120.0);
    let pan = pan_toward(&listener, Vec3::new(1.0, 0.0, 0.0));
    let (toward, away) = if pan > 0.0 { (1, 0) } else { (0, 1) };
    assert!(sum(near, toward) > sum(near, away) * 1.3, "{near:?}");
    let first = near.iter().position(|[l, r]| l + r > 0.0);
    assert_eq!(first.and_then(|i| TAPS_MS.get(i)), Some(&16.0));
    assert!(sum(near, toward) > sum(sides(400.0), toward) * 1.5);
}
