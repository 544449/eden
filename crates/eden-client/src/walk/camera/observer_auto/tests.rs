use std::f32::consts::{FRAC_PI_4, FRAC_PI_8};

use super::*;

fn agent(x: f32, y: f32, team: u32) -> Agent {
    Agent {
        position: [x, y, 0.0],
        team,
    }
}

fn pose() -> Pose {
    Pose {
        yaw: 0.0,
        pitch: FRAC_PI_8,
        distance: 500.0,
    }
}

/// The mean takes the band only, and skips the given team.
#[test]
fn the_average_takes_its_band_and_skips_the_team() {
    let agents = [
        agent(100.0, 0.0, 1),
        agent(-100.0, 0.0, 1),
        agent(1500.0, 0.0, 2),
        agent(0.0, 1500.0, 1),
    ];
    assert_eq!(
        find_average([0.0; 3], 0.0, 168.0, 0, &agents),
        [0.0, 0.0, 0.0]
    );
    assert_eq!(
        find_average([0.0; 3], 1000.0, 2000.0, 1, &agents),
        [1500.0, 0.0, 0.0]
    );
    assert_eq!(
        find_average([5.0, 5.0, 5.0], 1.0, 2.0, 0, &agents),
        [5.0, 5.0, 5.0]
    );
}

/// Near's pitch at the near distance, far's at the far one.
#[test]
fn the_pitch_follows_the_distance() {
    assert!((pitch_for(500.0) - FRAC_PI_8).abs() < 1e-6);
    assert!((pitch_for(2250.0) - FRAC_PI_4).abs() < 1e-6);
    let mid = pitch_for(1200.0);
    assert!(mid > FRAC_PI_8 && mid < FRAC_PI_4);
}

/// The others 1500 east and a bit north: the look offset snaps to east, so
/// the yaw turns toward the point 600 east of the cluster.
#[test]
fn the_yaw_turns_toward_the_others_snapped_to_45_degrees() {
    let agents = [agent(0.0, 0.0, 1), agent(1500.0, 200.0, 2)];
    let mut cam = ObserverAuto::new([0.0; 3], None);
    let mut p = pose();
    p.yaw = 1.0;
    // The eye south-west of the cluster: the look point (600, 0) is at
    // atan2(300, 900) from it.
    let eye = [-300.0, -300.0];
    let want = 300.0f32.atan2(900.0);
    for _ in 0..200 {
        cam.advance(0.05, Some(([0.0; 3], 1)), &agents, eye, 10.0, &mut p);
    }
    assert!((p.yaw - want).abs() < 0.2, "{} vs {want}", p.yaw);
}

/// For 2 s after the viewer's look or zoom nothing turns or zooms.
#[test]
fn nothing_steers_before_the_clock_runs() {
    let agents = [agent(0.0, 0.0, 1)];
    let mut cam = ObserverAuto::new([0.0; 3], None);
    let mut p = pose();
    p.yaw = 1.0;
    cam.advance(
        0.1,
        Some(([0.0; 3], 1)),
        &agents,
        [-300.0, 0.0],
        1.0,
        &mut p,
    );
    assert!((p.yaw - 1.0).abs() < f32::EPSILON, "{}", p.yaw);
    assert!((p.distance - 500.0).abs() < f32::EPSILON, "{}", p.distance);
}

/// A jump of 2000 or more zooms out toward the far distance, and the point
/// moves no faster than its cap.
#[test]
fn a_far_jump_zooms_out_and_the_point_is_capped() {
    let agents = [agent(3000.0, 0.0, 1)];
    let mut cam = ObserverAuto::new([0.0; 3], None);
    let mut p = pose();
    let before = cam.point();
    let point = cam.advance(
        0.1,
        Some(([3000.0, 0.0, 0.0], 1)),
        &agents,
        [0.0, 0.0],
        10.0,
        &mut p,
    );
    assert!(p.distance > 500.0, "zooms out: {}", p.distance);
    let moved = point
        .iter()
        .zip(before)
        .map(|(a, b)| (a - b) * (a - b))
        .sum::<f32>()
        .sqrt();
    let cap = 0.1 * ((p.distance / 500.0).powi(2)).min(6.0) * 300.0;
    assert!(moved <= cap + 1e-3, "{moved} > {cap}");
    assert!(moved > 0.0);
}
