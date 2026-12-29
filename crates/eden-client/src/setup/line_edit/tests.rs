//! The launcher field's Win32 `EDIT` behaviour.

use super::{LineEdit, Motion};

#[test]
fn the_caret_moves_by_character_word_and_end() {
    let mut e = LineEdit::new("C:\\Games  Guild Wars");
    assert_eq!(e.caret(), 20);
    e.move_caret(Motion::WordLeft, false);
    assert_eq!(e.caret(), 16, "the start of `Wars`");
    e.move_caret(Motion::WordLeft, false);
    assert_eq!(e.caret(), 10, "over the spaces to `Guild`");
    e.move_caret(Motion::WordRight, false);
    assert_eq!(e.caret(), 16, "the next word's start");
    e.move_caret(Motion::Home, false);
    e.move_caret(Motion::Right, false);
    assert_eq!(e.caret(), 1);
    e.move_caret(Motion::Left, false);
    e.move_caret(Motion::Left, false);
    assert_eq!(e.caret(), 0, "stops at the start");
    e.move_caret(Motion::End, false);
    e.move_caret(Motion::Right, false);
    assert_eq!(e.caret(), 20, "stops at the end");
    assert_eq!(e.selection(), None);
}

#[test]
fn shift_selects_and_a_plain_move_collapses_to_the_near_edge() {
    let mut e = LineEdit::new("abc def");
    e.move_caret(Motion::Home, false);
    e.move_caret(Motion::Right, true);
    e.move_caret(Motion::Right, true);
    assert_eq!(e.selection(), Some((0, 2)));
    assert_eq!(e.selected(), "ab");
    e.move_caret(Motion::Left, false);
    assert_eq!(
        (e.caret(), e.selection()),
        (0, None),
        "Left goes to the start"
    );
    e.move_caret(Motion::End, true);
    assert_eq!(e.selected(), "abc def");
    e.move_caret(Motion::Right, false);
    assert_eq!((e.caret(), e.selection()), (7, None));
    e.select_all();
    assert_eq!(e.selection(), Some((0, 7)));
}

#[test]
fn typing_backspace_and_delete_replace_the_selection() {
    let mut e = LineEdit::new("hello world");
    e.click(6, false);
    e.click(11, true);
    e.insert("there");
    assert_eq!((e.text(), e.caret()), ("hello there", 11));
    e.move_caret(Motion::Home, false);
    e.delete();
    assert_eq!(e.text(), "ello there");
    e.backspace();
    assert_eq!(e.text(), "ello there", "nothing before the start");
    e.move_caret(Motion::End, false);
    e.backspace();
    assert_eq!(e.text(), "ello ther");
    e.delete();
    assert_eq!(e.text(), "ello ther", "nothing after the end");
    e.select_all();
    e.backspace();
    assert_eq!((e.text(), e.caret()), ("", 0));
}

#[test]
fn copy_and_cut_return_the_selection_and_paste_inserts() {
    let mut e = LineEdit::new("auth.invalid:6112");
    assert_eq!(e.copy(), None, "nothing selected");
    e.select_word(2);
    assert_eq!(e.selected(), "auth.invalid:6112", "no space: the whole run");
    let mut e = LineEdit::new("one two  three");
    e.select_word(5);
    assert_eq!(e.selected(), "two  ", "the word and the spaces after it");
    e.select_word(7);
    assert_eq!(e.selected(), "  ", "on spaces: the spaces");
    e.select_word(5);
    assert_eq!(e.cut().as_deref(), Some("two  "));
    assert_eq!((e.text(), e.caret()), ("one three", 4));
    e.move_caret(Motion::End, false);
    e.insert(" two");
    assert_eq!(e.text(), "one three two");
}

#[test]
fn undo_is_one_step_and_toggles() {
    let mut e = LineEdit::new("abc");
    e.insert("d");
    e.insert("e");
    assert_eq!(e.text(), "abcde");
    e.undo();
    assert_eq!(
        (e.text(), e.caret()),
        ("abc", 3),
        "the typing run is one step"
    );
    e.undo();
    assert_eq!((e.text(), e.caret()), ("abcde", 5), "a second undo redoes");
    e.backspace();
    e.move_caret(Motion::Home, false);
    e.insert("x");
    assert_eq!(e.text(), "xabcd");
    e.undo();
    assert_eq!(e.text(), "abcd", "moving the caret ended the erase step");
}

#[test]
fn multibyte_text_edits_by_character() {
    let mut e = LineEdit::new("Größe");
    e.move_caret(Motion::Left, true);
    e.move_caret(Motion::Left, true);
    assert_eq!(e.selected(), "ße");
    assert_eq!(e.before(3), "Grö");
    e.insert("ss");
    assert_eq!(e.text(), "Gröss");
}

#[test]
fn the_view_scrolls_to_keep_the_caret_visible() {
    let mut e = LineEdit::new("x");
    assert_eq!(e.keep_visible(50, 300, 100), 0, "in view: no scroll");
    assert_eq!(e.keep_visible(250, 300, 100), 150, "right of the view");
    assert_eq!(e.keep_visible(200, 300, 100), 150, "still in view");
    assert_eq!(e.keep_visible(120, 300, 100), 120, "left of the view");
    assert_eq!(e.keep_visible(20, 80, 100), 0, "the text now fits");
}
