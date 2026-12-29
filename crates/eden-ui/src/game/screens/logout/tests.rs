//! The logout dialog as the client builds and lays it out, headless.

use super::{BUTTON_MIN_W, DIALOG_CODE, LogoutChoice, LogoutDialog, PROMPT_MARGIN, code};
use crate::game::{
    KeyEvent, Modifiers, Notify, Resources, ScaleInputs, Tree, UiKey, UiScale, UiScaleLevel,
};

fn res() -> Resources {
    crate::game::test_support::stepped_resources()
}

fn key(key: UiKey) -> KeyEvent {
    KeyEvent {
        key,
        pressed: true,
        repeat: false,
        mods: Modifiers::default(),
    }
}

/// After the game window is resized the dialog is centred on the new
/// screen. Fails if only a new prompt measure moves it: it keeps its old
/// offset, off centre or past the edge.
#[test]
#[allow(clippy::float_cmp, reason = "whole frame units, exact")]
fn the_dialog_is_centred_again_after_a_resize() {
    let mut res = res();
    let mut tree = crate::game::test_support::stepped_tree([1280, 800]);
    let mut d = LogoutDialog::open(&mut tree, &mut res, true);
    d.relayout(&mut tree, &mut res);
    tree.set_scale(UiScale::new(
        ScaleInputs::desktop(UiScaleLevel::Normal),
        &res.heights(0),
        [900, 600],
    ));
    d.relayout(&mut tree, &mut res);
    let screen = tree.rect(tree.root()).expect("the root");
    let r = tree.rect(d.window).expect("the dialog");
    assert_eq!(r.x, ((screen.w - r.w) * 0.5).trunc(), "{r:?} on {screen:?}");
    assert_eq!(r.y, ((screen.h - r.h) * 0.5).trunc(), "{r:?} on {screen:?}");
}

/// In the world: a centred dialog with the prompt and three buttons
/// stacked under it in the client's order, each filling the width and at
/// least 150 wide.
#[test]
fn in_the_world_the_dialog_has_three_stacked_buttons() {
    let mut res = res();
    let mut tree = crate::game::test_support::stepped_tree([1280, 800]);
    let d = LogoutDialog::open(&mut tree, &mut res, true);
    assert_eq!(tree.child(tree.root(), DIALOG_CODE), Some(d.window));
    let rect = |id| tree.rect(id).expect("placed");
    let buttons = [
        d.return_to_game,
        d.character_select.expect("in the world"),
        d.log_out,
    ];
    for pair in buttons.windows(2) {
        assert!(rect(pair[0]).y < rect(pair[1]).y, "stacked top to bottom");
    }
    for b in buttons {
        assert!(rect(b).w >= BUTTON_MIN_W, "{:?}", rect(b));
        assert!(
            (rect(b).w - rect(buttons[0]).w).abs() < 0.5,
            "each fills the width"
        );
    }
    let prompt = rect(d.prompt);
    assert!(prompt.y + prompt.h + PROMPT_MARGIN <= rect(d.return_to_game).y + 0.5);
    assert_eq!(
        tree.code(d.character_select.expect("built")),
        Some(code::CHARACTER_SELECT)
    );
    let window = tree.abs_rect(d.window).expect("placed");
    let screen = tree.rect(tree.root()).expect("root");
    assert!(
        (window.x * 2.0 + window.w - screen.w).abs() <= 1.0,
        "centred"
    );
}

/// Outside the world there is no Character Select.
#[test]
fn outside_the_world_there_is_no_character_select() {
    let mut res = res();
    let mut tree = crate::game::test_support::stepped_tree([1280, 800]);
    let d = LogoutDialog::open(&mut tree, &mut res, false);
    assert_eq!(d.character_select, None);
    assert_eq!(tree.child(d.window, code::CHARACTER_SELECT), None);
}

/// A click on each button is its choice;
/// Escape is Return To Game, Enter is Log Out.
#[test]
fn clicks_escape_and_enter_choose_as_the_client_does() {
    let mut res = res();
    let mut tree = crate::game::test_support::stepped_tree([1280, 800]);
    let d = LogoutDialog::open(&mut tree, &mut res, true);
    assert_eq!(
        d.choice(Notify::Activated(d.return_to_game)),
        Some(LogoutChoice::ReturnToGame)
    );
    assert_eq!(
        d.choice(Notify::Activated(d.character_select.expect("built"))),
        Some(LogoutChoice::CharacterSelect)
    );
    assert_eq!(
        d.choice(Notify::Activated(d.log_out)),
        Some(LogoutChoice::LogOut)
    );
    assert_eq!(d.choice(Notify::Activated(d.prompt)), None);

    let choices = |tree: &mut Tree, k| -> Vec<LogoutChoice> {
        tree.key(key(k))
            .notifies
            .into_iter()
            .filter_map(|n| d.choice(n))
            .collect()
    };
    assert_eq!(
        choices(&mut tree, UiKey::Escape),
        [LogoutChoice::ReturnToGame]
    );
    assert_eq!(choices(&mut tree, UiKey::Enter), [LogoutChoice::LogOut]);
}

/// Closing removes every frame of it.
#[test]
fn closing_removes_the_dialog() {
    let mut res = res();
    let mut tree = crate::game::test_support::stepped_tree([1280, 800]);
    let d = LogoutDialog::open(&mut tree, &mut res, true);
    let log_out = d.log_out;
    d.close(&mut tree);
    assert_eq!(tree.child(tree.root(), DIALOG_CODE), None);
    assert!(tree.rect(log_out).is_none());
    assert_eq!(tree.modal(), None, "no modal left");
}

/// The dialog is modal: while it is up the game-UI
/// layer takes every click, the world's included, and nothing beneath it
/// is reached.
#[test]
fn the_dialog_is_modal() {
    let mut res = res();
    let mut tree = crate::game::test_support::stepped_tree([1280, 800]);
    assert!(!tree.wants_pointer([1.0, 1.0]), "nothing up yet");
    let d = LogoutDialog::open(&mut tree, &mut res, true);
    assert_eq!(tree.modal(), Some(d.window));
    assert!(
        tree.wants_pointer([1.0, 1.0]),
        "a corner far from the dialog"
    );
}
