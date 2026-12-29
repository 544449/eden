//! **Player icon** and
//! **Zero-rect zones**.

use crate::maps::transform::{Rect4u, WorldMapPos, world_map_to_frame};
use eden_compat::table_inv_sqrt;

use super::super::{Fade, ViewState, WorldMapView};
use super::{FRAME, Fixture, HERE, zone};

/// The player's world-map `x` for game `x = n·96` on the fixture's zone.
fn wm_x(n: f32) -> f32 {
    1100.0 + n
}

/// Click on the zone icon from the overview.
fn zoom_in_on_here(view: &mut WorldMapView) {
    let icon = WorldMapPos {
        x: 1100.0,
        y: 1100.0,
    };
    let click = world_map_to_frame(view.view_rect(), FRAME, icon).unwrap();
    view.mouse_down(0, click, true);
    assert_eq!(view.state(), ViewState::ZoomingIn);
}

/// The icon is updated while zoomed in, during both zooms and on every scroll,
/// not while zoomed out and not during a drag between scroll events.
/// Fails when only the zoomed-in view updates.
#[test]
fn the_icon_follows_the_player_in_states_2_4_5_and_on_scroll() {
    let mut fx = Fixture::new();
    let mut view = fx.open();
    assert_eq!(view.player_location().x, wm_x(0.0));

    fx.set_agent(96.0, 0.0);
    view.advance(0.016, &fx.inputs());
    assert_eq!(view.player_location().x, wm_x(1.0), "state 2");

    view.key_toggle_zoom(&fx.inputs());
    fx.set_agent(192.0, 0.0);
    view.advance(0.04, &fx.inputs());
    assert_eq!(view.state(), ViewState::ZoomingOut);
    assert_eq!(view.player_location().x, wm_x(2.0), "state 5");
    while view.state() == ViewState::ZoomingOut {
        view.advance(0.1, &fx.inputs());
    }

    fx.set_agent(288.0, 0.0);
    view.advance(0.016, &fx.inputs());
    assert_eq!(view.state(), ViewState::ZoomedOut);
    assert_eq!(
        view.player_location().x,
        wm_x(2.0),
        "state 3 does not update"
    );

    zoom_in_on_here(&mut view);
    fx.set_agent(384.0, 0.0);
    view.advance(0.04, &fx.inputs());
    assert_eq!(view.state(), ViewState::ZoomingIn);
    assert_eq!(view.player_location().x, wm_x(4.0), "state 4");
    while view.state() == ViewState::ZoomingIn {
        view.advance(0.1, &fx.inputs());
    }

    view.mouse_move([400.0, 200.0], 0, &fx.inputs());
    view.mouse_down(2, [400.0, 200.0], true);
    fx.set_agent(480.0, 0.0);
    view.advance(0.016, &fx.inputs());
    assert_eq!(
        view.player_location().x,
        wm_x(4.0),
        "a drag frame does not update"
    );
    view.mouse_move([401.0, 200.0], 4, &fx.inputs());
    assert_eq!(view.player_location().x, wm_x(5.0), "the scroll does");

    view.mouse_up(0);
    fx.set_agent(576.0, 0.0);
    view.wheel(5.0, 2, &fx.inputs());
    assert_eq!(view.player_location().x, wm_x(6.0), "a wheel scroll does");
}

/// The position is the map's world position `(zoneRect, agent)` with no `+1`:
/// game `(0, 0)` on the fixture is exactly
/// `(1100, 1100)`, and the icon sits at the frame centre minus 16.
/// Fails with GWToolbox's `+1`.
#[test]
fn the_position_has_no_plus_one_and_the_icon_is_centred() {
    let fx = Fixture::new();
    let mut view = fx.open();
    // The first zoomed-in frame places the icon in the real frame size.
    view.advance(0.016, &fx.inputs());
    assert_eq!(
        view.player_location(),
        WorldMapPos {
            x: 1100.0,
            y: 1100.0
        }
    );
    assert_eq!(view.focus(), view.player_location());
    let icon = view.player_icon().unwrap();
    assert_eq!(icon.frame_pos, [400.0 - 16.0, 200.0 - 16.0]);
}

/// Rotated by the **camera** vector normalised through the table
/// inverse square root; the agent's facing changes nothing. Fails when rotated by the
/// agent's facing, as GWToolbox does.
#[test]
fn the_icon_turns_with_the_camera_not_the_agent() {
    let mut fx = Fixture::new();
    fx.player.camera = [3.0, 4.0];
    let mut view = fx.open();
    let k = table_inv_sqrt(25.0);
    let (vx, vy) = (3.0 * k, k * 4.0);
    let icon = view.player_icon().unwrap();
    assert_eq!(icon.direction, [vx, vy]);
    assert_eq!(
        icon.uv,
        [
            [vy, vx, 0.0, ((1.0 - vy) - vx) * 0.5],
            [-vx, vy, 0.0, f32::midpoint(1.0 - vy, vx)],
        ]
    );
    assert_ne!(k, 0.2, "the table, not 1/sqrt(25)");

    for facing in [0.0, 1.0, 2.5, -3.0] {
        if let Some(agent) = fx.player.agent.as_mut() {
            agent.facing = facing;
        }
        view.advance(0.016, &fx.inputs());
        assert_eq!(
            view.player_icon().unwrap().direction,
            [vx, vy],
            "facing {facing}"
        );
    }
    fx.player.camera = [-4.0, 3.0];
    view.advance(0.016, &fx.inputs());
    assert_ne!(view.player_icon().unwrap().direction, [vx, vy]);
}

/// The agent invalid for one frame keeps the last good value; the value
/// outlives the view.
#[test]
fn an_invalid_agent_keeps_the_last_good_position() {
    let mut fx = Fixture::new();
    let mut view = fx.open();
    fx.set_agent(96.0, 0.0);
    view.advance(0.016, &fx.inputs());
    assert_eq!(view.player_location().x, wm_x(1.0));
    fx.player.agent = None;
    view.advance(0.016, &fx.inputs());
    assert_eq!(view.player_location().x, wm_x(1.0));
    fx.set_agent(192.0, 0.0);
    view.advance(0.016, &fx.inputs());
    assert_eq!(view.player_location().x, wm_x(2.0));

    fx.player.agent = None;
    let next = WorldMapView::open(0, fx.bounds, view.last_good_position(), &fx.inputs()).unwrap();
    assert_eq!(next.player_location().x, wm_x(2.0));
    assert_eq!(next.state(), ViewState::ZoomedIn, "a known position");
}

/// Instance mode: the zone's art below the continent, so the player
/// is at the zone's icon. Mission 435's rects (A `(4352, 800)–(4928,
/// 1248)`, B `(3200, 5120)–(3776, 5568)`, Elona's `y1` 4608); the icon is
/// synthetic.
#[test]
fn instance_mode_puts_the_player_at_the_zone_icon() {
    let mut fx = Fixture::new();
    fx.world = 4;
    fx.bounds = Rect4u {
        x0: 0,
        y0: 0,
        x1: 6144,
        y1: 4608,
    };
    fx.zones[HERE as usize].rect_a = Rect4u {
        x0: 4352,
        y0: 800,
        x1: 4928,
        y1: 1248,
    };
    fx.zones[HERE as usize].rect_b = Rect4u {
        x0: 3200,
        y0: 5120,
        x1: 3776,
        y1: 5568,
    };
    fx.zones[HERE as usize].icon = [4600, 1000];
    fx.mission_map = 1;
    fx.set_agent(500.0, -700.0);
    let mut view = fx.open();
    assert!(view.instance_mode());
    assert!(view.offer_inset());
    let icon = WorldMapPos {
        x: 4600.0,
        y: 1000.0,
    };
    assert_eq!(view.player_location(), icon);
    fx.set_agent(9000.0, 9000.0);
    view.advance(0.016, &fx.inputs());
    assert_eq!(view.player_location(), icon);
}

/// An observer is at `(0, 0)` whatever the last good position; the zone
/// rect is never set, so no icon.
#[test]
fn an_observer_is_at_the_origin_without_an_icon() {
    let mut fx = Fixture::new();
    fx.observer = true;
    fx.player.agent = None;
    let last = WorldMapPos { x: 500.0, y: 500.0 };
    let mut view = WorldMapView::open(0, fx.bounds, last, &fx.inputs()).unwrap();
    view.advance(0.016, &fx.inputs());
    assert_eq!(view.player_location(), WorldMapPos::default());
    assert_eq!(view.zone_rect(), Rect4u::default());
    assert!(view.player_icon().is_none());
}

/// Zero-rect zones: a guild-hall row with both rects zero gets
/// the degenerate `{icon, icon}` rect, so **no player icon**, through every
/// state, and no panic. With the icon `(0, 0)` too the rect is all zero and
/// the transform is not called. Fails without the non-degenerate check.
#[test]
fn a_zero_rect_zone_has_no_icon_and_does_not_panic() {
    for icon in [[3000, 3000], [0, 0]] {
        let mut fx = Fixture::new();
        let mut gh = zone(Rect4u::default(), icon);
        gh.kind = 4;
        fx.zones[HERE as usize] = gh;
        let mut view = fx.open();
        let r = Rect4u {
            x0: icon[0],
            y0: icon[1],
            x1: icon[0],
            y1: icon[1],
        };
        assert_eq!(view.zone_rect(), r);
        assert!(!view.instance_mode());
        assert!(!view.player_icon_drawn());
        #[allow(clippy::cast_precision_loss)]
        let origin = WorldMapPos {
            x: icon[0] as f32,
            y: icon[1] as f32,
        };
        assert_eq!(view.player_location(), origin);

        view.mouse_move([10.0, 10.0], 0, &fx.inputs());
        view.mouse_down(0, [10.0, 10.0], true);
        for _ in 0..20 {
            view.advance(0.05, &fx.inputs());
        }
        view.key_toggle_zoom(&fx.inputs());
        for _ in 0..20 {
            view.advance(0.05, &fx.inputs());
        }
        view.mouse_down(2, [10.0, 10.0], true);
        view.mouse_move([30.0, 40.0], 4, &fx.inputs());
        view.mouse_up(0);
        view.wheel(3.0, 2, &fx.inputs());
        assert!(view.player_icon().is_none(), "icon {icon:?}");
        assert_eq!(view.player_location(), origin);
    }
}

/// The 0.08 s fades: out at the start of a zoom-out, in at
/// `p >= 0.8` of a zoom-in and not before.
#[test]
fn the_icon_fades_out_on_zoom_out_and_in_at_80_percent() {
    let fx = Fixture::new();
    let mut view = fx.open();
    assert_eq!(view.icon_fade(), None);
    view.key_toggle_zoom(&fx.inputs());
    let out = Fade {
        from: 1.0,
        to: 0.0,
        seconds: 0.08,
    };
    assert_eq!(view.icon_fade(), Some(out));
    assert_eq!(view.tag_fade(), Some(out));
    while view.state() == ViewState::ZoomingOut {
        view.advance(0.1, &fx.inputs());
    }
    zoom_in_on_here(&mut view);
    assert_eq!(
        view.tag_fade().map(|f| f.seconds.to_bits()),
        Some(0x3e23_d70b)
    );
    while view.progress() < 0.8 {
        assert_eq!(view.icon_fade(), Some(out), "p = {}", view.progress());
        view.advance(0.02, &fx.inputs());
    }
    assert_eq!(
        view.icon_fade(),
        Some(Fade {
            from: 0.0,
            to: 1.0,
            seconds: 0.08
        })
    );
}
