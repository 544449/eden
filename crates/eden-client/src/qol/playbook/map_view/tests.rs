#![allow(clippy::float_cmp, reason = "exact halves and units")]

use super::*;

fn view() -> MapView {
    MapView {
        centre: [100.0, 200.0],
        zoom: 0.5,
        rotation: 0.0,
        size: [400.0, 300.0],
    }
}

fn near(a: [f32; 2], b: [f32; 2]) -> bool {
    (a[0] - b[0]).abs() < 1e-3 && (a[1] - b[1]).abs() < 1e-3
}

#[test]
fn the_centre_is_the_middle_and_game_north_is_up() {
    let v = view();
    assert_eq!(v.to_screen([100.0, 200.0]), [200.0, 150.0]);
    // 100 game units north is 50 units up the pane.
    assert!(near(v.to_screen([100.0, 300.0]), [200.0, 100.0]));
    let turned = MapView { rotation: 0.7, ..v };
    for p in [[0.0, 0.0], [-1234.0, 567.0], [100.0, 200.0]] {
        assert!(near(turned.to_game(turned.to_screen(p)), p));
    }
}

#[test]
fn fitting_centres_the_bounds_at_95_percent_and_unturns() {
    let mut v = MapView {
        rotation: 1.0,
        ..view()
    };
    v.fit(Some([-1000.0, -500.0, 1000.0, 1500.0]));
    assert_eq!(v.centre, [0.0, 500.0]);
    assert_eq!(v.rotation, 0.0);
    assert!((v.zoom - 300.0 / 2000.0 * FIT_SHARE).abs() < 1e-6);
    v.fit(None);
    assert_eq!((v.centre, v.zoom), ([0.0; 2], EMPTY_ZOOM));
}

#[test]
fn a_fitted_view_keeps_its_scale_when_the_pane_grows() {
    let mut c = Canvas::default();
    c.resize([400.0, 300.0], Some([0.0, 0.0, 1000.0, 1000.0]));
    let zoom = c.view.zoom;
    c.resize([800.0, 900.0], None);
    assert!((c.view.zoom - zoom * 2.0).abs() < 1e-6);
}

fn instruction(at: [f32; 2], radius: f32) -> Card {
    Card {
        location: at,
        radius,
        ..Card::default()
    }
}

#[test]
fn hits_reach_the_radius_or_ten_units_and_the_nearest_wins() {
    let v = view();
    let small = instruction([100.0, 200.0], 1.0);
    // 1 game unit is half a screen unit: the pick radius rules.
    assert!(hit_distance(&small, &v, [209.0, 150.0]).is_some());
    assert!(hit_distance(&small, &v, [211.0, 150.0]).is_none());
    let big = instruction([140.0, 200.0], 100.0);
    assert_eq!(
        card_at(&[big.clone(), small.clone()], &v, [205.0, 150.0]),
        Some(1)
    );
    assert_eq!(card_at(&[small, big], &v, [225.0, 150.0]), Some(1));
}

#[test]
fn an_open_polygon_has_no_closing_edge_and_a_filled_one_hits_inside() {
    let v = MapView {
        centre: [0.0; 2],
        zoom: 1.0,
        rotation: 0.0,
        size: [0.0; 2],
    };
    let mut p = Card {
        kind: EntryKind::Polygon,
        points: vec![[0.0, 0.0], [100.0, 0.0], [100.0, -100.0]],
        ..Card::default()
    };
    // Screen y is game -y: the closing edge runs (0,0)-(100,100) on screen.
    assert_eq!(hit_distance(&p, &v, [50.0, 50.0]), None);
    assert_eq!(hit_distance(&p, &v, [70.0, 50.0]), None);
    p.filled = true;
    assert_eq!(hit_distance(&p, &v, [70.0, 50.0]), Some(0.0));
    assert!(hit_distance(&p, &v, [50.0, 50.0]).is_some());
}

#[test]
fn moving_shifts_points_or_the_location() {
    let mut line = Card {
        kind: EntryKind::Line,
        points: vec![[0.0, 0.0], [10.0, 10.0]],
        location: [5.0, 5.0],
        ..Card::default()
    };
    move_card(&mut line, [1.0, -2.0]);
    assert_eq!(line.points, [[1.0, -2.0], [11.0, 8.0]]);
    assert_eq!(line.location, [5.0, 5.0]);
    let mut circle = instruction([3.0, 4.0], 10.0);
    move_card(&mut circle, [1.0, 1.0]);
    assert_eq!(circle.location, [4.0, 5.0]);
}

#[test]
fn a_circle_plots_from_two_clicks_and_a_polygon_closes_on_its_first_corner() {
    let mut c = Canvas::default();
    c.resize([400.0, 300.0], None);
    c.start_plot(EntryKind::Circle);
    assert_eq!(c.down(MapButton::Left, [200.0, 150.0], &[], None), None);
    let Some(MapEvent::Plotted(card)) = c.down(MapButton::Left, [203.0, 154.0], &[], None) else {
        panic!("the second click finishes");
    };
    assert_eq!(
        (card.kind, card.location, card.name.as_str()),
        (EntryKind::Circle, [0.0, 0.0], "New circle")
    );
    assert!((card.radius - 100.0).abs() < 1e-3);
    assert_eq!(card.colour, DRAWING_COLOUR);
    assert!(c.plot.is_none());

    c.start_plot(EntryKind::Polygon);
    for at in [[100.0, 100.0], [200.0, 100.0], [200.0, 200.0]] {
        assert_eq!(c.down(MapButton::Left, at, &[], None), None);
    }
    let Some(MapEvent::Plotted(poly)) = c.down(MapButton::Left, [104.0, 103.0], &[], None) else {
        panic!("a click on the first corner finishes");
    };
    assert_eq!(poly.points.len(), 3);

    c.start_plot(EntryKind::Polygon);
    c.down(MapButton::Left, [0.0, 0.0], &[], None);
    assert_eq!(c.key(MapKey::Enter, None), (false, None));
    assert_eq!(c.key(MapKey::Escape, None), (true, None));
    assert!(c.plot.is_none());
    c.start_plot(EntryKind::Line);
    assert_eq!(c.down(MapButton::Right, [0.0, 0.0], &[], None), None);
    assert!(c.plot.is_none());
}

#[test]
fn a_click_opens_a_drag_pans_and_the_open_entry_drags() {
    let mut c = Canvas::default();
    c.resize([400.0, 300.0], None);
    c.view.zoom = 1.0;
    let cards = vec![instruction([0.0, 0.0], 5.0)];
    c.down(MapButton::Left, [202.0, 150.0], &cards, None);
    assert_eq!(
        c.up(MapButton::Left, [202.0, 150.0], &cards),
        Some(MapEvent::Select(0))
    );
    // A drag on the empty map pans it.
    c.down(MapButton::Left, [300.0, 150.0], &cards, Some(0));
    assert_eq!(c.moved([310.0, 150.0]), None);
    assert_eq!(c.view.centre, [-10.0, 0.0]);
    assert_eq!(c.up(MapButton::Left, [310.0, 150.0], &cards), None);
    // A press on the open entry drags it.
    let at = c.view.to_screen([0.0, 0.0]);
    c.down(MapButton::Left, at, &cards, Some(0));
    assert_eq!(
        c.moved([at[0] + 3.0, at[1]]),
        Some(MapEvent::Move(0, [3.0, 0.0]))
    );
    assert_eq!(c.view.centre, [-10.0, 0.0]);
}

#[test]
fn a_right_click_opens_the_menu_and_a_right_drag_turns() {
    let mut c = Canvas::default();
    c.resize([400.0, 300.0], None);
    c.down(MapButton::Right, [210.0, 150.0], &[], None);
    let Some(MapEvent::Menu(game, screen)) = c.up(MapButton::Right, [210.0, 150.0], &[]) else {
        panic!("a menu");
    };
    assert_eq!(screen, [210.0, 150.0]);
    assert!(near(game, [10.0 / EMPTY_ZOOM, 0.0]));
    c.down(MapButton::Right, [210.0, 150.0], &[], None);
    c.moved([230.0, 150.0]);
    assert!((c.view.rotation - 0.2).abs() < 1e-6);
    assert_eq!(c.up(MapButton::Right, [230.0, 150.0], &[]), None);
}

#[test]
fn the_wheel_zooms_within_range_and_delete_removes_the_open_entry() {
    let mut c = Canvas::default();
    c.view.zoom = 1.0;
    c.wheel(1.0);
    assert!((c.view.zoom - ZOOM_STEP).abs() < 1e-6);
    c.wheel(1000.0);
    assert_eq!(c.view.zoom, ZOOM_RANGE[1]);
    assert_eq!(
        c.key(MapKey::Delete, Some(2)),
        (true, Some(MapEvent::Remove(2)))
    );
    assert_eq!(c.key(MapKey::Delete, None), (false, None));
}

#[test]
fn geometry_takes_every_planes_trapezoids_and_their_bounds() {
    use eden_assets::map::path::Trapezoid;
    let t = |xtl: f32, xtr: f32, yt: f32, xbl: f32, xbr: f32, yb: f32| Trapezoid {
        neighbours: [Trapezoid::NO_NEIGHBOUR; 4],
        portals: [Trapezoid::NO_PORTAL; 2],
        x_top_left: xtl,
        x_top_right: xtr,
        y_top: yt,
        x_bottom_left: xbl,
        x_bottom_right: xbr,
        y_bottom: yb,
    };
    let quads = [
        t(0.0, 10.0, 5.0, -2.0, 12.0, 0.0),
        t(50.0, 60.0, 90.0, 50.0, 60.0, 80.0),
    ];
    let g = MapGeometry::from_trapezoids(&quads);
    assert_eq!(g.quads.len(), 2);
    assert_eq!(
        g.quads[0],
        [[0.0, 5.0], [10.0, 5.0], [12.0, 0.0], [-2.0, 0.0]]
    );
    assert_eq!(g.bounds, Some([-2.0, 0.0, 60.0, 90.0]));
    assert_eq!(MapGeometry::from_trapezoids(&[]).bounds, None);
}

/// **A selected line's corner handle drags that corner alone**
/// (`FindCornerHandle`, `moving_point`): a press on the corner sends the
/// pointer's game point for that corner; a press on the body still moves
/// the whole; an unselected line's corner is not a handle. Fails if a corner
/// drag moves the whole or the handle ignores the selection.
#[test]
fn a_selected_corner_handle_drags_one_corner() {
    let mut c = Canvas::default();
    c.resize([400.0, 300.0], None);
    c.view.zoom = 1.0;
    let cards = vec![Card {
        kind: EntryKind::Line,
        points: vec![[0.0, 0.0], [100.0, 0.0]],
        ..Card::default()
    }];
    let corner = c.view.to_screen([100.0, 0.0]);
    assert_eq!(
        corner_at(&cards[0], &c.view, [corner[0] + 3.0, corner[1]]),
        Some(1)
    );
    assert_eq!(
        corner_at(&cards[0], &c.view, [corner[0] + 30.0, corner[1]]),
        None
    );
    c.down(MapButton::Left, corner, &cards, Some(0));
    let to = [corner[0] + 5.0, corner[1] - 10.0];
    assert_eq!(
        c.moved(to),
        Some(MapEvent::Corner(0, 1, c.view.to_game(to)))
    );
    c.up(MapButton::Left, to, &cards);
    // The body still moves the whole.
    let mid = c.view.to_screen([50.0, 0.0]);
    c.down(MapButton::Left, mid, &cards, Some(0));
    assert_eq!(
        c.moved([mid[0] + 2.0, mid[1]]),
        Some(MapEvent::Move(0, [2.0, 0.0]))
    );
    c.up(MapButton::Left, mid, &cards);
    // Not selected: a press on the corner pans the map.
    c.down(MapButton::Left, corner, &cards, None);
    assert_eq!(c.moved([corner[0] + 5.0, corner[1]]), None);
}
