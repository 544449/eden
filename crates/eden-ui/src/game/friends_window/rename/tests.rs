//! The rename dialog as the client builds and lays it out, headless. Names
//! are invented.

use super::{BUTTON_MIN_W, FIELD_W, RenameDialog, RenameNotify, code};
use crate::game::friends_window::Typed;
use crate::game::test_support::stepped_tree;
use crate::game::{KeyEvent, Modifiers, Notify, Tree, UiKey};
use eden_client::ui_strings::StringKey;

fn u(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

/// Types `s` into the focused edit; the dialog's answers to its notifies.
fn type_text(tree: &mut Tree, d: &mut RenameDialog, s: &str) -> Vec<RenameNotify> {
    let mut out = Vec::new();
    for ch in s.chars() {
        for n in tree.text(ch).notifies {
            out.push(d.notify(tree, n));
        }
    }
    out
}

/// Centred, modal, the client's children by code: OK disabled, the new
/// name focused, the error hidden; the fields at least 250 wide, the buttons
/// at least 110, side by side under them.
#[test]
fn the_dialog_opens_as_the_client_builds_it() {
    let mut tree = stepped_tree([1280, 800]);
    let d = RenameDialog::open(&mut tree, &u("Qz Acct"));
    for (c, id) in [
        (code::OK, d.ok),
        (code::CANCEL, d.cancel),
        (code::NEW, d.edit),
        (code::ERROR, d.error),
    ] {
        assert_eq!(tree.child(d.window, c), Some(id));
    }
    assert!(!tree.is_enabled(d.ok));
    assert!(!tree.visible(d.error));
    assert_eq!(tree.key_focus(), Some(d.edit));
    let rect = |id| tree.rect(id).expect("placed");
    assert!(rect(d.edit).w >= FIELD_W - 0.5, "{:?}", rect(d.edit));
    let current = tree.child(d.window, code::CURRENT).expect("built");
    assert!(rect(current).y < rect(d.edit).y, "current over new");
    assert!(rect(d.ok).w >= BUTTON_MIN_W - 0.5);
    assert!((rect(d.ok).y - rect(d.cancel).y).abs() < 0.5, "one row");
    assert!(rect(d.ok).x < rect(d.cancel).x, "OK left of Cancel");
    assert!(rect(d.edit).bottom() <= rect(d.ok).y + 0.5);
    let window = tree.abs_rect(d.window).expect("placed");
    let screen = tree.rect(tree.root()).expect("root");
    assert!(
        (window.x * 2.0 + window.w - screen.w).abs() <= 1.0,
        "centred"
    );
}

/// A valid name enables OK; a refused unit (a Hebrew letter) disables it and asks for the
/// error once; a valid text hides the error. OK reports the typed name; Escape is Cancel.
#[test]
fn typing_gates_ok_and_the_error_as_the_client_does() {
    let mut tree = stepped_tree([1280, 800]);
    let mut d = RenameDialog::open(&mut tree, &u("Qz Acct"));
    type_text(&mut tree, &mut d, "Qz");
    assert!(tree.is_enabled(d.ok));
    let answers = type_text(&mut tree, &mut d, "\u{5d0}");
    assert!(!tree.is_enabled(d.ok), "a marked unit disables OK");
    assert_eq!(answers, [RenameNotify::Invalid(Typed(u("Qz\u{5d0}")))]);
    d.show_error(
        &mut tree,
        Some(StringKey::Id(eden_client::friends::rename::INVALID_TEXT)),
    );
    assert!(tree.visible(d.error));
    let rect = |tree: &Tree, id| tree.rect(id).expect("placed");
    assert!(
        rect(&tree, d.edit).bottom() <= rect(&tree, d.error).y + 0.5
            && rect(&tree, d.error).bottom() <= rect(&tree, d.ok).y + 0.5,
        "the error row between the fields and the buttons"
    );
    // Still invalid: the shown error stays, nothing new is asked.
    assert_eq!(type_text(&mut tree, &mut d, "x"), [RenameNotify::Consumed]);
    let back = tree.key(KeyEvent {
        key: UiKey::Backspace,
        pressed: true,
        repeat: false,
        mods: Modifiers::default(),
    });
    let _ = back
        .notifies
        .into_iter()
        .map(|n| d.notify(&mut tree, n))
        .count();
    let back = tree.key(KeyEvent {
        key: UiKey::Backspace,
        pressed: true,
        repeat: false,
        mods: Modifiers::default(),
    });
    let _ = back
        .notifies
        .into_iter()
        .map(|n| d.notify(&mut tree, n))
        .count();
    assert!(!tree.visible(d.error), "valid again: hidden");
    assert!(tree.is_enabled(d.ok));
    assert_eq!(
        d.notify(&mut tree, Notify::Activated(d.ok)),
        RenameNotify::Rename(Typed(u("Qz")))
    );
    d.sent(&mut tree);
    assert!(!tree.is_enabled(d.edit) && !tree.is_enabled(d.cancel));
    d.refused(&mut tree);
    assert!(tree.is_enabled(d.edit) && tree.is_enabled(d.cancel));
    let esc: Vec<RenameNotify> = tree
        .key(KeyEvent {
            key: UiKey::Escape,
            pressed: true,
            repeat: false,
            mods: Modifiers::default(),
        })
        .notifies
        .into_iter()
        .map(|n| d.notify(&mut tree, n))
        .collect();
    assert_eq!(esc, [RenameNotify::Cancel]);
    let window = d.window;
    d.close(&mut tree);
    assert!(tree.rect(window).is_none());
}
