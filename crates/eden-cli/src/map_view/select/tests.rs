//! The explorer's prop selection.

#![allow(
    clippy::float_cmp,
    reason = "exact literals and exact arithmetic on them"
)]

use super::{PartInfo, SelectHost, Selected, box_lines, sphere, union};
use crate::map_controls::{ClickGlide, GLIDE_SECONDS, fit_distance, map_basis, map_tuning};
use eden_render::controls::Orbit;

/// Clip = world (column-major identity): x, y pass through, w = 1.
const IDENTITY: [f32; 16] = [
    1.0, 0.0, 0.0, 0.0, //
    0.0, 1.0, 0.0, 0.0, //
    0.0, 0.0, 1.0, 0.0, //
    0.0, 0.0, 0.0, 1.0,
];

/// Clip `w` = world `z` (column 2's last row), so `z <= 0` is behind the eye.
const W_IS_Z: [f32; 16] = [
    1.0, 0.0, 0.0, 0.0, //
    0.0, 1.0, 0.0, 0.0, //
    0.0, 0.0, 1.0, 1.0, //
    0.0, 0.0, 0.0, 0.0,
];

/// One egui pass of `run`, its texture upload (the fonts) cleared: epaint
/// 0.37 debug-asserts a dropped `TexturesDelta` is empty.
fn pass(ctx: &egui::Context, run: impl FnMut(&mut egui::Ui)) {
    ctx.run_ui(egui::RawInput::default(), run)
        .textures_delta
        .clear();
}

fn part(min: [f32; 3], max: [f32; 3]) -> PartInfo {
    PartInfo {
        index: 0,
        geoset: 0,
        band: 0,
        blend: None,
        depth_write: true,
        alpha_test: None,
        texture: None,
        sun: true,
        min,
        max,
    }
}

fn selected() -> Selected {
    Selected {
        model_id: 0x1234,
        instance: 7,
        posed: None,
        min: [0.0; 3],
        max: [1.0; 3],
        parts: vec![part([0.0; 3], [1.0; 3])],
    }
}

#[test]
fn a_box_in_front_draws_its_twelve_edges_at_its_projected_corners() {
    let size = egui::vec2(200.0, 100.0);
    let lines = box_lines(&IDENTITY, ([-0.5, -0.5, 0.0], [0.5, 0.5, 0.0]), size);
    assert_eq!(lines.len(), 12);
    // Corner 0 (all min): NDC (-0.5, -0.5) -> a quarter of the way in.
    assert_eq!(lines[0][0], egui::pos2(50.0, 25.0));
    // Corner 1 (max x): NDC (0.5, -0.5).
    assert_eq!(lines[0][1], egui::pos2(150.0, 25.0));
}

#[test]
fn an_edge_with_an_end_behind_the_eye_is_left_out() {
    // z from -1 (behind) to +1 (in front): only the z = +1 face's four
    // edges have both ends in front.
    let lines = box_lines(
        &W_IS_Z,
        ([-1.0, -1.0, -1.0], [1.0, 1.0, 1.0]),
        egui::vec2(10.0, 10.0),
    );
    assert_eq!(lines.len(), 4);
}

#[test]
fn the_focus_sphere_is_the_box_centre_and_half_diagonal() {
    let (centre, radius) = sphere(([0.0, 0.0, 0.0], [2.0, 4.0, 4.0]));
    assert_eq!(centre, [1.0, 2.0, 2.0]);
    assert!((radius - 3.0).abs() < 1e-6, "{radius}");
}

#[test]
fn the_box_is_the_union_of_the_parts_and_empty_is_none() {
    let boxes = [
        ([0.0, 1.0, 2.0], [1.0, 2.0, 3.0]),
        ([-1.0, 1.5, 0.0], [0.5, 4.0, 2.5]),
    ];
    assert_eq!(
        union(boxes.into_iter()),
        Some(([-1.0, 1.0, 0.0], [1.0, 4.0, 3.0]))
    );
    assert_eq!(union(std::iter::empty()), None);
}

#[test]
fn a_new_selection_drops_the_picked_part_and_a_new_map_drops_the_selection() {
    let mut host = SelectHost::default();
    host.on_map(Some(1));
    host.set(Some(selected()));
    host.part = Some(0);
    host.set(Some(selected()));
    assert_eq!(host.part, None, "a reselect starts with no part picked");
    host.part = Some(0);
    host.on_map(Some(1));
    assert!(host.selected.is_some(), "the same map keeps it");
    host.on_map(Some(2));
    assert!(
        host.selected.is_none() && host.part.is_none(),
        "another map clears it"
    );
}

#[test]
fn the_wireframe_draws_the_instance_then_the_picked_part() {
    let mut host = SelectHost::default();
    let size = egui::vec2(100.0, 100.0);
    assert!(
        host.wireframe(&IDENTITY, size).is_empty(),
        "nothing selected, nothing drawn"
    );
    host.set(Some(selected()));
    assert_eq!(host.wireframe(&IDENTITY, size).len(), 12);
    host.part = Some(0);
    assert_eq!(host.wireframe(&IDENTITY, size).len(), 24);
}

#[test]
fn the_hover_pick_reruns_only_when_the_pointer_or_the_camera_moved() {
    let mut host = SelectHost::default();
    let mut runs = 0;
    let at = ([10, 20], [0.0, 0.0, -100.0], [0.0; 3]);
    host.hover_at(at, || {
        runs += 1;
        Some((3, None))
    });
    host.hover_at(at, || {
        runs += 1;
        None
    });
    assert_eq!(
        (runs, host.hover),
        (1, Some((3, None))),
        "a still pointer is not re-picked"
    );
    host.hover_at(([11, 20], at.1, at.2), || {
        runs += 1;
        None
    });
    assert_eq!((runs, host.hover), (2, None));
    host.hover_off();
    host.hover_at(([11, 20], at.1, at.2), || {
        runs += 1;
        None
    });
    assert_eq!(runs, 3, "back on the map after leaving it picks again");
}

#[test]
fn the_fit_arm_fills_the_view_with_the_sphere_within_the_bounds() {
    let tuning = map_tuning();
    let fov = std::f32::consts::FRAC_PI_2;
    let radius = 1000.0;
    let fit = fit_distance(radius, fov);
    assert!((fit - radius / (fov * 0.5).sin()).abs() < 1e-2, "{fit}");
    assert_eq!(fit_distance(f32::INFINITY, fov), tuning.min_distance);
    assert_eq!(fit_distance(1e12, fov), tuning.max_distance);
}

#[test]
fn the_animation_section_asks_nothing_until_clicked() {
    use eden_client::props::animation::{InstanceState, SequenceOverride};
    let state = InstanceState {
        model_id: 1,
        prop_index: 2,
        tag: Some(5),
        sequence_index: Some(1),
        sequence_id: Some(40),
        tick: Some(120),
        flags: 0,
        sequences: vec![(30, 0, 100), (40, 100, 300)],
        geosets: vec![0, 1],
        hidden_geosets: std::collections::BTreeSet::from([1]),
        vis_runs: true,
        overridden: SequenceOverride::Default,
        server: None,
        idle: true,
    };
    let ctx = egui::Context::default();
    let mut tick = 0;
    let mut asked = Some(SequenceOverride::Idle);
    pass(&ctx, |ui| {
        asked = super::animation_ui(ui, Some(&state), &mut tick, None);
    });
    assert_eq!(asked, None);
    pass(&ctx, |ui| {
        asked = super::animation_ui(ui, None, &mut tick, None);
    });
    assert_eq!(asked, None, "a static prop has no picker");
}

#[test]
fn the_physics_section_leaves_the_switches_alone_until_clicked() {
    let ctx = egui::Context::default();
    let host = super::super::physics::PhysicsHost::default();
    let mut rows = super::PhysicsRows::of(&host);
    rows.overlay.pathing = true;
    let before = rows.overlay;
    pass(&ctx, |ui| {
        super::physics_ui(ui, &mut rows, 7);
    });
    assert_eq!(rows.overlay, before, "drawing the rows sets nothing");
}

#[test]
fn the_effects_section_lists_and_asks_nothing_until_clicked() {
    use eden_client::props::effects::{EffectEntry, EffectKind};
    assert_eq!(super::kind_word(EffectKind::Particles), "particles");
    assert_eq!(super::kind_word(EffectKind::Bolts), "lightning");
    let info = crate::prop_clock::PropEffectsInfo {
        effects: vec![
            EffectEntry {
                kind: EffectKind::Particles,
                index: 0,
                instance: 3,
                live: 40,
                active: true,
                item_on: true,
                why_not: None,
            },
            EffectEntry {
                kind: EffectKind::Bolts,
                index: 1,
                instance: 3,
                live: 0,
                active: false,
                item_on: true,
                why_not: Some("switched off"),
            },
        ],
        particles_on: true,
        bolts_on: false,
        sounds_on: true,
        lights: Vec::new(),
    };
    let ctx = egui::Context::default();
    let mut asked = Some(super::EffectAsk::Lamps(false));
    pass(&ctx, |ui| {
        asked = super::effects_ui(
            ui,
            Some(&info),
            (Some((EffectKind::Particles, false, 1)), true),
        );
    });
    assert_eq!(asked, None);
    pass(&ctx, |ui| {
        asked = super::effects_ui(ui, None, (None, true));
    });
    assert_eq!(asked, None, "nothing read, nothing to switch");
}

#[test]
fn a_reselect_drops_what_was_pending_the_refusal_and_the_effects() {
    use eden_client::props::animation::SequenceOverride as O;
    let mut host = SelectHost::default();
    host.set(Some(selected()));
    host.override_request = Some(O::Idle);
    host.refused = Some(O::Sequence(9));
    host.effect_request = Some(super::EffectAsk::Item(
        (eden_client::props::effects::EffectKind::Particles, 0),
        false,
    ));
    host.set(Some(selected()));
    assert_eq!(
        (host.override_request, host.refused, host.state.is_none()),
        (None, None, true)
    );
    assert!(host.effect_request.is_none() && host.effects.is_none());
}

fn orbit(distance: f32) -> Orbit {
    Orbit::new(map_basis().expect("basis"), [0.0; 3], 0.3, 0.4, distance).expect("orbit")
}

#[test]
fn focus_eases_to_the_centre_and_fits_or_keeps_the_arm() {
    let fov = std::f32::consts::FRAC_PI_2;
    let centre = [100.0, 200.0, -50.0];
    // Too close for a 1000-radius box: the arm grows to the fit.
    let mut glide = ClickGlide::default();
    let near = orbit(500.0);
    glide.focus_on(&near, centre, 1000.0, fov);
    let mid = glide.advance(GLIDE_SECONDS * 0.25).expect("gliding");
    assert_ne!(mid.focus(), centre, "an ease, not a jump");
    let end = glide.advance(GLIDE_SECONDS).expect("the last frame");
    assert_eq!(end.focus(), centre);
    assert!((end.distance() - fit_distance(1000.0, fov)).abs() < 1e-1);
    assert_eq!(
        (end.yaw(), end.pitch()),
        (near.yaw(), near.pitch()),
        "the view turns not at all"
    );
    assert!(!glide.is_busy());
    // Already far enough for a small box: the arm is kept.
    let far = orbit(5000.0);
    glide.focus_on(&far, centre, 10.0, fov);
    let end = glide.advance(GLIDE_SECONDS * 2.0).expect("the last frame");
    assert!((end.distance() - 5000.0).abs() < 1e-1);
}

/// The scrub bar's fraction maps onto `[start, end]`,
/// clamped at both ends, and a step is one 30 fps frame of 1/100000 s ticks.
#[test]
fn the_scrub_bar_seeks_inside_the_sequence() {
    use super::{STEP_TICKS, scrub_tick};
    use eden_client::props::animation::SequenceTimeline;
    let t = SequenceTimeline {
        start: 1_333_333,
        end: 1_666_666,
        loop_point: 1_400_000,
        time: 1_333_333,
        once: false,
        paused: false,
    };
    assert_eq!(scrub_tick(&t, 0.0), 1_333_333);
    assert_eq!(scrub_tick(&t, 1.0), 1_666_666);
    assert_eq!(
        scrub_tick(&t, -0.5),
        1_333_333,
        "left of the bar: the start"
    );
    assert_eq!(scrub_tick(&t, 2.0), 1_666_666, "right of the bar: the end");
    let mid = scrub_tick(&t, 0.5);
    assert!((1_499_999..=1_500_000).contains(&mid), "{mid}");
    let empty = SequenceTimeline { end: t.start, ..t };
    assert_eq!(scrub_tick(&empty, 0.7), t.start, "a zero-length clip");
    assert_eq!(STEP_TICKS, 3333);
}
