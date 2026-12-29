use super::{CartoDraw, Stored};
use eden_client::maps::cartographer::{CustomPoint, FogSkip};
use std::sync::Arc;

/// **The rows of GWToolbox's `ContextMenuItems`**. The greyed header (and the
/// squares left); on the suggested square Skip + Never suggest; on the target's
/// own point Remove this fog point; on another point Remove fog point;
/// elsewhere Add fog point here; Clear all with two or more points. Each pick
/// maps to its action. Fails on a row offered in the wrong case or a pick
/// acting wrongly.
#[test]
fn the_map_menu_offers_gwtoolboxs_cartographer_rows() {
    use super::{CartoAction, CartoMenu, menu_action, menu_entries};
    use super::{
        MENU_CARTO_ADD as ADD, MENU_CARTO_CLEAR as CLEAR, MENU_CARTO_HEADER as HEADER,
        MENU_CARTO_LEFT as LEFT, MENU_CARTO_NEVER as NEVER, MENU_CARTO_REMOVE as REMOVE,
        MENU_CARTO_SKIP as SKIP, MENU_CARTO_STATUS as STATUS,
    };
    use eden_client::maps::cartographer::{Goal, Target};
    let values = |m: &CartoMenu, at: [f32; 2]| -> Vec<(u32, bool)> {
        menu_entries(m, at, 8.0)
            .into_iter()
            .map(|(v, _, on)| (v, on))
            .collect()
    };
    // A suggestion on square (2, 3) (32 world-map units a square).
    let stand = Target::Stand {
        cell: (2, 3),
        wm: [80.0, 112.0],
        reveals: 4,
    };
    let mut m = CartoMenu {
        target: Some(stand),
        points: vec![[400.0, 400.0]],
        map_fog: 12,
        status: super::CartoStatus::Scanning,
    };
    assert_eq!(
        values(&m, [70.0, 100.0]),
        [
            (HEADER, false),
            (STATUS, false),
            (LEFT, false),
            (SKIP, true),
            (NEVER, true)
        ]
    );
    assert_eq!(values(&m, [403.0, 404.0])[3..], [(REMOVE, true)]);
    assert_eq!(values(&m, [200.0, 200.0])[3..], [(ADD, true)]);
    // The target is a custom point: Remove this fog point, no Never, on
    // any point (GWToolbox's `target.custom &&
    // point_here`), the pick removing the target.
    m.target = Some(Target::Custom {
        wm: [400.0, 400.0],
        goal: Goal::Elsewhere,
    });
    m.points.push([600.0, 600.0]);
    m.map_fog = 0;
    let rows = [
        (HEADER, false),
        (STATUS, false),
        (SKIP, true),
        (CLEAR, true),
    ];
    assert_eq!(values(&m, [401.0, 400.0]), rows);
    assert_eq!(values(&m, [600.0, 600.0]), rows);
    assert_eq!(
        values(&m, [200.0, 200.0])[2..],
        [(ADD, true), (CLEAR, true)]
    );
    let texts = menu_entries(&m, [600.0, 600.0], 8.0);
    assert_eq!(
        texts[2].1,
        eden_client::ui_strings::StringKey::Eden {
            text: eden_client::eden_text::EdenText::MapCartoRemoveThis,
            num: None
        }
    );
    assert_eq!(
        texts[3].1,
        eden_client::ui_strings::StringKey::Eden {
            text: eden_client::eden_text::EdenText::MapCartoClear,
            num: Some(2)
        }
    );
    let at = [5.0, 6.0];
    assert_eq!(menu_action(SKIP, at, 8.0), Some(CartoAction::Skip));
    assert_eq!(menu_action(NEVER, at, 8.0), Some(CartoAction::Decline));
    assert_eq!(
        menu_action(REMOVE, at, 8.0),
        Some(CartoAction::RemoveNear { at, max: 8.0 })
    );
    assert_eq!(menu_action(ADD, at, 8.0), Some(CartoAction::Add(at)));
    assert_eq!(menu_action(CLEAR, at, 8.0), Some(CartoAction::Clear));
    assert_eq!(menu_action(HEADER, at, 8.0), None);
    assert_eq!(menu_action(LEFT, at, 8.0), None);
    assert_eq!(menu_action(STATUS, at, 8.0), None);
}

/// **the status row is GWToolbox's `BuildStatusText`**: the idle cases in its
/// order (blocked point, nothing left, scanning, nothing reachable), arrival on
/// the square, then the sentence with the distance as `%.1fk` units (96 game
/// units a world-map unit) and `CompassDir`'s octant. Fails on a case out of
/// order, a wrong distance or direction, or GWToolbox's English changed.
#[test]
fn the_status_row_is_gwtoolboxs_sentence() {
    use super::{CartoStatus as S, status, status_key};
    use eden_client::maps::cartographer::{Goal, Target};
    use eden_client::ui_strings::{Language, StringKey};
    let english = |s: S| match status_key(s) {
        StringKey::Eden { text, num } => eden_client::eden_text::resolve(text, num, Language(0)),
        StringKey::EdenArgs { text, nums, strs } => {
            eden_client::eden_text::resolve_args(text, nums, strs, Language(0))
        }
        _ => String::new(),
    };
    assert_eq!(status(None, None, true, Some(0), false), S::NoGoal);
    assert_eq!(status(None, None, false, Some(0), false), S::NothingLeft);
    assert_eq!(status(None, None, false, None, false), S::Scanning);
    assert_eq!(
        status(None, None, false, Some(3), true),
        S::NothingReachable
    );
    // The player at (16, 16); a stand 30 units east (2.88k game units),
    // then a point 30 north (y grows south).
    let player = Some([16.0, 16.0]);
    let stand = |wm| Target::Stand {
        cell: eden_client::maps::cartographer::square_at(wm),
        wm,
        reveals: 4,
    };
    assert_eq!(
        status(Some(stand([20.0, 20.0])), player, false, Some(5), true),
        S::Arrived
    );
    let east = status(Some(stand([46.0, 16.0])), player, true, Some(5), true);
    assert_eq!(
        east,
        S::Stand {
            tenths: 29,
            dir: 0,
            reveals: 4,
            blocked: true
        }
    );
    assert_eq!(
        english(east),
        "stand in the square 2.9k units E of you to uncover 4 squares \
         (a fog point here credits nothing reachable)"
    );
    let north = Target::Custom {
        wm: [16.0, -14.0],
        goal: Goal::Elsewhere,
    };
    let s = status(Some(north), player, false, Some(5), true);
    assert_eq!(
        english(s),
        "heading to your fog point, 2.9k units N of you (another map)"
    );
    let no_goal = Target::Custom {
        wm: [16.0, -14.0],
        goal: Goal::None,
    };
    assert_eq!(
        status(Some(no_goal), player, false, Some(5), true),
        S::NoGoal
    );
    let one = S::Stand {
        tenths: 5,
        dir: 3,
        reveals: 1,
        blocked: false,
    };
    assert_eq!(
        english(one),
        "stand in the square 0.5k units SW of you to uncover 1 square"
    );
}

/// **The picks change the Cartographer as GWToolbox's handlers do**. Skip
/// leaves the square for this map, Never suggest declines it for good, Add
/// snaps a point to its square's centre and makes it the target, Remove fog
/// point drops the nearest within reach (and the target it was), Clear all
/// empties the list. Fails on a pick that touches the wrong list.
#[test]
fn the_map_menu_picks_change_the_cartographer() {
    use super::{CartoAction as A, CartoHost};
    use eden_client::maps::cartographer::Target;
    use eden_client::maps::cartography::Cartography;
    let grid = Cartography::default();
    let stand = |cell| Target::Stand {
        cell,
        wm: [0.0, 0.0],
        reveals: 1,
    };
    let mut h = CartoHost {
        target: Some(stand((2, 3))),
        ..CartoHost::default()
    };
    h.apply(vec![A::Skip], &grid);
    assert!(h.skipped.contains(&(2, 3)) && h.stored.declined.is_empty());
    assert_eq!(h.target, None);
    h.target = Some(stand((4, 5)));
    h.apply(vec![A::Decline], &grid);
    assert!(h.stored.declined.contains(&(4, 5)) && !h.skipped.contains(&(4, 5)));
    h.apply(vec![A::Add([70.0, 100.0])], &grid);
    assert_eq!(h.stored.points.len(), 1);
    assert_eq!(h.stored.points[0].wm, [80.0, 112.0], "the square's centre");
    assert!(matches!(
        h.target,
        Some(Target::Custom {
            wm: [80.0, 112.0],
            ..
        })
    ));
    h.apply(vec![A::Add([200.0, 200.0])], &grid);
    h.apply(
        vec![A::RemoveNear {
            at: [90.0, 112.0],
            max: 5.0,
        }],
        &grid,
    );
    assert_eq!(h.stored.points.len(), 2, "out of reach");
    h.target = Some(Target::Custom {
        wm: [80.0, 112.0],
        goal: eden_client::maps::cartographer::Goal::None,
    });
    h.apply(
        vec![A::RemoveNear {
            at: [84.0, 112.0],
            max: 5.0,
        }],
        &grid,
    );
    assert_eq!(h.stored.points.len(), 1);
    assert_eq!(h.target, None, "its target went with it");
    // The target's own point: Skip removes it.
    h.target = Some(Target::Custom {
        wm: h.stored.points[0].wm,
        goal: eden_client::maps::cartographer::Goal::None,
    });
    h.apply(vec![A::Skip], &grid);
    assert!(h.stored.points.is_empty() && h.target.is_none());
    h.apply(
        vec![A::Add([10.0, 10.0]), A::Add([300.0, 10.0]), A::Clear],
        &grid,
    );
    assert!(h.stored.points.is_empty() && h.target.is_none());
}

/// The settings file round-trips GWToolbox's keys; unknown keys and a
/// missing file keep the defaults (enabled off, whole continent and
/// uncoverable on). **Fails if** a key is dropped or renamed.
#[test]
fn the_settings_file_round_trips() {
    let mut s = Stored::default();
    assert!(!s.settings.enabled && s.settings.whole_continent && s.settings.show_uncoverable);
    assert!(s.settings.show_stand_cells && !s.settings.show_grid && s.settings.set_quest_marker);
    s.settings.enabled = true;
    s.settings.gate_glitch = true;
    s.settings.show_stand_cells = false;
    s.settings.show_grid = true;
    s.settings.set_quest_marker = false;
    s.points.push(CustomPoint {
        wm: [16.0, 48.0],
        was_fog: true,
    });
    s.declined.insert((3, 4));
    let text = s.text();
    assert!(text.contains("custom_points=16.0:48.0:1\n"), "{text}");
    assert!(text.contains("declined_cells=3:4\n"));
    assert_eq!(Stored::parse(&text), s);
    assert_eq!(Stored::parse("nonsense\nfoo=1"), Stored::default());
}

/// The overlay through a projection: one quad per fog, uncoverable,
/// player and target square, a diamond per point; a square that does
/// not project is left out.
#[test]
fn the_overlay_projects_squares_and_points() {
    let draw = CartoDraw {
        fog: Arc::new(vec![((1, 1), vec![255; 25]), ((99, 99), vec![0; 25])]),
        uncoverable: Arc::new(vec![((2, 1), FogSkip::GlitchOnly)]),
        player: Some((0, 0)),
        target: Some((1, 2)),
        points: vec![([48.0, 48.0], true)],
        menu: None,
        grid: None,
        stand: Vec::new(),
        px_per_unit: 1.0,
    };
    let project = |wm: [f32; 2]| (wm[0] < 1000.0).then_some([wm[0] * 2.0, 600.0 - wm[1] * 2.0]);
    let (quads, sprites) = draw.quads(&project);
    assert_eq!(quads.len(), 4, "the off-frame fog square left out");
    assert_eq!(quads[0].frame, [64.0, 472.0, 128.0, 536.0]);
    assert_eq!(quads[1].colour[..3], [255, 205, 55]);
    assert_eq!(sprites.len(), 1);
    assert_eq!(sprites[0].at, [96.0, 504.0]);
}

/// GWToolbox's `DrawGrid` and `DrawStandCells` (`show_grid`,
/// `show_stand_cells`): the map's square boundaries as 1-unit white lines at
/// alpha 40, none when a square is under 3 units, a centre dot at alpha 70 from
/// 12 units; a stand square in `kStandColor` at `10 + 6s` fill and a `60 + 12s`
/// edge for strength `s`. Fails on a wrong count, alpha or threshold.
#[test]
fn the_grid_and_stand_squares_draw_as_gwtoolbox() {
    let at_scale = |k: f32, draw: &CartoDraw| {
        let project = move |wm: [f32; 2]| Some([wm[0] * k, 600.0 - wm[1] * k]);
        draw.quads(&project).0
    };
    let grid = CartoDraw {
        grid: Some([0, 0, 2, 1]),
        ..CartoDraw::default()
    };
    let near = at_scale(2.0, &grid);
    let lines: Vec<_> = near
        .iter()
        .filter(|q| q.colour == [255, 255, 255, 40])
        .collect();
    let dots: Vec<_> = near
        .iter()
        .filter(|q| q.colour == [255, 255, 255, 70])
        .collect();
    assert_eq!((lines.len(), dots.len(), near.len()), (5, 2, 7));
    assert_eq!(
        lines[0].frame,
        [-0.5, 536.0, 0.5, 600.0],
        "x = 0, one square high"
    );
    assert_eq!(
        dots[0].frame,
        [30.5, 566.5, 33.5, 569.5],
        "the first square's centre"
    );
    assert_eq!(
        at_scale(0.25, &grid).len(),
        5,
        "8 units a square: lines, no dots"
    );
    assert!(
        at_scale(0.05, &grid).is_empty(),
        "1.6 units a square: nothing"
    );
    // The limits are screen pixels: at 2 px a unit, 8 units are 16 px (dots
    // too) and 1.6 units are 3.2 px (lines); the lines stay 1 px (0.5 units).
    let big = CartoDraw {
        px_per_unit: 2.0,
        ..grid.clone()
    };
    assert_eq!(at_scale(0.25, &big).len(), 7);
    let thin = at_scale(0.05, &big);
    assert_eq!(thin.len(), 5);
    assert_eq!(thin[0].frame[2] - thin[0].frame[0], 0.5);
    let stand = CartoDraw {
        stand: vec![((1, 1), 9), ((2, 1), 1)],
        ..CartoDraw::default()
    };
    let q = at_scale(2.0, &stand);
    assert_eq!(q.len(), 10, "a fill and four edges each");
    assert_eq!(q[0].colour, [255, 236, 170, 64]);
    assert_eq!(q[0].frame, [64.0, 472.0, 128.0, 536.0]);
    assert!(q[1..5].iter().all(|e| e.colour == [255, 236, 170, 168]));
    assert_eq!(
        q[1].frame,
        [64.0, 535.0, 128.0, 536.0],
        "the top edge, inside"
    );
    assert_eq!((q[5].colour[3], q[6].colour[3]), (16, 72));
}

/// GWToolbox's `SyncQuestMarker` (`set_quest_marker`): a custom target's stand
/// square gets the marker; the same point and goal leave it; a moved goal moves
/// it only while it is still ours (a marker cleared by hand stays cleared); a
/// stand square outside the map's world-map rect, a suggested square or the
/// setting off release it, and a release never touches a marker that is no
/// longer where the Cartographer put it. Fails on a marker set, moved or
/// cleared where GWToolbox does not.
#[test]
#[allow(clippy::assert_is_empty, reason = "test fixtures")]
fn the_quest_marker_follows_fog_points_as_gwtoolbox() {
    use super::{MarkerOut as O, MarkerSync};
    use eden_client::maps::cartographer::{Goal, Target};
    use eden_client::maps::transform::Rect4u;
    let zone = Rect4u {
        x0: 0,
        y0: 0,
        x1: 1000,
        y1: 1000,
    };
    let custom = |stand: [f32; 2]| {
        Some(Target::Custom {
            wm: [100.0, 100.0],
            goal: Goal::Stand {
                cell: (0, 0),
                wm: stand,
            },
        })
    };
    let mut m = MarkerSync::default();
    assert_eq!(
        m.sync(true, custom([90.0, 90.0]), zone, None),
        [O::Set([90.0, 90.0])]
    );
    let now = Some([90.0, 90.0]);
    assert!(m.sync(true, custom([90.0, 90.0]), zone, now).is_empty());
    assert_eq!(
        m.sync(true, custom([60.0, 60.0]), zone, now),
        [O::Set([60.0, 60.0])]
    );
    // Cleared by hand: the moved goal leaves it cleared.
    assert!(m.sync(true, custom([30.0, 30.0]), zone, None).is_empty());
    // Off the map's rect: released (not ours any more, so nothing to clear).
    assert!(m.sync(true, custom([2000.0, 30.0]), zone, None).is_empty());
    assert_eq!(
        m.sync(true, custom([30.0, 30.0]), zone, None),
        [O::Set([30.0, 30.0])]
    );
    let now = Some([30.0, 30.0]);
    let stand = Some(Target::Stand {
        cell: (0, 0),
        wm: [5.0, 5.0],
        reveals: 3,
    });
    assert_eq!(
        m.sync(true, stand, zone, now),
        [O::Clear],
        "suggestions never get one"
    );
    assert_eq!(
        m.sync(true, custom([30.0, 30.0]), zone, None),
        [O::Set([30.0, 30.0])]
    );
    assert_eq!(
        m.sync(false, custom([30.0, 30.0]), zone, now),
        [O::Clear],
        "the setting off"
    );
    m.sync(true, custom([30.0, 30.0]), zone, None);
    assert!(
        m.release(Some([500.0, 500.0])).is_none(),
        "somebody else's marker"
    );
    // An already explored point: the marker on the point itself.
    let waypoint = Some(Target::Custom {
        wm: [100.0, 100.0],
        goal: Goal::Waypoint,
    });
    assert_eq!(m.sync(true, waypoint, zone, None), [O::Set([100.0, 100.0])]);
}

/// A map whose ground does not read is not read again every frame while it
/// is drawn (a new thread and a whole map fetch each time). **Fails if**
/// the failed file is forgotten.
#[test]
fn a_map_whose_ground_does_not_read_is_not_read_again() {
    let mut host = super::CartoHost::default();
    host.stored.settings.enabled = true;
    let (tx, rx) = std::sync::mpsc::channel();
    tx.send(None).expect("the answer");
    host.loading = Some((7, rx));
    host.poll();
    let mut asked = 0;
    host.set_map_file(Some(7), || {
        asked += 1;
        None
    });
    assert_eq!(asked, 0, "the failed map is not fetched again");
    host.set_map_file(Some(8), || {
        asked += 1;
        None
    });
    assert_eq!(asked, 1, "another map is");
}

/// Catches the custom points and declined squares lost to a file that did not
/// read, at the next change or once the file reads again.
///
/// Fails if `save` does not ask `Held`.
#[test]
fn an_unreadable_cartographer_file_is_kept_and_taken_in_once_it_reads() {
    let dir = std::env::temp_dir().join(format!("eden-carto-held-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("dir");
    let path = dir.join(super::FILE);
    let mut host = super::CartoHost::default();
    host.load(&dir);
    host.stored.declined.insert((3, 4));
    host.save();
    let good = std::fs::read(&path).expect("an absent file is created");
    let bad = b"\xff\xfec\0";
    std::fs::write(&path, bad).expect("write");
    let mut host = super::CartoHost::default();
    host.load(&dir);
    host.stored.settings.enabled = true;
    host.save();
    assert_eq!(std::fs::read(&path).expect("read"), bad);
    std::fs::write(&path, &good).expect("write");
    host.save();
    assert_eq!(std::fs::read(&path).expect("read"), good);
    assert!(host.stored.declined.contains(&(3, 4)));
    assert!(host.stored.settings.enabled);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Fifteen seconds in the suggested square with a Bird's Eye Compass and no
/// credit: the fog only the wide radius reaches is demoted, so the square
/// scores less; the next stand there skips it. A fog point stood for from
/// past the normal radius is demoted itself. Leaving the square starts the
/// clock anew. **Fails if** nothing fills `strict`: a square that never
/// credits is suggested for ever.
#[test]
fn a_wide_stand_without_credit_demotes_its_fog() {
    use super::{Visit, judge};
    use eden_client::maps::cartographer::{self as engine, Goal, MapScope, StandCell, Target};
    use std::collections::{BTreeMap, BTreeSet};
    use std::time::{Duration, Instant};
    let mut grid = eden_client::maps::cartography::Cartography::default();
    grid.init_start([64, 64], 0).expect("a grid");
    let cell = StandCell {
        reachable: true,
        navmesh: true,
        ..StandCell::default()
    };
    let cells = BTreeMap::from([((10, 10), cell)]);
    let rect = [0, 0, 64, 64];
    let stand = |strict: &BTreeSet<_>| {
        let scope = MapScope {
            rect,
            cells: &cells,
            strict,
        };
        engine::score(&grid, &scope, (10, 10), 3)
    };
    let (mut strict, mut skipped) = (BTreeSet::new(), BTreeSet::new());
    // The ground reaches one square around (10, 10): no fog past the normal
    // radius qualifies yet.
    assert_eq!(stand(&strict), 9);
    let wide = BTreeMap::from([((10, 10), cell), ((12, 10), cell)]);
    let suggestion = Target::Stand {
        cell: (10, 10),
        wm: [336.0, 336.0],
        reveals: 12,
    };
    let start = Instant::now();
    let mut visit: Option<Visit> = None;
    let mut target = Some(suggestion);
    let mut at = |secs, player, target: &mut Option<Target>, strict: &mut _, skipped: &mut _| {
        let now = start + Duration::from_secs(secs);
        let map = (&grid, rect, &wide);
        judge((&mut visit, target), (strict, skipped), map, 3, player, now);
    };
    at(0, (10, 10), &mut target, &mut strict, &mut skipped);
    at(10, (11, 10), &mut target, &mut strict, &mut skipped);
    at(11, (10, 10), &mut target, &mut strict, &mut skipped);
    at(20, (10, 10), &mut target, &mut strict, &mut skipped);
    assert!(strict.is_empty() && target.is_some(), "nine seconds");
    at(27, (10, 10), &mut target, &mut strict, &mut skipped);
    // Around (12, 10), the squares two and three away.
    let demoted = (9..=11).flat_map(|y| [(12, y), (13, y)]).collect();
    assert_eq!(strict, demoted);
    assert!(target.is_none() && skipped.is_empty(), "chosen again");
    target = Some(suggestion);
    at(28, (10, 10), &mut target, &mut strict, &mut skipped);
    at(44, (10, 10), &mut target, &mut strict, &mut skipped);
    assert_eq!(skipped, BTreeSet::from([(10, 10)]));
    // A fog point, stood for from two squares away.
    let mut point = Some(Target::Custom {
        wm: engine::square_centre((8, 10)),
        goal: Goal::Stand {
            cell: (10, 10),
            wm: [336.0, 336.0],
        },
    });
    at(50, (10, 10), &mut point, &mut strict, &mut skipped);
    at(66, (10, 10), &mut point, &mut strict, &mut skipped);
    assert!(strict.contains(&(8, 10)), "the point's own square");
    assert!(point.is_some(), "kept: a nearer square is looked for");
}
