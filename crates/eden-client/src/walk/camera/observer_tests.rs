//! The observer cameras: the orbit under the auto camera, and the ground.

#![allow(clippy::expect_used, clippy::panic, reason = "tests")]

use super::observer_auto::{Agent, CLUSTER};
use super::terrain::altitude;
use super::{CameraGround, DesiredDirection, FollowCamera, MOUSE_QUIET_S, Viewpoint};
use crate::pick::MapPick;

const DT: f32 = 1.0 / 60.0;
const FOV: f32 = 0.862_931_4;
const LIFT: f32 = 100.0;

struct Nobody;

impl DesiredDirection for Nobody {
    fn desired(&self) -> Option<[f32; 2]> {
        None
    }
    fn set_desired(&mut self, _: [f32; 2]) {}
}

fn viewpoint(at: [f32; 3], auto: bool) -> Viewpoint {
    Viewpoint {
        point: [at[0], at[1], at[2] - LIFT],
        agent: Some((at, 1)),
        auto,
    }
}

fn heading(camera: &mut FollowCamera) -> f32 {
    let [x, y, _] = camera.vector();
    y.atan2(x)
}

const AT: [f32; 3] = [1000.0, 2000.0, -500.0];

/// The auto camera on an agent with the other team 1500 east.
fn auto_at_rest() -> (FollowCamera, [Agent; 2]) {
    let agents = [
        Agent {
            position: AT,
            team: 1,
        },
        Agent {
            position: [2500.0, 2000.0, -500.0],
            team: 2,
        },
    ];
    let mut camera = FollowCamera::new(FOV);
    camera.take_view([900.0, 1200.0, -900.0], [900.0, 1900.0, -600.0]);
    run(&mut camera, &agents, 30.0);
    (camera, agents)
}

fn run(camera: &mut FollowCamera, agents: &[Agent], seconds: f32) {
    let mut t = 0.0;
    while t < seconds {
        camera.advance_observer(DT, viewpoint(AT, true), agents, None);
        t += DT;
    }
}

/// The auto camera rests near the agent at the near distance, facing the
/// others.
#[test]
fn the_auto_camera_settles_on_the_agent_facing_the_others() {
    let (mut camera, _) = auto_at_rest();
    let (_, look, _) = camera.get();
    assert!(
        (look[0] - AT[0]).hypot(look[1] - AT[1]) < CLUSTER,
        "{look:?}"
    );
    assert!((camera.distance() - 500.0).abs() < 2.0);
    let yaw = heading(&mut camera);
    assert!(yaw.abs() < std::f32::consts::FRAC_PI_8, "{yaw}");
}

/// A drag under the auto camera turns the view; nothing turns it back for
/// 2 s, and it faces the others again some seconds later. A drag that goes
/// on is never fought.
#[test]
fn a_drag_holds_the_auto_camera_off() {
    let (mut camera, agents) = auto_at_rest();
    let before = heading(&mut camera);
    for _ in 0..60 {
        camera.on_mouse_look([-20.0, 0.0], &mut Nobody);
        run(&mut camera, &agents, DT);
    }
    let turned = before + 1200.0 * super::LOOK_RAD_PER_UNIT;
    run(&mut camera, &agents, 1.8);
    let held = heading(&mut camera);
    assert!((held - turned).abs() < 0.02, "{held}, turned to {turned}");
    run(&mut camera, &agents, 12.0);
    let back = heading(&mut camera);
    assert!(back.abs() < std::f32::consts::FRAC_PI_8, "{back}");
}

/// Off the observer the follow camera has its limits and flags again.
#[test]
fn the_follow_camera_comes_back_whole() {
    let fresh = FollowCamera::new(FOV);
    let (mut camera, _) = auto_at_rest();
    assert!(camera.since_mouse_rotation > MOUSE_QUIET_S);
    camera.end_observer(None);
    assert_eq!(camera.flags, fresh.flags);
    assert_eq!(camera.controller, fresh.controller);
    assert!((camera.max_distance - fresh.max_distance).abs() < f32::EPSILON);
    assert!((camera.min_distance - fresh.min_distance).abs() < f32::EPSILON);
}

/// The least height of the eye over `ground` while an observer camera is on
/// an agent that runs from `at`, is dragged hard both ways, zoomed to both
/// ends, and jumps by 400 and by 3000.
fn least_clearance(ground: &CameraGround<'_>, at: [f32; 2], auto: bool) -> f32 {
    let mut camera = FollowCamera::new(FOV);
    let stand = |x: f32, y: f32| [x, y, altitude(ground, [x, y, 0.0])];
    let mut least = f32::INFINITY;
    let mut from = at;
    let start = stand(at[0], at[1]);
    let raised = [start[0], start[1], start[2] - LIFT];
    camera.take_view([start[0] - 500.0, start[1], start[2] - 600.0], raised);
    for frame in 0_u16..1800 {
        if frame == 900 {
            from[0] += 400.0;
        } else if frame == 1200 {
            from[1] += 3000.0;
        } else if frame == 1500 {
            from[1] -= 3000.0;
        }
        let t = f32::from(frame) * DT;
        let agent = stand(from[0] + 290.0 * (t % 8.0), from[1]);
        match frame {
            // Undragged first, then round, down to look up, and back.
            300..=600 => camera.on_mouse_look([25.0, 8.0], &mut Nobody),
            700..=1000 => camera.on_mouse_look([-60.0, -4.0], &mut Nobody),
            1100 | 1300 => camera.on_mouse_wheel(-10.0, &mut Nobody),
            1210 | 1400 => camera.on_mouse_wheel(10.0, &mut Nobody),
            _ => {}
        }
        let agents = [Agent {
            position: agent,
            team: 1,
        }];
        camera.advance_observer(DT, viewpoint(agent, auto), &agents, Some(ground));
        let (eye, _, _) = camera.get();
        least = least.min(altitude(ground, eye) - eye[2]);
    }
    least
}

/// The eye never goes under the ground of a map with steep hills, with the
/// auto and the plain camera, dragged, zoomed and after jumps.
#[test]
fn the_observer_eye_stays_over_steep_hills() {
    const SIDE: u32 = 65;
    const RECT: [f32; 4] = [0.0, 0.0, 6144.0, 6144.0];
    #[allow(clippy::cast_precision_loss, reason = "indices below 65")]
    let heights = (0..SIDE)
        .flat_map(|y| (0..SIDE).map(move |x| (x, y)))
        .map(|(x, y)| {
            let (x, y) = (x as f32, y as f32);
            -700.0 * ((x * 0.6).sin() * (y * 0.5).cos() + 1.2)
        })
        .collect();
    let pick = MapPick::new(RECT).with_terrain(heights, SIDE, SIDE, RECT, false);
    let ground = pick.camera_ground().expect("a ground");
    for auto in [false, true] {
        for at in [[500.0, 900.0], [1500.0, 1700.0], [2500.0, 2600.0]] {
            let least = least_clearance(&ground, at, auto);
            assert!(least > 0.0, "auto {auto}, {at:?}: {least}");
        }
    }
}

/// The same on the steepest places of a real map.
#[test]
#[ignore = "needs EDEN_GAME_DAT"]
fn the_observer_eye_stays_over_a_real_maps_slopes() {
    /// The Burning Isle (a guild battle's map) and Spearhead Peak.
    const MAPS: [u32; 2] = [127_565, 46_597];
    let Some(dat) = crate::retail_dat::game_dat() else {
        return;
    };
    let maps =
        crate::map_content::geometry::MapLoader::open_legacy_archive(std::path::Path::new(&dat))
            .expect("Gw.dat opens");
    for map in MAPS {
        let pick = maps.pick(map).expect("a pick");
        let ground = pick.camera_ground().expect("a ground");
        let mut worst = f32::INFINITY;
        for (relief, at) in steepest(&ground) {
            for auto in [false, true] {
                let least = least_clearance(&ground, at, auto);
                println!("map {map} {at:?} relief {relief} auto {auto}: {least}");
                worst = worst.min(least);
            }
        }
        assert!(worst > 0.0, "map {map}: {worst}");
    }
}

/// The ten lattice points with the most relief within 300.
fn steepest(ground: &CameraGround<'_>) -> Vec<(f32, [f32; 2])> {
    let [x0, y0, x1, y1] = ground.map_rect;
    let mut found = Vec::new();
    let mut x = x0 + 3500.0;
    while x < x1 - 3500.0 {
        let mut y = y0 + 3500.0;
        while y < y1 - 3500.0 {
            let around = [
                [0.0, 0.0],
                [300.0, 0.0],
                [-300.0, 0.0],
                [0.0, 300.0],
                [0.0, -300.0],
            ]
            .map(|[dx, dy]| altitude(ground, [x + dx, y + dy, 0.0]));
            let low = around.iter().copied().fold(f32::MIN, f32::max);
            let high = around.iter().copied().fold(f32::MAX, f32::min);
            found.push((low - high, [x, y]));
            y += 400.0;
        }
        x += 400.0;
    }
    found.sort_by(|a, b| b.0.total_cmp(&a.0));
    found.truncate(10);
    found
}
