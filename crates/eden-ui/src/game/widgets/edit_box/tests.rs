use std::sync::Arc;

use super::*;
use crate::game::test_support::unit_scale as scale;
use crate::game::{FrameId, FrameSpec, Modifiers, Tree, UiImage, UiScale};

thread_local! {
    /// Per dropped [`Units`] on this test's thread: its allocation's
    /// length and whether every unit was zero after the wipe.
    static DROPS: RefCell<Vec<(usize, bool)>> = const { RefCell::new(Vec::new()) };
}

pub(super) fn note_drop(store: &[u16]) {
    let zero = store.iter().all(|&u| u == 0);
    DROPS.with(|d| d.borrow_mut().push((store.len(), zero)));
}

/// The multi-line wrap: greedy at spaces over the caret stops, a line
/// holding the units from its start; the caret's row by its index.
#[test]
fn multi_line_wraps_after_the_last_fitting_space() {
    let mut e = EditBox::new();
    e.set_multi_line(true);
    let text: Vec<u16> = "aa bb cc".encode_utf16().collect();
    assert!(e.set_text(&text));
    // Ten units per character.
    let stops: Vec<(usize, Unit)> = (0..=text.len())
        .map(|i| (i, Unit::from(u16::try_from(i).unwrap_or(0)) * 10.0))
        .collect();
    *e.stops.borrow_mut() = (e.generation, stops);
    let starts = e.wrap(&text, 35.0);
    assert_eq!(starts, vec![0, 3, 6]);
    assert_eq!(EditBox::line_of(&starts, 4), (1, 3));
    assert_eq!(EditBox::line_of(&starts, 6), (2, 6));
    // A word wider than the line breaks at a character.
    let long: Vec<u16> = "abcdef".encode_utf16().collect();
    assert_eq!(e.wrap(&long, 35.0), vec![0, 3, 6]);
}

/// A multi-line box holding `text`, laid out once ([`relayout`]).
fn multi(text: &str, rows: u16) -> EditBox {
    let mut e = EditBox::new();
    e.set_multi_line(true);
    let units: Vec<u16> = text.encode_utf16().collect();
    assert!(e.set_text(&units));
    relayout(&e, rows);
    e
}

/// The draw's layout over synthetic stops (ten units a character): 35
/// wide, so "aa bb cc" wraps three units a line, `rows` lines of 10
/// tall in view. Run between keys, as a frame is drawn between the
/// client's key messages.
fn relayout(e: &EditBox, rows: u16) {
    let stops: Vec<(usize, Unit)> = (0..=e.buf.len())
        .map(|i| (i, Unit::from(u16::try_from(i).unwrap_or(0)) * 10.0))
        .collect();
    *e.stops.borrow_mut() = (e.generation, stops);
    let display = e.buf.to_vec();
    e.layout_multi(&display, 35.0, Unit::from(rows) * 10.0, 10.0);
}

fn top_of(e: &EditBox) -> usize {
    e.top.get()
}

/// The multiline edit's set text zeroes the caret and the displayed
/// ranges: a long MOTD shows from its first line. Catches the single-line box's
/// caret at the end, which a later key would scroll to the last page.
#[test]
fn multi_line_set_text_shows_the_start_with_the_caret_at_0() {
    let mut e = multi("aa bb cc dd ee ff", 3);
    assert_eq!((e.caret, e.anchor, top_of(&e)), (0, 0, 0));
    // A box scrolled down keeps no stale view across a new text.
    e.top.set(2);
    assert!(e.set_text(&"gg hh ii jj".encode_utf16().collect::<Vec<_>>()));
    assert_eq!((e.caret, top_of(&e)), (0, 0));
}

/// Up / Down: the adjacent line at the remembered x, which a short line between
/// does not shorten; a caret just past the view scrolls it one line. Catches
/// the single-line box's no-move, the x re-taken from the short line ("cc" col
/// 1 instead of 2), and a scroll by more than a line. The cap at a wrapping
/// line's last unit is assumed.
#[test]
fn multi_line_up_down_keep_the_x_and_scroll_one_line() {
    // Lines: "aa " 0..3, "b " 3..5, "cc " 5..8, "dd " 8..11, "ee" 11..13.
    let mut e = multi("aa b cc dd ee", 2);
    assert_eq!(e.lines.borrow().starts, vec![0, 3, 5, 8, 11]);
    press(&mut e, UiKey::Right, false, false);
    press(&mut e, UiKey::Right, false, false);
    relayout(&e, 2); // the x of index 2: 20
    assert!(matches!(
        press(&mut e, UiKey::Down, false, false),
        KeyOutcome::Consumed(None)
    ));
    assert_eq!(e.caret, 4, "\"b \": capped before its break");
    relayout(&e, 2);
    press(&mut e, UiKey::Down, false, false);
    assert_eq!(e.caret, 7, "\"cc \" at x 20, not at \"b\"'s 10");
    assert_eq!(top_of(&e), 1, "line 2 was just below the view");
    relayout(&e, 2);
    press(&mut e, UiKey::Up, false, false);
    assert_eq!((e.caret, top_of(&e)), (4, 1));
    relayout(&e, 2);
    press(&mut e, UiKey::Up, false, false);
    assert_eq!((e.caret, top_of(&e)), (2, 0), "line 0 just above");
    // Shift keeps the anchor.
    relayout(&e, 2);
    press(&mut e, UiKey::Down, false, true);
    assert_eq!((e.anchor, e.caret), (2, 4));
}

/// Home / End: the caret's line's start and end (the next line's start); with
/// Ctrl the text's, and the view stays. Catches the single-line box's
/// whole-text Home / End and a Ctrl+End that scrolls.
#[test]
fn multi_line_home_end_are_the_lines_and_ctrl_the_texts() {
    let mut e = multi("aa bb cc dd ee ff", 3);
    press(&mut e, UiKey::Down, false, false);
    assert_eq!(e.caret, 3);
    relayout(&e, 3);
    press(&mut e, UiKey::End, false, false);
    assert_eq!(e.caret, 6);
    press(&mut e, UiKey::Home, false, false);
    assert_eq!(e.caret, 3);
    relayout(&e, 3);
    press(&mut e, UiKey::End, true, false);
    assert_eq!((e.caret, top_of(&e)), (17, 0));
    press(&mut e, UiKey::Home, true, false);
    assert_eq!(e.caret, 0);
    // End's caret is the next line's start, which the next layout
    // takes as the caret's line; End remembers the full width, so Down
    // lands at the end of the line after.
    relayout(&e, 3);
    press(&mut e, UiKey::End, false, false);
    assert_eq!(e.caret, 3);
    relayout(&e, 3);
    press(&mut e, UiKey::Down, false, false);
    assert_eq!(e.caret, 8, "\"cc \": its last unit before the break");
}

/// `PageUp` / `PageDown`: the view a page on, the caret to its first line; on
/// the last page `PageDown` sends the caret to the view's first line, and with
/// all text shown, to 0; `PageUp` at 0 does nothing. Catches a page key that
/// leaves the caret or moves the view by a line. The client's ranges carry a
/// `+1` on their start that Eden does not reproduce.
#[test]
fn multi_line_page_keys_move_a_page_and_the_caret_to_its_first_line() {
    let mut e = multi("aa bb cc dd ee ff gg", 3);
    press(&mut e, UiKey::PageDown, false, false);
    assert_eq!((top_of(&e), e.caret), (3, 9));
    relayout(&e, 3);
    press(&mut e, UiKey::PageDown, false, false);
    assert_eq!(e.caret, 18);
    relayout(&e, 3);
    assert_eq!(top_of(&e), 4, "clamped: the last page is full");
    press(&mut e, UiKey::PageDown, false, false);
    assert_eq!(
        (top_of(&e), e.caret),
        (4, 12),
        "the last page: its first line"
    );
    press(&mut e, UiKey::PageUp, false, false);
    assert_eq!((top_of(&e), e.caret), (1, 3));
    relayout(&e, 3);
    press(&mut e, UiKey::PageUp, false, false);
    assert_eq!((top_of(&e), e.caret), (0, 0));
    assert!(matches!(
        press(&mut e, UiKey::PageUp, false, false),
        KeyOutcome::Consumed(None)
    ));
    assert_eq!(e.caret, 0);
    let mut short = multi("aa bb", 3);
    press(&mut short, UiKey::End, true, false);
    press(&mut short, UiKey::PageDown, false, false);
    assert_eq!(short.caret, 0, "every line shown: the page is the text");
}

/// A base key that takes the caret out of view: one line just below scrolls one
/// line, anywhere else re-centres. The wheel moves the view a line per detent
/// event, not the caret, and a single-line box leaves it to its parent. Catches
/// a caret left out of view, a minimal scroll where the client re-centres, and
/// a wheel that moves the caret.
#[test]
fn multi_line_follow_and_wheel_move_the_view() {
    let sc = scale();
    let v = view(&sc, true);
    // Lines 0..8 of three units, three in view.
    let mut e = multi("aa bb cc dd ee ff gg hh ii", 3);
    for _ in 0..8 {
        press(&mut e, UiKey::Right, false, false);
    }
    relayout(&e, 3);
    assert_eq!((e.caret, top_of(&e)), (8, 0));
    press(&mut e, UiKey::Right, false, false);
    assert_eq!((e.caret, top_of(&e)), (9, 1), "just below: one line");
    relayout(&e, 3);
    assert!(e.wheel(&v, -1.0));
    assert!(e.wheel(&v, -1.0));
    assert!(e.wheel(&v, -1.0));
    relayout(&e, 3);
    assert_eq!((e.caret, top_of(&e)), (9, 4), "the wheel leaves the caret");
    for _ in 0..9 {
        assert!(e.wheel(&v, -1.0));
    }
    relayout(&e, 3);
    assert_eq!(top_of(&e), 6, "the last page is full");
    assert!(e.wheel(&v, 1.0));
    assert_eq!(top_of(&e), 5);
    // The caret is above the view (5..=7): Left re-centres on line 2.
    relayout(&e, 3);
    press(&mut e, UiKey::Left, false, false);
    assert_eq!((e.caret, top_of(&e)), (8, 1), "line 2 centred");
    let mut single = EditBox::new();
    assert!(!single.wheel(&v, -1.0));
}

/// Enter and Escape on the multi-line box notify its parent; Eden stores no
/// newline. Catches the single-line box's Enter that goes on to a default
/// button, and a newline typed as a space.
#[test]
fn multi_line_enter_and_escape_notify_the_parent() {
    let mut e = multi("aa", 3);
    assert_eq!(
        press(&mut e, UiKey::Enter, false, false),
        KeyOutcome::Consumed(Some(Notify::Activated(FrameId(1))))
    );
    assert_eq!(
        press(&mut e, UiKey::Escape, false, false),
        KeyOutcome::Consumed(Some(Notify::EditEscape(FrameId(1))))
    );
    assert_eq!(content(&e), "aa");
}

/// A box with line breaks (the bug report's note): Enter types a newline
/// at the caret, kept in the text and a pasted one too; the wrap starts a
/// line after it; End stops before it. A plain multi-line box is as above.
#[test]
fn line_breaks_enter_types_a_newline_that_ends_its_line() {
    let mut e = multi("a", 3);
    e.set_line_breaks(true);
    press(&mut e, UiKey::End, true, false);
    assert_eq!(
        press(&mut e, UiKey::Enter, false, false),
        KeyOutcome::Consumed(Some(Notify::EditChanged(FrameId(1))))
    );
    for c in "b".encode_utf16() {
        assert!(e.insert(&[c]));
    }
    assert!(e.insert(&"\nc".encode_utf16().collect::<Vec<_>>()));
    assert_eq!(content(&e), "a\nb\nc");
    relayout(&e, 3);
    assert_eq!(e.lines.borrow().starts, vec![0, 2, 4]);
    // From the first line's start, End stops before its break.
    press(&mut e, UiKey::Home, true, false);
    relayout(&e, 3);
    press(&mut e, UiKey::End, false, false);
    assert_eq!(e.caret, 1);
}

fn take_drops() -> Vec<(usize, bool)> {
    DROPS.with(|d| std::mem::take(&mut *d.borrow_mut()))
}

#[test]
fn units_zero_what_they_let_go() {
    let mut u = Units::new();
    let _ = take_drops();
    for c in "abcdefghijklmnopqrstuvwxyz".encode_utf16() {
        u.push(c); // grows past 16: the old allocation is wiped and dropped
    }
    assert_eq!(
        take_drops(),
        vec![(0, true), (16, true)],
        "each outgrown store"
    );
    assert_eq!(
        &*u,
        &*"abcdefghijklmnopqrstuvwxyz"
            .encode_utf16()
            .collect::<Vec<_>>()
    );
    u.splice(2, 24, &[]);
    assert_eq!(&*u, &[0x61, 0x62, 0x79, 0x7a]);
    assert!(
        u.raw().get(4..).is_some_and(|t| t.iter().all(|&x| x == 0)),
        "the tail"
    );
    u.splice(1, 1, &[0x41, 0x42]);
    assert_eq!(&*u, &[0x61, 0x41, 0x42, 0x62, 0x79, 0x7a]);
    u.truncate(3);
    assert!(u.raw().get(3..).is_some_and(|t| t.iter().all(|&x| x == 0)));
    u.wipe();
    assert!(u.is_empty() && !u.raw().is_empty());
    assert!(u.raw().iter().all(|&x| x == 0), "wiped, allocation kept");
}

#[test]
fn clear_and_drop_zero_the_typed_text() {
    let mut e = EditBox::new();
    typed(&mut e, "Qz7secret");
    assert!(e.buf.raw().iter().any(|&u| u != 0));
    e.clear();
    assert_eq!(e.typed_units(), []);
    assert!(!e.buf.raw().is_empty() && e.buf.raw().iter().all(|&u| u == 0));
    assert_eq!((e.caret, e.anchor), (0, 0));
    typed(&mut e, "Qz7again");
    let _ = take_drops();
    drop(e);
    let drops = take_drops();
    assert!(drops.iter().any(|&(n, _)| n > 0), "{drops:?}");
    assert!(drops.iter().all(|&(_, zero)| zero), "{drops:?}");
}

/// Every printable ASCII glyph advances 5 (plus spacing 1), and both
/// skins are present.
fn resources() -> Resources {
    let mut res = crate::game::test_support::resources();
    crate::game::test_support::insert_ascii_faces(&mut res);
    for file_id in [ART_IDLE, ART_FOCUSED] {
        res.insert_image(UiImage {
            file_id,
            width: 32,
            height: 16,
            rgba: Arc::from(vec![255_u8; 32 * 16 * 4]),
        });
    }
    res
}

const RECT: Rect = Rect::new(100.0, 50.0, 200.0, 24.0);

/// A view with the key focus given or not; the global phase on.
fn view(s: &UiScale, focused: bool) -> FrameView<'_> {
    FrameView {
        focused,
        caret_on: focused,
        ..FrameView::new(FrameId(1), RECT, s)
    }
}

fn typed(e: &mut EditBox, s: &str) {
    let sc = scale();
    for ch in s.chars() {
        assert!(
            e.text(&view(&sc, true), ch),
            "the focused edit takes {ch:?}"
        );
    }
}

/// After a scale change the caret stops are measured again, though the text
/// did not change. Fails if they are kept by text generation alone: the
/// caret and hit tests use the old scale's positions.
#[test]
#[allow(clippy::float_cmp, reason = "the same measure, bit for bit")]
fn a_new_scale_measures_the_caret_stops_again() {
    let mut res = resources();
    let a = scale();
    let b = UiScale {
        px_per_unit: 0.5,
        font_unit: 2.0,
        ..scale()
    };
    let mut e = EditBox::new();
    typed(&mut e, "abc");
    let display = e.display_for_glyph();
    let last = |e: &EditBox| e.stops.borrow().1.last().map(|s| s.1);
    e.stops_for(&mut res, &view(&a, true), &display);
    let at_a = last(&e).expect("stops");
    e.stops_for(&mut res, &view(&b, true), &display);
    let at_b = last(&e).expect("stops");
    let mut fresh = EditBox::new();
    typed(&mut fresh, "abc");
    fresh.stops_for(&mut res, &view(&b, true), &display);
    assert!(at_a > 0.0);
    assert_eq!(Some(at_b), last(&fresh), "the new scale's stops");
    assert!((at_b - at_a).abs() > 0.5, "{at_a} -> {at_b}");
}

/// The caret stops of `text`, each code point's cut measured alone (the
/// stops' definition).
fn stops_by_prefix(res: &mut Resources, s: &UiScale, text: &str) -> Vec<(usize, Unit)> {
    let units: Vec<u16> = text.encode_utf16().collect();
    let mut v = vec![(0, 0.0)];
    let mut at = 0;
    while at < units.len() {
        at = next_boundary(&units, at);
        let prefix = String::from_utf16_lossy(&units[..at]);
        let slots = [SlotValue::Glyphs(&prefix)];
        let req = request(
            &view(s, true),
            &slots,
            Rect::new(0.0, 0.0, 1.0e6, 1.0e6),
            [0; 4],
            0,
        );
        v.push((at, crate::game::text::measure(res, &req, s)[0]));
    }
    v
}

/// The caret stops come from one layout per text change and equal each
/// cut measured alone (spaces, a line break, a glyph the face lacks, a
/// surrogate pair). Fails if the stops measure each prefix again (a layout
/// per character: a long note stalls every key).
#[test]
#[allow(clippy::float_cmp, reason = "the same measure, bit for bit")]
fn the_caret_stops_are_one_layout_and_match_each_cut() {
    eden_client::text_styles::use_test_text_styles();
    let mut res = resources();
    let s = scale();
    for text in [
        "abc def",
        "ab  c\nxy z\n\nlonger line here",
        "caf\u{e9} \u{1f600}x",
        "",
    ] {
        let mut e = EditBox::new();
        e.set_multi_line(true);
        let units: Vec<u16> = text.encode_utf16().collect();
        let _ = e.set_text(&units);
        let display = e.display_for_glyph();
        let before = crate::game::text::LAYOUTS.get();
        e.stops_for(&mut res, &view(&s, true), &display);
        let layouts = crate::game::text::LAYOUTS.get() - before;
        assert!(layouts <= 1, "{text:?}: {layouts} layouts");
        let want = stops_by_prefix(&mut res, &s, &String::from_utf16_lossy(&display));
        assert_eq!(e.stops.borrow().1, want, "{text:?}");
    }
}

fn content(e: &EditBox) -> String {
    String::from_utf16_lossy(e.typed_units())
}

fn press(e: &mut EditBox, key: UiKey, ctrl: bool, shift: bool) -> KeyOutcome {
    let sc = scale();
    e.key(
        &view(&sc, true),
        KeyEvent {
            key,
            pressed: true,
            mods: Modifiers {
                shift,
                ctrl,
                alt: false,
            },
            repeat: false,
        },
    )
}

#[test]
fn typing_inserts_at_the_caret_and_replaces_the_selection() {
    let mut e = EditBox::new();
    typed(&mut e, "abd");
    press(&mut e, UiKey::Left, false, false);
    typed(&mut e, "c");
    assert_eq!(content(&e), "abcd");
    press(&mut e, UiKey::Home, false, true);
    typed(&mut e, "x");
    assert_eq!(content(&e), "xd", "the selection Home..caret is replaced");
}

#[test]
fn max_char_count_counts_the_terminator_and_is_enforced_at_insertion() {
    let mut e = EditBox::new();
    e.set_max_char_count(4);
    typed(&mut e, "abcdef");
    assert_eq!(
        content(&e),
        "abc",
        "4 holds 3 characters; the rest are refused"
    );
    // Replacing a selection does not go over the limit.
    press(&mut e, UiKey::Left, false, true);
    typed(&mut e, "Z");
    assert_eq!(content(&e), "abZ");
    // A smaller maximum cuts what is there.
    e.set_max_char_count(2);
    assert_eq!(content(&e), "a");
    // A surrogate pair is two units and does not fit in one.
    let mut e = EditBox::new();
    e.set_max_char_count(2);
    typed(&mut e, "\u{1F600}");
    assert_eq!(e.typed_units(), []);
    // A cut never splits a pair.
    let mut e = EditBox::new();
    typed(&mut e, "a\u{1F600}");
    e.set_max_char_count(3);
    assert_eq!(content(&e), "a", "cut before the pair, not inside it");
}

#[test]
fn word_case_style_title_cases_as_the_client_revises() {
    // The delete dialog's edit: style 0x2c300.
    let style = EditStyle::from_bits(0x2c300);
    assert_eq!(style.case, EditCase::Word);
    let mut e = EditBox::new();
    e.set_style(style);
    typed(&mut e, "mY nAME");
    assert_eq!(content(&e), "My Name");
    // Deleting the space joins the words: the text revise lower-cases the join.
    press(&mut e, UiKey::Home, false, false);
    press(&mut e, UiKey::Right, false, false);
    press(&mut e, UiKey::Right, false, false);
    press(&mut e, UiKey::Delete, false, false);
    assert_eq!(content(&e), "Myname");
}

#[test]
fn filter_styles_refuse_what_revise_char_refuses() {
    let mut e = EditBox::new();
    e.set_style(EditStyle {
        letters: true,
        ..EditStyle::default()
    });
    typed(&mut e, "a1 b");
    assert_eq!(content(&e), "ab");
    let mut e = EditBox::new();
    e.set_style(EditStyle {
        letters: true,
        digits: true,
        ..EditStyle::default()
    });
    typed(&mut e, "a1-");
    assert_eq!(content(&e), "a1");
    let mut e = EditBox::new();
    e.set_style(EditStyle {
        collapse_spaces: true,
        ..EditStyle::default()
    });
    typed(&mut e, " a  b ");
    assert_eq!(content(&e), "a b ", "no leading or double separator");
    let mut e = EditBox::new();
    e.set_style(EditStyle {
        no_spaces: true,
        ..EditStyle::default()
    });
    typed(&mut e, "a b\tc");
    assert_eq!(content(&e), "abc");
}

#[test]
fn arrows_home_end_shift_extend_and_a_plain_arrow_collapses() {
    let mut e = EditBox::new();
    typed(&mut e, "abcd");
    press(&mut e, UiKey::Home, false, false);
    assert_eq!((e.caret, e.anchor), (0, 0));
    press(&mut e, UiKey::Right, false, true);
    press(&mut e, UiKey::Right, false, true);
    assert_eq!((e.caret, e.anchor), (2, 0), "Shift extends");
    press(&mut e, UiKey::Left, false, false);
    assert_eq!(
        (e.caret, e.anchor),
        (0, 0),
        "Left collapses to the left end"
    );
    press(&mut e, UiKey::End, false, true);
    press(&mut e, UiKey::Right, false, false);
    assert_eq!(
        (e.caret, e.anchor),
        (4, 4),
        "Right collapses to the right end"
    );
    press(&mut e, UiKey::Right, false, false);
    assert_eq!(e.caret, 4, "stops at the end");
}

#[test]
fn ctrl_arrows_move_by_words_as_word_prev_and_word_next() {
    let mut e = EditBox::new();
    typed(&mut e, "ab  cd ef");
    press(&mut e, UiKey::Home, false, false);
    press(&mut e, UiKey::Right, true, false);
    assert_eq!(e.caret, 4, "over the word, then over the separators");
    press(&mut e, UiKey::Right, true, false);
    assert_eq!(e.caret, 7);
    press(&mut e, UiKey::Right, true, false);
    assert_eq!(e.caret, 9);
    press(&mut e, UiKey::Left, true, false);
    assert_eq!(e.caret, 7, "to the start of the word");
    press(&mut e, UiKey::Left, true, false);
    assert_eq!(e.caret, 4, "back over separators, then to the word start");
    press(&mut e, UiKey::Left, true, false);
    assert_eq!(e.caret, 0);
}

#[test]
fn backspace_and_delete_take_one_character_or_the_selection() {
    let mut e = EditBox::new();
    typed(&mut e, "a\u{1F600}bc");
    press(&mut e, UiKey::Left, false, false);
    press(&mut e, UiKey::Left, false, false);
    press(&mut e, UiKey::Backspace, false, false);
    assert_eq!(content(&e), "abc", "a surrogate pair goes as one");
    press(&mut e, UiKey::Delete, false, false);
    assert_eq!(content(&e), "ac");
    press(&mut e, UiKey::End, false, false);
    press(&mut e, UiKey::Delete, false, false);
    assert_eq!(content(&e), "ac", "Delete at the end does nothing");
    press(&mut e, UiKey::Home, false, true);
    press(&mut e, UiKey::Backspace, false, false);
    assert_eq!(content(&e), "");
    press(&mut e, UiKey::Backspace, false, false);
    assert_eq!(content(&e), "");
}

fn copied(e: &mut EditBox) -> Option<String> {
    match e.take_clipboard_request() {
        Some(ClipboardRequest::Copy(s)) => Some(s.into_string()),
        _ => None,
    }
}

#[test]
fn ctrl_a_selects_all_with_the_caret_at_the_end() {
    let mut e = EditBox::new();
    typed(&mut e, "abc");
    press(&mut e, UiKey::Home, false, false);
    assert_eq!(
        press(&mut e, UiKey::Char('a'), true, false),
        KeyOutcome::Consumed(None)
    );
    assert_eq!((e.caret, e.anchor), (3, 0));
}

#[test]
fn copy_cut_and_paste_queue_clipboard_requests() {
    let mut e = EditBox::new();
    typed(&mut e, "abcd");
    press(&mut e, UiKey::Char('c'), true, false);
    assert!(
        e.take_clipboard_request().is_none(),
        "no selection, no copy"
    );
    press(&mut e, UiKey::Left, false, true);
    press(&mut e, UiKey::Left, false, true);
    press(&mut e, UiKey::Char('C'), true, false);
    assert_eq!(copied(&mut e).as_deref(), Some("cd"));
    assert_eq!(content(&e), "abcd", "copy leaves the text");
    let cut = press(&mut e, UiKey::Char('x'), true, false);
    assert_eq!(
        cut,
        KeyOutcome::Consumed(Some(Notify::EditChanged(FrameId(1))))
    );
    assert_eq!(copied(&mut e).as_deref(), Some("cd"));
    assert_eq!(content(&e), "ab", "cut deletes the selection");
    press(&mut e, UiKey::Char('v'), true, false);
    assert_eq!(e.take_clipboard_request(), Some(ClipboardRequest::Paste));
    // The paste comes back as typed text, under the maximum.
    e.set_max_char_count(4);
    typed(&mut e, "xyz");
    assert_eq!(content(&e), "abx");
    // Read-only: copy yes, cut and paste no.
    e.set_read_only(true);
    press(&mut e, UiKey::Char('a'), true, false);
    press(&mut e, UiKey::Char('x'), true, false);
    assert!(e.take_clipboard_request().is_none());
    assert_eq!(content(&e), "abx");
    press(&mut e, UiKey::Char('v'), true, false);
    assert!(e.take_clipboard_request().is_none());
    press(&mut e, UiKey::Char('c'), true, false);
    assert_eq!(copied(&mut e).as_deref(), Some("abx"));
    // Style 0x10000 refuses paste.
    let mut e = EditBox::new();
    e.set_style(EditStyle::from_bits(0x1_0000));
    press(&mut e, UiKey::Char('v'), true, false);
    assert!(e.take_clipboard_request().is_none());
}

#[test]
fn edits_by_key_notify_a_change() {
    let mut e = EditBox::new();
    typed(&mut e, "ab");
    let n = Some(Notify::EditChanged(FrameId(1)));
    assert_eq!(
        press(&mut e, UiKey::Backspace, false, false),
        KeyOutcome::Consumed(n)
    );
    assert_eq!(
        press(&mut e, UiKey::Left, false, false),
        KeyOutcome::Consumed(None)
    );
    assert_eq!(
        press(&mut e, UiKey::Delete, false, false),
        KeyOutcome::Consumed(n)
    );
    assert_eq!(
        press(&mut e, UiKey::Delete, false, false),
        KeyOutcome::Consumed(None),
        "nothing left to delete"
    );
}

#[test]
fn enter_escape_tab_and_f_keys_go_on_every_other_key_is_taken() {
    let mut e = EditBox::new();
    for k in [UiKey::Enter, UiKey::Escape, UiKey::Tab, UiKey::F(1)] {
        assert_eq!(press(&mut e, k, false, false), KeyOutcome::Ignored, "{k:?}");
    }
    for k in [
        UiKey::Char('w'),
        UiKey::Space,
        UiKey::Up,
        UiKey::Down,
        UiKey::PageUp,
        UiKey::Other(0x2d),
    ] {
        assert_eq!(
            press(&mut e, k, false, false),
            KeyOutcome::Consumed(None),
            "{k:?}"
        );
    }
    assert_eq!(
        press(&mut e, UiKey::Char('q'), true, false),
        KeyOutcome::Consumed(None),
        "an unbound Ctrl letter is the edit's too"
    );
    // AltGr arrives as Ctrl+Alt: never a shortcut. Any key
    // with Alt held is left by the edit, so it is Ignored, not taken.
    let sc = scale();
    typed(&mut e, "ab");
    let altgr = KeyEvent {
        key: UiKey::Char('x'),
        pressed: true,
        mods: Modifiers {
            shift: false,
            ctrl: true,
            alt: true,
        },
        repeat: false,
    };
    press(&mut e, UiKey::Char('a'), true, false);
    assert_eq!(e.key(&view(&sc, true), altgr), KeyOutcome::Ignored);
    assert!(e.take_clipboard_request().is_none(), "AltGr+X is not cut");
    assert_eq!(content(&e), "ab");
}

#[test]
fn focus_selects_all_and_losing_it_collapses_and_drops_the_composition() {
    let sc = scale();
    let mut e = EditBox::new();
    typed(&mut e, "abc");
    press(&mut e, UiKey::Home, false, false);
    e.focus_changed(&view(&sc, true), true);
    assert_eq!((e.caret, e.anchor), (3, 0));
    assert!(e.ime_preedit(&view(&sc, true), "ka"));
    e.focus_changed(&view(&sc, false), false);
    assert_eq!((e.caret, e.anchor), (3, 3));
    assert!(e.preedit.is_empty(), "the composition is discarded");
    assert_eq!(content(&e), "abc");
}

#[test]
fn read_only_refuses_edits_but_keeps_the_caret() {
    let sc = scale();
    let mut e = EditBox::new();
    typed(&mut e, "abc");
    e.set_read_only(true);
    typed(&mut e, "d");
    press(&mut e, UiKey::Backspace, false, false);
    press(&mut e, UiKey::Delete, false, false);
    assert_eq!(content(&e), "abc");
    press(&mut e, UiKey::Home, false, false);
    e.focus_changed(&view(&sc, true), true);
    assert_eq!((e.caret, e.anchor), (0, 0), "no select-all when read-only");
}

#[test]
fn control_characters_are_stored_as_spaces() {
    // The character revise: below 0x20 and 0x7f become 0x20 (single line).
    let mut e = EditBox::new();
    typed(&mut e, "a\n\t\u{7f}b");
    assert_eq!(content(&e), "a   b");
}

/// Whether `dump` carries the sentinel as text, or its first units as a
/// `Debug` list of `u16` or `u8` (`[81, 122, 55, 83` is `Qz7S` in both).
fn leaks(dump: &str, sentinel: &str) -> bool {
    let units: Vec<String> = sentinel
        .encode_utf16()
        .take(4)
        .map(|u| u.to_string())
        .collect();
    dump.contains("SENTINEL") || dump.contains(&units.join(", ")) || dump.contains(sentinel)
}

// ---- CredentialEdit ----

fn ctrl(key: UiKey) -> KeyEvent {
    KeyEvent {
        key,
        pressed: true,
        mods: Modifiers {
            shift: false,
            ctrl: true,
            alt: false,
        },
        repeat: false,
    }
}

/// A tree with one focused password field.
fn password_tree() -> (Tree, FrameId) {
    let mut t = Tree::new(scale());
    let spec = FrameSpec::new(RECT, Box::new(CredentialEdit::new(PASSWORD_MAX_CHAR_COUNT)));
    let id = t.add(t.root(), spec);
    t.set_key_focus(Some(id));
    (t, id)
}

fn cred(t: &mut Tree, id: FrameId) -> &mut CredentialEdit {
    t.control_mut::<CredentialEdit>(id)
        .expect("credential edit")
}

/// The quads drawn with the mask band's texture, and how many textures
/// the frame's text used.
fn mask_quads(t: &mut Tree, res: &mut Resources) -> (usize, Vec<egui::TextureId>) {
    let frame = t.frame(res);
    let skins = [ART_IDLE, ART_FOCUSED].map(|id| res.image(id).expect("art").0.texture_id());
    let white = res.white().texture_id();
    let text: Vec<_> = frame
        .draws
        .iter()
        .filter(|d| d.mesh.texture_id != white && !skins.contains(&d.mesh.texture_id))
        .collect();
    let mut textures: Vec<_> = text.iter().map(|d| d.mesh.texture_id).collect();
    textures.dedup();
    let quads = text.iter().map(|d| d.mesh.vertices.len() >> 2).sum();
    (quads, textures)
}

#[test]
fn the_mask_draws_one_glyph_per_unit_from_one_constant_band() {
    let mut res = resources();
    let (mut t, id) = password_tree();
    tree_type(&mut t, "Q");
    let (one, first) = mask_quads(&mut t, &mut res);
    assert!(one >= 1);
    tree_type(&mut t, "z7SENTINELq");
    let (twelve, textures) = mask_quads(&mut t, &mut res);
    assert_eq!(twelve, 12 * one, "one mask glyph per unit");
    assert_eq!(
        textures, first,
        "the same one band, not re-baked per length or text"
    );
    assert_eq!(textures.len(), 1);
    // A plain edit bakes per text: the check above is live.
    let mut plain = Tree::new(scale());
    let p = plain.add(plain.root(), FrameSpec::new(RECT, Box::new(EditBox::new())));
    plain.set_key_focus(Some(p));
    tree_type(&mut plain, "a");
    let (_, a) = mask_quads(&mut plain, &mut res);
    tree_type(&mut plain, "b");
    let (_, ab) = mask_quads(&mut plain, &mut res);
    assert_ne!(a, ab, "a new text is a new band");
    // The caret and scroll are measured on the mask: stops grow evenly.
    let e = &cred(&mut t, id).edit;
    let step = e.x_of(2) - e.x_of(1);
    assert!(step > 0.0 && (e.x_of(12) - e.x_of(11) - step).abs() < 1e-4);
    assert_eq!(MASK_CHAR, '*');
}

#[test]
fn both_edits_are_view_frames_that_clip_to_themselves() {
    assert!(EditBox::new().clips_self());
    assert!(CredentialEdit::new(PASSWORD_MAX_CHAR_COUNT).clips_self());
}

#[test]
fn nothing_reads_or_copies_the_password() {
    let (mut t, id) = password_tree();
    tree_type(&mut t, "Qz7secret");
    assert!(
        t.control_mut::<EditBox>(id).is_none(),
        "the box is unreachable"
    );
    t.key(ctrl(UiKey::Char('a')));
    t.key(ctrl(UiKey::Char('c')));
    assert_eq!(t.take_clipboard_request(), None, "copy writes nothing");
    let r = t.key(ctrl(UiKey::Char('x')));
    assert!(r.consumed && r.notifies.is_empty());
    assert_eq!(t.take_clipboard_request(), None, "cut writes nothing");
    assert_eq!(cred(&mut t, id).edit.buf.len(), 9, "and deletes nothing");
    t.key(ctrl(UiKey::Char('v')));
    assert_eq!(t.take_clipboard_request(), Some(ClipboardRequest::Paste));
    // Typing raises no notify, not even a change count.
    assert_eq!(t.text('x').notifies, []);
    tree_type(&mut t, " yz");
    let r = t.key(KeyEvent {
        key: UiKey::Backspace,
        pressed: true,
        mods: Modifiers::default(),
        repeat: false,
    });
    assert_eq!(r.notifies, []);
    // Ctrl+arrows do not reveal word boundaries: whole field.
    assert_eq!(cred(&mut t, id).edit.caret, 3, "\"x y\"");
    t.key(ctrl(UiKey::Left));
    assert_eq!(cred(&mut t, id).edit.caret, 0);
    t.key(ctrl(UiKey::Right));
    assert_eq!(cred(&mut t, id).edit.caret, 3);
}

#[test]
fn a_paste_is_typed_in_under_the_password_maximum() {
    let (mut t, id) = password_tree();
    tree_type(&mut t, &"p".repeat(150));
    assert_eq!(cred(&mut t, id).edit.buf.len(), 100, "0x65 holds 100");
}

#[test]
fn the_ime_is_off_for_the_password() {
    let (mut t, id) = password_tree();
    assert!(t.key_focus_takes_text());
    assert!(!t.key_focus_ime_allowed(), "no OS IME, no candidate window");
    assert!(!t.ime_preedit("ka"));
    let sc = scale();
    assert!(!cred(&mut t, id).ime_preedit(&view(&sc, true), "ka"));
    assert!(cred(&mut t, id).edit.preedit.is_empty());
}

#[test]
fn probe_debug_and_frame_are_the_same_typed_or_empty() {
    const SENTINEL: &str = "Qz7SENTINELq";
    let mut res = resources();
    let (mut empty, _) = password_tree();
    let (mut typed, id) = password_tree();
    tree_type(&mut typed, SENTINEL);
    let snap = |t: &Tree| format!("{:?}", crate::game::inspect::snapshot(t));
    assert_eq!(snap(&typed), snap(&empty));
    assert_eq!(format!("{typed:?}"), format!("{empty:?}"), "Tree's Debug");
    let row = crate::game::inspect::snapshot(&typed);
    let row = row.rows.iter().find(|r| r.id == id).expect("row");
    assert_eq!(
        (row.kind, row.text),
        ("credential-edit", TextSource::Credential)
    );
    assert_eq!(row.text.label(), "masked");
    assert_eq!(
        format!("{:?}", cred(&mut typed, id)),
        "CredentialEdit { .. }"
    );
    let frame = format!("{:?}", typed.frame(&mut res));
    assert!(!leaks(&frame, SENTINEL));
    let _ = empty.frame(&mut res);
}

#[test]
fn the_caps_lock_tip_follows_caps_focus_keys_and_the_first_char() {
    let (mut t, id) = password_tree();
    let opacity = |t: &mut Tree| cred(t, id).tip.get();
    t.advance(1.0);
    assert!(opacity(&mut t) <= 0.0, "caps off: no tip");
    t.set_caps_lock(true);
    assert_eq!(t.next_tick(), Some(0.0), "a fade is timed");
    t.advance(CAPS_TIP_FADE * 0.5);
    assert!(
        (opacity(&mut t) - 0.5).abs() < 1e-4,
        "fading in over 0.15 s"
    );
    t.advance(CAPS_TIP_FADE);
    assert!((opacity(&mut t) - 1.0).abs() < 1e-6);
    tree_type(&mut t, "Q");
    t.advance(CAPS_TIP_FADE);
    assert!(opacity(&mut t) <= 0.0, "the first char hides it");
    t.key(KeyEvent {
        key: UiKey::Left,
        pressed: true,
        mods: Modifiers::default(),
        repeat: false,
    });
    t.advance(CAPS_TIP_FADE);
    assert!(
        (opacity(&mut t) - 1.0).abs() < 1e-6,
        "a key down with caps on shows it"
    );
    t.set_key_focus(None);
    t.advance(CAPS_TIP_FADE);
    assert!(opacity(&mut t) <= 0.0, "focus loss hides it");
    // Focus gain shows it again from the current caps state.
    t.set_key_focus(Some(id));
    t.advance(CAPS_TIP_FADE);
    assert!((opacity(&mut t) - 1.0).abs() < 1e-6);
    t.set_caps_lock(false);
    t.advance(CAPS_TIP_FADE);
    assert!(opacity(&mut t) <= 0.0);
}

#[test]
fn the_caps_tip_draws_the_tip_skin_right_aligned_only_while_shown() {
    let mut res = resources();
    res.insert_image(UiImage {
        file_id: tooltip::SKIN,
        width: 32,
        height: 32,
        rgba: Arc::from(vec![255_u8; 32 * 32 * 4]),
    });
    let (mut t, id) = password_tree();
    let tip = cred(&mut t, id).caps_tip();
    let frame = Rect::new(84.0, 50.0, 200.0, 80.0);
    let tip_id = t.add(t.root(), FrameSpec::new(frame, Box::new(tip)));
    let skin_tex = res.image(tooltip::SKIN).expect("art").0.texture_id();
    let drew = |t: &mut Tree, res: &mut Resources| {
        t.frame(res)
            .draws
            .iter()
            .filter(|d| d.mesh.texture_id == skin_tex)
            .map(|d| d.mesh.vertices.clone())
            .next()
    };
    assert!(drew(&mut t, &mut res).is_none(), "hidden at opacity 0");
    t.set_caps_lock(true);
    t.advance(1.0);
    // No archive: the id draws as its digits once its lookup fails.
    let key = eden_client::ui_strings::StringKey::Id(CAPS_TIP_TEXT);
    assert!(drew(&mut t, &mut res).is_none(), "pending draws nothing");
    res.strings().land(eden_client::ui_strings::Landed {
        key,
        epoch: 0,
        result: Err(eden_client::ui_strings::StringError::NoTable),
    });
    let v = drew(&mut t, &mut res).expect("the tip skin");
    let right = v.iter().map(|p| p.pos.x).fold(f32::MIN, f32::max);
    let top = v.iter().map(|p| p.pos.y).fold(f32::MAX, f32::min);
    t.set_caps_lock(false);
    t.advance(1.0);
    assert!(drew(&mut t, &mut res).is_none(), "faded out: nothing drawn");
    let want = scale().to_device(Rect::new(frame.right(), frame.y, 0.0, 0.0));
    assert!(
        (right - want.x).abs() < 1.0,
        "right edge {right} vs {}",
        want.x
    );
    assert!((top - want.y).abs() < 1.0, "top {top} vs {}", want.y);
    let snap = crate::game::inspect::snapshot(&t);
    let row = snap.rows.iter().find(|r| r.id == tip_id).expect("row");
    assert_eq!(
        (row.kind, row.text),
        ("caps-tip", TextSource::Authored(CAPS_TIP_TEXT))
    );
}

#[test]
fn the_password_is_zeroed_on_clear_and_drop() {
    let (mut t, id) = password_tree();
    tree_type(&mut t, "Qz7secret");
    let c = cred(&mut t, id);
    c.clear();
    assert!(c.edit.buf.is_empty());
    assert!(c.edit.buf.raw().iter().all(|&u| u == 0) && !c.edit.buf.raw().is_empty());
    tree_type(&mut t, "Qz7again");
    let _ = take_edit_drops();
    t.remove(id);
    assert_eq!(
        take_edit_drops(),
        vec![EditDrop {
            credential: true,
            zeroed: true
        }]
    );
}

#[test]
fn debug_the_snapshot_and_the_drawn_frame_carry_nothing_typed() {
    const SENTINEL: &str = "Qz7SENTINELq";
    let mut t = Tree::new(scale());
    let id = t.add(t.root(), FrameSpec::new(RECT, Box::new(EditBox::new())));
    t.set_key_focus(Some(id));
    assert_eq!(t.key_focus(), Some(id));
    for ch in SENTINEL.chars() {
        assert!(t.text(ch).consumed);
    }
    // Copy it, so the pending clipboard request holds it too.
    let ctrl_a = KeyEvent {
        key: UiKey::Char('a'),
        pressed: true,
        mods: Modifiers {
            shift: false,
            ctrl: true,
            alt: false,
        },
        repeat: false,
    };
    t.key(ctrl_a);
    t.key(KeyEvent {
        key: UiKey::Char('c'),
        ..ctrl_a
    });
    let e = t.control_mut::<EditBox>(id).expect("edit");
    assert_eq!(content(e), SENTINEL);
    let dbg = format!("{e:?}");
    assert!(!leaks(&dbg, SENTINEL), "{dbg}");
    assert!(
        !dbg.contains(&SENTINEL.len().to_string()),
        "no length: {dbg}"
    );
    // A derived Debug on the buffer would print the unit list: the check
    // is live (this is what `leaks` catches).
    assert!(leaks(&format!("{:?}", e.typed_units()), SENTINEL));
    assert!(!leaks(&format!("{t:?}"), SENTINEL), "Tree's Debug");
    let snap = crate::game::inspect::snapshot(&t);
    let row = snap.rows.iter().find(|r| r.id == id).expect("row");
    assert_eq!((row.kind, row.text), ("edit", TextSource::Typed));
    assert!(!leaks(&format!("{snap:?}"), SENTINEL));
    // Render and dump.
    let mut res = resources();
    let frame = t.frame(&mut res);
    assert!(!leaks(&format!("{frame:?}"), SENTINEL), "the drawn frame");
    let req = t.take_clipboard_request();
    assert!(!leaks(&format!("{req:?}"), SENTINEL), "the copy's Debug");
    assert!(matches!(req, Some(ClipboardRequest::Copy(_))));
    t.remove(id);
    assert!(
        t.control_mut::<EditBox>(id).is_none(),
        "the buffer went with the frame"
    );
}

/// The solid quads drawn at `colour`, as device `[x, y, w, h]`.
fn quads(out: &DrawList, colour: [u8; 4]) -> Vec<[f32; 4]> {
    quads_in(out.draws(), colour)
}

fn quads_in(draws: &[crate::game::GameDraw], colour: [u8; 4]) -> Vec<[f32; 4]> {
    let [red, green, blue, alpha] = colour;
    let want = egui::Color32::from_rgba_premultiplied(red, green, blue, alpha);
    let mut found = Vec::new();
    for draw in draws {
        for quad in draw.mesh.vertices.chunks(4) {
            if quad.len() == 4 && quad.iter().all(|vx| vx.color == want) {
                let (x0, y0) = (quad[0].pos.x, quad[0].pos.y);
                let (x1, y1) = (quad[3].pos.x, quad[3].pos.y);
                found.push([x0, y0, x1 - x0, y1 - y0]);
            }
        }
    }
    found
}

fn draw(e: &EditBox, res: &mut Resources, focused: bool) -> DrawList {
    let s = scale();
    let screen = Rect::new(0.0, 0.0, 1280.0, 800.0);
    let mut out = DrawList::new(s.to_device(screen));
    let v = FrameView {
        clip: screen,
        ..view(&s, focused)
    };
    e.draw(&v, &mut out, res);
    out
}

fn drew(out: &DrawList, res: &mut Resources, file_id: u32) -> bool {
    let tex = res.image(file_id).expect("art").0.texture_id();
    out.draws().iter().any(|d| d.mesh.texture_id == tex)
}

#[test]
fn the_skin_is_134717_only_while_focused_and_editable() {
    let mut res = resources();
    let mut e = EditBox::new();
    let out = draw(&e, &mut res, false);
    assert!(drew(&out, &mut res, ART_IDLE));
    assert!(!drew(&out, &mut res, ART_FOCUSED));
    let out = draw(&e, &mut res, true);
    assert!(drew(&out, &mut res, ART_FOCUSED));
    e.set_read_only(true);
    let out = draw(&e, &mut res, true);
    assert!(drew(&out, &mut res, ART_IDLE));
    assert!(!drew(&out, &mut res, ART_FOCUSED));
}

#[test]
fn the_caret_is_two_device_pixels_and_hidden_by_a_selection_or_focus_loss() {
    let mut res = resources();
    let mut e = EditBox::new();
    typed(&mut e, "ab");
    let out = draw(&e, &mut res, true);
    assert!(
        e.x_of(2) > e.x_of(1) && e.x_of(1) > 0.0,
        "the stops were measured"
    );
    let caret = quads(&out, CARET_COLOUR);
    assert_eq!(caret.len(), 1, "{caret:?}");
    let [cx, cy, cw, ch] = caret[0];
    // The skin's `{6, 3, 6, 3}` border, literally.
    let (left, bottom, top) = (6.0, 3.0, 3.0);
    let at = scale().to_device(Rect::new(RECT.x + left + e.x_of(2), RECT.y + top, 0.0, 0.0));
    assert!((cx - (at.x - 1.0)).abs() < 1e-3, "x {cx} vs {}", at.x);
    assert!((cw - 2.0).abs() < 1e-3, "w {cw}");
    assert!((cy - at.y).abs() < 1e-3, "y {cy}");
    assert!((ch - (RECT.h - top - bottom)).abs() < 1e-3, "h {ch}");
    // Off the focus frame, layer 7 is hidden.
    assert_eq!(
        quads(&draw(&e, &mut res, false), CARET_COLOUR),
        <[[f32; 4]; 0]>::default()
    );
    // A selection hides it; so does read-only.
    press(&mut e, UiKey::Left, false, true);
    assert_eq!(
        quads(&draw(&e, &mut res, true), CARET_COLOUR),
        <[[f32; 4]; 0]>::default()
    );
    press(&mut e, UiKey::End, false, false);
    e.set_read_only(true);
    assert_eq!(
        quads(&draw(&e, &mut res, true), CARET_COLOUR),
        <[[f32; 4]; 0]>::default()
    );
}

/// Whether the tree's drawn frame carries a caret quad.
fn tree_caret(t: &mut Tree, res: &mut Resources) -> bool {
    !quads_in(&t.frame(res).draws, CARET_COLOUR).is_empty()
}

fn tree_type(t: &mut Tree, s: &str) {
    for ch in s.chars() {
        assert!(t.text(ch).consumed);
    }
}

#[test]
fn the_caret_blinks_on_the_trees_global_phase() {
    let mut res = resources();
    let mut t = Tree::new(scale());
    let a = t.add(t.root(), FrameSpec::new(RECT, Box::new(EditBox::new())));
    let b_rect = Rect::new(100.0, 100.0, 200.0, 24.0);
    let b = t.add(t.root(), FrameSpec::new(b_rect, Box::new(EditBox::new())));
    t.set_key_focus(Some(a));
    tree_type(&mut t, "ab");
    assert!(tree_caret(&mut t, &mut res), "on at focus");
    t.advance(0.3);
    assert!(tree_caret(&mut t, &mut res), "0.3 s: still on");
    t.advance(0.3);
    assert!(!tree_caret(&mut t, &mut res), "past 0.5 s: off");
    tree_type(&mut t, "c");
    assert!(!tree_caret(&mut t, &mut res), "typing keeps the phase");
    t.advance(0.5);
    assert!(!tree_caret(&mut t, &mut res), "the overshoot was dropped");
    t.advance(0.1);
    assert!(tree_caret(&mut t, &mut res), "back on");
    t.advance(0.6);
    assert!(!tree_caret(&mut t, &mut res));
    // A focus change shows it at once and restarts the phase; only the
    // focus frame draws one (both edits have a collapsed selection).
    t.set_key_focus(Some(b));
    tree_type(&mut t, "x");
    assert_eq!(quads_in(&t.frame(&mut res).draws, CARET_COLOUR).len(), 1);
    t.advance(0.4);
    assert!(tree_caret(&mut t, &mut res));
}

/// A stand-in validator: digits are invalid.
fn no_digits(units: &[u16]) -> Vec<bool> {
    units.iter().map(|u| (0x30..=0x39).contains(u)).collect()
}

#[test]
fn invalid_characters_are_kept_and_marked_not_refused() {
    let mut e = EditBox::new();
    e.set_validator(Some(no_digits));
    typed(&mut e, "ab");
    assert!(!e.has_invalid());
    // A paste arrives as typed characters: kept, then marked.
    typed(&mut e, "c1d");
    assert_eq!(content(&e), "abc1d", "inserted, not refused");
    assert!(e.has_invalid());
    assert_eq!(e.marks, vec![false, false, false, true, false]);
    // Deleting it clears the mark.
    press(&mut e, UiKey::Left, false, false);
    press(&mut e, UiKey::Backspace, false, false);
    assert_eq!(content(&e), "abcd");
    assert!(!e.has_invalid());
    // No validator: nothing is marked.
    e.set_validator(None);
    typed(&mut e, "9");
    assert!(!e.has_invalid());
    assert!(!format!("{e:?}").contains("true"), "Debug shows no marks");
}

#[test]
fn marked_runs_get_a_translucent_red_box_under_the_text() {
    let mut res = resources();
    let mut e = EditBox::new();
    e.set_validator(Some(no_digits));
    typed(&mut e, "a12b");
    let out = draw(&e, &mut res, true);
    let boxes = quads(&out, INVALID_COLOUR);
    assert_eq!(boxes.len(), 1, "one run: {boxes:?}");
    let [bx, _, bw, bh] = boxes[0];
    let at = scale().to_device(Rect::new(RECT.x + 6.0 + e.x_of(1), 0.0, 0.0, 0.0));
    assert!((bx - at.x).abs() < 1e-3, "x {bx} vs {}", at.x);
    assert!((bw - (e.x_of(3) - e.x_of(1))).abs() < 1e-3, "w {bw}");
    // The line box grown 1 unit up and down (12-unit cell + 2 pitch).
    assert!(bh > 2.0, "h {bh}");
    // Layer 4: drawn before the text bands (layer 6).
    let red = egui::Color32::from_rgba_premultiplied(0xfa, 0x32, 0x32, 0x80);
    let white = res.white().texture_id();
    let skins = [ART_IDLE, ART_FOCUSED].map(|id| res.image(id).expect("art").0.texture_id());
    let draws = out.draws();
    let first_red = draws
        .iter()
        .position(|d| d.mesh.vertices.iter().any(|v| v.color == red))
        .expect("a red box");
    let first_band = draws
        .iter()
        .position(|d| d.mesh.texture_id != white && !skins.contains(&d.mesh.texture_id))
        .expect("a text band");
    assert!(first_red < first_band, "red {first_red}, text {first_band}");
}

#[test]
fn typing_through_the_tree_notifies_a_change_unless_refused() {
    let mut t = Tree::new(scale());
    let mut edit = EditBox::new();
    edit.set_max_char_count(2);
    let a = t.add(t.root(), FrameSpec::new(RECT, Box::new(edit)));
    t.set_key_focus(Some(a));
    assert_eq!(t.text('x').notifies, vec![Notify::EditChanged(a)]);
    let full = t.text('y');
    assert!(full.consumed, "the focused edit takes it");
    assert!(full.notifies.is_empty(), "refused: no change");
}

/// A plain window body: not focusable.
#[derive(Debug)]
struct Plain;

impl Control for Plain {
    fn draw(&self, _: &FrameView<'_>, _: &mut DrawList, _: &mut Resources) {}
}

#[test]
fn a_press_on_a_frame_that_is_no_dialog_keeps_the_keyboard_focus() {
    let mut t = Tree::new(scale());
    let a = t.add(t.root(), FrameSpec::new(RECT, Box::new(EditBox::new())));
    let other = Rect::new(500.0, 300.0, 200.0, 100.0);
    t.add(t.root(), FrameSpec::new(other, Box::new(Plain)));
    t.set_key_focus(Some(a));
    let at = [600.0 + 0.5, 350.0 + 0.5];
    crate::game::test_support::click(&mut t, at);
    assert_eq!(t.key_focus(), Some(a), "the edit keeps the focus");
}

#[test]
fn the_selection_is_filled_translucent_blue_between_its_ends() {
    let mut res = resources();
    let mut e = EditBox::new();
    typed(&mut e, "abcd");
    press(&mut e, UiKey::Left, false, true);
    press(&mut e, UiKey::Left, false, true);
    let out = draw(&e, &mut res, true);
    let sel = quads(&out, SELECTION_COLOUR);
    assert_eq!(sel.len(), 1);
    let w = e.x_of(4) - e.x_of(2);
    assert!((sel[0][2] - w).abs() < 1e-3, "{sel:?} vs {w}");
}

#[test]
fn a_press_puts_the_caret_at_the_nearest_stop_and_a_drag_extends() {
    let mut res = resources();
    let s = scale();
    let mut e = EditBox::new();
    typed(&mut e, "abcd");
    draw(&e, &mut res, true);
    let x2 = BORDER[0] + e.x_of(2);
    e.event(&view(&s, true), FrameEvent::Press([x2 + 1.0, 5.0]));
    assert_eq!((e.caret, e.anchor), (2, 2));
    e.event(&view(&s, true), FrameEvent::Drag([RECT.x + 500.0, 60.0]));
    assert_eq!((e.caret, e.anchor), (4, 2));
    e.event(&view(&s, true), FrameEvent::Release { inside: true });
    e.event(&view(&s, true), FrameEvent::Drag([RECT.x, 60.0]));
    assert_eq!(e.caret, 4, "no drag after release");
}

/// A tap that moves the caret moves where typing and Backspace act: text
/// typed after it goes in there, and Backspace takes the character before
/// it, not the text's last (the phone's keyboard sends its edits as these
/// keys). Catches Backspace taking the last character.
#[test]
fn typing_and_backspace_act_at_a_caret_a_press_moved() {
    let mut res = resources();
    let s = scale();
    let mut e = EditBox::new();
    typed(&mut e, "abcdef");
    draw(&e, &mut res, true);
    let x3 = BORDER[0] + e.x_of(3);
    e.event(&view(&s, true), FrameEvent::Press([x3 + 1.0, 5.0]));
    e.event(&view(&s, true), FrameEvent::Release { inside: true });
    assert_eq!((e.caret, e.anchor), (3, 3));
    typed(&mut e, "XY");
    assert_eq!(content(&e), "abcXYdef");
    press(&mut e, UiKey::Backspace, false, false);
    press(&mut e, UiKey::Backspace, false, false);
    press(&mut e, UiKey::Backspace, false, false);
    assert_eq!(content(&e), "abdef", "the two typed and the c before them");
    assert_eq!(e.caret, 2);
}

#[test]
fn a_double_click_selects_the_word() {
    let s = scale();
    let mut e = EditBox::new();
    typed(&mut e, "ab cde f");
    e.collapse(4);
    let ev = ButtonEvent {
        button: MouseButton::Primary,
        pressed: true,
        pos: [0.0, 0.0],
        inside: true,
        double: true,
    };
    e.button(&view(&s, true), ev);
    // The word and its trailing separator
    // (the edit's mouse down).
    assert_eq!((e.anchor, e.caret), (3, 7));
}

#[test]
fn long_text_scrolls_in_80_unit_steps_and_keeps_the_caret_inside() {
    let mut res = resources();
    let mut e = EditBox::new();
    typed(&mut e, &"m".repeat(60));
    draw(&e, &mut res, true);
    let client_w = RECT.w - BORDER[0] - BORDER[2];
    let text_w = e.x_of(60);
    assert!(text_w > client_w, "the text overflows: {text_w}");
    let s = e.scroll.get();
    let stepped = (s / SCROLL_STEP).fract().abs() < 1e-4;
    let clamped = (s - (client_w - text_w)).abs() < 1e-4;
    assert!(s < 0.0 && (stepped || clamped), "{s}");
    let caret_x = text_w + s;
    assert!((0.0..=client_w).contains(&caret_x), "{caret_x}");
    press(&mut e, UiKey::Home, false, false);
    draw(&e, &mut res, true);
    assert!(e.scroll.get().abs() < 1e-4, "back at the start");
    // Caret 40 characters in: past the right edge by less than a step,
    // so the view moves one whole step.
    for _ in 0..40 {
        press(&mut e, UiKey::Right, false, false);
    }
    draw(&e, &mut res, true);
    let over = e.x_of(40) - client_w;
    assert!(over > 0.0 && over < SCROLL_STEP, "{over}");
    assert!(
        (e.scroll.get() + SCROLL_STEP).abs() < 1e-4,
        "{}",
        e.scroll.get()
    );
}

/// A finger on the multi-line box: a swipe moves the lines and leaves the
/// caret, a tap places it, a rest and then a drag selects.
/// Fails when `swipes` answers `No`.
#[test]
fn a_finger_scrolls_the_lines_and_a_tap_sets_the_caret() {
    use crate::game::test_support::{swipe, tree};
    use crate::game::{FrameSpec, GameInput};
    let mut t = tree([1280, 800]);
    let root = t.root();
    // Lines 0..10 of three units, five in view, 10 high.
    let edit = multi("aa bb cc dd ee ff gg hh ii jj", 5);
    let rect = Rect::new(100.0, 100.0, 60.0, 60.0);
    let id = t.add(root, FrameSpec::new(rect, Box::new(edit)));
    let state = |t: &mut Tree| {
        let e = t.control_mut::<EditBox>(id).unwrap();
        (top_of(e), e.caret, e.anchor)
    };
    let at = [115.0, 145.0];
    swipe(&mut t, at, [0.0, -40.0]);
    assert_eq!(state(&mut t), (3, 0, 0), "32 of 40 units");
    // A touch stops the glide; the next is a tap.
    swipe(&mut t, at, [0.0, 0.0]);
    let (top, caret, _) = state(&mut t);
    assert_eq!(caret, 0);
    swipe(&mut t, at, [0.0, 0.0]);
    let (_, caret, anchor) = state(&mut t);
    assert!(caret > 0 && caret == anchor, "{caret} {anchor}");
    // A rest, long after the tap: the drag is the text's.
    t.advance(1.0);
    let button = |pos, pressed| GameInput::PointerButton {
        pos,
        primary: true,
        pressed,
    };
    t.input(button(at, true));
    for _ in 0..30 {
        t.advance(0.016);
    }
    let up = [at[0], at[1] - 20.0];
    t.input(GameInput::PointerMoved(up));
    t.input(button(up, false));
    let (still, caret, anchor) = state(&mut t);
    assert!(still == top && caret < anchor, "{caret} {anchor}");
}

/// The party window's invite box shows a selected player's coded name: decoded
/// by the string service of a real client, drawn as wide as the same letters
/// typed. Fails when the prompt is drawn without its slots' values.
#[test]
#[ignore = "requires a real Gw.exe + Gw.dat (EDEN_GAME_DAT); set EDEN_REQUIRE_GAME_DAT=1 to make a skip a failure"]
fn retail_a_players_coded_name_is_drawn_as_the_prompt() {
    use eden_client::ui_strings::{Language, StringKey, StringService};
    const NAME: &str = "Ann Example";
    let Some(dat) = std::env::var_os("EDEN_GAME_DAT").map(std::path::PathBuf::from) else {
        crate::game::test_support::announce_skip("EDEN_GAME_DAT unset");
        return;
    };
    let exe = std::env::var_os("EDEN_GAME_EXE").map_or_else(
        || dat.parent().expect("dat dir").join("Gw.exe"),
        std::path::PathBuf::from,
    );
    let units: Vec<u16> = NAME.encode_utf16().collect();
    let name = eden_client::agent_text::names::player_name(&units).expect("a name");
    let mut service = StringService::open(&dat, &exe, Language::ENGLISH).expect("strings");
    let key = StringKey::Wire(service.submit_wire(name));
    let mut res = resources();
    // Every quad past the empty box's own.
    let count = |e: &EditBox, res: &mut Resources| {
        let out = draw(e, res, false);
        out.draws()
            .iter()
            .map(|d| d.mesh.vertices.len())
            .sum::<usize>()
    };
    let empty = count(&EditBox::new(), &mut res);
    let glyphs = |e: &EditBox, res: &mut Resources| count(e, res) - empty;

    let mut typed = EditBox::new();
    assert!(typed.set_text(&units));
    let want = glyphs(&typed, &mut res);
    assert!(want > 0, "the typed letters are drawn");

    let mut e = EditBox::new();
    e.set_prompt(Some(key));
    assert_eq!(glyphs(&e, &mut res), 0, "pending");
    for key in res.strings().drain_requests() {
        service.request(key);
    }
    let start = std::time::Instant::now();
    let mut landed = false;
    while !landed && start.elapsed().as_secs() < 30 {
        for l in service.poll() {
            landed |= l.key == key;
            res.strings().land(l);
        }
        std::thread::yield_now();
    }
    assert!(landed, "the name resolved");
    assert_eq!(glyphs(&e, &mut res), want);
}
