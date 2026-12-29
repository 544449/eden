#![allow(clippy::expect_used, reason = "test fixtures")]

use eden_client::options::{EdenPref as P, flag};

use super::*;
use crate::game::{ScaleInputs, UiScale, UiScaleLevel, test_support};

const NOON: Now = Now {
    map: MapSky::Day,
    hour: 12.5,
    light: [0.0, 0.6, 0.8],
    canopy: true,
};

fn prefs(set: &[(P, u32)]) -> OptionsPrefs {
    let mut prefs = OptionsPrefs::new();
    for &(pref, value) in [(P::DayNight, 1)].iter().chain(set) {
        prefs.set(PrefId::Eden(pref), value);
    }
    prefs
}

fn tree() -> Tree {
    test_support::tree([1280, 800])
}

/// The settings with a row on the open page.
fn shown(w: &DayNightWindow) -> Vec<P> {
    w.parts.rows.iter().map(|r| r.row.pref).collect()
}

/// What the name of `pref`'s row says when the mouse is over it.
fn tip(t: &mut Tree, w: &DayNightWindow, pref: P) -> Vec<StringKey> {
    let row = w.parts.rows.iter().find(|r| r.row.pref == pref);
    if let Some(Made::Check(id)) = row.map(|r| r.made) {
        return t.control_mut::<CheckBox>(id).expect("a box").tip().to_vec();
    }
    let id = row.and_then(|r| r.name).expect("a name");
    t.control_mut::<Name>(id).expect("a name").tip.clone()
}

/// The control of `pref`'s row.
fn frame(w: &DayNightWindow, pref: P) -> FrameId {
    let row = w.parts.rows.iter().find(|r| r.row.pref == pref);
    match row.expect("a row").made {
        Made::Check(id) | Made::Pick(id) => id,
        Made::Slider(s) => s.slider,
    }
}

/// A device without shadows of its own has no rows for them, no profiles and
/// no tab "Shadows"; with them there are seven tabs, each with rows, and all
/// rows lie under one another.
///
/// Fails when `build` does not test for what a device has.
#[test]
fn a_device_without_shadows_has_no_rows_for_them() {
    let mut t = tree();
    let short = prefs(&[]);
    let w = DayNightWindow::open(&mut t, &short, &NOON, false);
    assert!(w.parts.card.is_some() && w.parts.performance.is_none());
    assert_eq!(shown(&w).len(), 8);
    assert!(!shown(&w).contains(&P::DayNightShadows));
    w.close(&mut t);

    let long = prefs(&[(P::DayNightAdvanced, 1), (P::DayNightPlaceSun, 1)]);
    let mut w = DayNightWindow::open(&mut t, &long, &NOON, false);
    let tabs: Vec<usize> = w.parts.tabs.iter().map(|t| t.1).collect();
    assert_eq!(tabs, [0, 1, 2, 3, 4, 6]);
    w.turn_to(4);
    w.update(&mut t, &long, &NOON);
    assert!(shown(&w).contains(&P::DayNightFireLights));
    assert!(!shown(&w).contains(&P::DayNightFireShadows));
    w.close(&mut t);

    let w = DayNightWindow::open(&mut t, &short, &NOON, true);
    assert!(w.parts.performance.is_some());
    assert_eq!(shown(&w).len(), 9);
    w.close(&mut t);
    let mut w = DayNightWindow::open(&mut t, &long, &NOON, true);
    assert_eq!(w.parts.tabs.len(), PAGES.len());
    for at in 0..PAGES.len() {
        w.turn_to(at);
        w.update(&mut t, &long, &NOON);
        assert_eq!(w.shape.page, Some(at));
        assert!(!shown(&w).is_empty(), "page {at}");
        let tops: Vec<Unit> = w.parts.all.iter().map(|p| p.1.y).collect();
        assert!(tops.is_sorted_by(|a, b| b - a > -LINE_H), "{tops:?}");
        // The scroll reaches the last row's end.
        let end = w
            .parts
            .all
            .iter()
            .map(|p| p.1.bottom())
            .fold(0.0, Unit::max);
        let body = t.control_mut::<ScrollView>(w.body).expect("the body");
        assert!(body.content_height() >= end, "page {at}: {end}");
    }
}

/// The clock's rows ask for the clock; a check box, a list, a profile and
/// the two switches write their settings.
///
/// Fails when `sets_clock` is false.
#[test]
fn each_control_reports_what_it_asks() {
    let mut t = tree();
    let long = prefs(&[(P::DayNightAdvanced, 1)]);
    let mut w = DayNightWindow::open(&mut t, &long, &NOON, true);
    let set = |pref, value| Some(DayNightAction::Set(vec![(pref, value)]));
    let sun = frame(&w, P::DayNightPlaceSun);
    let on = w.notify(&mut t, Notify::CheckedOn(sun));
    assert_eq!(on, set(P::DayNightPlaceSun, 1));
    let effects = w.parts.effects.expect("a box");
    let off = w.notify(&mut t, Notify::CheckedOff(effects));
    assert_eq!(off, set(P::DayNight, 0));

    let hour = frame(&w, P::DayNightFixedHour);
    let slider = t.control_mut::<super::super::widgets::slider::Slider>(hour);
    slider.expect("a slider").set_value(0.0);
    let asked = w.notify(&mut t, Notify::Activated(hour));
    assert_eq!(asked, Some(DayNightAction::Clock(P::DayNightFixedHour, 0)));

    // A tab turns the page at the next update and asks nothing.
    let (tab, at) = *w.parts.tabs.last().expect("a tab");
    assert_eq!(w.notify(&mut t, Notify::CheckedOn(tab)), None);
    w.update(&mut t, &long, &NOON);
    assert_eq!(w.shape.page, Some(at));
    let window = w.window;
    let closed = w.notify(&mut t, Notify::CloseClicked(window));
    assert_eq!(closed, Some(DayNightAction::Closed));
    w.close(&mut t);

    let short = prefs(&[]);
    let mut w = DayNightWindow::open(&mut t, &short, &NOON, true);
    let cycle = w.parts.three_hours.expect("a box");
    let ticked = t.control_mut::<CheckBox>(cycle).map(|c| c.checked());
    assert_eq!(ticked, Some(true), "the default clock");
    let off = w.notify(&mut t, Notify::CheckedOff(cycle));
    assert_eq!(off, Some(DayNightAction::ThreeHours(false)));
}

/// "Reset" asks first: Cancel changes nothing, the button writes the
/// defaults.
///
/// Fails when either answer resets.
#[test]
fn reset_asks_first() {
    let mut t = tree();
    let short = prefs(&[]);
    let mut w = DayNightWindow::open(&mut t, &short, &NOON, true);
    let reset = w.parts.reset.expect("a button");
    for (slot, asked) in [(SLOT_NO, None), (SLOT_YES, Some(DayNightAction::Reset))] {
        assert_eq!(w.notify(&mut t, Notify::Activated(reset)), None);
        let ask = w.ask.as_ref().expect("the question");
        let button = ask.button(slot).expect("its button");
        assert!(w.owns(&mut t, Notify::Activated(button)));
        assert_eq!(w.notify(&mut t, Notify::Activated(button)), asked);
        assert!(w.ask.is_none() && t.rect(button).is_none());
    }
}

/// The page reaches the window's lower edge; a status takes its line's height
/// from the view's end and gives it back. No row moves when it comes, goes or
/// changes, on the short page and on each advanced one, scrolled or not, also
/// in the smallest window.
///
/// Fails when a strip is kept free under the page while nothing is said, or the
/// status is in the body above the rows.
#[test]
fn the_status_takes_only_the_views_end() {
    fn rects(t: &Tree, id: FrameId, out: &mut Vec<(FrameId, Rect)>) {
        out.extend(t.rect(id).map(|r| (id, r)));
        for &child in t.children(id) {
            rects(t, child, out);
        }
    }
    use EdenText as T;
    let states = [
        (1, 1, MapSky::Day, None),
        (0, 1, MapSky::Day, Some(T::DayNightWindowOff)),
        (1, 1, MapSky::Waiting, Some(T::DayNightWindowWaiting)),
        (1, 0, MapSky::Day, Some(T::DayNightWindowGameSky)),
        (1, 1, MapSky::Own, Some(T::DayNightWindowOwnSky)),
    ];
    for small in [false, true] {
        for page in std::iter::once(None).chain((0..PAGES.len()).map(Some)) {
            let mut t = tree();
            let with = |effects, time| {
                prefs(&[
                    (P::DayNight, effects),
                    (P::DayNightChangeTime, time),
                    (P::DayNightAdvanced, u32::from(page.is_some())),
                ])
            };
            let all = with(1, 1);
            let mut w = DayNightWindow::open_at(&mut t, &all, &NOON, true, page.unwrap_or(0));
            if small {
                crate::game::toolbox::drag_grip(&mut t, w.window, [-900.0, -900.0]);
                w.refit(&mut t, &all, &NOON);
                let body = t.rect(w.body).expect("the body");
                let s = t.control_mut::<ScrollView>(w.body).expect("a view");
                s.fit(body);
                // A short page fits and has nothing to scroll.
                if s.content_height() > body.h {
                    s.set_pos(60);
                    assert!(s.pos() > 0, "{page:?}");
                }
            }
            let pos = |t: &mut Tree, w: &DayNightWindow| {
                t.control_mut::<ScrollView>(w.body).map(|s| s.pos())
            };
            let scrolled = pos(&mut t, &w);
            let mut before = Vec::new();
            rects(&t, w.window, &mut before);
            let foot = [w.body, w.status, w.rule];
            before.retain(|r| !foot.contains(&r.0));
            let client = crate::game::toolbox::client(&t, w.window, WINDOW_STYLE);
            let full = client.expect("the client area").h;
            for (effects, time, map, said) in states {
                let now = Now { map, ..NOON };
                w.update(&mut t, &with(effects, time), &now);
                let mut after = Vec::new();
                rects(&t, w.window, &mut after);
                after.retain(|r| !foot.contains(&r.0));
                assert_eq!(after, before, "{small} {page:?} {said:?}");
                assert_eq!(pos(&mut t, &w), scrolled, "{small} {page:?} {said:?}");
                assert_eq!(t.shown(w.status), said.is_some(), "{said:?}");
                assert_eq!(t.shown(w.rule), said.is_some(), "{said:?}");
                let [body, line, rule] = foot.map(|id| t.rect(id).expect("a frame"));
                if said.is_some() {
                    assert!((body.bottom() - rule.y).abs() < 0.01, "{body:?} {rule:?}");
                    assert!(line.y > rule.y, "{line:?} {rule:?}");
                    let room = body.y + full - line.bottom();
                    assert!((0.0..=STATUS_PAD + 0.01).contains(&room), "{line:?} {full}");
                } else {
                    assert!((body.h - full).abs() < 0.01, "{body:?} {full}");
                }
                let line = t.control_mut::<Label>(w.status).expect("a line");
                if let Some(text) = said {
                    assert_eq!(line.text_key(), Some(key(text)));
                }
            }
        }
    }
}

/// A page scrolled to its end stays when a status comes, and its last row is
/// then one scroll further; when the status goes, the page comes down by what
/// it was scrolled past its own end. A text of two lines takes two.
///
/// Fails when `place_status` does not `fit` the view.
#[test]
fn a_status_at_the_pages_end() {
    let mut t = tree();
    let with = |effects| prefs(&[(P::DayNight, effects), (P::DayNightAdvanced, 1)]);
    let mut w = DayNightWindow::open(&mut t, &with(1), &NOON, true);
    crate::game::toolbox::drag_grip(&mut t, w.window, [0.0, -900.0]);
    w.refit(&mut t, &with(1), &NOON);
    let pos = |t: &mut Tree, w: &DayNightWindow, to: Option<i32>| {
        let h = t.rect(w.body).expect("the body").h;
        let s = t.control_mut::<ScrollView>(w.body).expect("a view");
        s.fit(Rect::new(0.0, 0.0, 0.0, h));
        if let Some(to) = to {
            s.set_pos(to);
        }
        s.pos()
    };
    let end = pos(&mut t, &w, Some(10_000));
    assert!(end > 0);
    w.update(&mut t, &with(0), &NOON);
    assert_eq!(pos(&mut t, &w, None), end, "nothing moved");
    let further = pos(&mut t, &w, Some(10_000));
    assert!(further > end, "{further} {end}");
    w.update(&mut t, &with(1), &NOON);
    let s = t.control_mut::<ScrollView>(w.body).expect("a view");
    assert_eq!(s.pos(), end);

    w.update(&mut t, &with(0), &NOON);
    let one = t.rect(w.body).expect("the body").h;
    w.said_h *= 2.0;
    let line = w.said_h * 0.5;
    w.place_status(&mut t);
    let two = t.rect(w.body).expect("the body").h;
    assert!((one - two - line).abs() < 0.01, "{one} {two} {line}");
}

/// On a map that keeps its own time the clock's rows are greyed out and the
/// status says so, the placed sun is not; a group is greyed while its switch
/// is off.
///
/// Fails when `enabled` leaves out the map or `fires_can_shade`.
#[test]
fn rows_without_effect_are_greyed() {
    let mut t = tree();
    let long = prefs(&[(P::DayNightAdvanced, 1), (P::DayNightWater, 0)]);
    let mut w = DayNightWindow::open(&mut t, &long, &NOON, true);
    assert!(t.is_enabled(frame(&w, P::DayNightClockMode)));
    let own = Now {
        map: MapSky::Own,
        ..NOON
    };
    w.update(&mut t, &long, &own);
    assert_eq!(w.said, Some(EdenText::DayNightWindowOwnSky));
    for pref in [
        P::DayNightClockMode,
        P::DayNightCycleMinutes,
        P::DayNightFixedHour,
    ] {
        assert!(!t.is_enabled(frame(&w, pref)), "{pref:?}");
    }
    assert!(t.is_enabled(frame(&w, P::DayNightPlaceSun)));

    w.turn_to(3);
    w.update(&mut t, &long, &NOON);
    assert!(t.is_enabled(frame(&w, P::DayNightWater)));
    assert!(!t.is_enabled(frame(&w, P::DayNightWaterStrength)));

    // The distance needs both of its switches.
    w.turn_to(5);
    for (all, own, enabled) in [(1, 1, true), (1, 0, false), (0, 1, false)] {
        let p = prefs(&[
            (P::DayNightAdvanced, 1),
            (P::DayNightShadows, all),
            (P::DayNightCharacterShadows, own),
        ]);
        w.update(&mut t, &p, &NOON);
        let distance = frame(&w, P::DayNightCharacterShadowDistance);
        assert_eq!(t.is_enabled(distance), enabled, "{all}, {own}");
    }

    // A fire's shadows need the depth that dynamic shadows or the ambient
    // occlusion draw.
    w.turn_to(4);
    for (replaced, occlusion, enabled) in [(0, 0, false), (1, 0, true), (0, 1, true)] {
        let mut p = prefs(&[
            (P::DayNightAdvanced, 1),
            (P::DayNightReplaceShadows, replaced),
            (P::AmbientOcclusion, occlusion),
        ]);
        for flag in [flag::SSAO, flag::POST_PROCESS] {
            p.set(PrefId::Flag(flag), 1);
        }
        w.update(&mut t, &p, &NOON);
        let row = frame(&w, P::DayNightFireShadows);
        assert_eq!(t.is_enabled(row), enabled, "{replaced}, {occlusion}");
    }
}

/// Without "Change the time of day" the clock's rows are greyed out, the
/// status says how to change it and does not blame the map.
///
/// Fails when `fill` leaves out `changes_time`.
#[test]
fn the_clock_is_greyed_while_the_time_is_left_alone() {
    let mut t = tree();
    let kept = prefs(&[(P::DayNightAdvanced, 1), (P::DayNightChangeTime, 0)]);
    let mut w = DayNightWindow::open(&mut t, &kept, &Now::default(), true);
    assert_eq!(w.said, Some(EdenText::DayNightWindowWaiting));
    assert!(!t.is_enabled(frame(&w, P::DayNightClockMode)));
    w.update(&mut t, &kept, &NOON);
    assert_eq!(w.said, Some(EdenText::DayNightWindowGameSky));
    assert!(!t.is_enabled(frame(&w, P::DayNightClockMode)));
    assert!(t.is_enabled(frame(&w, P::DayNightChangeTime)));
}

/// The greyed rows of the clock say why in their tips, and are silent again
/// once they work.
///
/// Fails when `fill` leaves out `why` or `set_mouse_enabled`.
#[test]
fn a_greyed_clock_row_says_why() {
    let mut t = tree();
    let long = |time| prefs(&[(P::DayNightAdvanced, 1), (P::DayNightChangeTime, time)]);
    let own = Now {
        map: MapSky::Own,
        ..NOON
    };
    let mut w = DayNightWindow::open(&mut t, &long(1), &own, true);
    let rows = [P::DayNightClockMode, P::DayNightCycleMinutes];
    let place = |t: &Tree, w: &DayNightWindow| {
        let row = w.parts.rows.iter().find(|r| r.row.pref == rows[0]);
        let id = row.and_then(|r| r.name).expect("a name");
        let r = t.abs_rect(id).expect("a rect");
        let s = t.scale().px_per_unit;
        (id, [(r.x + 4.0) * s, (r.y + r.h * 0.5) * s])
    };
    for (time, now, says) in [
        (1, own, Some(EdenText::DayNightWindowOwnSky)),
        (1, NOON, None),
        (0, NOON, Some(EdenText::DayNightWindowGameSky)),
        (0, own, Some(EdenText::DayNightWindowOwnSky)),
    ] {
        w.update(&mut t, &long(time), &now);
        for pref in rows {
            let said = tip(&mut t, &w, pref);
            assert_eq!(said, says.map(key).into_iter().collect::<Vec<_>>());
        }
        let (id, at) = place(&t, &w);
        assert_eq!(
            t.hit_name(at).is_some_and(|(hit, _)| hit == id),
            says.is_some(),
            "{says:?}"
        );
    }
}

/// A row that does nothing is greyed and says why, on the short page and the
/// advanced ones. A map without a day has none of those that need one. At the
/// map's own time the clock's do nothing; with nothing drawn on the sky
/// either, only what puts something there works. The others always do.
///
/// Fails when `enabled` leaves out `there`, `there` leaves out the replaced
/// sky, `fill` leaves out `why`, or the 3-hour box is left alone.
#[test]
fn the_games_own_sky_greys_the_rows_it_makes_idle() {
    use EdenText as T;
    // A replaced sky is something there with nothing else on it.
    let alone = |replace| {
        prefs(&[
            (P::DayNightChangeTime, 0),
            (P::DayNightClouds, 0),
            (P::DayNightSunAndMoon, 0),
            (P::DayNightReplaceSky, replace),
        ])
    };
    for (replace, works) in [(0, false), (1, true)] {
        assert_eq!(super::there(Needs::Day, &alone(replace), &NOON), works);
    }
    let own = Now {
        map: MapSky::Own,
        ..NOON
    };
    let (sky, day, time) = (Needs::Sky, Needs::Day, Needs::Time);
    for page in std::iter::once(None).chain((0..PAGES.len()).map(Some)) {
        let mut t = tree();
        let with = |time, drawn| {
            prefs(&[
                (P::DayNightAdvanced, u32::from(page.is_some())),
                (P::DayNightChangeTime, time),
                (P::DayNightClouds, 0),
                (P::DayNightSunAndMoon, drawn),
            ])
        };
        let all = with(1, 1);
        let mut w = DayNightWindow::open_at(&mut t, &all, &NOON, true, page.unwrap_or(0));
        let rows: Vec<Row> = w.parts.rows.iter().map(|r| *r.row).collect();
        for (prefs, now, idle, says) in [
            (
                with(1, 1),
                own,
                vec![sky, day, time],
                Some(T::DayNightWindowOwnSky),
            ),
            (with(1, 1), NOON, vec![], None),
            (with(0, 1), NOON, vec![time], Some(T::DayNightWindowGameSky)),
            (
                with(0, 0),
                NOON,
                vec![day, time],
                Some(T::DayNightWindowGameSky),
            ),
            (with(1, 0), NOON, vec![], None),
        ] {
            w.update(&mut t, &prefs, &now);
            assert_eq!(w.said, says);
            // "Regional sky colours" waits for its own switch too.
            let need = |r: &&Row| r.needs != Needs::Nothing && r.pref != P::DayNightSkyStyle;
            for row in rows.iter().filter(need) {
                let greyed = idle.contains(&row.needs);
                assert_eq!(t.is_enabled(frame(&w, row.pref)), !greyed, "{row:?}");
                let why = says.filter(|_| greyed);
                let want: Vec<_> = row.help.into_iter().chain(why).map(key).collect();
                assert_eq!(tip(&mut t, &w, row.pref), want, "{row:?}");
            }
            for pref in [
                P::DayNightChangeTime,
                P::DayNightPlaceSun,
                P::DayNightRegion,
                P::DayNightWater,
                P::DayNightFireLights,
                P::DayNightSharpen,
            ] {
                if rows.iter().any(|r| r.pref == pref) {
                    assert!(t.is_enabled(frame(&w, pref)), "{pref:?}");
                }
            }
            if let Some(id) = w.parts.three_hours {
                assert_eq!(t.is_enabled(id), !idle.contains(&time), "the 3-hour box");
            }
        }
    }
}

/// "Map's clouds" is greyed and shown off while custom ones are drawn, and
/// keeps what was chosen; "Map's canopy" is greyed where the map has none;
/// both are under a sky that replaces the map's. They say why in the place of
/// their help. "Regional sky colours" is greyed while no sky is replaced.
///
/// Fails when `enabled` or the tip leaves out `nothing_to_switch`, or the box
/// shows the stored value.
#[test]
fn the_maps_own_sky_rows_say_when_there_is_nothing_to_hide() {
    use EdenText as T;
    let mut t = tree();
    let with = |clouds, replace| {
        prefs(&[
            (P::DayNightAdvanced, 1),
            (P::DayNightClouds, clouds),
            (P::DayNightReplaceSky, replace),
        ])
    };
    let mut w = DayNightWindow::open_at(&mut t, &with(1, 0), &NOON, true, 1);
    let none = Now {
        canopy: false,
        ..NOON
    };
    let replaced = Some(T::DayNightWindowSkyReplaced);
    for (clouds, replace, now, clouds_row, canopy_row) in [
        (1, 0, NOON, Some(T::DayNightWindowCloudsInPlace), None),
        (0, 0, none, None, Some(T::DayNightWindowNoCanopy)),
        (0, 1, NOON, replaced, replaced),
        (1, 1, none, replaced, replaced),
    ] {
        w.update(&mut t, &with(clouds, replace), &now);
        assert_eq!(t.is_enabled(frame(&w, P::DayNightSkyStyle)), replace != 0);
        for (pref, why, help) in [
            (
                P::DayNightMapClouds,
                clouds_row,
                T::DayNightWindowHelpMapClouds,
            ),
            (
                P::DayNightMapCanopy,
                canopy_row,
                T::DayNightWindowHelpMapCanopy,
            ),
        ] {
            let id = frame(&w, pref);
            assert_eq!(t.is_enabled(id), why.is_none(), "{pref:?}");
            assert_eq!(tip(&mut t, &w, pref), [key(why.unwrap_or(help))]);
            let ticked = t.control_mut::<CheckBox>(id).expect("a box").checked();
            let hidden = replace != 0 || (pref == P::DayNightMapClouds && clouds != 0);
            assert_eq!(ticked, !hidden, "{pref:?}");
        }
    }
}

/// The hour can be set on the two clocks that keep one.
///
/// Fails when `OwnClock` holds for every clock but the system's.
#[test]
fn the_maps_own_time_has_no_hour_to_set() {
    let mut t = tree();
    let with = |mode| prefs(&[(P::DayNightAdvanced, 1), (P::DayNightClockMode, mode)]);
    let mut w = DayNightWindow::open(&mut t, &with(1), &NOON, true);
    for (mode, has) in [(0, false), (1, true), (2, true), (3, false)] {
        w.update(&mut t, &with(mode), &NOON);
        assert_eq!(shown(&w).contains(&P::DayNightFixedHour), has, "{mode}");
    }
}

/// The status that says how to get a day names the switch, "Advanced" and the
/// tab as the window writes them, in every language.
///
/// Fails when one language has another name for the switch.
#[test]
fn the_way_to_a_day_is_named_as_the_window_names_it() {
    use EdenText as T;
    for language in (0..Language::SLOTS).map(Language) {
        let said = eden_text::template(T::DayNightWindowGameSky, language);
        for name in [
            T::DayNightChangeTime,
            T::DayNightAdvanced,
            T::DayNightWindowTabTime,
        ] {
            let name = eden_text::template(name, language);
            assert!(said.contains(name), "{language:?}: {name} in {said}");
        }
    }
}

/// The composed lines, and the hour that runs on the slider.
///
/// Fails when `phase` starts dusk at 17, or the slider shows the stored hour.
#[test]
fn the_card_and_the_sun_line_read_as_gwtoolboxs() {
    let card = |hour| Readout::Card(hour).text(Language::ENGLISH);
    assert_eq!(card(4.99), "04:59   Night");
    assert_eq!(card(5.0), "05:00   Dawn");
    assert_eq!(card(8.0), "08:00   Day");
    assert_eq!(card(17.99), "17:59   Day");
    assert_eq!(card(18.0), "18:00   Dusk");
    assert_eq!(card(21.0), "21:00   Night");
    let sun = |light| Readout::Sun(light).text(Language::ENGLISH);
    assert_eq!(
        sun([0.0, -0.8, 0.6]),
        "Sun direction 270 degrees, height 37 degrees"
    );
    assert_eq!(
        sun([1.0, 0.0, -0.05]),
        "Sun direction 0 degrees, height -3 degrees"
    );

    let mut t = tree();
    let long = prefs(&[(P::DayNightAdvanced, 1)]);
    let w = DayNightWindow::open(&mut t, &long, &NOON, true);
    let hour = w
        .parts
        .rows
        .iter()
        .find(|r| r.row.pref == P::DayNightFixedHour);
    assert_eq!(hour.and_then(|r| r.last), Some((1250, true)));
}

/// "Performance" names the profile in force, "Custom" when none is. Its tip
/// says what the profile sets.
///
/// Fails when `fill_performance` leaves out "Custom" or the summary.
#[test]
fn performance_names_the_profile_in_force() {
    let mut t = tree();
    let mut p = prefs(&[]);
    let mut w = DayNightWindow::open(&mut t, &p, &NOON, true);
    let (name, list) = w.parts.performance.expect("the list");
    let state = |t: &mut Tree| {
        t.control_mut::<DropList>(list)
            .map(|d| (d.selected(), d.len()))
    };
    assert_eq!(state(&mut t), Some((0, 4)));
    p.set(PrefId::Eden(P::DayNightFireCount), 3);
    w.update(&mut t, &p, &NOON);
    assert_eq!(state(&mut t), Some((4, 5)), "Custom");
    let tip = |t: &mut Tree| t.control_mut::<Name>(name).map(|n| n.tip.len());
    assert_eq!(tip(&mut t), Some(1));
    for (pref, value) in PROFILES[2].settings(true) {
        p.set(PrefId::Eden(pref), value);
    }
    w.update(&mut t, &p, &NOON);
    assert_eq!(state(&mut t), Some((2, 4)));
    assert_eq!(tip(&mut t), Some(2));
}

/// Dragged wider, a slider reaches the wider body's edge and "Reset" moves
/// with it; after the interface size changed the window is on the screen,
/// with its page.
///
/// Fails when `refit` opens the first page.
#[test]
fn the_window_follows_its_width_and_the_screen() {
    let mut t = tree();
    let long = prefs(&[(P::DayNightAdvanced, 1)]);
    let mut w = DayNightWindow::open(&mut t, &long, &NOON, true);
    let ids = [
        frame(&w, P::DayNightFixedHour),
        w.parts.reset.expect("reset"),
    ];
    let rects = |t: &Tree| ids.map(|id| t.rect(id).expect("a frame"));
    let before = rects(&t);
    crate::game::toolbox::drag_grip(&mut t, w.window, [200.0, 0.0]);
    w.refit(&mut t, &long, &NOON);
    let wide = rects(&t);
    assert!((wide[0].w - before[0].w - 200.0).abs() < 0.01, "{wide:?}");
    assert!((wide[1].x - before[1].x - 200.0).abs() < 0.01, "{wide:?}");

    w.turn_to(2);
    w.update(&mut t, &long, &NOON);
    let first = w.window;
    t.set_scale(UiScale::new(
        ScaleInputs::desktop(UiScaleLevel::Level4),
        &test_support::heights(),
        [1280, 800],
    ));
    w.refit(&mut t, &long, &NOON);
    assert!(t.rect(first).is_none(), "the old window is gone");
    assert_eq!(w.shape.page, Some(2));
    let r = t.rect(w.window).expect("rect");
    let [sw, sh] = t.scale().screen;
    assert!(r.x >= 0.0 && r.y >= 0.0, "{r:?}");
    assert!(r.right() <= sw + 0.01 && r.bottom() <= sh + 0.01, "{r:?}");
}
