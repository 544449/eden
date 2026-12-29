use super::*;
use crate::game::{chat, party};

/// A 1024 × 768 HUD: the margin is 15, the column 225.28 wide from 399.36.
fn input() -> MobileInput {
    MobileInput {
        size: [1024.0, 768.0],
        units_per_inch: 1000.0,
        outpost: true,
        party: true,
        cluster_aspect: Some(1.6),
        compass_aspect: 1.0,
        tracker: [275.0, 32.0],
        mission_height: 30.0,
    }
}

fn near(what: &str, got: Rect, want: [f32; 4]) {
    for (g, w) in [got.x, got.y, got.w, got.h].into_iter().zip(want) {
        assert!((g - w).abs() < 0.02, "{what}: {got:?}, not {want:?}");
    }
}

fn keyed(places: &MobilePlaces, key: WindowKey) -> Rect {
    let mut found = places.keyed.iter().filter(|(k, _)| *k == key);
    let (_, rect) = *found.next().expect("placed");
    assert!(found.next().is_none(), "{key:?} placed twice");
    rect
}

/// Every piece of the client's placement table at 1024 × 768, worked out by
/// hand from the client's shares (its `y` turned top-down).
/// Catches a swapped edge, a wrong share or order, an unturned `y`.
#[test]
fn every_piece_stands_where_the_client_puts_it() {
    let p = place(&input());
    for (what, key, want) in [
        ("hint", hud::HINT, [387.0, 15.0, 250.0, 200.0]),
        ("xp", hud::LEVEL_PROGRESS, [404.36, 744.0, 215.28, 20.0]),
        ("health", hud::STAT_HEALTH, [404.36, 719.0, 107.64, 20.0]),
        ("energy", hud::STAT_ENERGY, [512.0, 719.0, 107.64, 20.0]),
        ("target", hud::TARGET, [399.36, 682.0, 225.28, 32.0]),
        ("monitor", hud::SKILL_MONITOR, [399.36, 637.0, 225.28, 40.0]),
        ("upkeep", hud::SKILL_UPKEEP, [399.36, 524.0, 225.28, 108.0]),
        ("party", party::WINDOW_KEY, [778.15, 15.0, 219.31, 492.15]),
        ("chat", chat::PREF_WINDOW, [20.0, 15.0, 604.64, 733.0]),
        ("compass", hud::COMPASS, [-25.6, 15.0, 256.0, 256.0]),
        ("tracker", hud::TASK_TRACKER, [0.0, 286.0, 275.0, 32.0]),
        (
            "progress",
            hud::MISSION_PROGRESS,
            [15.0, 286.0, 369.36, 48.0],
        ),
        ("talk 1", hud::NPC_DIALOGUE_1, [230.4, 63.0, 437.75, 110.0]),
        ("talk 2", hud::NPC_DIALOGUE_2, [340.4, 85.0, 437.75, 110.0]),
        ("mission", PARTY_MISSION, [430.08, 15.0, 163.84, 30.0]),
        ("effects", hud::EFFECTS, [207.0, 35.0, 551.15, 51.2]),
    ] {
        near(what, keyed(&p, key), want);
    }
    near(
        "cluster",
        p.cluster.expect("placed"),
        [639.64, 522.15, 369.36, 230.85],
    );
    near("weapons", p.weapons, [15.0, 602.95, 230.85, 57.71]);
    near("autorun", p.autorun, [15.0, 660.66, 46.17, 46.17]);
    near("labels", p.labels, [15.0, 706.83, 46.17, 46.17]);
    near("menu", p.menu, [230.4, 15.0, 48.0, 48.0]);
}

/// On a large screen the cluster stops at 3 inches and the compass at 2.25,
/// the party list is narrower outside an outpost, and without one the talk
/// and the effects reach to the right margin.
/// Catches a cap on the width, a cap that bends the shape, and pieces still
/// kept clear of a list that is not there.
#[test]
fn a_large_screen_caps_the_thumb_pieces() {
    let mut i = input();
    i.units_per_inch = 50.0;
    i.outpost = false;
    let p = place(&i);
    near(
        "cluster",
        p.cluster.expect("placed"),
        [769.0, 603.0, 240.0, 150.0],
    );
    near(
        "party",
        keyed(&p, party::WINDOW_KEY),
        [885.25, 15.0, 116.25, 573.0],
    );
    near(
        "compass",
        keyed(&p, hud::COMPASS),
        [-11.25, 15.0, 112.5, 112.5],
    );
    i.party = false;
    let p = place(&i);
    assert!(p.keyed.iter().all(|(k, _)| *k != party::WINDOW_KEY));
    near(
        "effects",
        keyed(&p, hud::EFFECTS),
        [207.0, 35.0, 782.0, 51.2],
    );
}

/// The thumb buttons, the column and the party list stay clear of each other
/// at the window shapes Eden is looked at in, a phone's among them.
/// Catches a group laid over another.
#[test]
fn the_groups_never_overlap() {
    for size in [
        [1280.0, 800.0],
        [800.0, 600.0],
        [2400.0, 1080.0],
        [640.0, 400.0],
    ] {
        for units_per_inch in [60.0, 96.0, 160.0] {
            let mut i = input();
            i.size = size;
            i.units_per_inch = units_per_inch;
            let p = place(&i);
            let groups = [
                p.cluster.expect("placed"),
                p.weapons,
                p.autorun,
                p.labels,
                keyed(&p, hud::SKILL_UPKEEP),
                keyed(&p, hud::STAT_HEALTH),
                keyed(&p, hud::STAT_ENERGY),
                keyed(&p, party::WINDOW_KEY),
            ];
            for (n, a) in groups.iter().enumerate() {
                for b in groups.iter().skip(n + 1) {
                    let apart = a.x + a.w <= b.x + 0.01
                        || b.x + b.w <= a.x + 0.01
                        || a.y + a.h <= b.y + 0.01
                        || b.y + b.h <= a.y + 0.01;
                    assert!(apart, "{size:?}: {a:?} over {b:?}");
                }
            }
        }
    }
}

/// The action cluster from a forms section: each slot and button stands
/// where the form says, one that reaches past the form's edge takes a press
/// there, a gutter takes the near misses, and the points between are the
/// world's. A section without one of its children is refused.
/// Catches a swapped control, sums from the wrong edge, a child cut at the
/// frame's edge, a cluster that swallows the whole corner.
#[test]
fn the_cluster_stands_on_its_form() {
    use super::thumbs::{ClusterForm, ThumbButton, ThumbPress, take_press};
    use crate::game::GameInput;
    use crate::game::skillbar::SkillBarUi;
    use crate::game::test_support::tree;
    use eden_client::skillbar::MapKind;
    use eden_client::ui_forms::UiForms;
    use eden_client::world::AgentId;
    use std::fmt::Write as _;

    let mut text = String::from("[GmMobileActionCluster]\nDefSize=400, 200\nScaleMode=contain\n");
    for i in 0..8 {
        writeln!(text, "Skill{}={}, 0, 20, 20", i + 1, 100 + i * 30).expect("a string");
    }
    text += "ActionButton=300, 100, 100, 100\nSelectLeft=-20, 150, 40, 40\n\
             SelectClosest=40, 150, 40, 40\nSelectRight=100, 150, 40, 40\n\
             TapGutter1=-20, 140, 170, 60\nTapGutter2=90, 0, 10, 10\n";
    assert!(
        ClusterForm::read(&UiForms::parse(text.as_bytes()).expect("parses")).is_none(),
        "the third gutter is missing"
    );
    text += "TapGutter3=90, 10, 10, 10\n";
    let form = ClusterForm::read(&UiForms::parse(text.as_bytes()).expect("parses")).expect("whole");
    assert!((form.aspect - 2.0).abs() < 1e-6);

    let mut t = tree([1600, 900]);
    // The form at twice its size from (100, 100).
    let at = form.outer(Rect::new(100.0, 100.0, 800.0, 400.0));
    near("outer", at, [60.0, 100.0, 840.0, 400.0]);
    let ui = SkillBarUi::open_cluster(&mut t, at, MapKind::Explorable, AgentId(1), form);
    let slot = |t: &crate::game::Tree, i: usize| t.abs_rect(ui.slots[i]).expect("placed");
    near("skill 1", slot(&t, 0), [300.0, 100.0, 40.0, 40.0]);
    near("skill 8", slot(&t, 7), [720.0, 100.0, 40.0, 40.0]);
    let cluster = ui.cluster().expect("a cluster");
    let button = |b: ThumbButton| cluster.buttons().find(|(_, k)| *k == b).expect("made").0;
    let left = button(ThumbButton::SelectPrevious);
    near(
        "select left",
        t.abs_rect(left).expect("placed"),
        [60.0, 400.0, 80.0, 80.0],
    );
    let action = button(ThumbButton::Action);
    near(
        "action",
        t.abs_rect(action).expect("placed"),
        [700.0, 300.0, 200.0, 200.0],
    );
    let k = t.scale().px_per_unit;
    let press = |t: &mut crate::game::Tree, p: [f32; 2], pressed| {
        let p = p.map(|v| v * k);
        t.input(GameInput::PointerMoved(p));
        t.input(GameInput::PointerButton {
            pos: p,
            primary: true,
            pressed,
        });
    };
    press(&mut t, [70.0, 440.0], true);
    assert_eq!(
        take_press(&mut t, left),
        Some((ThumbButton::SelectPrevious, ThumbPress::Down)),
        "past the form's edge"
    );
    press(&mut t, [70.0, 440.0], false);
    assert_eq!(
        take_press(&mut t, left),
        Some((ThumbButton::SelectPrevious, ThumbPress::Up { inside: true }))
    );
    assert_eq!(take_press(&mut t, left), None, "taken once");
    let under = |t: &crate::game::Tree, p| t.frame_under(p);
    assert!(under(&t, [160.0, 440.0]), "a gutter between two buttons");
    assert!(!under(&t, [500.0, 250.0]), "the world's");
}

/// Two taps in one frame are four halves, each read once and in order.
///
/// Fails with one slot for the presses instead of a queue.
#[test]
fn a_button_keeps_every_press_of_a_frame() {
    use super::thumbs::{ThumbButton, ThumbPress, open, take_press};
    use crate::game::GameInput;
    let mut t = crate::game::test_support::tree([1280, 800]);
    let root = t.root();
    let at = Rect::new(0.0, 0.0, 100.0, 100.0);
    let id = open(&mut t, root, at, ThumbButton::Action);
    let _ = t.input(GameInput::PointerMoved([20.0, 20.0]));
    for pressed in [true, false, true, false] {
        let _ = t.input(GameInput::PointerButton {
            pos: [20.0, 20.0],
            primary: true,
            pressed,
        });
    }
    let (down, up) = (ThumbPress::Down, ThumbPress::Up { inside: true });
    for half in [down, up, down, up] {
        assert_eq!(take_press(&mut t, id), Some((ThumbButton::Action, half)));
    }
    assert_eq!(take_press(&mut t, id), None);
}

/// The flag row is on the screen and clear of every placed piece but the
/// hint, with tiles of half an inch, at every interface size of the two
/// screens Eden is looked at on and of a phone.
///
/// Fails when the pieces are not asked (the compass) or the screen's edges are
/// not (a row below the screen).
#[test]
fn the_flag_row_is_clear_of_every_piece() {
    use super::flags::{grid, place_flags};
    for (device, ppp, least) in [
        ([1280.0, 800.0], 1.0, 0.48),
        ([2400.0, 1080.0], 1.0, 0.48),
        ([2400.0, 1080.0], 2.625, 0.48),
        ([800.0, 600.0], 1.0, 0.27),
    ] {
        for chrome in [0.9_f32, 1.0, 7.0 / 6.0, 4.0 / 3.0, 11.0 / 6.0, 13.0 / 6.0] {
            for (outpost, aspect) in [(false, 1.3), (true, 1.6), (false, 2.0)] {
                let mut i = input();
                i.size = device.map(|side: f32| side / chrome);
                i.units_per_inch = 96.0 * ppp / chrome;
                i.outpost = outpost;
                i.cluster_aspect = Some(aspect);
                let p = place(&i);
                let mut pieces: Vec<Rect> = p
                    .keyed
                    .iter()
                    .filter(|(key, _)| ![hud::HINT, chat::PREF_WINDOW].contains(key))
                    .map(|p| p.1)
                    .collect();
                pieces.extend([p.weapons, p.autorun, p.labels, p.menu]);
                pieces.extend(p.cluster);
                let margin = i.size[0] * MARGIN;
                let at = place_flags(i.size, i.units_per_inch, margin, &pieces, &[]);
                let what = format!("{device:?} {ppp} {chrome}: {at:?}");
                assert!(at.x >= margin && at.right() <= i.size[0] - margin, "{what}");
                assert!(
                    at.y >= margin && at.bottom() <= i.size[1] - margin,
                    "{what}"
                );
                for q in pieces {
                    let apart = at.right() <= q.x
                        || q.right() <= at.x
                        || at.bottom() <= q.y
                        || q.bottom() <= at.y;
                    assert!(apart, "{what} over {q:?}");
                }
                let (columns, side) = grid(at);
                assert!(side >= least * i.units_per_inch, "{what}: tiles of {side}");
                assert!(least < 0.3 || columns == 9, "{what}");
            }
        }
    }
    // A place for nobody: still on the screen.
    let full = [Rect::new(0.0, 0.0, 300.0, 200.0)];
    let at = place_flags([300.0, 200.0], 96.0, 5.0, &full, &[]);
    assert!(at.x >= 5.0 && at.right() <= 295.0 && at.y >= 5.0 && at.bottom() <= 195.0);
    assert_eq!(grid(at).0, 5);
}
