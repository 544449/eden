use std::sync::Arc;

use eden_client::ui_strings::StringKey;
use eden_client::{CharacterCard, CharacterName, PregameCharacters};

use super::{RerollWindow, name_order};
use crate::game::{Notify, Tree};

/// Invented names, out of name order.
fn roster() -> PregameCharacters {
    let mut r = PregameCharacters::from_login(0, 0, Vec::new());
    for name in ["Synthetic Zulu", "Synthetic Alpha", "Synthetic Mike"] {
        r.push(CharacterCard {
            name: CharacterName::new(name.to_owned()),
            error: 0,
            last_outpost: 449,
            campaign: 1,
            level: 20,
            is_pvp: false,
            helm_shown: true,
            has_guild: false,
            primary_profession: 1,
            secondary_profession: 0,
            appearance_word: 0,
            worn: Vec::new(),
            dye: Vec::new(),
            beta_modes: eden_client::qol::beta_modes::BetaModes::NONE,
        });
    }
    r
}

fn tree() -> Tree {
    crate::game::test_support::stepped_tree([1280, 800])
}

fn open(
    t: &mut Tree,
    roster: Option<(Arc<PregameCharacters>, Option<usize>)>,
    switches: [bool; 3],
) -> RerollWindow {
    let hints = [StringKey::Id(1), StringKey::Id(2)];
    RerollWindow::open(t, "Reroll", hints, roster, switches)
}

/// `Draw` 569–599: one button per character in name order, the playing one
/// disabled; a click is that character's roster index; a notify that is not
/// a button's is not the window's. Without a list: no buttons.
///
/// Fails when the buttons are in roster order (no `name_order`).
#[test]
fn every_character_is_a_button_in_name_order_the_current_one_disabled() {
    let mut t = tree();
    let roster = Arc::new(roster());
    let cards = roster.characters();
    let w = open(
        &mut t,
        Some((Arc::clone(&roster), Some(1))),
        [true, true, false],
    );
    let slots: Vec<usize> = w.buttons().iter().map(|&(_, s)| s).collect();
    assert_eq!(slots, [1, 2, 0], "Alpha, Mike, Zulu");
    assert_eq!(name_order(&roster), [1, 2, 0]);
    assert_eq!(cards.len(), 3);
    for &(id, slot) in w.buttons() {
        assert_eq!(t.is_enabled(id), slot != 1, "slot {slot}");
        assert_eq!(w.on_notify(Notify::Activated(id)), Some(slot));
    }
    assert_eq!(w.on_notify(Notify::Activated(w.window)), None);
    w.close(&mut t);

    let empty = open(&mut t, None, [true, true, false]);
    assert!(empty.buttons().is_empty(), "no roster, no buttons");
}

/// The grip sizes it and the two columns share the new width.
/// Fails with `resizable: [false, false]` or without `relayout`.
#[test]
fn its_grip_sizes_it_and_the_columns_follow() {
    let mut t = tree();
    let roster = Arc::new(roster());
    let w = open(&mut t, Some((roster, None)), [true, true, false]);
    let [a, b] = [w.buttons()[0].0, w.buttons()[1].0].map(|id| t.rect(id).unwrap_or_default());
    let [before, after] = crate::game::toolbox::drag_grip(&mut t, w.window, [100.0, 0.0]);
    assert!((after.w - before.w - 100.0).abs() < 1e-3, "{after:?}");
    w.relayout(&mut t);
    let [a2, b2] = [w.buttons()[0].0, w.buttons()[1].0].map(|id| t.rect(id).unwrap_or_default());
    assert!((a2.w - a.w - 50.0).abs() < 1e-3, "{a2:?}");
    assert!((b2.x - b.x - 50.0).abs() < 1e-3, "{b2:?}");
    assert!((a2.x - a.x).abs() < 1e-3);
}

///The button rows' drawn bodies are
/// the form gap apart (the rects overlap by the art's clear rows), and a
/// click on the lower body still reaches its button. Fails with the shared form
/// gap between the rects.
#[test]
fn button_rows_are_a_gap_apart_as_drawn() {
    let mut t = tree();
    let roster = Arc::new(roster());
    let w = open(
        &mut t,
        Some((Arc::clone(&roster), None)),
        [true, true, false],
    );
    let ids: Vec<_> = w.buttons().iter().map(|&(id, _)| id).collect();
    let (upper, lower) = (ids[0], ids[2]);
    let body = |t: &Tree, id| crate::game::toolbox::button_body(t.abs_rect(id).expect("placed"));
    let (a, b) = (body(&t, upper), body(&t, lower));
    assert!((b.y - a.bottom() - super::GAP).abs() < 1e-3, "{a:?} {b:?}");
    let at = [b.x + 4.0, b.y + 1.0];
    let hit = t.hit_path(at);
    assert!(hit.contains(&lower) && !hit.contains(&upper), "{hit:?}");
}

///`fit_hint`
/// widens the window until its hint fits one line (GWToolbox's
/// `ImGui::Text`), its least width too. Fails when `fit_hint` is a no-op.
#[test]
fn the_hint_fits_one_line() {
    use eden_client::ui_art::RichText;
    let mut t = tree();
    let mut res = crate::game::test_support::resources();
    crate::game::test_support::insert_ascii_faces(&mut res);
    let hint = StringKey::Id(1);
    let strings = res.strings();
    let _ = strings.get(hint);
    let text = "Click on a character name to switch to that character (a longer translation).";
    crate::game::test_support::land(strings, hint, RichText::plain(text));
    let roster = Arc::new(roster());
    let w = open(&mut t, Some((roster, None)), [true, true, false]);
    let before = t.rect(w.window).unwrap().w;
    for _ in 0..3 {
        w.fit_hint(&mut t, &mut res);
    }
    let after = t.rect(w.window).unwrap().w;
    assert!(after > before, "{before} -> {after}");
    assert!(
        (t.resize_min(w.window)[0] - after).abs() < 0.5,
        "the least width follows"
    );
    w.close(&mut t);
}

/// (`Draw` 561-563): with a character list, the
/// three boxes stand under the hint and above the buttons in GWToolbox's
/// order, showing the prefs; a click on one names it and its state;
/// without a list there are none. Fails when no boxes are added.
#[test]
fn the_three_boxes_stand_above_the_buttons() {
    use super::SWITCHES;
    let mut t = tree();
    let roster = Arc::new(roster());
    let w = open(&mut t, Some((roster, None)), [true, false, true]);
    assert_eq!(w.checks.len(), SWITCHES.len());
    let first_button = w.buttons()[0].0;
    let button_y = t.rect(first_button).unwrap().y;
    let mut last_y = f32::NEG_INFINITY;
    for (i, &id) in w.checks.iter().enumerate() {
        let r = t.rect(id).unwrap();
        assert!(
            r.y > last_y && r.bottom() <= button_y + 1e-3,
            "box {i}: {r:?}"
        );
        last_y = r.y;
        let on = t
            .control_mut::<crate::game::widgets::check_box::CheckBox>(id)
            .map(|c| c.checked());
        assert_eq!(on, Some(i != 1), "box {i} shows its pref");
        assert_eq!(w.switched(Notify::CheckedOff(id)), Some((i, false)));
    }
    assert_eq!(w.switched(Notify::Activated(first_button)), None);
    w.set_switches(&mut t, [false; 3]);
    assert!(w.checks.iter().all(|&id| {
        t.control_mut::<crate::game::widgets::check_box::CheckBox>(id)
            .is_some_and(|c| !c.checked())
    }));
    w.close(&mut t);
    let empty = open(&mut t, None, [true; 3]);
    assert!(empty.checks.is_empty(), "no list, no boxes");
}
