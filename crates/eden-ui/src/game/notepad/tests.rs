use eden_client::qol::notepad::Notes;

use super::{MAX_UNITS, NotepadWindow, TAB_H};
use crate::game::widgets::edit_box::EditBox;
use crate::game::widgets::tab_strip::{TabStrip, TabStripEvent};
use crate::game::{Notify, ScaleInputs, Tree, UiScale, UiScaleLevel};

fn tree_at(level: UiScaleLevel) -> Tree {
    let heights = crate::game::test_support::stepped_heights();
    Tree::new(UiScale::new(
        ScaleInputs::desktop(level),
        &heights,
        [1280, 800],
    ))
}

fn tree() -> Tree {
    tree_at(UiScaleLevel::Normal)
}

/// Two tabs, the first holding `text`.
fn two(text: &str) -> Notes {
    let mut n = Notes::default();
    n.add("", None);
    n.add("Second", None);
    n.tabs[0].text = text.encode_utf16().collect();
    n
}

fn units(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

fn strip_click(t: &mut Tree, w: &mut NotepadWindow, ev: TabStripEvent) {
    if let Some(s) = t.control_mut::<TabStrip>(w.strip) {
        s.push_event(ev);
    }
    w.frame(t);
}

fn type_note(t: &mut Tree, w: &NotepadWindow, text: &str) {
    if let Some(e) = t.control_mut::<EditBox>(w.edit) {
        let _ = e.set_text(&units(text));
    }
}

/// Catches the notepad opening past a small screen's right or bottom edge (its
/// default place is fixed).
#[test]
fn the_notepad_opens_on_a_small_screen() {
    let mut t = tree_at(UiScaleLevel::Level4);
    let w = NotepadWindow::open(&mut t, "Notepad", Notes::default(), 0);
    let r = t.rect(w.window).expect("window");
    let screen = t.scale().screen;
    assert!(
        r.x >= 0.0 && r.right() <= screen[0] + 0.01,
        "{r:?} {screen:?}"
    );
    assert!(
        r.y >= 0.0 && r.bottom() <= screen[1] + 0.01,
        "{r:?} {screen:?}"
    );
}

/// The window opens with its text under the strip and closes; the text is
/// bounded by GWToolbox's buffer; no tabs open as GWToolbox's "Note 1".
#[test]
fn the_notepad_holds_its_text_up_to_the_bound() {
    let mut t = tree();
    let mut w = NotepadWindow::open(&mut t, "Notepad", two("a note"), 0);
    assert_eq!(w.notes(&mut t).tabs[0].text, units("a note"));
    assert_eq!(
        t.rect(w.edit).map(|r| r.y),
        t.rect(w.strip).map(|r| r.y + TAB_H)
    );
    assert!(!w.take_closed(&mut t));
    w.close(&mut t);
    let mut long = Notes::default();
    long.add("", None);
    long.tabs[0].text = vec![u16::from(b'x'); MAX_UNITS + 10];
    let mut w = NotepadWindow::open(&mut t, "Notepad", long, 0);
    assert_eq!(w.notes(&mut t).tabs[0].text.len(), MAX_UNITS);
    w.close(&mut t);
    let mut w = NotepadWindow::open(&mut t, "Notepad", Notes::default(), 0);
    assert_eq!(w.notes(&mut t).tabs[0].name, "Note 1");
}

/// Catches a tab switch losing a note, `+` not selecting its new tab, a drag
/// not carrying the note, or a close skipping the confirm or deleting the wrong
/// tab.
#[test]
#[allow(clippy::assert_is_empty, reason = "test fixtures")]
fn tabs_switch_add_move_and_close_as_gwtoolbox() {
    let mut t = tree();
    let mut w = NotepadWindow::open(&mut t, "Notepad", two("first"), 0);
    type_note(&mut t, &w, "first, typed");
    strip_click(&mut t, &mut w, TabStripEvent::Select(1));
    assert_eq!(w.active(), 1);
    type_note(&mut t, &w, "second");
    strip_click(&mut t, &mut w, TabStripEvent::Add);
    assert_eq!(
        (w.active(), w.notes(&mut t).tabs[2].name.as_str()),
        (2, "Note 3")
    );
    assert!(w.notes(&mut t).tabs[2].text.is_empty());
    strip_click(&mut t, &mut w, TabStripEvent::Select(0));
    strip_click(&mut t, &mut w, TabStripEvent::Move { from: 0, to: 2 });
    let order: Vec<u32> = w.notes(&mut t).tabs.iter().map(|tab| tab.id).collect();
    assert_eq!((order, w.active()), (vec![1, 2, 0], 2));
    assert_eq!(w.notes(&mut t).tabs[2].text, units("first, typed"));
    strip_click(&mut t, &mut w, TabStripEvent::Close(0));
    assert!(w.confirm.is_some(), "Close asks first");
    assert!(w.take_deleted().is_empty());
    w.delete(&mut t, 1);
    assert_eq!(w.take_deleted(), [1]);
    assert_eq!(w.active(), 1, "the shown tab stays shown");
    assert_eq!(w.notes(&mut t).tabs[1].text, units("first, typed"));
    w.close(&mut t);
}

/// Catches the rename box not taking the focus, Enter not renaming, an empty
/// name taking, or the box surviving its focus loss.
#[test]
fn the_rename_box_keeps_a_name_on_enter_and_ends_on_focus_loss() {
    let mut t = tree();
    let mut w = NotepadWindow::open(&mut t, "Notepad", two(""), 0);
    w.rename_active(&mut t);
    let field = w.rename.as_ref().and_then(|r| r.field).expect("the box");
    assert_eq!(t.key_focus(), Some(field));
    assert!(t.rect(w.edit).map(|r| r.y) > t.rect(field).map(|r| r.y));
    if let Some(e) = t.control_mut::<EditBox>(field) {
        let _ = e.set_text(&units("Runs"));
    }
    assert!(w.on_notify(&mut t, Notify::Activated(field)));
    assert_eq!(w.notes(&mut t).tabs[0].name, "Runs");
    assert!(w.rename.is_none());
    w.rename_active(&mut t);
    let field = w.rename.as_ref().and_then(|r| r.field).expect("the box");
    if let Some(e) = t.control_mut::<EditBox>(field) {
        let _ = e.set_text(&[]);
    }
    assert!(w.on_notify(&mut t, Notify::Activated(field)));
    assert_eq!(
        w.notes(&mut t).tabs[0].name,
        "Runs",
        "an empty name is not kept"
    );
    w.rename_active(&mut t);
    w.frame(&mut t);
    t.set_key_focus(None);
    w.frame(&mut t);
    assert!(w.rename.is_none(), "leaving the box cancels it");
}
