use eden_client::maps::compass::Rect4f;
use eden_client::maps::mission_map::MissionMap;
use eden_client::maps::world_map::ZoneMapData;
use eden_ui::game::WHITE;

/// An observer's window on a 96 × 64-unit map (query rect 9216 × 6144).
fn observer_map(zoom: &mut f32) -> MissionMap {
    let query = Rect4f {
        x0: 0.0,
        y0: 0.0,
        x1: 9216.0,
        y1: 6144.0,
    };
    let zone = ZoneMapData::default();
    let mut map = MissionMap::open_as(
        &zone,
        0,
        1,
        eden_client::maps::world_map::Rect4u::default(),
        query,
        None,
        zoom,
        true,
    );
    map.set_dims([400.0, 300.0], *zoom);
    map
}

impl<'a> super::LayerInputs<'a> {
    /// The layers with nothing from the session but the markers, the heroes'
    /// flags and the Cartographer overlay.
    pub(crate) fn empty(
        markers: &'a super::Markers,
        heroes: &'a std::collections::BTreeMap<u32, [f32; 2]>,
        carto: &'a super::super::carto::CartoDraw,
    ) -> Self {
        Self {
            markers,
            fog: None,
            party: super::super::NO_POINT,
            heroes,
            quest: None,
            dots: &[],
            viewpoint: None,
            overlay: &[],
            playbook: &[],
            frontier: &[],
            pathing: None,
            pathing_style: Default::default(),
            carto,
            vanquish: None,
            terrain: None,
            dots_pick: false,
            range_circles: &[],
            range_extra: &[],
            strokes: None,
            symbols: None,
        }
    }
}

/// An observer's window is isolated (zoom 2.5), so
/// it builds no view layer and draws no quest point. Fails when the observer
/// flag is dropped (the window not isolated).
#[test]
fn an_observer_window_is_isolated() {
    let mut zoom = 1.0;
    let map = observer_map(&mut zoom);
    assert!(map.isolated());
    assert!(map.observer);
    assert!((zoom - 2.5).abs() < 1e-6);
}

/// One wheel notch as Eden's tree passes it (1.0) is the client's 120 units,
/// half a zoom step. Fails when the notch is read as one client unit (1/240).
#[test]
fn one_wheel_notch_is_half_a_zoom_step() {
    assert!((super::wheel_zoom(1.0) - 0.5).abs() < 1e-5);
    assert!((super::wheel_zoom(-2.0) + 1.0).abs() < 1e-5);
}

/// A window opens with the host's title hotkey, and without one when the action
/// is unbound. Fails when the hotkey is not handed to the window.
#[test]
fn the_window_opens_with_its_title_hotkey() {
    use eden_ui::game::strings::TextSlot;
    use eden_ui::game::text::LabelText;
    let mut tree = eden_ui::game::test_support::tree([1280, 800]);
    let mut host = super::MissionMapHost::default();
    let unbound = host.open_ui(&mut tree, None);
    assert!(!unbound.has_title_hotkey(&mut tree));
    host.set_hotkey(Some(LabelText::Client(TextSlot::new(
        eden_client::ui_strings::StringKey::Id(1),
    ))));
    let bound = host.open_ui(&mut tree, None);
    assert!(bound.has_title_hotkey(&mut tree));
}

/// A pane opened before any hero is
/// active (zone-in, before the `114`s) builds its flag layer once heroes
/// arrive; five flagged heroes and the party flag then draw six flags
/// with the numbered row on. Without `sync_flags`' build: none.
#[test]
fn a_pane_opened_before_the_heroes_shows_their_flags() {
    let mut tree = eden_ui::game::test_support::tree([1280, 800]);
    let mut host = super::MissionMapHost::default();
    let mut zoom = 1.0;
    let none = std::collections::BTreeMap::new();
    let markers = super::Markers::default();
    let carto = super::super::carto::CartoDraw::default();
    let l = super::LayerInputs::empty(&markers, &none, &carto);
    let ui = host.open_ui(&mut tree, None);
    let flags = eden_ui::game::hero_flags::HeroFlagRow::on_mission_map(&mut tree, &ui);
    let skull = eden_ui::game::vanquish_button::VanquishButton::on_mission_map(&mut tree, &ui);
    host.open = Some(super::Open {
        ui,
        flags,
        skull,
        pane: super::Pane::new(observer_map(&mut zoom), 1, &l),
        hover: None,
    });
    let heroes: std::collections::BTreeMap<u32, [f32; 2]> = (0x10..0x15u32)
        .map(|a| (a, [f32::from(u16::try_from(a).unwrap_or(0)), 0.0]))
        .collect();
    host.sync_flags(true, true, [1.0, 1.0], &heroes);
    let w = host
        .open
        .as_ref()
        .and_then(|o| o.pane.waypoints.as_ref())
        .expect("built late");
    assert_eq!(w.drawn().count(), 6, "the party flag and five heroes");
    host.sync_flags(false, true, [1.0, 1.0], &heroes);
    let w = host
        .open
        .as_ref()
        .and_then(|o| o.pane.waypoints.as_ref())
        .expect("kept");
    assert_eq!(w.drawn().count(), 4, "the client's four with the row off");
}

/// The isolated frame is 8 black quads; each band is
/// `32 · zoom` frame units wide, opaque at the bounds' side and clear
/// inside. Fails when the ramp is reversed, or the bands are outside the
/// bounds.
#[test]
fn the_isolated_frame_fades_inside_the_bounds() {
    let mut zoom = 1.0;
    let map = observer_map(&mut zoom);
    let quads = super::isolated_frame(&map, zoom, 300.0, WHITE);
    assert!(quads.len() >= 4, "the four bands at least");
    let left = &quads[0];
    let w = left.frame[2] - left.frame[0];
    assert!((w - super::ISOLATED_EDGE * zoom).abs() < 1e-3);
    let fog = left.fog.as_ref().expect("a ramp");
    assert_eq!(
        fog.alpha,
        vec![0xff, 0, 0xff, 0],
        "opaque at the bounds' left side"
    );
    assert!(quads.iter().all(|q| q.colour == [0, 0, 0, 0xff]));
}

/// A drawing is a line per knot pair and a ping its
/// ring and dot (the range circles are `eden_client::maps::compass::ranges`'
/// `user_circles_sit_on_the_player_or_the_target`). Fails when a stroke's first
/// pair is dropped.
#[test]
fn the_minimap_layers_reach_the_mission_map() {
    let game = |p: [f32; 2]| p;
    let mut canvas = eden_client::maps::canvas::StrokeCanvas::default();
    canvas.add_points(1, 1, &[0x0001_0001, 0x0002_0002, 0x0003_0003], 0);
    canvas.add_ping(super::GamePos { x: 0.0, y: 0.0 }, 0xFFFF_0000);
    let mut res = eden_ui::game::test_support::resources();
    let mut draw = super::WorldMapDraw::default();
    super::strokes_and_pings(
        &canvas,
        100_000,
        [0xFFFF_FFFF, 0x68FF_0000],
        &game,
        &mut res,
        &mut draw,
    );
    assert_eq!(draw.lines.len(), 2, "three knots, two pairs");
    assert_eq!(
        draw.lines.first().map(|l| l.points.first().copied()),
        Some(Some([96.0, 96.0]))
    );
}

/// The pathing map on a pane: a zone with no rect
/// draws nothing; an observer's (isolated) window draws, projected once
/// and moved by a pan. Fails when a zero rect places the mesh at the origin, a
/// pan projects again, or a style change does not.
#[test]
fn a_none_zone_draws_no_pathing_map() {
    use eden_assets::map::path::Trapezoid;
    use eden_client::maps::pathing_overlay::{HeightSource, assemble, plane_mesh};
    // A square over the whole 9216 x 6144 map and beyond.
    let square = Trapezoid {
        neighbours: [Trapezoid::NO_NEIGHBOUR; 4],
        portals: [Trapezoid::NO_PORTAL; 2],
        x_top_left: -5000.0,
        x_top_right: 15_000.0,
        y_top: 12_000.0,
        x_bottom_left: -5000.0,
        x_bottom_right: 15_000.0,
        y_bottom: -5000.0,
    };
    let (mesh, _) = plane_mesh(0, None, &[square], HeightSource::Terrain, &|_, _| 0.0);
    let overlay = assemble(1, vec![mesh]);
    let query = Rect4f {
        x0: 0.0,
        y0: 0.0,
        x1: 9216.0,
        y1: 6144.0,
    };
    let mut zoom = 1.0;
    let mut none = MissionMap::open_as(
        &ZoneMapData::default(),
        0,
        1,
        eden_client::maps::world_map::Rect4u::default(),
        query,
        None,
        &mut zoom,
        false,
    );
    none.set_dims([400.0, 300.0], zoom);
    assert_eq!(
        super::pathing_on_pane(
            &none,
            query,
            &overlay,
            eden_client::maps::pathing_overlay::draw::DrawStyle::default()
        ),
        None
    );
    let mut zoom = 1.0;
    let map = observer_map(&mut zoom);
    // Projected once; a pan moves the placement only (the same `Arc`, the same
    // scale, the offset by the pan).
    let mut pane = super::Pane {
        map,
        size: [400.0, 300.0],
        waypoints: None,
        quest: eden_client::maps::mission_map::layers::QuestPoint::default(),
        carto: std::cell::RefCell::new(None),
        pathing: std::cell::RefCell::new(None),
        vanquish: std::cell::RefCell::new(None),
    };
    let style = (
        eden_client::maps::pathing_overlay::draw::DrawStyle::default(),
        0,
    );
    let a = pane
        .pathing_draw(Some(&overlay), style, zoom, query)
        .expect("isolated: a rect");
    assert_ne!(a.draw.fill, Vec::<[f32; 2]>::new());
    let mut at = pane.map.position();
    at.x += 3.0;
    pane.map.set_position(at, true, zoom);
    let b = pane
        .pathing_draw(Some(&overlay), style, zoom, query)
        .expect("still");
    assert!(
        std::sync::Arc::ptr_eq(&a.draw, &b.draw),
        "not projected again"
    );
    assert!(
        eden_ui::game::layer::LayerKey::moved_by(&b, &a).is_some(),
        "a pan moves the cached layer"
    );
    let c = pane
        .pathing_draw(
            Some(&overlay),
            (
                eden_client::maps::pathing_overlay::draw::DrawStyle::default(),
                1,
            ),
            zoom,
            query,
        )
        .expect("restyled");
    assert!(
        !std::sync::Arc::ptr_eq(&a.draw, &c.draw),
        "a style change projects again"
    );
}

/// GWToolbox's minimap colours on the mission map's
/// strokes and pings: a drawing takes `color_drawings`' RGB under its alpha;
/// a ping keeps its RGB with `color_pings`' alpha, a ping of no colour takes
/// `color_pings`. Fails when the ping's own RGB is dropped.
#[test]
fn drawings_and_pings_take_the_minimap_colours() {
    use super::{drawing_argb, ping_rgba};
    assert_eq!(drawing_argb(0xFF12_3456, 255), 0xFF12_3456);
    assert_eq!(drawing_argb(0x8012_3456, 255), 0x8012_3456, "the ceiling");
    assert_eq!(drawing_argb(0xFF12_3456, 0), 0x0012_3456);
    assert_eq!(ping_rgba(0xFF00_FF00, 0x68FF_0000, 1.0), [0, 255, 0, 104]);
    assert_eq!(ping_rgba(0, 0x68FF_0000, 1.0), [255, 0, 0, 104]);
    assert_eq!(ping_rgba(0xFF00_FF00, 0x68FF_0000, 0.5), [0, 255, 0, 52]);
}

/// The mission map's Vanquish projection is kept for its source layer
/// (held, compared by identity) and query rect: a second, different layer
/// projects again. **Fails if** the key is the source's address alone.
#[test]
fn the_mission_vanquish_projection_follows_its_layer() {
    use eden_client::maps::pathing_overlay::draw::PathingDraw;
    use std::sync::Arc;
    let layer = Arc::new(PathingDraw::default());
    let query = [1_u32, 2, 3, 4];
    let cache = (Arc::clone(&layer), query, Arc::new(PathingDraw::default()));
    assert!(super::vanquish_cached(Some(&cache), &layer, query));
    assert!(
        !super::vanquish_cached(Some(&cache), &layer, [0; 4]),
        "another rect"
    );
    let next = Arc::new(PathingDraw::default());
    assert!(
        !super::vanquish_cached(Some(&cache), &next, query),
        "another layer"
    );
    assert!(Arc::strong_count(&layer) > 1, "the source is held");
}
