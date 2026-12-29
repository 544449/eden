//! The transforms' tests: each pins a rule with an
//! absolute value, not a relation the defect could preserve. A round trip
//! alone is blind to a Y negation dropped in both directions, so every
//! round trip here is anchored by exact corner values.

// Exact float equality is the assertion: every expected value is exactly
// representable and the client's result is bit-exact. Zone rects are small
// integers, converted as the client's u32 -> float.
#![allow(clippy::cast_precision_loss, clippy::float_cmp)]

use super::{
    COMPASS_TERRAIN_DIM, CompassBasis, CompassCanvas, CompassFacing, GamePos, KnotPos,
    MissionViewport, Rect4f, Rect4u, WorldMapPos, clamp_focus, clamp_view_centre, clamp_zoom,
    compass_terrain_transform, compass_to_world, frame_to_world_map, game_to_world_map,
    mission_world_rect, world_map_to_frame, world_map_to_game, world_map_view_rect,
    world_to_compass,
};

fn gp(x: f32, y: f32) -> GamePos {
    GamePos { x, y }
}

fn wm(x: f32, y: f32) -> WorldMapPos {
    WorldMapPos { x, y }
}

/// Mission 435's two rects: one of the 20 zones whose A and B differ, so the
/// two rects are genuinely different origins.
const RECT_A: Rect4u = Rect4u {
    x0: 4352,
    y0: 800,
    x1: 4928,
    y1: 1248,
};
const RECT_B: Rect4u = Rect4u {
    x0: 3200,
    y0: 5120,
    x1: 3776,
    y1: 5568,
};

/// A loaded map rect (game units), synthetic: 576 × 448
/// world-map units like the zone, and deliberately NOT centred on 0, so
/// `x0` vs `x1` and `y0` vs `y1` give different answers.
const MAP: Rect4f = Rect4f {
    x0: -20000.0,
    y0: -30000.0,
    x1: 35296.0,
    y1: 13008.0,
};

#[test]
fn game_to_world_map_round_trips_on_rect_a_and_rect_b() {
    for zone in [RECT_A, RECT_B] {
        // Corners: exact, and they fix the orientation absolutely. Game
        // (x0, y1) is world-map (x0, y0); game y0 is world-map y1 (Y negated).
        let top = game_to_world_map(zone, MAP, gp(MAP.x0, MAP.y1));
        assert_eq!(top, wm(zone.x0 as f32, zone.y0 as f32), "{zone:?}");
        let bottom = game_to_world_map(zone, MAP, gp(MAP.x1, MAP.y0));
        assert_eq!(bottom, wm(zone.x1 as f32, zone.y1 as f32), "{zone:?}");
        // A point 960 units up from the map's y0 is 10 units above zone.y1.
        let up = game_to_world_map(zone, MAP, gp(MAP.x0 + 480.0, MAP.y0 + 960.0));
        assert_eq!(up, wm(zone.x0 as f32 + 5.0, zone.y1 as f32 - 10.0));

        // The inverse is exact at the corners too.
        assert_eq!(
            world_map_to_game(zone, MAP, wm(zone.x0 as f32, zone.y0 as f32)),
            gp(MAP.x0, MAP.y1)
        );
        assert_eq!(
            world_map_to_game(zone, MAP, wm(zone.x1 as f32, zone.y1 as f32)),
            gp(MAP.x1, MAP.y0)
        );

        // Interior points come back to within float precision: a world-map
        // value near 5000 is quantised to 2^-11 world-map units, which is
        // 96 · 2^-11 ≈ 0.047 game units, inherent to the client's `f32`.
        for p in [gp(-1234.5, 777.25), gp(30000.0, -29999.0), gp(0.0, 0.0)] {
            let back = world_map_to_game(zone, MAP, game_to_world_map(zone, MAP, p));
            assert!(
                (back.x - p.x).abs() <= 0.1 && (back.y - p.y).abs() <= 0.1,
                "{zone:?} {p:?} -> {back:?}"
            );
        }
    }
    // The two rects put one game point in different places.
    let p = gp(100.0, 200.0);
    assert_ne!(
        game_to_world_map(RECT_A, MAP, p),
        game_to_world_map(RECT_B, MAP, p)
    );
}

#[test]
fn a_degenerate_zone_rect_falls_back_to_its_origin() {
    // Zero width, non-zero origin: the answer is not (0, 0) and not p.
    let flat = Rect4u {
        x0: 4352,
        y0: 800,
        x1: 4352,
        y1: 1248,
    };
    // Valid in X, reversed in Y: the test is per axis, both must hold.
    let reversed = Rect4u {
        x0: 10,
        y0: 1248,
        x1: 20,
        y1: 800,
    };
    for p in [gp(0.0, 0.0), gp(-5000.0, 9000.0), gp(f32::NAN, 1.0)] {
        assert_eq!(game_to_world_map(flat, MAP, p), wm(4352.0, 800.0));
        assert_eq!(game_to_world_map(reversed, MAP, p), wm(10.0, 1248.0));
    }
    // The comparison and the conversion are unsigned: 2^31 is not negative.
    let high = Rect4u {
        x0: 0x8000_0000,
        y0: 7,
        x1: 0x8000_0000,
        y1: 7,
    };
    assert_eq!(
        game_to_world_map(high, MAP, gp(1.0, 1.0)),
        wm(2_147_483_648.0, 7.0)
    );
}

#[test]
fn the_rect_selector_falls_back_only_when_all_four_are_zero() {
    let zero = Rect4u::default();
    assert_eq!(mission_world_rect(RECT_A, RECT_B, 0), Some(RECT_A));
    assert_eq!(mission_world_rect(RECT_A, RECT_B, 1), Some(RECT_B));
    // Any non-zero mission-map type selects B.
    assert_eq!(mission_world_rect(RECT_A, RECT_B, 7), Some(RECT_B));
    assert_eq!(mission_world_rect(zero, RECT_B, 0), Some(RECT_B));
    assert_eq!(mission_world_rect(RECT_A, zero, 1), Some(RECT_A));
    // A rect with a zero origin is not all-zero.
    let corner = Rect4u {
        x0: 0,
        y0: 0,
        x1: 0,
        y1: 512,
    };
    assert_eq!(mission_world_rect(corner, RECT_B, 0), Some(corner));
    assert_eq!(mission_world_rect(RECT_A, corner, 1), Some(corner));
}

/// 143 of 888 mission rows have both rects zero. Eden reports no rect for them, for either
/// mission-map type, so nothing can transform with it (a zero rect would collapse every point onto
/// `(0, 0)`).
#[test]
fn a_zone_with_both_rects_zero_has_no_world_map_rect() {
    let zero = Rect4u::default();
    for mission_map in [0, 1, 7] {
        assert_eq!(mission_world_rect(zero, zero, mission_map), None);
    }
    // Only all-zero is unavailable: a degenerate but non-zero rect (the
    // client's `{icon, icon}` fallback shape) is still a rect.
    let icon = Rect4u {
        x0: 4352,
        y0: 800,
        x1: 4352,
        y1: 800,
    };
    assert_eq!(mission_world_rect(zero, icon, 0), Some(icon));
    assert_eq!(mission_world_rect(icon, zero, 1), Some(icon));
}

#[test]
fn world_to_compass_unrotated_is_offset_over_span() {
    let origin = gp(1000.0, -2000.0);
    let c = world_to_compass(origin, CompassBasis::LOCKED, gp(3250.0, -2000.0));
    assert_eq!(
        c,
        Some(CompassCanvas {
            u: 0.703_125,
            v: 0.5
        })
    );
    let c = world_to_compass(origin, CompassBasis::LOCKED, gp(1000.0, -3125.0));
    assert_eq!(
        c,
        Some(CompassCanvas {
            u: 0.5,
            v: 0.398_437_5
        })
    );
    assert_eq!(
        world_to_compass(origin, CompassBasis::LOCKED, origin),
        Some(CompassCanvas { u: 0.5, v: 0.5 })
    );
}

#[test]
fn world_to_compass_rotates_without_mirroring() {
    // basis (1, 0): u = -dy + 0.5, v = dx + 0.5. dx ≠ dy, both non-zero.
    let basis = CompassBasis { x: 1.0, y: 0.0 };
    let c = world_to_compass(gp(0.0, 0.0), basis, gp(2250.0, -1125.0));
    assert_eq!(
        c,
        Some(CompassCanvas {
            u: 0.601_562_5,
            v: 0.703_125
        })
    );
}

#[test]
fn the_compass_rim_is_kept_and_the_next_float_out_is_culled() {
    let o = gp(0.0, 0.0);
    // 4500 × INV_SPAN is exactly 0.40625, so r² equals the literal.
    let rim = world_to_compass(o, CompassBasis::LOCKED, gp(4500.0, 0.0));
    assert_eq!(rim, Some(CompassCanvas { u: 0.90625, v: 0.5 }));
    let past = f32::from_bits(4500.0f32.to_bits() + 1);
    assert_eq!(
        world_to_compass(o, CompassBasis::LOCKED, gp(past, 0.0)),
        None
    );
    assert_eq!(
        world_to_compass(o, CompassBasis::LOCKED, gp(0.0, -past)),
        None
    );
    // NaN is not culled: the client's compare is ordered.
    assert!(world_to_compass(o, CompassBasis::LOCKED, gp(f32::NAN, 0.0)).is_some());
}

#[test]
fn compass_to_world_inverts_world_to_compass() {
    let origin = gp(-7000.0, 12000.0);
    let basis = CompassBasis { x: 0.6, y: 0.8 };
    // The canvas centre is the origin, exactly.
    assert_eq!(
        compass_to_world(origin, basis, CompassCanvas { u: 0.5, v: 0.5 }),
        origin
    );
    // Unrotated: an exact absolute anchor (catches a sign flip in the inverse).
    assert_eq!(
        compass_to_world(
            origin,
            CompassBasis::LOCKED,
            CompassCanvas {
                u: 0.906_25,
                v: 0.398_437_5
            }
        ),
        gp(-7000.0 + 4500.0, 12000.0 - 1125.0)
    );
    for p in [
        gp(-5000.0, 13000.0),
        gp(-9000.0, 10500.0),
        gp(-6000.0, 12100.0),
    ] {
        let c = world_to_compass(origin, basis, p);
        let back = compass_to_world(origin, basis, c.unwrap_or(CompassCanvas { u: 0.0, v: 0.0 }));
        assert!(
            (back.x - p.x).abs() < 0.05 && (back.y - p.y).abs() < 0.05,
            "{p:?} -> {c:?} -> {back:?}"
        );
    }
}

#[test]
fn canvas_from_frame_does_not_subtract_the_left_edge() {
    // X is divided without subtracting rect.x0; y
    // subtracts rect.y0. A non-zero x0 exposes which one is done.
    let rect = Rect4f {
        x0: 10.0,
        y0: 20.0,
        x1: 110.0,
        y1: 220.0,
    };
    assert_eq!(
        CompassCanvas::from_frame([60.0, 120.0], rect),
        CompassCanvas { u: 0.6, v: 0.5 }
    );
}

/// The table inverse square root of 25 (entry index 200), written out rather than taken from
/// the computed table (`table_math`): `0x3e4c4a38` ≈ 0.19950. `1/sqrt(25)` is 0.2 exactly.
#[test]
fn the_camera_facing_uses_the_table_inverse_square_root() {
    let f = CompassFacing::INITIAL.update(3.0, 4.0);
    assert_eq!(
        (f.x.to_bits(), f.y.to_bits()),
        (0x3f19_37aa, 0x3f4c_4a38),
        "facing {f:?}; 1/sqrt would give (0x3f19999a, 0x3f4ccccd)"
    );
}

#[test]
fn a_degenerate_camera_keeps_the_previous_facing() {
    let prev = CompassFacing { x: 0.6, y: -0.8 };
    // len² = 0.0316² ≈ 0.000999 ≤ 0.001: kept.
    assert_eq!(prev.update(0.0, 0.0316), prev);
    assert_eq!(prev.update(0.0, 0.0), prev);
    assert_eq!(prev.update(f32::NAN, 1.0), prev);
    // len² = 0.0317² ≈ 0.001005 > 0.001: accepted, points along +y.
    let f = prev.update(0.0, 0.0317);
    assert_eq!(f.x, 0.0);
    assert!(f.y > 0.9 && f.y < 1.1, "{f:?}");
}

#[test]
fn the_rotation_lock_pins_the_basis_but_not_the_facing() {
    let f = CompassFacing { x: 0.6, y: -0.8 };
    assert_eq!(f.basis(true), CompassBasis { x: 0.0, y: 1.0 });
    assert_eq!(f.basis(false), CompassBasis { x: 0.6, y: -0.8 });
    assert_eq!(CompassBasis::LOCKED, CompassBasis { x: 0.0, y: 1.0 });
}

#[test]
fn the_compass_terrain_transform_is_world_position_over_n() {
    assert_eq!(COMPASS_TERRAIN_DIM, 128);
    // The derivation: ceil(9000 / 96) + 32 margin, rounded up to 2^k.
    assert_eq!(9000.0f32 / 96.0, 93.75);
    assert_eq!((94u32 + 32).next_power_of_two(), COMPASS_TERRAIN_DIM);

    let map = Rect4f {
        x0: -6144.0,
        y0: -1000.0,
        x1: 6144.0,
        y1: 11288.0,
    };
    let basis = CompassBasis { x: 0.6, y: 0.8 };
    let t = compass_terrain_transform(gp(6144.0, 5144.0), basis, map);
    // (6144 + 6144) / 12288 = 1; (11288 − 5144) / 12288 = 0.5.
    assert_eq!(t.u, [0.8, 0.6, 0.0, 1.0]);
    assert_eq!(t.v, [0.6, -0.8, 0.0, 0.5]);
    assert_eq!(t.w, [0.0, 0.0, 1.0, 0.0]);
    assert_eq!(t.scale, 4500.0 / 12288.0);
}

#[test]
fn knots_round_half_away_from_zero_and_keep_their_sign() {
    // -30000 / 96 = -312.5 exactly: half-even or truncation give -312.
    assert_eq!(
        KnotPos::from_game(gp(-30000.0, 30000.0)),
        KnotPos { x: -313, y: 313 }
    );
    assert_eq!(
        KnotPos::from_game(gp(-100.0, 47.9)),
        KnotPos { x: -1, y: 0 }
    );
    assert_eq!(KnotPos { x: -313, y: 313 }.to_game(), gp(-30048.0, 30048.0));
    // The wire keeps the low 16 bits: 40000 is -25536 as i16.
    assert_eq!(
        KnotPos::from_game(gp(3_840_000.0, 0.0)),
        KnotPos { x: -25536, y: 0 }
    );
    // NaN converts to 0x8000_0000; its low half is 0.
    assert_eq!(
        KnotPos::from_game(gp(f32::NAN, 96.0)),
        KnotPos { x: 0, y: 1 }
    );
}

#[test]
fn zoom_steps_by_half_and_clamps_to_six_values() {
    let w = MissionViewport::Window;
    let mut z = 1.0;
    let mut seen = vec![z];
    for _ in 0..8 {
        z = w.step_zoom(z, 0.5);
        seen.push(z);
    }
    assert_eq!(seen, [1.0, 1.5, 2.0, 2.5, 3.0, 3.5, 3.5, 3.5, 3.5]);
    assert_eq!(w.step_zoom(1.0, -0.5), 1.0);
    assert_eq!(clamp_zoom(0.25), 1.0);
    assert_eq!(clamp_zoom(9.0), 3.5);
    // Both compares are ordered: NaN passes through, as in the client.
    assert!(clamp_zoom(f32::NAN).is_nan());
}

#[test]
fn zoom_in_on_the_inset_viewport_stores_one_and_a_half() {
    // The stored zoom is 3.0, so neither 3.5 (stored + 0.5) nor 3.0
    // (unchanged) can pass: the base is the viewport's constant 1.0.
    assert_eq!(MissionViewport::Inset.step_zoom(3.0, 0.5), 1.5);
    assert_eq!(MissionViewport::Inset.zoom(3.0), 1.0);
    assert_eq!(MissionViewport::Window.zoom(3.0), 3.0);
}

#[test]
fn a_map_smaller_than_the_viewport_is_centred_not_clamped() {
    // X: bounds 100 wide, view 300 wide at zoom 1 -> centre, whatever pos.
    // Y: bounds 10000 tall, view 200 tall -> clamp pos.
    let bounds = Rect4u {
        x0: 1000,
        y0: 0,
        x1: 1100,
        y1: 10000,
    };
    let c = clamp_view_centre(bounds, [300.0, 200.0], 1.0, wm(5000.0, 20000.0));
    assert_eq!(c, wm(1050.0, 9900.0));
    let c = clamp_view_centre(bounds, [300.0, 200.0], 1.0, wm(-5000.0, -20.0));
    assert_eq!(c, wm(1050.0, 100.0));
    let c = clamp_view_centre(bounds, [300.0, 200.0], 1.0, wm(0.0, 4321.0));
    assert_eq!(c, wm(1050.0, 4321.0));
    // Zoom divides the span: at 3.0 the 300-wide view is 100, not > 100,
    // so it still centres; at 3.5 it is 85.7 and clamps.
    let c = clamp_view_centre(bounds, [300.0, 200.0], 3.0, wm(5000.0, 0.0));
    assert_eq!(c.x, 1050.0);
    let c = clamp_view_centre(bounds, [300.0, 200.0], 3.5, wm(5000.0, 0.0));
    assert_eq!(c.x, 1100.0 - (300.0 * (1.0 / 3.5)) * 0.5);
}

#[test]
fn the_viewport_clamp_keeps_the_clients_integer_and_nan_behaviour() {
    // The centre is (x0 + x1) as a wrapping u32 add, then converted.
    let wide = Rect4u {
        x0: 0x8000_0000,
        y0: 0,
        x1: 0x8000_000a,
        y1: 10,
    };
    let c = clamp_view_centre(wide, [300.0, 300.0], 1.0, wm(0.0, 0.0));
    assert_eq!(c, wm(5.0, 5.0));
    // A NaN position clamps to the upper bound (`hi > NaN` is false).
    let bounds = Rect4u {
        x0: 0,
        y0: 0,
        x1: 1000,
        y1: 1000,
    };
    let c = clamp_view_centre(bounds, [100.0, 100.0], 1.0, wm(f32::NAN, f32::NAN));
    assert_eq!(c, wm(950.0, 950.0));
}

const WORLD: Rect4u = Rect4u {
    x0: 0,
    y0: 0,
    x1: 8192,
    y1: 6144,
};

#[test]
fn the_world_map_view_fits_the_shorter_axis_at_zero_and_is_one_to_one_at_one() {
    let focus = wm(1000.0, 2000.0);
    // Wide frame: H is the shorter axis, so the world's height fits it.
    let out = world_map_view_rect(0.0, focus, WORLD, [1600.0, 900.0]);
    assert_eq!((out.y0, out.y1), (0.0, 6144.0));
    assert!(
        (f32::midpoint(out.x0, out.x1) - 4096.0).abs() < 0.01,
        "{out:?}"
    );
    let inn = world_map_view_rect(1.0, focus, WORLD, [1600.0, 900.0]);
    assert_eq!(
        inn,
        Rect4f {
            x0: 200.0,
            y0: 1550.0,
            x1: 1800.0,
            y1: 2450.0
        }
    );
    // Tall frame: W is the shorter axis, so the world's width fits it.
    let tall = world_map_view_rect(0.0, focus, WORLD, [900.0, 1600.0]);
    assert_eq!((tall.x0, tall.x1), (0.0, 8192.0));
    // Square frame takes the Y span (the `W < H` test is strict).
    let sq = world_map_view_rect(0.0, focus, WORLD, [1000.0, 1000.0]);
    assert_eq!((sq.y0, sq.y1), (0.0, 6144.0));
}

#[test]
fn world_map_to_frame_flips_y_and_rejects_an_invalid_view() {
    let view = Rect4f {
        x0: 200.0,
        y0: 1550.0,
        x1: 1800.0,
        y1: 2450.0,
    };
    let frame = [1600.0, 900.0];
    assert_eq!(
        world_map_to_frame(view, frame, wm(200.0, 1550.0)),
        Some([0.0, 900.0])
    );
    assert_eq!(
        world_map_to_frame(view, frame, wm(1800.0, 2450.0)),
        Some([1600.0, 0.0])
    );
    assert_eq!(
        world_map_to_frame(view, frame, wm(600.0, 1775.0)),
        Some([400.0, 675.0])
    );
    assert_eq!(
        frame_to_world_map(view, frame, [400.0, 675.0]),
        Some(wm(600.0, 1775.0))
    );
    let reversed = Rect4f { x0: 1900.0, ..view };
    assert_eq!(world_map_to_frame(reversed, frame, wm(0.0, 0.0)), None);
    assert_eq!(frame_to_world_map(reversed, frame, [0.0, 0.0]), None);
    let nan = Rect4f {
        y1: f32::NAN,
        ..view
    };
    assert_eq!(world_map_to_frame(nan, frame, wm(0.0, 0.0)), None);
}

#[test]
fn the_view_rect_sums_the_bounds_as_integers_before_converting() {
    let frame = [1600.0, 900.0];
    // 1 + 16_777_217 is 16_777_218 as an integer, exact in f32; converting
    // each term first rounds 16_777_217 to 16_777_216 and the sum to
    // 16_777_216 (ties to even), one unit short of the centre sum.
    let bounds = Rect4u {
        x0: 1,
        y0: 0,
        x1: 16_777_217,
        y1: 900,
    };
    let out = world_map_view_rect(0.0, wm(0.0, 0.0), bounds, frame);
    assert_eq!((out.x0, out.x1), (8_387_809.0, 8_389_409.0));
    // The integer sum wraps as u32: 0x8000_0000 + 0x8000_0002 is 2.
    let wrap = Rect4u {
        x0: 0x8000_0000,
        y0: 0,
        x1: 0x8000_0002,
        y1: 900,
    };
    let out = world_map_view_rect(0.0, wm(0.0, 0.0), wrap, frame);
    assert_eq!((out.x0, out.x1), (-799.0, 801.0));
}

#[test]
fn the_focus_clamp_lets_the_upper_bound_win_and_centres_a_small_map() {
    // The focus clamp: the window is the frame size.
    let bounds = Rect4u {
        x0: 1000,
        y0: 0,
        x1: 1100,
        y1: 10000,
    };
    let frame = [300.0, 200.0];
    // X: bounds 100 wide, frame 300 -> centred whatever the focus.
    // Y: clamped to [0 + 100, 10000 - 100].
    assert_eq!(
        clamp_focus(bounds, frame, wm(5000.0, 20000.0)),
        wm(1050.0, 9900.0)
    );
    assert_eq!(
        clamp_focus(bounds, frame, wm(-5000.0, -20.0)),
        wm(1050.0, 100.0)
    );
    assert_eq!(
        clamp_focus(bounds, frame, wm(0.0, 4321.0)),
        wm(1050.0, 4321.0)
    );
    // As wide as the frame is not wider: still centred.
    let exact = Rect4u { x1: 1300, ..bounds };
    assert_eq!(clamp_focus(exact, frame, wm(0.0, 0.0)).x, 1150.0);
    // A crossed rect (x1 < x0 wraps to a huge span): lo = 1000 + 150 = 1150
    // is above hi = 500 - 150 = 350, and the upper bound wins either way.
    let crossed = Rect4u {
        x0: 1000,
        y0: 0,
        x1: 500,
        y1: 10,
    };
    assert_eq!(clamp_focus(crossed, frame, wm(0.0, 0.0)).x, 350.0);
    assert_eq!(clamp_focus(crossed, frame, wm(9999.0, 0.0)).x, 350.0);
    // NaN focus: the lower bound is kept, then the upper bound caps it.
    assert_eq!(
        clamp_focus(bounds, frame, wm(f32::NAN, f32::NAN)),
        wm(1050.0, 100.0)
    );
}
