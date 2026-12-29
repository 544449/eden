//! Behavioural tests for the particle cloud simulation.
//!
//! These are **structural** tests: each one pins a property of the client's algorithm that
//! an independently-written implementation gets wrong by default, and would
//! keep getting wrong with no visible symptom. They are not a bit-exactness
//! suite, and the one test that touches the random stream
//! ([`a_run_is_reproducible_from_a_pinned_seed_but_not_across_seeds`]) says in
//! its own body what it does and does not prove.

// Every float compared below is either an exact binary value produced by an
// exact arithmetic path, or compared against a stated tolerance. Exactness is
// the assertion, not an oversight.
#![allow(clippy::float_cmp)]

use super::{
    Cloud, CloudParams, Coord3f, Emitter, EmitterParams, EmitterShape, EmitterTransform,
    EmitterVertices, Hermite, ModelVertex, MsvcRand, NoEmitterVertices, Obstacle, ObstacleKind,
    Particle, Range2f,
};

/// A cloud with no forces and no drag, so the integrator's own behaviour is
/// visible without any physics layered on top of it.
fn inert_params() -> CloudParams {
    CloudParams {
        accel_a: [0.0; 3],
        accel_b: [0.0; 3],
        drag: 0.0,
        lifetime: Range2f::new(10.0, 0.0),
        base_scale: 0.0,
    }
}

/// A particle at `x` drifting one unit per second along +X.
fn drifting(x: f32, lifetime: f32) -> Particle {
    Particle {
        position: [x, 0.0, 0.0],
        velocity: [1.0, 0.0, 0.0],
        acceleration: [0.0; 3],
        inv_mass: 1.0,
        age: 0.0,
        lifetime,
        rotation_index: 0,
    }
}

/// An emitter that spawns at the origin with a fixed base velocity and takes
/// exactly one draw per spawn (the unconditional rotation index).
fn plain_emitter(period: f32, base_velocity: Coord3f) -> Emitter {
    Emitter::new(EmitterParams {
        shape: EmitterShape::Sphere,
        period,
        spread: Range2f::ZERO,
        base_velocity,
        emitter_velocity_scale: Range2f::ZERO,
        speed: Range2f::ZERO,
        random_velocity: Range2f::ZERO,
        particle_mass: Range2f::new(1.0, 0.0),
    })
}

fn advance(cloud: &mut Cloud, dt: f32, rng: &mut MsvcRand) -> bool {
    let enabled = vec![true; cloud.emitters.len()];
    cloud.advance(dt, &enabled, &NoEmitterVertices, rng)
}

#[test]
fn a_free_particle_follows_the_kick_drift_form_exactly() {
    // pos += (v + 0.5*a*dt)*dt ; v += a*dt, with `a` constant. Two steps of
    // 0.5 s under a = 2 from rest: after step 1, v = 1 and x = 0.25; after
    // step 2, v = 2 and x = 1.0. Both exact in binary.
    let mut cloud = Cloud::new(inert_params());
    cloud.particles.push(Particle {
        position: [0.0; 3],
        velocity: [0.0; 3],
        acceleration: [2.0, 0.0, 0.0],
        inv_mass: 1.0,
        age: 0.0,
        lifetime: 10.0,
        rotation_index: 0,
    });
    let mut rng = MsvcRand::new(1);
    advance(&mut cloud, 0.5, &mut rng);
    assert_eq!(cloud.particles[0].position[0], 0.25);
    assert_eq!(cloud.particles[0].velocity[0], 1.0);
    advance(&mut cloud, 0.5, &mut rng);
    assert_eq!(cloud.particles[0].position[0], 1.0);
    assert_eq!(cloud.particles[0].velocity[0], 2.0);
}

#[test]
fn drag_is_applied_to_the_pre_step_velocity_not_the_post_step_one() {
    // dv = (0 - drag*v_old)*dt. With v = 1, drag = 1, dt = 0.5: dv = -0.5, so
    // v becomes 0.5 and x advances by (-0.25 + 1)*0.5 = 0.375.
    let mut params = inert_params();
    params.drag = 1.0;
    let mut cloud = Cloud::new(params);
    cloud.particles.push(drifting(0.0, 10.0));
    let mut rng = MsvcRand::new(1);
    advance(&mut cloud, 0.5, &mut rng);
    assert_eq!(cloud.particles[0].velocity[0], 0.5);
    assert_eq!(cloud.particles[0].position[0], 0.375);
}

#[test]
fn drag_is_unclamped_and_diverges_when_dt_times_drag_exceeds_two() {
    // A faithful port has to keep this: `dt*drag > 2` makes the integrator
    // oscillate and grow, and the client does not guard it. An
    // implementation that "fixed" it with a clamp would be stable where the
    // client is not.
    let mut params = inert_params();
    params.drag = 10.0;
    let mut cloud = Cloud::new(params);
    cloud.particles.push(drifting(0.0, 100.0));
    let mut rng = MsvcRand::new(1);
    let mut magnitudes = Vec::new();
    for _ in 0..6 {
        advance(&mut cloud, 0.5, &mut rng);
        magnitudes.push(cloud.particles[0].velocity[0]);
    }
    assert!(
        magnitudes.last().copied().unwrap_or(0.0).abs() > 1.0,
        "expected divergence, got {magnitudes:?}"
    );
}

#[test]
fn death_is_strictly_greater_than_lifetime_so_exact_equality_survives() {
    let mut cloud = Cloud::new(inert_params());
    cloud.particles.push(drifting(0.0, 0.5));
    let mut rng = MsvcRand::new(1);
    // The age becomes exactly 0.5, which is not > 0.5.
    assert!(advance(&mut cloud, 0.5, &mut rng));
    assert_eq!(cloud.particles.len(), 1);
    assert_eq!(cloud.particles[0].age, 0.5);
    assert!(!advance(&mut cloud, 0.5, &mut rng));
    assert_eq!(cloud.particles, []);
}

#[test]
fn the_walk_is_backward_so_swap_with_last_never_double_advances() {
    // THE structural test. Four drifting particles at x = 0, 1, 2, 3, each
    // moving +1/s; the one at x = 1 dies this step.
    //
    // Backward: 3 advances to 3.5, 2 to 2.5, then index 1 dies and the
    // already-advanced tail (3.5) is swapped into its slot, then 0 advances
    // to 0.5. Result: [0.5, 3.5, 2.5].
    //
    // A forward walk with the same removal swaps in the *unadvanced* tail and
    // never touches it again, giving [0.5, 3.0, 2.5]. That 3.5 is the whole
    // difference between correct and silently wrong.
    let mut cloud = Cloud::new(inert_params());
    cloud.particles.push(drifting(0.0, 10.0));
    cloud.particles.push(drifting(1.0, 0.0));
    cloud.particles.push(drifting(2.0, 10.0));
    cloud.particles.push(drifting(3.0, 10.0));
    let mut rng = MsvcRand::new(1);
    advance(&mut cloud, 0.5, &mut rng);
    let xs: Vec<f32> = cloud.particles.iter().map(|p| p.position[0]).collect();
    assert_eq!(xs, vec![0.5, 3.5, 2.5]);
}

#[test]
fn a_zero_delta_is_a_pause_that_changes_nothing_at_all() {
    let mut cloud = Cloud::new(inert_params());
    cloud.particles.push(drifting(0.0, 10.0));
    cloud.emitters.push(plain_emitter(0.1, [0.0; 3]));
    let mut rng = MsvcRand::new(1);
    let before = cloud.particles.clone();
    assert!(advance(&mut cloud, 0.0, &mut rng));
    assert_eq!(cloud.particles, before, "no particle may move");
    assert_eq!(
        cloud.emitters[0].accumulator(),
        0.1,
        "no time may be banked"
    );
    assert_eq!(rng.state(), 1, "no draw may be taken");
    assert!(cloud.advanced_ever(), "the latch is set before the dt test");
}

#[test]
fn emitters_run_in_descending_index_order() {
    // Two emitters that both fire on the first step. Descending order means
    // emitter 1 spawns first, so its particle lands at index 0. The base
    // velocities are the labels.
    let mut cloud = Cloud::new(inert_params());
    cloud.emitters.push(plain_emitter(1.0, [10.0, 0.0, 0.0]));
    cloud.emitters.push(plain_emitter(1.0, [20.0, 0.0, 0.0]));
    let mut rng = MsvcRand::new(1);
    advance(&mut cloud, 0.001, &mut rng);
    assert_eq!(cloud.particles.len(), 2);
    assert_eq!(
        cloud.particles[0].velocity[0], 20.0,
        "emitter 1 must have spawned before emitter 0"
    );
    assert_eq!(cloud.particles[1].velocity[0], 10.0);
}

#[test]
fn a_disabled_emitter_banks_no_time_and_spawns_nothing() {
    // This is how the client silences a torch without popping the smoke
    // already in the air: existing particles keep simulating.
    let mut cloud = Cloud::new(inert_params());
    cloud.emitters.push(plain_emitter(0.1, [0.0; 3]));
    cloud.particles.push(drifting(0.0, 10.0));
    let mut rng = MsvcRand::new(1);
    cloud.advance(0.5, &[false], &NoEmitterVertices, &mut rng);
    assert_eq!(cloud.particles.len(), 1, "no spawn");
    assert_eq!(cloud.particles[0].position[0], 0.5, "but it still moves");
    assert_eq!(
        cloud.emitters[0].accumulator(),
        0.1,
        "a disabled emitter's accumulator does not advance"
    );
}

#[test]
fn a_quiet_frame_banks_time_without_rolling_the_emitter_history_forward() {
    let mut cloud = Cloud::new(inert_params());
    cloud.emitters.push(plain_emitter(10.0, [0.0; 3]));
    cloud.set_emitter_transform(0, EmitterTransform::IDENTITY);
    let mut rng = MsvcRand::new(1);

    // A fresh emitter's accumulator starts AT its period, so the very first
    // step fires and rolls the history forward to the origin.
    advance(&mut cloud, 0.5, &mut rng);
    assert_eq!(cloud.emitters[0].previous_position(), [0.0, 0.0, 0.0]);
    assert_eq!(cloud.emitters[0].accumulator(), 0.5);

    // Now move the emitter a long way and take a step far too short to fire.
    let mut moved = EmitterTransform::IDENTITY;
    moved.rows[0][3] = 100.0;
    cloud.set_emitter_transform(0, moved);
    advance(&mut cloud, 0.5, &mut rng);
    assert_eq!(cloud.emitters[0].accumulator(), 1.0, "the time is banked");
    assert_eq!(
        cloud.emitters[0].previous_position(),
        [0.0, 0.0, 0.0],
        "prev_pos is only rolled forward on a frame that actually fires, so the \
         next firing frame's spline spans the whole interval since the last one"
    );
}

#[test]
fn the_newborn_is_integrated_by_its_remaining_sub_frame_time() {
    // period 0.5, dt 1.0, accumulator starting at `period`: A = 1.5, so three
    // spawns with 1.0, 0.5 and 0.0 seconds of the step left. The first has
    // lived a whole second of it, the last none of it.
    let mut cloud = Cloud::new(inert_params());
    cloud.emitters.push(plain_emitter(0.5, [1.0, 0.0, 0.0]));
    let mut rng = MsvcRand::new(1);
    advance(&mut cloud, 1.0, &mut rng);
    assert_eq!(cloud.particles.len(), 3);
    let ages: Vec<f32> = cloud.particles.iter().map(|p| p.age).collect();
    assert_eq!(ages, vec![1.0, 0.5, 0.0]);
    let xs: Vec<f32> = cloud.particles.iter().map(|p| p.position[0]).collect();
    assert_eq!(xs, vec![1.0, 0.5, 0.0]);
}

#[test]
fn the_accumulator_clamp_subtracts_whole_periods_and_preserves_phase() {
    // A 5.1-second stall on a cloud whose particles live at most 1 s and
    // whose emitter fires every 0.25 s. The clamp bounds the spawn COUNT, not
    // the step size, and lands the accumulator on the same sub-period phase
    // it would have had with no clamp at all:
    //
    //   A = 0.25 + 5.1 = 5.35; whole = floor((5.35-1.0)/0.25) = 17;
    //   A = 5.35 - 4.25 = 1.10  ->  four spawns  ->  0.10 left.
    //
    // A naive `A = min(A, max_lifetime)` would leave 0.0 and shift the
    // emitter's phase permanently.
    let mut params = inert_params();
    params.lifetime = Range2f::new(1.0, 0.0);
    let mut cloud = Cloud::new(params);
    cloud.emitters.push(plain_emitter(0.25, [0.0; 3]));
    let mut rng = MsvcRand::new(1);
    advance(&mut cloud, 5.1, &mut rng);
    assert_eq!(cloud.particles.len(), 4, "the spawn count is bounded");
    let left = cloud.emitters[0].accumulator();
    assert!(
        (left - 0.10).abs() < 1e-4,
        "phase must survive the clamp; got {left}"
    );
}

#[test]
fn a_stall_never_extrapolates_the_spawn_spline_outside_the_segment() {
    // After the accumulator clamp the sub-frame fraction `u = (dt - A)/dt` must
    // not go negative: that would extrapolate the spline backwards past p0 and
    // fling the first catch-up particles across the map.
    //
    // The argument: an emitter always enters a frame with `accumulator <
    // period` (the spawn loop drains to that, and the early-out path only
    // exits below it), so `A = accumulator + dt < period + dt`. The first
    // spawn subtracts one whole period, leaving `A' < dt`, hence `u > 0`.
    // The clamp only ever *reduces* A, so it cannot rescue the claim either.
    // The one entry state with `accumulator == period` is a brand-new
    // emitter, and there `A' == dt` exactly, i.e. `u == 0`.
    //
    let mut params = inert_params();
    params.lifetime = Range2f::new(1.0, 0.0);
    let mut cloud = Cloud::new(params);
    cloud.emitters.push(plain_emitter(0.25, [0.0; 3]));
    cloud.set_emitter_transform(0, EmitterTransform::IDENTITY);
    let mut rng = MsvcRand::new(1);
    // Establish a history at the origin, then teleport the emitter and stall.
    advance(&mut cloud, 0.02, &mut rng);
    cloud.particles.clear();
    let mut moved = EmitterTransform::IDENTITY;
    moved.rows[0][3] = 1_000.0;
    cloud.set_emitter_transform(0, moved);
    advance(&mut cloud, 5.0, &mut rng);

    assert!(!cloud.particles.is_empty(), "the stall must have spawned");
    for particle in &cloud.particles {
        let x = particle.position[0];
        assert!(
            (-0.001..=1_000.001).contains(&x),
            "a spawn landed outside the segment p0..p1, at x = {x}"
        );
    }
}

#[test]
fn a_zero_spread_nullifies_speed_entirely() {
    // Counter-intuitive and load-bearing: `speed` multiplies the raw shape
    // offset, so a point emitter with a directional speed is not expressible
    // in this format at all.
    let mut cloud = Cloud::new(inert_params());
    let mut emitter = plain_emitter(1.0, [0.0; 3]);
    emitter.params.speed = Range2f::new(100.0, 0.0);
    emitter.params.spread = Range2f::ZERO;
    cloud.emitters.push(emitter);
    let mut rng = MsvcRand::new(1);
    advance(&mut cloud, 0.001, &mut rng);
    assert_eq!(
        cloud.particles[0].velocity,
        [0.0, 0.0, 0.0],
        "speed times a zero offset is zero"
    );

    // Give it a spread and the same speed now does something.
    let mut cloud = Cloud::new(inert_params());
    let mut emitter = plain_emitter(1.0, [0.0; 3]);
    emitter.params.speed = Range2f::new(100.0, 0.0);
    emitter.params.spread = Range2f::new(2.0, 0.0);
    cloud.emitters.push(emitter);
    let mut rng = MsvcRand::new(1);
    advance(&mut cloud, 0.001, &mut rng);
    let v = cloud.particles[0].velocity;
    let speed = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    assert!(
        speed > 150.0,
        "expected ~200 (two units of offset times speed), got {speed}"
    );
}

#[test]
fn the_rectangle_shape_has_asymmetric_half_extents() {
    // `spread` encodes half-extents of (min + range, min) along the two axes
    // -- it is not an interval. With min = 1 and range = 9 the first axis
    // reaches +/-10 and the second only +/-1.
    let mut cloud = Cloud::new(inert_params());
    let mut emitter = plain_emitter(0.001, [0.0; 3]);
    emitter.params.shape = EmitterShape::Rectangle;
    emitter.params.spread = Range2f::new(1.0, 9.0);
    cloud.emitters.push(emitter);
    cloud.set_emitter_transform(0, EmitterTransform::IDENTITY);
    let mut rng = MsvcRand::new(9);
    advance(&mut cloud, 0.05, &mut rng);
    assert!(
        cloud.particles.len() > 20,
        "need a sample to see the extents"
    );
    let max_x = cloud
        .particles
        .iter()
        .map(|p| p.position[0].abs())
        .fold(0.0_f32, f32::max);
    let max_y = cloud
        .particles
        .iter()
        .map(|p| p.position[1].abs())
        .fold(0.0_f32, f32::max);
    assert!(
        max_x > 5.0,
        "first axis should reach toward 10, got {max_x}"
    );
    assert!(max_y <= 1.001, "second axis is capped at min, got {max_y}");
}

#[test]
fn acceleration_is_folded_once_from_a_force_and_an_acceleration() {
    let mut params = inert_params();
    params.accel_a = [4.0, 0.0, 0.0]; // a force: scaled by 1/mass
    params.accel_b = [0.0, 1.0, 0.0]; // a plain acceleration
    let mut cloud = Cloud::new(params);
    let mut emitter = plain_emitter(1.0, [0.0; 3]);
    emitter.params.particle_mass = Range2f::new(2.0, 0.0);
    cloud.emitters.push(emitter);
    let mut rng = MsvcRand::new(1);
    advance(&mut cloud, 0.001, &mut rng);
    assert_eq!(cloud.particles[0].inv_mass, 0.5);
    assert_eq!(cloud.particles[0].acceleration, [2.0, 1.0, 0.0]);
}

#[test]
fn every_spawn_takes_exactly_one_draw_when_nothing_else_is_authored() {
    // The rotation index is the one unconditional draw, so a fully degenerate
    // emitter costs exactly one `rand()` per particle -- the floor of the "1
    // to unbounded" range that makes replay unreachable.
    let mut cloud = Cloud::new(inert_params());
    cloud.emitters.push(plain_emitter(0.5, [0.0; 3]));
    let mut rng = MsvcRand::new(1);
    advance(&mut cloud, 1.0, &mut rng);
    assert_eq!(cloud.particles.len(), 3);
    let mut probe = MsvcRand::new(1);
    let expected: Vec<u32> = (0..3).map(|_| probe.next() & 0xF).collect();
    let actual: Vec<u32> = cloud.particles.iter().map(|p| p.rotation_index).collect();
    assert_eq!(actual, expected);
    assert_eq!(probe.state(), rng.state(), "exactly three draws were taken");
}

fn plane_cloud(kind: ObstacleKind, loss: f32) -> Cloud {
    let mut cloud = Cloud::new(inert_params());
    cloud.obstacles.push(Obstacle {
        normal: [0.0, 0.0, 1.0],
        d: 0.0,
        kind,
        velocity_loss: loss,
    });
    cloud.particles.push(Particle {
        position: [0.0, 0.0, 1.0],
        velocity: [0.0, 0.0, -4.0],
        acceleration: [0.0; 3],
        inv_mass: 1.0,
        age: 0.0,
        lifetime: 100.0,
        rotation_index: 0,
    });
    cloud
}

#[test]
fn an_obstacle_kill_removes_the_particle() {
    let mut cloud = plane_cloud(ObstacleKind::Kill, 0.0);
    let mut rng = MsvcRand::new(1);
    assert!(!advance(&mut cloud, 0.5, &mut rng));
    assert_eq!(cloud.particles, []);
}

#[test]
fn an_obstacle_stick_freezes_the_particle_at_the_contact_point() {
    let mut cloud = plane_cloud(ObstacleKind::Stick, 0.0);
    let mut rng = MsvcRand::new(1);
    advance(&mut cloud, 0.5, &mut rng);
    let p = cloud.particles[0];
    assert!(p.position[2].abs() < 1e-5, "parked on the plane: {p:?}");
    assert_eq!(p.velocity, [0.0; 3]);
    assert_eq!(p.acceleration, [0.0; 3], "stick zeroes acceleration too");
    assert_eq!(p.age, 0.5, "and it still ages out normally");
}

#[test]
fn an_obstacle_bounce_reflects_and_then_also_damps() {
    // Bounce falls through into slide in the client, so `velocity_loss` is
    // the restitution rather than an independent knob: with loss 0.5 the
    // reflected +4 comes back as +2.
    let mut cloud = plane_cloud(ObstacleKind::Bounce, 0.5);
    let mut rng = MsvcRand::new(1);
    advance(&mut cloud, 0.5, &mut rng);
    assert_eq!(cloud.particles[0].velocity[2], 2.0);
    assert!(cloud.particles[0].position[2] > 0.0, "pushed back out");
}

#[test]
fn a_particle_already_on_the_far_side_is_never_affected() {
    // The test is a sign CROSSING, not a penetration test: a particle spawned
    // below the plane ignores it forever.
    let mut cloud = plane_cloud(ObstacleKind::Kill, 0.0);
    cloud.particles[0].position = [0.0, 0.0, -1.0];
    let mut rng = MsvcRand::new(1);
    assert!(advance(&mut cloud, 0.5, &mut rng));
    assert_eq!(cloud.particles.len(), 1, "no crossing, so no kill");
}

#[test]
fn bounds_are_padded_by_one_and_a_half_base_scales_and_empty_without_particles() {
    let mut params = inert_params();
    params.base_scale = 2.0;
    let mut cloud = Cloud::new(params);
    let mut rng = MsvcRand::new(1);
    assert!(!advance(&mut cloud, 0.5, &mut rng));
    assert_eq!(cloud.bounds, None, "the +INF seed survives an empty cloud");

    cloud.particles.push(Particle {
        velocity: [0.0; 3],
        ..drifting(0.0, 10.0)
    });
    advance(&mut cloud, 0.5, &mut rng);
    assert_eq!(
        cloud.bounds,
        Some(([-3.0, -3.0, -3.0], [3.0, 3.0, 3.0])),
        "a point cloud's box is base_scale * 1.5 in every direction"
    );
}

#[test]
fn insane_coordinates_empty_the_bounding_box_rather_than_reporting_them() {
    let mut cloud = Cloud::new(inert_params());
    cloud.particles.push(Particle {
        position: [2e6, 0.0, 0.0],
        velocity: [0.0; 3],
        ..drifting(0.0, 10.0)
    });
    let mut rng = MsvcRand::new(1);
    advance(&mut cloud, 0.5, &mut rng);
    assert_eq!(cloud.bounds, None, "|component| >= 1e6 empties the box");
}

#[test]
fn the_emitter_warm_start_prevents_a_map_scale_first_frame() {
    // Before the cloud's first advance, pushing a transform also seeds the
    // emitter's previous position, so p0 == p1 and the first spawn inherits
    // no motion. Without it, a torch appearing 10 000 units from the origin
    // fires its first particles at 10 000 units per frame.
    let mut cloud = Cloud::new(inert_params());
    cloud.emitters.push(plain_emitter(1.0, [0.0; 3]));
    let mut far = EmitterTransform::IDENTITY;
    far.rows[0][3] = 10_000.0;
    cloud.set_emitter_transform(0, far);
    assert_eq!(cloud.emitters[0].previous_position(), [10_000.0, 0.0, 0.0]);

    // After the first advance the latch is set and the seeding stops.
    let mut rng = MsvcRand::new(1);
    advance(&mut cloud, 0.001, &mut rng);
    let mut further = EmitterTransform::IDENTITY;
    further.rows[0][3] = 20_000.0;
    cloud.set_emitter_transform(0, further);
    assert_eq!(
        cloud.emitters[0].previous_position(),
        [10_000.0, 0.0, 0.0],
        "the warm start is creation-only"
    );
}

#[test]
fn the_hermite_passes_through_both_endpoints_and_both_tangents() {
    // position(0) == p0, position(1) == p1, velocity(0) == v0,
    // velocity(1) == v1 -- the algebraic check that the coefficients, and the
    // pre-scaling of the derivative ones by 1, 2 and 3, are right.
    let spline = Hermite::build(
        [1.0, 2.0, 3.0],
        [4.0, 6.0, 8.0],
        [0.5, 0.0, -0.5],
        [3.0, 4.0, 5.0],
    );
    assert_eq!(spline.position(0.0), [1.0, 2.0, 3.0]);
    let end = spline.position(1.0);
    for (axis, expected) in [4.0_f32, 6.0, 8.0].into_iter().enumerate() {
        assert!((end[axis] - expected).abs() < 1e-4, "{end:?}");
    }
    assert_eq!(spline.velocity(0.0, 1.0), [0.5, 0.0, -0.5]);
    let v1 = spline.velocity(1.0, 1.0);
    for (axis, expected) in [3.0_f32, 4.0, 5.0].into_iter().enumerate() {
        assert!((v1[axis] - expected).abs() < 1e-3, "{v1:?}");
    }
}

/// A single-vertex geometry source for the shape-2 tests.
#[derive(Debug)]
struct OneVertex(Vec<ModelVertex>);

impl EmitterVertices for OneVertex {
    fn submodel_count(&self, _emitter_index: usize) -> u32 {
        1
    }

    fn submodel_vertices(&self, _emitter_index: usize, _submodel: u32) -> &[ModelVertex] {
        &self.0
    }
}

#[test]
fn shape_two_overwrites_the_spline_position_with_a_model_vertex() {
    let vertices = OneVertex(vec![ModelVertex {
        position: [7.0, 8.0, 9.0],
        normal: [0.0, 0.0, 1.0],
    }]);
    let mut cloud = Cloud::new(inert_params());
    let mut emitter = plain_emitter(1.0, [0.0; 3]);
    emitter.params.shape = EmitterShape::ModelVertices;
    emitter.params.spread = Range2f::ZERO;
    cloud.emitters.push(emitter);
    // Put the emitter somewhere else entirely; shape 2 must ignore it.
    let mut far = EmitterTransform::IDENTITY;
    far.rows[0][3] = 500.0;
    cloud.set_emitter_transform(0, far);
    let mut rng = MsvcRand::new(1);
    cloud.advance(0.001, &[true], &vertices, &mut rng);
    assert_eq!(
        cloud.particles[0].position,
        [7.0, 8.0, 9.0],
        "the vertex position replaces the spline result, it does not offset it"
    );
}

#[test]
fn shape_two_without_geometry_falls_back_to_the_spline_and_takes_no_extra_draw() {
    let mut cloud = Cloud::new(inert_params());
    let mut emitter = plain_emitter(1.0, [0.0; 3]);
    emitter.params.shape = EmitterShape::ModelVertices;
    cloud.emitters.push(emitter);
    cloud.set_emitter_transform(0, EmitterTransform::IDENTITY);
    let mut rng = MsvcRand::new(1);
    advance(&mut cloud, 0.001, &mut rng);
    assert_eq!(cloud.particles[0].position, [0.0, 0.0, 0.0]);
    // Only the unconditional rotation draw was taken.
    let mut probe = MsvcRand::new(1);
    let _ = probe.next();
    assert_eq!(probe.state(), rng.state());
}

#[test]
fn a_run_is_reproducible_from_a_pinned_seed_but_not_across_seeds() {
    // The honest statement of what the RNG port buys: determinism given a
    // seed, and nothing more. This is NOT replay compatibility with a live
    // client -- see the module docs on `rng` for why that is out of reach.
    // Do not "fix" a flaky particle test by pinning a seed and calling the
    // result compatibility.
    let build = || {
        let mut cloud = Cloud::new(inert_params());
        let mut emitter = plain_emitter(0.05, [0.0; 3]);
        emitter.params.spread = Range2f::new(0.0, 2.0);
        emitter.params.random_velocity = Range2f::new(0.0, 1.0);
        cloud.emitters.push(emitter);
        cloud
    };
    let run = |seed: u32| {
        let mut cloud = build();
        let mut rng = MsvcRand::new(seed);
        for _ in 0..20 {
            advance(&mut cloud, 1.0 / 60.0, &mut rng);
        }
        cloud
            .particles
            .iter()
            .map(|p| p.position)
            .collect::<Vec<_>>()
    };
    assert_eq!(run(1), run(1), "same seed, same trajectory");
    assert_ne!(run(1), run(2), "a different seed diverges immediately");
}

#[test]
fn a_long_run_stays_bounded_and_never_panics() {
    // A thousand steps of a fully-authored cloud with obstacles, forces and
    // every draw enabled: the point is that nothing indexes out of bounds,
    // nothing overflows, and the particle count stays bounded by
    // ceil(max_lifetime / period) as the clamp guarantees.
    let mut params = inert_params();
    params.accel_a = [0.0, 0.0, -30.0];
    params.accel_b = [1.0, 0.0, 0.0];
    params.drag = 0.5;
    params.lifetime = Range2f::new(0.5, 1.5);
    let mut cloud = Cloud::new(params);
    cloud.obstacles.push(Obstacle {
        normal: [0.0, 0.0, 1.0],
        d: 5.0,
        kind: ObstacleKind::Bounce,
        velocity_loss: 0.2,
    });
    let mut emitter = plain_emitter(0.02, [0.0, 0.0, 1.0]);
    emitter.params.shape = EmitterShape::Disc;
    emitter.params.spread = Range2f::new(0.5, 1.0);
    emitter.params.speed = Range2f::new(1.0, 2.0);
    emitter.params.random_velocity = Range2f::new(0.0, 0.5);
    emitter.params.emitter_velocity_scale = Range2f::new(0.5, 0.5);
    emitter.params.particle_mass = Range2f::new(0.5, 1.0);
    cloud.emitters.push(emitter);
    cloud.set_emitter_transform(0, EmitterTransform::IDENTITY);

    let mut rng = MsvcRand::new(2026);
    let mut peak = 0;
    for step in 0..1_000 {
        let mut transform = EmitterTransform::IDENTITY;
        #[allow(clippy::cast_precision_loss, reason = "step < 1000 is exact in f32")]
        let t = step as f32 * 0.01;
        transform.rows[0][3] = t.sin() * 20.0;
        cloud.set_emitter_transform(0, transform);
        advance(&mut cloud, 1.0 / 60.0, &mut rng);
        peak = peak.max(cloud.particles.len());
    }
    // ceil(2.0 / 0.02) == 100 spawns per step at the absolute worst, and a
    // 2-second lifetime at 60 fps holds about 120 alive.
    assert!(peak > 0 && peak < 400, "particle count ran away: {peak}");
    assert!(
        cloud.particles.iter().all(|p| p.position[0].is_finite()),
        "a position went non-finite"
    );
}

/// `Cloud::carry` moves positions by the affine and turns velocities by its
/// linear part only. Catches translating a velocity.
#[test]
fn carry_moves_positions_and_turns_velocities() {
    let mut cloud = Cloud::new(inert_params());
    cloud.particles.push(Particle {
        position: [1.0, 0.0, 0.0],
        velocity: [1.0, 0.0, 0.0],
        acceleration: [0.0, 0.0, 1.0],
        ..drifting(0.0, 1.0)
    });
    // A quarter turn about z, then 10 along x.
    let m = EmitterTransform {
        rows: [
            [0.0, -1.0, 0.0, 10.0],
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
        ],
    };
    cloud.carry(&m);
    let p = cloud.particles[0];
    assert_eq!(p.position, [10.0, 1.0, 0.0]);
    assert_eq!(p.velocity, [0.0, 1.0, 0.0]);
    assert_eq!(p.acceleration, [0.0, 0.0, 1.0]);
}

/// The client's emitter clear
/// drops the emitters and keeps the particles, returning the longest life
/// left. The cloud then spawns nothing and empties once that time has run.
#[test]
fn clearing_the_emitters_keeps_the_particles_and_returns_their_longest_life_left() {
    let mut cloud = Cloud::new(inert_params());
    cloud.emitters.push(plain_emitter(0.1, [0.0; 3]));
    cloud.particles.push(drifting(0.0, 2.0));
    cloud.particles.push(drifting(1.0, 1.5));
    cloud.particles[0].age = 0.5;
    assert_eq!(cloud.clear_emitters(), 1.5);
    assert!(cloud.emitters.is_empty(), "{:?}", cloud.emitters);
    assert_eq!(cloud.particles.len(), 2);
    let mut rng = MsvcRand::new(1);
    assert!(advance(&mut cloud, 1.0, &mut rng));
    assert_eq!(cloud.particles.len(), 2, "no spawn, none dead yet");
    assert!(!advance(&mut cloud, 0.75, &mut rng));
    assert_eq!(Cloud::new(inert_params()).clear_emitters(), 0.0);
}
