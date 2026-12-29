//! **Tag style and enable**, the zoom
//! animation and the initial state.

use crate::maps::transform::{Rect4u, WorldMapPos, world_map_to_frame};

use super::super::{TagStyle, ViewState, WorldMapView, overview_style, tags_enabled};
use super::{FRAME, Fixture, above, below};

/// A view zoomed out on Tyria: no agent and the last good position
/// `(0, 0)` make the position unknown.
fn zoomed_out() -> (Fixture, WorldMapView) {
    let mut fx = Fixture::new();
    fx.player.agent = None;
    let view = fx.open();
    assert_eq!(view.state(), ViewState::ZoomedOut);
    (fx, view)
}

/// A full zoom-in then zoom-out at `dt = 0.04` (`p` steps of `0.1`): the
/// style changes at the first `p >= 0.4` and `p >= 0.8` in, the first
/// `p >= 0.19999999` and `p >= 0.6` out; tags are disabled in every frame
/// of both zooms and enabled once idle. Adversarial: a zoom-out right after
/// a zoom-in completes. Fails when the style is read as shown/hidden.
#[test]
fn zoom_sequences_switch_style_at_the_thresholds_and_disable_tags() {
    let (fx, mut view) = zoomed_out();
    assert!(!view.tags().is_empty(), "the overview has tags");
    assert!(view.tags().iter().all(|t| t.enabled && t.overview_style));

    // Click on the zone's icon, so its tag survives the culled passes.
    let icon = WorldMapPos {
        x: 1100.0,
        y: 1100.0,
    };
    let click = world_map_to_frame(view.view_rect(), FRAME, icon).unwrap();
    view.mouse_down(0, click, true);
    assert_eq!(view.state(), ViewState::ZoomingIn);
    assert_eq!(view.tag_style(), TagStyle::Overview);
    let mut seen_in = Vec::new();
    while view.state() == ViewState::ZoomingIn {
        view.advance(0.04, &fx.inputs());
        let p = view.progress();
        let expected = if p >= 0.8 {
            TagStyle::Detail
        } else if p >= 0.4 {
            TagStyle::Switching
        } else {
            TagStyle::Overview
        };
        assert_eq!(view.tag_style(), expected, "zoom-in p = {p}");
        if view.state() == ViewState::ZoomingIn {
            assert!(view.tags().iter().all(|t| !t.enabled), "p = {p}");
            assert_eq!(
                view.tags().iter().all(|t| t.overview_style),
                expected == TagStyle::Overview
            );
        }
        seen_in.push(expected);
    }
    assert!(seen_in.contains(&TagStyle::Switching));
    assert_eq!(view.state(), ViewState::ZoomedIn);
    assert_eq!(view.blend(), 1.0);
    assert_ne!(view.tags(), []);
    assert!(view.tags().iter().all(|t| t.enabled && !t.overview_style));

    view.key_toggle_zoom(&fx.inputs());
    assert_eq!(view.state(), ViewState::ZoomingOut);
    assert_eq!(view.tag_style(), TagStyle::Detail);
    while view.state() == ViewState::ZoomingOut {
        view.advance(0.04, &fx.inputs());
        let p = view.progress();
        let expected = if p >= 0.6 {
            TagStyle::Overview
        } else if p >= 0.199_999_99 {
            TagStyle::Switching
        } else {
            TagStyle::Detail
        };
        assert_eq!(view.tag_style(), expected, "zoom-out p = {p}");
        if view.state() == ViewState::ZoomingOut {
            assert!(view.tags().iter().all(|t| !t.enabled), "p = {p}");
            assert_eq!(
                view.tags().iter().all(|t| t.overview_style),
                expected != TagStyle::Detail
            );
        }
    }
    assert_eq!(view.state(), ViewState::ZoomedOut);
    assert_eq!(view.blend(), 0.0);
    assert!(view.tags().iter().all(|t| t.enabled && t.overview_style));
}

/// A drag disables tags; the release re-enables them.
#[test]
fn a_drag_disables_tags() {
    let fx = Fixture::new();
    let mut view = fx.open();
    assert!(view.tags().iter().all(|t| t.enabled));
    view.mouse_move([10.0, 10.0], 0, &fx.inputs());
    view.mouse_down(2, [10.0, 10.0], true);
    assert_ne!(view.tags(), []);
    assert!(view.tags().iter().all(|t| !t.enabled));
    view.mouse_up(0);
    assert!(view.tags().iter().all(|t| t.enabled));
}

/// The predicates over every state.
#[test]
fn style_and_enable_predicates() {
    use TagStyle::{Detail, Initial, Overview, Switching};
    use ViewState::{Created, DragScrolling, ZoomedIn, ZoomedOut, ZoomingIn, ZoomingOut};
    for s in [Detail, Switching, Overview, Initial] {
        assert!(overview_style(ZoomedOut, s));
        assert!(!overview_style(ZoomedIn, s));
        assert!(!overview_style(DragScrolling, s));
        assert!(!overview_style(Created, s));
        assert_eq!(overview_style(ZoomingIn, s), s == Overview);
        assert_eq!(
            overview_style(ZoomingOut, s),
            matches!(s, Switching | Overview)
        );
    }
    for (state, on) in [
        (DragScrolling, false),
        (ZoomedIn, true),
        (ZoomedOut, true),
        (ZoomingIn, false),
        (ZoomingOut, false),
        (Created, true),
    ] {
        assert_eq!(tags_enabled(state), on, "{state:?}");
    }
}

/// Step a zoom by `dt = 0` from progress `p` with style `s`.
fn step(view: &mut WorldMapView, fx: &Fixture, state: ViewState, s: TagStyle, p: f32) {
    view.state = state;
    view.tag_style = s;
    view.progress = p;
    view.advance(0.0, &fx.inputs());
}

/// The style switches as a zoom passes its thresholds. In: `0.4` and `0.8`
/// are inclusive, one ulp below is not. Out: `0.19999999` (`0x3e4ccccc`)
/// switches, one ulp below does not (`0.2f` is one ulp above it); at `0.6`,
/// inclusive too, one ulp below does not switch and above does.
#[test]
fn the_zoom_style_thresholds_are_inclusive() {
    use TagStyle::{Detail, Overview, Switching};
    use ViewState::{ZoomingIn, ZoomingOut};
    let (fx, mut view) = zoomed_out();
    assert_eq!(above(0.199_999_99), 0.2);
    // The row at `0.6` is last: its fade is read below.
    for (state, style, p, want) in [
        (ZoomingIn, Overview, below(0.4), Overview),
        (ZoomingIn, Overview, 0.4, Switching),
        (ZoomingIn, Switching, below(0.8), Switching),
        (ZoomingIn, Switching, 0.8, Detail),
        (ZoomingOut, Detail, below(0.199_999_99), Detail),
        (ZoomingOut, Detail, 0.199_999_99, Switching),
        (ZoomingOut, Switching, below(0.6), Switching),
        (ZoomingOut, Switching, above(0.6), Overview),
        (ZoomingOut, Switching, 0.6, Overview),
    ] {
        step(&mut view, &fx, state, style, p);
        assert_eq!(view.tag_style(), want, "{state:?} from {style:?} at {p}");
    }
    assert_eq!(
        view.tag_fade().map(|f| f.seconds.to_bits()),
        Some(0x3e23_d70b)
    );
}

/// Smoothstep endpoints and midpoint; the end of each zoom stores exactly
/// `1` / `0`.
#[test]
fn smoothstep_endpoints() {
    use super::super::zoom::smoothstep;
    assert_eq!(smoothstep(0.0), 0.0);
    assert_eq!(smoothstep(1.0), 1.0);
    assert_eq!(smoothstep(0.5), 0.5);
    assert!(smoothstep(0.25) < 0.25 && smoothstep(0.75) > 0.75);
}

/// `zoomable` per the world bounds — false for worlds 1, 3, 5, 8, 9 and
/// true for 0, 2, 4, 6, 7 — and the initial state: a non-zoomable world
/// opens zoomed in on the bounds' centre when the position is unknown.
#[test]
fn zoomable_and_initial_state_per_continent() {
    let table: [(u32, [u32; 4], bool); 14] = [
        (0, [0, 0, 8192, 9216], true),
        (1, [286, 190, 1536, 1440], false),
        (2, [0, 0, 6144, 4608], true),
        (3, [416, 256, 1632, 1280], false),
        (4, [0, 0, 6144, 4608], true),
        (5, [384, 0, 1664, 960], false),
        (6, [0, 0, 4096, 3072], true),
        (7, [0, 0, 8192, 9216], true),
        (8, [416, 256, 1632, 1280], false),
        (9, [384, 0, 1664, 960], false),
        // Adversarial, synthetic: one axis past 0x800 suffices; 0x800 is
        // not past it.
        (0, [0, 0, 4096, 1024], true),
        (0, [0, 0, 1024, 4096], true),
        (0, [0, 0, 2048, 2048], false),
        (0, [0, 0, 2049, 2048], true),
    ];
    for (world, [x0, y0, x1, y1], zoomable) in table {
        // An observer's position is `(0, 0)`: unknown on every continent.
        let mut fx = Fixture::new();
        fx.observer = true;
        fx.world = world;
        fx.bounds = Rect4u { x0, y0, x1, y1 };
        let view =
            WorldMapView::open(world, fx.bounds, WorldMapPos::default(), &fx.inputs()).unwrap();
        assert_eq!(view.zoomable(), zoomable, "world {world}");
        if zoomable {
            assert_eq!(view.state(), ViewState::ZoomedOut, "world {world}");
            assert_eq!(view.blend(), 0.0);
        } else {
            assert_eq!(view.state(), ViewState::ZoomedIn, "world {world}");
            assert_eq!(view.blend(), 1.0);
            let c = WorldMapPos {
                x: (x0 + x1) as f32 * 0.5,
                y: (y0 + y1) as f32 * 0.5,
            };
            assert_eq!(view.focus(), c, "world {world}");
        }
    }
}

/// `known` needs **both** coordinates away from zero, `|v| >= 0.0001`.
/// Fails when either coordinate suffices.
#[test]
fn a_position_is_known_only_on_both_axes() {
    for (last, zoomed_in) in [
        (WorldMapPos { x: 0.0, y: 500.0 }, false),
        (WorldMapPos { x: 500.0, y: 0.0 }, false),
        (
            WorldMapPos {
                x: 0.0001,
                y: 500.0,
            },
            true,
        ),
        (
            WorldMapPos {
                x: below(0.0001),
                y: 500.0,
            },
            false,
        ),
        (
            WorldMapPos {
                x: -0.0001,
                y: 500.0,
            },
            true,
        ),
    ] {
        let mut fx = Fixture::new();
        fx.player.agent = None;
        let view = WorldMapView::open(0, fx.bounds, last, &fx.inputs()).unwrap();
        let expected = if zoomed_in {
            ViewState::ZoomedIn
        } else {
            ViewState::ZoomedOut
        };
        assert_eq!(view.state(), expected, "{last:?}");
    }
}
