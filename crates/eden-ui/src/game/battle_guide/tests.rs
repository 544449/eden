#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

use super::*;
use crate::game::test_support::{insert_ascii_faces, resources, tree as tree_at};

fn tree() -> Tree {
    tree_at([1280, 800])
}

/// Three kinds, then a scrimmage and a challenge to join; invented strings.
fn rows() -> Vec<GuideRow> {
    [
        (1, KIND_AUTOMATIC),
        (3, KIND_NEW_CHALLENGE),
        (4, KIND_CHALLENGE),
        (2, KIND_NEW_SCRIMMAGE),
        (5, KIND_SCRIMMAGE),
    ]
    .map(|(id, kind)| {
        let [title, desc] = row_texts(kind).expect("a guild hall's kind");
        GuideRow {
            id,
            kind,
            title: StringKey::Id(title),
            desc: StringKey::Id(desc),
            locked: false,
        }
    })
    .to_vec()
}

/// Resources with every text of the window in: a wide Cancel, and a new
/// challenge's description of `words` words.
fn landed(words: usize) -> Resources {
    use eden_client::ui_strings::{Landed, UiText};
    let mut res = resources();
    insert_ascii_faces(&mut res);
    let mut land = |id: u32, text: &str| {
        let _ = res.strings().get(StringKey::Id(id));
        let epoch = res.strings().epoch();
        res.strings().land(Landed {
            key: StringKey::Id(id),
            epoch,
            result: Ok(std::sync::Arc::new(UiText::from_rich(
                crate::game::ui_art::RichText::from_text(text),
            ))),
        });
    };
    land(text::ENTER, "Enter Battle");
    land(text::JOIN, "Join");
    land(text::CREATE, "Create");
    land(text::CANCEL, "A Cancel wider than a hundred units");
    land(text::RECIPIENT, "Recipient guild name:");
    land(text::INFORMATION, "Tournament Information");
    let tournaments = [
        KIND_TOURNAMENT,
        KIND_TOURNAMENT_WITHDRAW,
        KIND_NO_TOURNAMENT,
    ];
    for kind in rows().iter().map(|r| r.kind).chain(tournaments) {
        let [title, desc] = row_texts(kind).expect("a guild hall's kind");
        land(title, "A battle");
        let long = kind == KIND_NEW_CHALLENGE;
        land(desc, &"word ".repeat(if long { words } else { 4 }));
    }
    res
}

fn open(t: &mut Tree, kind: Option<u8>, name: &str) -> BattleGuide {
    let name: Vec<u16> = name.encode_utf16().collect();
    BattleGuide::open(t, &rows(), kind, &name)
}

fn type_name(t: &mut Tree, w: &mut BattleGuide, name: &str) {
    let units: Vec<u16> = name.encode_utf16().collect();
    let _ = t
        .control_mut::<EditBox>(w.edit)
        .expect("the edit")
        .set_text(&units);
    assert_eq!(
        w.notify(t, Notify::EditChanged(w.edit)),
        Some(GuideNotify::Consumed)
    );
}

/// The buttons at the bottom right, Cancel last; the list above them; for a
/// new challenge the edit between, beside its label. Measured or not, and
/// after the window shrank to its least size, nothing overlaps and nothing
/// leaves the window.
///
/// Fails when the list keeps the edit's room, or the edit starts at its label's
/// left.
#[test]
fn the_parts_place_as_the_size_handler() {
    let mut t = tree();
    let mut res = landed(4);
    let mut w = open(&mut t, None, "");
    let check = |t: &Tree, w: &BattleGuide, edit: bool| {
        let r = |id| t.rect(id).expect("placed");
        let (frame, list) = (r(w.window), r(w.list_box));
        let [bl, bt, br, bb] = BOX_BORDER;
        assert_eq!(
            r(w.list),
            Rect::new(list.x + bl, list.y + bt, list.w - bl - br, list.h - bt - bb),
            "inside its box"
        );
        let (accept, cancel) = (r(w.accept), r(w.cancel));
        assert_eq!(accept.x + accept.w, cancel.x);
        assert!(accept.w >= BUTTON_W && cancel.w >= BUTTON_W);
        assert!(cancel.x + cancel.w <= frame.w && cancel.y + cancel.h <= frame.h);
        let below = if edit {
            let (label, edit) = (r(w.edit_label), r(w.edit));
            assert_eq!(edit.x, label.x + label.w + LABEL_GAP);
            assert_eq!((edit.y, edit.h), (label.y, label.h));
            assert_eq!(edit.y + edit.h + GAP, accept.y);
            assert_eq!(edit.x + edit.w, cancel.x + cancel.w);
            edit.y
        } else {
            accept.y
        };
        assert_eq!(list.y + list.h + GAP, below);
        assert!(list.h > 0.0);
    };
    check(&t, &w, false);
    w.measure(&mut t, &mut res);
    assert!(w.sizes.is_some(), "every text is in");
    assert!(t.rect(w.cancel).expect("placed").w > BUTTON_W, "its text's");
    check(&t, &w, false);
    w.pick(&mut t, 3);
    check(&t, &w, true);
    w.measure(&mut t, &mut res);
    check(&t, &w, true);
    let r = t.rect(w.window).expect("placed");
    t.set_rect(w.window, Rect::new(r.x, r.y, MIN_SIZE[0], MIN_SIZE[1]));
    assert_eq!(
        w.notify(&mut t, Notify::Resized(w.window)),
        Some(GuideNotify::Consumed)
    );
    w.measure(&mut t, &mut res);
    check(&t, &w, true);
}

/// While the grip is dragged, before the window reports its new size, a
/// frame's measure lays it out: the list, and each row's texts wrapped to it.
///
/// Fails with a layout only on the report.
#[test]
fn a_drag_lays_out_each_frame() {
    let mut t = tree();
    let mut res = landed(40);
    let mut w = open(&mut t, None, "");
    w.measure(&mut t, &mut res);
    let frame = t.rect(w.window).expect("placed");
    let before = t.rect(w.rows[1].desc).expect("placed");
    t.set_rect(w.window, Rect::new(frame.x, frame.y, MIN_SIZE[0], frame.h));
    w.measure(&mut t, &mut res);
    let r = |id| t.rect(id).expect("placed");
    let [left, _, right, _] = client_border(WINDOW_STYLE);
    assert_eq!(r(w.list_box).w, MIN_SIZE[0] - left - right);
    let (back, desc) = (r(w.rows[1].back), r(w.rows[1].desc));
    assert!(back.w <= r(w.list).w && desc.x + desc.w <= back.w);
    assert!(desc.h > before.h, "wrapped to more lines");
}

/// A row: the icon at the left, the title and the description right of it,
/// each inside the row; the rows stacked without a gap. A description longer
/// than its icon makes its row higher, and the rows then leave the scroll
/// bar its room.
///
/// Fails when a row's height leaves out its texts, or the rows are as wide as
/// the list beside the bar.
#[test]
fn a_row_holds_its_icon_and_texts() {
    let mut t = tree();
    let mut res = landed(400);
    let mut w = open(&mut t, None, "");
    w.measure(&mut t, &mut res);
    let r = |id| t.rect(id).expect("placed");
    let heights: Vec<Unit> = w.rows.iter().map(|row| r(row.back).h).collect();
    assert!(heights[1] > heights[0]);
    assert_eq!(heights[2], heights[0]);
    assert!(heights.iter().sum::<Unit>() > r(w.list).h, "it scrolls");
    assert_eq!(
        r(w.rows[0].back).w,
        r(w.list).w - BAR_WIDTH - CONTENT_GAP,
        "beside the bar"
    );
    let mut y = 0.0;
    for row in &w.rows {
        let (back, icon) = (r(row.back), r(row.icon));
        let (title, desc) = (r(row.title), r(row.desc));
        assert_eq!(back.y, y);
        y += back.h;
        assert_eq!((icon.w, icon.h), (ICON, ICON));
        assert!(title.x > icon.x + icon.w);
        assert_eq!(desc.x, title.x);
        assert!(desc.y >= title.y + title.h);
        assert!(icon.y + icon.h < back.h && desc.y + desc.h < back.h);
        assert!(title.x + title.w <= back.w);
    }
}

/// The accept button and the edit follow the pick.
///
/// Fails when a new challenge can be created without a name.
#[test]
fn accept_follows_the_picked_kind() {
    assert_eq!(accept_state(None, true), (text::ENTER, false));
    for kind in [KIND_AUTOMATIC, KIND_CHALLENGE, KIND_SCRIMMAGE] {
        assert_eq!(accept_state(Some(kind), false), (text::JOIN, true));
    }
    assert_eq!(
        accept_state(Some(KIND_NEW_SCRIMMAGE), false),
        (text::CREATE, true)
    );
    let mut t = tree();
    let mut w = open(&mut t, None, "");
    assert!(!t.is_enabled(w.accept) && !t.visible(w.edit));
    w.pick(&mut t, 1);
    assert!(t.is_enabled(w.accept) && !t.visible(w.edit));
    w.pick(&mut t, 3);
    assert!(!t.is_enabled(w.accept), "no recipient yet");
    assert!(t.visible(w.edit) && t.visible(w.edit_label));
    type_name(&mut t, &mut w, "Example Guild");
    assert!(t.is_enabled(w.accept));
    type_name(&mut t, &mut w, "");
    assert!(!t.is_enabled(w.accept));
}

/// Accept, Enter in the edit and a double click on a row send the row; only
/// a new challenge sends the name.
///
/// Fails when the name is sent for every kind, or a double click does not pick
/// its row first.
#[test]
fn accept_sends_the_picked_row() {
    let mut t = tree();
    let mut w = open(&mut t, None, "Example Guild");
    let accept = Notify::Activated(w.accept);
    assert_eq!(w.notify(&mut t, accept), Some(GuideNotify::Consumed));
    let first = w.row(0).expect("a row");
    assert_eq!(
        w.notify(&mut t, Notify::Activated(first)),
        Some(GuideNotify::Consumed)
    );
    let sent = |id, name: &str| {
        Some(GuideNotify::Accept {
            id,
            name: name.encode_utf16().collect(),
        })
    };
    assert_eq!(w.notify(&mut t, accept), sent(1, ""));
    let second = w.row(1).expect("a row");
    assert_eq!(
        w.notify(&mut t, Notify::DoubleClicked(second)),
        sent(3, "Example Guild")
    );
    let edit = Notify::Activated(w.edit);
    assert_eq!(w.notify(&mut t, edit), sent(3, "Example Guild"));
    type_name(&mut t, &mut w, "");
    assert_eq!(
        w.notify(&mut t, edit),
        Some(GuideNotify::Consumed),
        "Enter without a name"
    );
}

/// Cancel, the close box and Escape each withdraw.
///
/// Fails when Escape is not taken.
#[test]
fn every_way_out_withdraws() {
    let mut t = tree();
    let mut w = open(&mut t, None, "");
    for n in [
        Notify::Activated(w.cancel),
        Notify::CloseClicked(w.window),
        Notify::EscapeClosed(w.window),
    ] {
        assert_eq!(w.notify(&mut t, n), Some(GuideNotify::Cancel), "{n:?}");
    }
    let other = t.root();
    assert_eq!(w.notify(&mut t, Notify::CloseClicked(other)), None);
}

/// The last kind and name come back at the open; an update keeps the pick
/// while its row is listed and drops it with the row.
///
/// Fails when the pick is kept without its row.
#[test]
fn the_pick_lives_as_long_as_its_row() {
    let mut t = tree();
    let mut w = open(&mut t, Some(KIND_NEW_CHALLENGE), "Example Guild");
    assert_eq!(w.kind(), Some(KIND_NEW_CHALLENGE));
    assert!(t.is_enabled(w.accept) && t.visible(w.edit));
    let name: Vec<u16> = "Example Guild".encode_utf16().collect();
    assert_eq!(w.name(&mut t), name);

    let mut now = rows();
    now.remove(0);
    let gone = w.row(0).expect("a row");
    w.set_rows(&mut t, &now);
    assert_eq!(w.rows.len(), 4);
    assert_eq!(t.rect(gone), None, "the old rows are gone");
    assert_eq!(w.kind(), Some(KIND_NEW_CHALLENGE));
    let first = w.row(0).expect("a row");
    assert!(
        t.control_mut::<GuideRowBack>(first)
            .expect("the back")
            .picked
    );
    now.remove(0);
    w.set_rows(&mut t, &now);
    assert_eq!(w.kind(), None);
    assert!(!t.is_enabled(w.accept) && !t.visible(w.edit));
    w.set_rows(&mut t, &rows());
    assert_eq!(w.kind(), None, "the row is back, not its pick");
    assert_eq!(open(&mut t, Some(9), "").kind(), None, "no such kind");
}

/// The typed name never reaches a log.
#[test]
fn a_typed_name_is_not_printed() {
    let n = GuideNotify::Accept {
        id: 3,
        name: "Example".encode_utf16().collect(),
    };
    assert_eq!(format!("{n:?}"), "Accept(3, 7 units)");
}

/// One measure asks for every row's texts, also when none has landed: a row
/// out of view does not draw, and one text a frame would leave the rows a
/// line high for as many frames.
///
/// Fails when the first pending text ends the asking.
#[test]
fn one_measure_asks_for_every_row() {
    let mut t = tree();
    let mut res = landed(4);
    let mut w = open(&mut t, None, "");
    let pending: Vec<GuideRow> = (0..5)
        .map(|i| GuideRow {
            id: i,
            kind: KIND_SCRIMMAGE,
            title: StringKey::Id(0x7000 + u32::from(i)),
            desc: StringKey::Id(0x7100 + u32::from(i)),
            locked: false,
        })
        .collect();
    w.set_rows(&mut t, &pending);
    let _ = res.strings().drain_requests();
    w.measure(&mut t, &mut res);
    let asked = res.strings().drain_requests();
    for row in &pending {
        assert!(asked.contains(&row.title) && asked.contains(&row.desc));
    }
}

/// A tournament's rows: "Register" and "Withdraw", both grey when they can't
/// be used, their icons, and "Tournament Information" left of them, which
/// tells the row and keeps the guide. In the least window it has a row of its
/// own above them, at its full width, and the list ends above it.
///
/// Fails when it stays beside accept there, cut or not.
#[test]
fn a_tournament_has_its_own_buttons() {
    let row = |id, kind, locked| {
        let [title, desc] = row_texts(kind).expect("a guild hall's kind");
        GuideRow {
            id,
            kind,
            title: StringKey::Id(title),
            desc: StringKey::Id(desc),
            locked,
        }
    };
    let entries = [
        row(1, KIND_TOURNAMENT, false),
        row(2, KIND_TOURNAMENT_WITHDRAW, false),
        row(3, KIND_TOURNAMENT_WITHDRAW, true),
        row(4, KIND_NO_TOURNAMENT, false),
        row(5, KIND_AUTOMATIC, false),
    ];
    assert_eq!(entries.map(|r| icon_cell(r.kind)), [2, 3, 3, 2, 1]);
    let mut t = tree();
    let mut res = landed(4);
    let mut w = BattleGuide::open(&mut t, &entries, None, &[]);
    assert!(!t.visible(w.information), "nothing picked");
    for (id, label, on) in [
        (1, text::REGISTER, true),
        (2, text::WITHDRAW, true),
        (3, text::WITHDRAW, false),
        (4, text::REGISTER, false),
        (5, text::JOIN, true),
    ] {
        w.pick(&mut t, id);
        assert_eq!(w.accept_state(false), (label, on), "{id}");
        assert_eq!(t.is_enabled(w.accept), on, "{id}");
        assert_eq!(t.visible(w.information), id != 5, "{id}");
        let index = usize::from(id) - 1;
        let back = w.row(index).expect("a row");
        let sent = if on {
            GuideNotify::Accept {
                id,
                name: Vec::new(),
            }
        } else {
            GuideNotify::Consumed
        };
        assert_eq!(w.notify(&mut t, Notify::DoubleClicked(back)), Some(sent));
        if id != 5 {
            let information = Notify::Activated(w.information);
            assert_eq!(
                w.notify(&mut t, information),
                Some(GuideNotify::Information { id })
            );
        }
    }
    w.pick(&mut t, 5);
    let r = |t: &Tree, id| t.rect(id).expect("placed");
    w.measure(&mut t, &mut res);
    assert!(w.sizes.is_some(), "every text is in");
    w.pick(&mut t, 1);
    w.measure(&mut t, &mut res);
    let (wide, accept) = (r(&t, w.information), r(&t, w.accept));
    assert!(wide.w >= BUTTON_W);
    assert_eq!(wide.x + wide.w, accept.x);
    assert_eq!((wide.y, wide.h), (accept.y, accept.h));
    let at = r(&t, w.window);
    let least = Rect::new(at.x, at.y, MIN_SIZE[0], MIN_SIZE[1]);
    t.set_rect(w.window, least);
    w.measure(&mut t, &mut res);
    let (own, accept, list) = (r(&t, w.information), r(&t, w.accept), r(&t, w.list_box));
    assert_eq!((own.w, own.h), (wide.w, wide.h));
    assert_eq!(own.y + own.h + GAP, accept.y);
    assert_eq!(own.x + own.w, list.x + list.w);
    assert!(own.x >= list.x);
    assert_eq!(list.y + list.h + GAP, own.y);
    // A row without the button gives its room back to the list.
    w.pick(&mut t, 5);
    let list = r(&t, w.list_box);
    assert_eq!(list.y + list.h + GAP, r(&t, w.accept).y);
}
