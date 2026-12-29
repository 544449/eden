//! The character bar on synthetic agents and cameras: every expected value is the
//! client's rule worked by hand, not read back.

#![allow(
    clippy::float_cmp,
    clippy::indexing_slicing,
    clippy::unwrap_used,
    clippy::arithmetic_side_effects,
    reason = "test fixtures with exact expected values"
)]

use super::{
    ARROW_INDICES, ARROW_TEXTURE, BAR_INDICES, BAR_TEXTURE, BarSize, BarState, CAP, CharAgent,
    CharBarView, CharBars, GateInput, MarkerMesh, MarkerVertex, Shown, TYPE_DEAD,
    TYPE_OWN_CHARACTER, advance_phase, arrow_mesh, arrow_z, bar_mesh, camera_direction_2d,
    camera_distance, gate, min_health,
};
use crate::agent_text::filter::MissionMap;
use crate::agent_text::name_flag;
use crate::options::{EdenPref, OptionsPrefs, PrefId};
use crate::pick::model::PosedModel;

/// A bar's 16 vertices for `fraction`, `highlighted`.
fn bar(fraction: f32, highlighted: bool) -> [MarkerVertex; 16] {
    BarState {
        fraction,
        highlighted,
    }
    .vertices()
}

/// Quad `q`'s left and right `y`.
fn edges(v: &[MarkerVertex; 16], q: usize) -> (f32, f32) {
    (v[4 * q].position[1], v[4 * q + 2].position[1])
}

/// The vertex build at full health, not highlighted: the cap is `1/63`; the fill's
/// rows are 66–94 (`0.515625..0.734375`), the empty quad's 98–126, the dark
/// frame's 2–30 (`0.015625..0.234375`); `u = (t·252 + 2)/256`; the quads
/// tile the 27 units from −13.5 to 13.5, top `+1.5` then bottom `−1.5`.
#[test]
fn the_bar_vertices_follow_the_vertex_format() {
    let v = bar(1.0, false);
    // Quad A: t 0..c, layer 0 from u(0).
    assert_eq!(v[0].position, [0.0, -13.5, 1.5]);
    assert_eq!(v[1].position, [0.0, -13.5, -1.5]);
    assert_eq!(v[0].uv0, [2.0 / 256.0, 0.515_625]);
    assert_eq!(v[1].uv0, [2.0 / 256.0, 0.734_375]);
    assert_eq!(v[0].uv1, [2.0 / 256.0, 0.015_625]);
    assert_eq!(v[1].uv1, [2.0 / 256.0, 0.234_375]);
    assert_eq!(v[2].position[1], CAP * 27.0 - 13.5);
    // Quad C samples the right cap's texels: u(1 − c) .. u(1).
    assert_eq!(v[8].uv0[0], ((1.0 - CAP) * 252.0 + 2.0) / 256.0);
    assert!((v[10].uv0[0] - 254.0 / 256.0).abs() < 1e-6);
    // Quad D: the transparent rows, from f to 1 (here empty).
    assert_eq!(v[12].uv0[1], 0.765_625);
    assert_eq!(v[13].uv0[1], 0.984_375);
    let (d0, d1) = edges(&v, 3);
    assert!(
        (d0 - 13.5).abs() < 1e-5 && (d1 - 13.5).abs() < 1e-5,
        "{d0} {d1}"
    );
    // Contiguous, left to right.
    for q in 0..3 {
        assert!(
            (edges(&v, q).1 - edges(&v, q + 1).0).abs() < 1e-5,
            "quad {q}"
        );
    }
    assert_eq!(BAR_INDICES[..6], [0, 2, 1, 1, 2, 3]);
    assert_eq!(BAR_INDICES[18..], [12, 14, 13, 13, 14, 15]);
}

/// Half full and highlighted: the gold frame's rows 34–62 on layer 1, the
/// fill ending at the middle, the empty quad from there to the right end.
/// Under `2/63` the cap is half the fill (the middle quad has no width);
/// at 0 every fill quad is empty and D covers the bar.
#[test]
fn the_fill_and_the_frame_follow_the_fraction_and_the_highlight() {
    let v = bar(0.5, true);
    assert_eq!(v[0].uv1[1], 0.265_625, "gold frame");
    assert_eq!(v[1].uv1[1], 0.484_375);
    let (c0, c1) = edges(&v, 2);
    assert!((c1 - 0.0).abs() < 1e-5 && (c1 - c0 - CAP * 27.0).abs() < 1e-5);
    // The fill's end cap samples the texture's right cap, not the middle.
    assert_eq!(v[8].uv0[0], ((1.0 - CAP) * 252.0 + 2.0) / 256.0);
    assert!((v[8].uv1[0] - ((0.5 - CAP) * 252.0 + 2.0) / 256.0).abs() < 1e-6);
    let (d0, d1) = edges(&v, 3);
    assert!(d0.abs() < 1e-5 && (d1 - 13.5).abs() < 1e-5);
    assert_eq!(v[12].uv0[0], v[12].uv1[0], "D's layer 0 starts at f");

    let small = bar(0.01, false);
    let (a0, a1) = edges(&small, 0);
    assert!((a1 - a0 - 0.005 * 27.0).abs() < 1e-5, "c = f/2");
    let (b0, b1) = edges(&small, 1);
    assert_eq!(b0, b1, "no middle");

    let empty = bar(0.0, false);
    for q in 0..3 {
        let (l, r) = edges(&empty, q);
        assert_eq!((l, r), (-13.5, -13.5), "quad {q}");
    }
    assert_eq!(edges(&empty, 3), (-13.5, 13.5));
}

/// The fill: the min is the first health value unless the second is smaller;
/// unhighlighted at full health (or NaN) nothing moves; a change under 0.005 is
/// not stored unless the fill reached exactly 0; the fill is clamped to `[0,
/// 1]`; a NaN fill is never stored.
#[test]
fn the_fraction_follows_advance() {
    const HOVER: u32 = name_flag::HIGHLIGHTED;
    let step = |old: f32, flags: u32, health: [f32; 2]| {
        let mut s = BarState {
            fraction: old,
            highlighted: false,
        };
        (s.update(flags, health), s.fraction)
    };
    assert_eq!(min_health([0.4, 0.3]), 0.3);
    assert_eq!(min_health([0.3, 0.4]), 0.3);
    assert!(
        min_health([f32::NAN, 0.3]).is_nan(),
        "unordered keeps the first value"
    );
    assert_eq!(min_health([0.3, f32::NAN]), 0.3);

    assert_eq!(
        step(1.0, 0, [1.0, 1.0]),
        (false, 1.0),
        "healthy, not hovered"
    );
    assert_eq!(step(1.0, 0, [0.5, 1.0]), (true, 0.5));
    assert_eq!(step(1.0, 0, [0.998, 1.0]), (false, 1.0), "under 0.005");
    assert_eq!(step(1.0, HOVER, [0.9, 0.99]), (true, 0.9));
    assert_eq!(step(1.0, 0, [f32::NAN, 1.0]), (false, 1.0), "NaN skips");
    assert_eq!(
        step(1.0, HOVER, [f32::NAN, 1.0]),
        (false, 1.0),
        "never stored"
    );
    assert_eq!(step(0.5, HOVER, [-0.5, -0.5]), (true, 0.0), "clamped low");
    assert_eq!(step(0.5, HOVER, [2.0, 2.0]), (true, 1.0), "clamped high");
    assert_eq!(step(0.003, HOVER, [0.0, 0.0]), (true, 0.0), "exactly 0");
    assert_eq!(step(0.0, HOVER, [0.0, 0.0]), (false, 0.0));
    assert_eq!(step(0.004, HOVER, [0.001, 0.001]), (false, 0.004));
    // The store is `d >= 0.005f`, so a change of exactly the
    // step is stored and one just under it is not.
    assert_eq!(
        step(0.0, 0, [super::FRACTION_STEP, 1.0]),
        (true, super::FRACTION_STEP),
        "exactly the step"
    );
    let under = super::FRACTION_STEP.next_down();
    assert_eq!(step(0.0, 0, [under, 1.0]), (false, 0.0), "just under");
}

/// The character view's render's gate.
#[test]
fn the_gate_reads_as_the_client() {
    let base = GateInput {
        type_bits: 0,
        map: MissionMap::Explorable,
        distance: 500.0,
        flags: name_flag::HIGHLIGHTED,
        health: [1.0, 1.0],
        ui_visible: true,
        gamepad: false,
    };
    let with = |f: &dyn Fn(&mut GateInput)| {
        let mut input = base;
        f(&mut input);
        gate(&input)
    };
    assert_eq!(gate(&base), Some(Shown { arrow: false }));
    assert_eq!(with(&|g| g.type_bits = TYPE_DEAD), None, "dead");
    assert_eq!(with(&|g| g.type_bits = TYPE_OWN_CHARACTER), None, "own");
    assert_eq!(with(&|g| g.map = MissionMap::Outpost), None, "outpost");
    assert!(
        with(&|g| g.map = MissionMap::Loading).is_some(),
        "mission map 2"
    );
    assert_eq!(with(&|g| g.distance = 99.9), None);
    assert!(with(&|g| g.distance = 100.0).is_some());
    assert!(with(&|g| g.distance = 3000.0).is_some());
    assert_eq!(with(&|g| g.distance = 3000.1), None);
    assert!(with(&|g| g.distance = f32::NAN).is_some(), "NaN passes");
    assert_eq!(with(&|g| g.flags = 0), None, "healthy, not highlighted");
    assert!(
        with(&|g| {
            g.flags = 0;
            g.health = [0.99, 1.0];
        })
        .is_some()
    );
    assert!(
        with(&|g| {
            g.flags = 0;
            g.health = [f32::NAN, 1.0];
        })
        .is_some(),
        "NaN health shows"
    );
    assert_eq!(with(&|g| g.ui_visible = false), None);
    assert_eq!(
        with(&|g| g.flags = name_flag::EVALUATED_TARGET),
        Some(Shown { arrow: true })
    );
    assert_eq!(
        with(&|g| {
            g.flags = name_flag::EVALUATED_TARGET;
            g.gamepad = true;
        }),
        Some(Shown { arrow: false })
    );
    assert_eq!(
        with(&|g| g.flags = name_flag::MANUAL_TARGET),
        Some(Shown { arrow: false })
    );
}

/// The camera's distance from a point and the camera's 2-D direction go through the
/// client's table roots, and the direction ignores the camera's pitch.
#[test]
fn the_camera_helpers_use_the_table_roots() {
    use eden_compat::table_math::{table_inv_sqrt, table_sqrt};
    let eye = [100.0, 200.0, -300.0];
    assert_eq!(
        camera_distance(eye, [400.0, 600.0, -300.0]),
        table_sqrt(250_000.0)
    );
    let d = camera_direction_2d(eye, [103.0, 204.0, 0.0]);
    let inv = table_inv_sqrt(25.0);
    assert_eq!(d, [3.0 * inv, 4.0 * inv]);
    assert_eq!(
        d,
        camera_direction_2d(eye, [103.0, 204.0, -900.0]),
        "no pitch"
    );
}

/// The phase: `fmod(dt·8 + phase, 2π)` — a full bob every `2π/8` s.
#[test]
fn the_bob_wraps_at_two_pi() {
    assert_eq!(advance_phase(0.0, 0.25), 2.0);
    assert_eq!(
        advance_phase(6.0, 0.1),
        (0.8_f32 + 6.0) % std::f32::consts::TAU
    );
    assert!(advance_phase(6.25, 0.01) < 0.1, "wrapped");
    assert_eq!(arrow_z(-100.0, 0.0), -129.0);
    assert_eq!(arrow_z(-100.0, std::f32::consts::FRAC_PI_2), -126.5);
}

/// The view from `yaw` (radians) at `distance` and `height` above an agent at
/// the origin's ground.
fn eye_at(yaw: f32, distance: f32, height: f32) -> [f32; 3] {
    [distance * yaw.cos(), distance * yaw.sin(), -height]
}

/// Both models turn about the vertical to face the camera and never tilt
/// with its pitch: the bar's width runs across the view, its sides are
/// vertical, 16 above the cylinder's top (×2.25 wide when highlighted); the
/// arrow 12 × 12, 29 above.
#[test]
fn bar_and_arrow_are_cylindrical_billboards() {
    let top = [0.0, 0.0, -80.0];
    let state = BarState::default();
    for step in 0..8u8 {
        let yaw = f32::from(step) * std::f32::consts::FRAC_PI_4;
        let low = camera_direction_2d(eye_at(yaw, 600.0, 50.0), top);
        let high = camera_direction_2d(eye_at(yaw, 600.0, 900.0), top);
        assert_eq!(low, high, "pitch never enters");
        let mesh = bar_mesh(1, &state, BarSize::default(), top, low, 0);
        assert_eq!(mesh.texture_file_id, BAR_TEXTURE);
        let v = &mesh.vertices;
        let across = [
            v[14].position[0] - v[0].position[0],
            v[14].position[1] - v[0].position[1],
        ];
        let dot = across[0] * low[0] + across[1] * low[1];
        assert!(dot.abs() < 1e-3, "yaw {yaw}: across the view, {dot}");
        // `d` is unit only to the inverse square root table's accuracy.
        let width = across[0].hypot(across[1]);
        assert!((width - 27.0).abs() < 0.27, "yaw {yaw}: {width}");
        assert_eq!(v[0].position[..2], v[1].position[..2], "vertical side");
        assert_eq!(v[0].position[2], -80.0 - 16.0 - 1.5);
        assert_eq!(v[1].position[2], -80.0 - 16.0 + 1.5);
        let lit = bar_mesh(
            1,
            &BarState {
                fraction: 1.0,
                highlighted: true,
            },
            BarSize::default(),
            top,
            low,
            0,
        );
        let wide = lit.vertices[14].position[0] - lit.vertices[0].position[0];
        let wide_y = lit.vertices[14].position[1] - lit.vertices[0].position[1];
        assert!((wide.hypot(wide_y) / width - 2.25).abs() < 1e-4);

        let arrow = arrow_mesh(1, top, low, 0.0, 0);
        assert_eq!(arrow.texture_file_id, ARROW_TEXTURE);
        let a = &arrow.vertices;
        assert_eq!(a[0].position[2], -80.0 - 29.0 - 6.0, "top edge");
        assert_eq!(a[2].position[2], -80.0 - 29.0 + 6.0);
        let w = [
            a[1].position[0] - a[0].position[0],
            a[1].position[1] - a[0].position[1],
        ];
        assert!((w[0].hypot(w[1]) / width - 12.0 / 27.0).abs() < 1e-4);
        assert_eq!(a[0].uv0, [0.5, 0.0]);
        assert_eq!(a[0].uv1, [0.0, 0.0]);
        assert_eq!(a[3].uv0, [1.0, 1.0]);
    }
}

/// A selected agent standing at `x` on the ground at 0, 72 tall.
fn living(id: u32, x: f32, flags: u32) -> CharAgent {
    CharAgent {
        id,
        position: [x, 0.0, -1.0],
        height: 72.0,
        flags,
        type_bits: 0,
        health: [1.0, 1.0],
        argb: 0xFF00_FF00,
    }
}

/// The arrow is clickable from any side: from eight camera yaws a ray from the eye through the
/// arrow's centre hits it through the model fallback's cone test, once the frame's arrow is
/// added to the agent's posed parts. The bar is never offered.
#[test]
fn the_arrow_picks_from_any_side() {
    for step in 0..8u8 {
        let yaw = f32::from(step) * std::f32::consts::FRAC_PI_4;
        let eye = eye_at(yaw, 600.0, 300.0);
        let view = CharBarView {
            eye,
            target: [0.0, 0.0, -50.0],
            map: MissionMap::Explorable,
            ui_visible: true,
        };
        let mut bars = CharBars::default();
        let frame = bars.frame(&view, &[living(7, 0.0, name_flag::EVALUATED_TARGET)], 0.0);
        assert_eq!(frame.meshes.len(), 2, "bar then arrow");
        let [(agent, corners)] = frame.arrows[..] else {
            panic!("one arrow: {:?}", frame.arrows);
        };
        assert_eq!(agent, 7);
        let centre: [f32; 3] =
            std::array::from_fn(|i| corners.iter().map(|c| c[i]).sum::<f32>() / 4.0);
        let to = [centre[0] - eye[0], centre[1] - eye[1], centre[2] - eye[2]];
        let len = (to[0] * to[0] + to[1] * to[1] + to[2] * to[2]).sqrt();
        let dir = to.map(|v| v / len);
        let posed = PosedModel::default().with_world_part(&corners, &ARROW_INDICES);
        // The cone (radius 0.01 per unit) meets the tilted quad up to its
        // own radius nearer than the axis does.
        let hit = posed.cone_hit(eye, dir, 5000.0);
        assert!(
            hit.is_some_and(|t| t <= len && len - t < 0.01 * len),
            "yaw {yaw}: {hit:?} vs {len}"
        );
    }
}

/// The frame: far to near, each bar then its arrow; the gate drops the
/// healthy unhovered, the dead and the own character; an agent that leaves
/// loses its bar.
#[test]
fn the_frame_orders_far_to_near_and_applies_the_gate() {
    let view = CharBarView {
        eye: [-1000.0, 0.0, -300.0],
        target: [0.0, 0.0, -50.0],
        map: MissionMap::Explorable,
        ui_visible: true,
    };
    let mut dead = living(4, 0.0, name_flag::HIGHLIGHTED);
    dead.type_bits = TYPE_DEAD;
    let mut own = living(5, 0.0, name_flag::HIGHLIGHTED);
    own.type_bits = TYPE_OWN_CHARACTER;
    let agents = [
        living(1, -500.0, name_flag::HIGHLIGHTED),
        living(2, 500.0, name_flag::EVALUATED_TARGET),
        living(3, 0.0, 0),
        dead,
        own,
    ];
    let mut bars = CharBars::default();
    let frame = bars.frame(&view, &agents, 0.1);
    let order: Vec<(u32, u32)> = frame
        .meshes
        .iter()
        .map(|m| (m.agent, m.texture_file_id))
        .collect();
    assert_eq!(
        order,
        [(2, BAR_TEXTURE), (2, ARROW_TEXTURE), (1, BAR_TEXTURE)]
    );
    assert_eq!(frame.meshes[0].argb, 0xFF00_FF00);
    assert_eq!(bars.phase(), 0.8);
    assert!(bars.bar(1).is_some_and(|b| b.highlighted));
    let frame = bars.frame(&view, &agents[..1], 0.0);
    assert_eq!(frame.meshes.len(), 1);
    assert!(bars.bar(2).is_none(), "gone");
    // A damaged unhovered living shows, at its fill.
    let mut hurt = living(9, 0.0, 0);
    hurt.health = [0.25, 1.0];
    let frame = bars.frame(&view, &[hurt], 0.0);
    assert_eq!(frame.meshes.len(), 1);
    assert_eq!(
        bars.bar(9).map(|b| (b.fraction, b.highlighted)),
        Some((0.25, false))
    );
}

/// The character view's advance skips a dead agent, so its bar keeps
/// the fill it had while living though its health changes.
///
/// Fails when `frame` updates a dead agent's fill.
#[test]
fn a_dead_agents_bar_keeps_its_fill() {
    let view = CharBarView {
        eye: [-1000.0, 0.0, -300.0],
        target: [0.0, 0.0, -50.0],
        map: MissionMap::Explorable,
        ui_visible: true,
    };
    let mut agent = living(6, 0.0, name_flag::HIGHLIGHTED);
    agent.health = [0.5, 1.0];
    let mut bars = CharBars::default();
    bars.frame(&view, &[agent], 0.0);
    assert_eq!(bars.bar(6).map(|b| b.fraction), Some(0.5));
    agent.type_bits = TYPE_DEAD;
    agent.health = [0.2, 1.0];
    bars.frame(&view, &[agent], 0.0);
    assert_eq!(bars.bar(6).map(|b| b.fraction), Some(0.5), "dead: kept");
}

/// A bar's mesh at `size` percent (width, height), a third full.
fn sized(size: [u32; 2], highlighted: bool) -> MarkerMesh {
    let mut prefs = OptionsPrefs::default();
    prefs.set(PrefId::Eden(EdenPref::HealthBarWidth), size[0]);
    prefs.set(PrefId::Eden(EdenPref::HealthBarHeight), size[1]);
    let state = BarState {
        fraction: 0.3,
        highlighted,
    };
    bar_mesh(1, &state, BarSize::of(&prefs), SIZED_TOP, SIZED_D, 0)
}
const SIZED_TOP: [f32; 3] = [713.3, -241.7, -83.1];
const SIZED_D: [f32; 2] = [0.6, 0.8];

/// At 100 percent, the default, every vertex is the client's bit for bit.
/// The width moves only across, times itself; the height moves only the
/// upper edge, up by the bar's added height. Both on a highlighted bar's scale.
///
/// Fails when the height is about the bar's middle, the lift lacks the
/// highlighted scale, or the width applies to the height too.
#[test]
fn the_players_size_stretches_the_bar_from_its_lower_edge() {
    let prefs = OptionsPrefs::default();
    assert_eq!(BarSize::of(&prefs), BarSize::default());
    for (highlighted, k) in [(false, 1.0_f32), (true, 2.25)] {
        let own = sized([100, 100], highlighted);
        let state = BarState {
            fraction: 0.3,
            highlighted,
        };
        let middle = [SIZED_TOP[0], SIZED_TOP[1], SIZED_TOP[2] - 16.0];
        for (have, local) in own.vertices.iter().zip(state.vertices()) {
            let [_, y, z] = local.position;
            let want = super::place(middle, SIZED_D, k, [y, z]);
            assert_eq!(have.position.map(f32::to_bits), want.map(f32::to_bits));
        }
        let across = |v: &MarkerVertex| {
            let [x, y] = [v.position[0] - SIZED_TOP[0], v.position[1] - SIZED_TOP[1]];
            x * SIZED_D[1] - y * SIZED_D[0]
        };
        for (width, height) in [(300_u16, 100_u16), (100, 300), (50, 50), (200, 150)] {
            let mesh = sized([width.into(), height.into()], highlighted);
            let [w, h] = [width, height].map(|v| f32::from(v) / 100.0);
            for (new, old) in mesh.vertices.iter().zip(&own.vertices) {
                assert_eq!((new.uv0, new.uv1), (old.uv0, old.uv1));
                assert!((across(new) - w * across(old)).abs() < 1e-3);
                let upper = old.position[2] < middle[2];
                let up = if upper { 3.0 * k * (h - 1.0) } else { 0.0 };
                assert!((old.position[2] - new.position[2] - up).abs() < 1e-4);
            }
        }
    }
}

/// The target's arrow keeps its distance from the bar's upper edge, and is the
/// client's at 100 percent; a wider bar does not move it.
///
/// Fails when `frame` uses `top` for the arrow, or the lift lacks the
/// highlighted scale.
#[test]
fn the_arrow_goes_up_with_a_higher_bar() {
    let view = CharBarView {
        eye: [0.0, -600.0, -200.0],
        target: [0.0, 0.0, -80.0],
        map: MissionMap::Explorable,
        ui_visible: true,
    };
    let agent = living(1, 0.0, name_flag::EVALUATED_TARGET);
    let drawn = |width: f32, height: f32| {
        let mut bars = CharBars::default();
        bars.set_size(BarSize { width, height });
        let frame = bars.frame(&view, &[agent], 0.1);
        assert_eq!(frame.meshes.len(), 2, "the bar and its arrow");
        let highest = |mesh: &MarkerMesh| {
            let up = mesh.vertices.iter().map(|v| -v.position[2]);
            up.fold(f32::MIN, f32::max)
        };
        (highest(&frame.meshes[0]), highest(&frame.meshes[1]), frame)
    };
    let (bar, arrow, own) = drawn(1.0, 1.0);
    assert_eq!(own, CharBars::default().frame(&view, &[agent], 0.1));
    assert!((drawn(3.0, 1.0).1 - arrow).abs() < 1e-4);
    for height in [0.5, 2.0, 3.0] {
        let (high, over, frame) = drawn(1.0, height);
        assert!((high - bar - 6.75 * (height - 1.0)).abs() < 1e-3);
        assert!((over - high - (arrow - bar)).abs() < 1e-3, "{height}");
        // The pick's corners are the drawn ones.
        let corners = frame.arrows[0].1.map(|c| -c[2]);
        assert!((corners.into_iter().fold(f32::MIN, f32::max) - over).abs() < 1e-6);
    }
}
