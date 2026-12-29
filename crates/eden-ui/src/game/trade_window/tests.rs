//! The Trade window over a synthetic tree.
#![allow(clippy::arithmetic_side_effects, reason = "fixture ids")]

use eden_client::ui_strings::StringKey;

use super::{ROW_GAP, ROW_HOVER, ROWS, ScrollView, TradeRowView, TradeWindow, TradeWindowAction};
use crate::game::{Notify, Tree};

fn tree() -> Tree {
    crate::game::test_support::stepped_tree([1280, 800])
}

fn row(i: u32) -> TradeRowView {
    TradeRowView {
        sender: StringKey::Id(i),
        message: StringKey::Id(i + 100),
    }
}

/// Rows show as given, the rest hide; past [`ROWS`] more are built; the
/// search button is the window's action with the box's text; another
/// frame's click is not.
///
/// Fails when `set_rows` leaves the spare rows visible.
#[test]
fn rows_show_and_the_button_searches() {
    let mut t = tree();
    let mut w = TradeWindow::open(&mut t, "Trade", "Search", "Powered by site");
    w.set_rows(&mut t, &[row(1), row(2)]);
    assert_eq!(w.shown(), 2);
    let [sender, message] = w.row(1).expect("row 1");
    assert!(t.visible(sender) && t.visible(message));
    let [spare, _] = w.row(2).expect("a spare row");
    assert!(!t.visible(spare), "a spare row hides");
    let many: Vec<TradeRowView> = (0..u32::try_from(ROWS).unwrap() + 3).map(row).collect();
    w.set_rows(&mut t, &many);
    assert_eq!(w.shown(), ROWS + 3);
    assert!(w.row(ROWS + 2).is_some(), "built past ROWS");
    assert_eq!(
        w.on_notify(&mut t, Notify::Activated(w.search)),
        Some(TradeWindowAction::Search(Vec::new()))
    );
    assert_eq!(
        w.on_notify(&mut t, Notify::Activated(w.footer)),
        Some(TradeWindowAction::Site)
    );
    let (list, foot) = (t.rect(w.list).unwrap(), t.rect(w.footer).unwrap());
    assert!(foot.y >= list.bottom(), "{foot:?} under {list:?}");
    assert_eq!(w.on_notify(&mut t, Notify::Activated(w.window)), None);
    assert!(!w.take_closed(&mut t));
    w.close(&mut t);
}

/// Enter in the focused search box searches, as the module docs promise.
/// Fails if the box does not submit on Enter: the key is consumed and no
/// search is asked for.
#[test]
fn enter_in_the_box_searches() {
    use crate::game::{KeyEvent, Modifiers, UiKey};
    let mut t = tree();
    let w = TradeWindow::open(&mut t, "Trade", "Search", "Powered by site");
    t.set_key_focus(Some(w.edit));
    let notifies = t
        .key(KeyEvent {
            key: UiKey::Enter,
            pressed: true,
            mods: Modifiers::default(),
            repeat: false,
        })
        .notifies;
    let searches: Vec<_> = notifies
        .into_iter()
        .filter_map(|n| w.on_notify(&mut t, n))
        .collect();
    assert_eq!(searches, [TradeWindowAction::Search(Vec::new())]);
    w.close(&mut t);
}

/// Presses and releases the primary button at `p`: the release's notifies.
fn click(t: &mut Tree, p: [f32; 2]) -> Vec<Notify> {
    t.input(crate::game::GameInput::PointerMoved(p));
    t.input(crate::game::GameInput::PointerButton {
        pos: p,
        primary: true,
        pressed: true,
    });
    t.input(crate::game::GameInput::PointerButton {
        pos: p,
        primary: true,
        pressed: false,
    })
}

/// The corner grip sizes the window; the box and the list
/// widen, the button keeps the right edge, a message widens with the list.
/// Fails when the window is not resizable.
#[test]
fn its_grip_sizes_it_and_the_box_list_and_button_follow() {
    let mut t = tree();
    let mut w = TradeWindow::open(&mut t, "Trade", "Search", "Powered by site");
    w.set_rows(&mut t, &[row(1)]);
    let before = t.rect(w.window).unwrap();
    let edit = t.rect(w.edit).unwrap();
    let button = t.rect(w.search).unwrap();
    let message = t.rect(w.row(0).unwrap()[1]).unwrap();
    let corner = [before.x + before.w - 2.0, before.y + before.h - 2.0];
    let to = [corner[0] + 100.0, corner[1] + 40.0];
    crate::game::test_support::drag(&mut t, corner, to);
    let after = t.rect(w.window).unwrap();
    assert!((after.w - before.w - 100.0).abs() < 1e-3, "{after:?}");
    assert!((t.rect(w.edit).unwrap().w - edit.w - 100.0).abs() < 1e-3);
    assert!((t.rect(w.search).unwrap().x - button.x - 100.0).abs() < 1e-3);
    let grown = t.rect(w.row(0).unwrap()[1]).unwrap();
    assert!((grown.w - message.w - 100.0).abs() < 1e-3, "{grown:?}");
}

/// The search box is the
/// client's edit height beside its button and its DRAWN frame is centred on the button's drawn body (each art's clear
/// rows taken off). Fails with equal rects (the box's frame off the body's
/// centre).
#[test]
fn the_search_box_lines_up_with_its_button() {
    use crate::game::toolbox::{BUTTON_CLEAR, EDIT_CLEAR, edit_height_beside};
    let mut t = tree();
    let w = TradeWindow::open(&mut t, "Trade", "Search", "Powered by site");
    let (edit, button) = (t.rect(w.edit).unwrap(), t.rect(w.search).unwrap());
    let drawn = |r: crate::game::Rect, c: [f32; 2]| (r.y + c[0], r.y + r.h - c[1]);
    let (e, b) = (drawn(edit, EDIT_CLEAR), drawn(button, BUTTON_CLEAR));
    let mid = |(top, bottom): (f32, f32)| f32::midpoint(top, bottom);
    assert!((mid(e) - mid(b)).abs() < 1e-3, "centres {e:?} {b:?}");
    assert!(
        (edit.h - edit_height_beside(button.h)).abs() < 1e-3,
        "{edit:?}"
    );
}

/// A click on a shown row's sender is that row's
/// `Author`; the age and message are not clickable. Fails when the sender is a
/// plain label (no notify).
#[test]
fn a_click_on_a_sender_is_its_rows_author() {
    let mut t = tree();
    let mut w = TradeWindow::open(&mut t, "Trade", "Search", "Powered by site");
    w.set_rows(&mut t, &[row(1), row(2)]);
    let sender = t.abs_rect(w.row(1).unwrap()[0]).unwrap();
    let notes = click(&mut t, [sender.x + 4.0, sender.y + sender.h / 2.0]);
    let actions: Vec<_> = notes
        .into_iter()
        .filter_map(|n| w.on_notify(&mut t, n))
        .collect();
    assert_eq!(actions, [TradeWindowAction::Author(1)]);
    let age = t.abs_rect(w.age(1).unwrap()).unwrap();
    let notes = click(&mut t, [age.x + 4.0, age.y + age.h / 2.0]);
    assert!(
        notes.into_iter().all(|n| w.on_notify(&mut t, n).is_none()),
        "the age is not a sender"
    );
    assert!(
        age.y >= sender.y + sender.h - 1e-3,
        "the age under the name"
    );
}

/// `set_ages` puts each row's age key on its label.
#[test]
fn each_row_takes_its_age() {
    use eden_client::eden_text::EdenText;
    let mut t = tree();
    let mut w = TradeWindow::open(&mut t, "Trade", "Search", "Powered by site");
    w.set_rows(&mut t, &[row(1), row(2)]);
    let key = StringKey::Eden {
        text: EdenText::TradeAgeSeconds,
        num: Some(30),
    };
    w.set_ages(&mut t, &[key, key]);
    let label = w.age(1).unwrap();
    let got = t
        .control_mut::<crate::game::widgets::label::Label>(label)
        .and_then(|l| l.text_key());
    assert_eq!(got, Some(key));
}

/// The window over synthetic faces (a character 6 wide) with posts whose
/// texts have landed.
struct Fix {
    t: Tree,
    res: crate::game::Resources,
    w: TradeWindow,
}

impl Fix {
    fn new() -> Self {
        use crate::game::test_support;
        let mut t = test_support::tree([1280, 800]);
        let mut res = test_support::resources();
        test_support::insert_ascii_faces(&mut res);
        let w = TradeWindow::open(&mut t, "Trade", "Search", "Powered by site");
        Self { t, res, w }
    }

    /// Shows `posts` (id, message) and lands their texts; post `i`'s
    /// sender is "Name".
    fn show(&mut self, posts: &[(u32, &str)]) {
        let rows: Vec<TradeRowView> = posts.iter().map(|&(i, _)| row(i)).collect();
        self.w.set_rows(&mut self.t, &rows);
        // Asked for by measuring; then they land.
        self.w.measure(&mut self.t, &mut self.res);
        for &(i, message) in posts {
            self.land(i, "Name");
            self.land(i + 100, message);
        }
        self.w.measure(&mut self.t, &mut self.res);
    }

    fn land(&mut self, id: u32, text: &str) {
        use eden_client::ui_art::RichText;
        use eden_client::ui_strings::{Landed, UiText};
        let epoch = 0;
        self.res.strings().land(Landed {
            key: StringKey::Id(id),
            epoch,
            result: Ok(std::sync::Arc::new(UiText::from_rich(RichText::from_text(
                text,
            )))),
        });
    }

    fn widen(&mut self, by: f32) {
        let r = self.t.rect(self.w.window).unwrap();
        let r = crate::game::Rect { w: r.w + by, ..r };
        self.t.set_rect(self.w.window, r);
        self.w.measure(&mut self.t, &mut self.res);
    }

    /// Row `i`'s message on screen.
    fn message(&self, i: usize) -> crate::game::Rect {
        self.t.abs_rect(self.w.row(i).unwrap()[1]).unwrap()
    }

    fn sender(&self, i: usize) -> crate::game::Rect {
        self.t.abs_rect(self.w.row(i).unwrap()[0]).unwrap()
    }

    fn pos(&mut self) -> i32 {
        let list = self.w.list;
        self.t.control_mut::<ScrollView>(list).unwrap().pos()
    }

    fn scroll(&mut self, pos: i32) {
        let list = self.w.list;
        self.t.control_mut::<ScrollView>(list).unwrap().set_pos(pos);
    }

    fn button(&mut self, pos: [f32; 2], pressed: bool) -> Vec<TradeWindowAction> {
        let notes = self.t.input(crate::game::GameInput::PointerButton {
            pos,
            primary: true,
            pressed,
        });
        let (w, t) = (&self.w, &mut self.t);
        notes
            .into_iter()
            .filter_map(|n| w.on_notify(t, n))
            .collect()
    }
}

/// Words, then one word wider than any column.
fn long() -> String {
    format!("{}{}", "word ".repeat(30), "x".repeat(150))
}

fn centre(r: crate::game::Rect) -> [f32; 2] {
    [r.x + r.w * 0.5, r.y + r.h * 0.5]
}

/// At the least window width a message wraps inside its column, words and a
/// word wider than it alike; its row is as tall as the text and the next one
/// starts under it; a short one keeps the height of the name and the age.
/// Fails with the message `NO_WRAP` (one line, wider than the column).
#[test]
fn a_message_wraps_in_its_column_at_the_least_width() {
    let mut f = Fix::new();
    f.show(&[(1, &long()), (2, "short")]);
    f.w.narrow(&mut f.t);
    f.w.measure(&mut f.t, &mut f.res);
    let (first, second) = (f.message(0), f.message(1));
    let id = f.w.row(0).unwrap()[1];
    let inks = f.t.paint_text_inks(&mut f.res);
    let ink = inks.iter().find(|i| i.frame == id).expect("drawn");
    assert!(ink.wraps && ink.lines > 5, "{ink:?}");
    let k = f.t.scale().px_per_unit;
    let right = ink.visible.x + ink.visible.w;
    assert!(right <= first.right() * k + 1.0, "{ink:?} in {first:?}");
    assert!(ink.visible.h <= first.h * k + 1.0, "{ink:?} in {first:?}");
    assert!((second.h - f.w.row_h).abs() < 1e-3, "{second:?}");
    assert!((second.y - first.bottom() - ROW_GAP).abs() < 1e-3);
}

/// A wider window gives the text fewer lines and the rows under it move up;
/// back at the old width they are where they were. The same frame again
/// moves nothing. Fails when the width is left out of `Metrics` (the old
/// heights stay).
#[test]
fn a_resize_wraps_the_messages_again() {
    let mut f = Fix::new();
    f.show(&[(1, &long()), (2, "short")]);
    f.w.narrow(&mut f.t);
    f.w.measure(&mut f.t, &mut f.res);
    let (first, second) = (f.message(0), f.message(1));
    f.widen(300.0);
    assert!(f.message(0).h < first.h, "{:?} {first:?}", f.message(0));
    assert!(f.message(1).y < second.y);
    f.widen(-300.0);
    assert_eq!((f.message(0), f.message(1)), (first, second));
    let passes = f.t.layout_passes();
    f.w.measure(&mut f.t, &mut f.res);
    f.t.settle_layout();
    f.t.settle_layout();
    assert!(f.t.layout_passes() <= passes + 1, "nothing placed again");
}

/// The messages start right of the widest name or age, however short the
/// names are, and no further right than the widest column. An age that gets
/// longer moves them, one that gets shorter does not; another list has its
/// own column.
///
/// Fails when the ages are left out of `fit_senders`, the column is fitted
/// again at every measure, or another list keeps `fitted`.
#[test]
fn the_sender_column_is_as_wide_as_its_texts() {
    use super::{COLUMN_GAP, GAP, SENDER_W};
    let mut f = Fix::new();
    let widest = SENDER_W + GAP;
    let left = |f: &Fix| f.message(0).x - f.sender(0).x;
    f.w.set_rows(&mut f.t, &[row(1)]);
    f.w.measure(&mut f.t, &mut f.res);
    assert!((left(&f) - widest).abs() < 1e-3, "nothing landed yet");
    f.show(&[(1, "a"), (2, &long())]);
    let name = f.sender(0).w;
    assert!((left(&f) - name - COLUMN_GAP).abs() < 1e-3, "{}", left(&f));
    let right = f.message(1).right();
    let age = |f: &mut Fix, id: u32, text: &str| {
        let key = StringKey::Id(id);
        f.w.set_ages(&mut f.t, &[key, key]);
        f.w.measure(&mut f.t, &mut f.res);
        f.land(id, text);
        f.w.measure(&mut f.t, &mut f.res);
        left(f)
    };
    let long_age = age(&mut f, 901, "59 seconds ago");
    assert!(long_age > name + COLUMN_GAP + 1.0, "{long_age}");
    assert!(
        (f.message(1).right() - right).abs() < 1e-3,
        "its right edge"
    );
    let short_age = age(&mut f, 902, "1 day");
    assert!((short_age - long_age).abs() < 1e-3, "{short_age}");
    f.show(&[(3, "c")]);
    assert!(left(&f) < long_age - 1.0, "another list: {}", left(&f));
    let far = age(&mut f, 903, &"x".repeat(80));
    assert!((far - widest).abs() < 1e-3, "{far}");
}

/// A row that showed another post is as tall and its name as wide as the new
/// post's texts, though it draws the old ones until those land.
///
/// Fails when `landed_size` answers for the old text.
#[test]
fn a_reused_row_is_measured_for_its_new_texts() {
    let mut f = Fix::new();
    f.show(&[(1, &long())]);
    assert!(f.message(0).h > f.w.row_h + 1.0);
    f.show(&[(2, "short")]);
    assert!((f.message(0).h - f.w.row_h).abs() < 1e-3, "the old height");
}

/// A line between two rows, in the gap: none above the first row, none
/// under the last, none for a spare row. Fails when each row's line shows (one
/// too many).
#[test]
fn a_line_parts_two_rows() {
    let mut f = Fix::new();
    let lines = |f: &Fix| -> Vec<f32> {
        let shown = f.w.rows.iter().filter(|r| f.t.visible(r.line));
        shown.map(|r| f.t.abs_rect(r.line).unwrap().y).collect()
    };
    assert_eq!(lines(&f).len(), 0, "no posts");
    f.show(&[(1, "a"), (2, &long()), (3, "c")]);
    let ys = lines(&f);
    assert_eq!(ys.len(), 2);
    for (i, y) in ys.iter().enumerate() {
        assert!(*y > f.message(i).bottom() && *y < f.message(i + 1).y);
    }
    f.show(&[(3, "c")]);
    assert_eq!(lines(&f).len(), 0, "one post");
}

/// Whether an upload is a sender's text with a line under it: its gold
/// across the band's last row, which the glyphs do not reach.
fn underlined(uploads: &[crate::game::GameUpload]) -> bool {
    uploads.iter().any(|u| {
        let row = usize::try_from(u.size[0]).unwrap() * 4;
        let last = u.rgba.rchunks_exact(row.max(4)).next().unwrap_or_default();
        // A band keeps 4 bits of a channel: the full ones only.
        let gold = |c: &[u8; 4]| [c[0], c[2], c[3]] == [0xff, 0, 0xff];
        !last.is_empty() && last.as_chunks().0.iter().all(gold)
    })
}

/// What the frame at `p` draws: the lit rows' fills and whether a text got
/// an underline (a row filled across its band) this frame.
fn hover(f: &mut Fix, p: [f32; 2]) -> (usize, bool) {
    f.t.input(crate::game::GameInput::PointerMoved(p));
    let frame = f.t.frame(&mut f.res);
    let lit = frame
        .draws
        .iter()
        .flat_map(|d| d.mesh.vertices.as_chunks::<4>().0)
        .filter(|quad| quad.iter().all(|v| v.color.a() == ROW_HOVER[3]))
        .count();
    (lit, underlined(&frame.uploads))
}

/// The row under the pointer is lit, its sender underlined only while the
/// pointer is on the name; a click on the message or on the free ground
/// right of the name is nothing. Fails without the underline in
/// `SenderLabel::draw`.
#[test]
fn the_row_is_lit_and_the_name_underlined_under_the_pointer() {
    let mut f = Fix::new();
    f.show(&[(1, "a"), (2, "b")]);
    let name = f.sender(1);
    assert!(name.w < 30.0, "its text's width: {name:?}");
    let away = [2.0, 2.0];
    assert_eq!(hover(&mut f, away), (0, false));
    let message = centre(f.message(1));
    assert_eq!(hover(&mut f, message), (1, false), "the row");
    assert_eq!(hover(&mut f, centre(name)), (1, true), "the name");
    let ground = [name.right() + 10.0, name.y + name.h * 0.5];
    assert_eq!(hover(&mut f, ground), (1, false), "right of the name");
    assert_eq!(hover(&mut f, away), (0, false));
    for (p, want) in [
        (message, None),
        (ground, None),
        (centre(name), Some(TradeWindowAction::Author(1))),
    ] {
        f.t.input(crate::game::GameInput::PointerMoved(p));
        assert_eq!(f.button(p, true), []);
        assert_eq!(f.button(p, false), Vec::from_iter(want));
    }
}

/// Scrolled down, new posts, one that goes above and the late text of a new
/// one leave the post being read where it is on screen; at the top the
/// newest shows. Fails when `place` ignores the reading (the rows move by the
/// new posts' height).
#[test]
fn new_posts_do_not_move_what_is_read() {
    let mut f = Fix::new();
    let text = long();
    let posts: Vec<(u32, &str)> = (20..50).map(|i| (i, text.as_str())).collect();
    f.show(&posts);
    let first = f.message(0);
    let mut more = vec![(10, text.as_str()), (11, "short")];
    more.extend(&posts);
    f.show(&more);
    assert_eq!(f.pos(), 0, "at the top");
    assert_eq!(f.message(0), first, "the newest shows");
    // Into post 24, two posts above it new and one gone.
    f.show(&posts);
    let y = f.w.rows[4].y;
    #[allow(clippy::cast_possible_truncation, reason = "a small height")]
    f.scroll(y as i32 + 7);
    let read = f.message(4);
    let rows: Vec<TradeRowView> = more.iter().map(|&(i, _)| row(i)).collect();
    f.w.set_rows(&mut f.t, &rows);
    assert_eq!(f.message(6), read, "its text not landed yet");
    f.show(&more);
    assert_eq!(f.message(6), read, "landed");
    more.remove(3);
    f.show(&more);
    assert_eq!(f.message(5), read, "one above it gone");
    // The post read goes itself: the next one keeps its place.
    let next = f.message(6);
    more.remove(5);
    f.show(&more);
    assert_eq!(f.message(5), next);
    // Another list: from its top.
    f.show(&[(60, "new")]);
    assert_eq!(f.pos(), 0);
}

/// Posts arriving between press and release on a name: the release is no
/// click of the post now under the pointer; the pressed post's name keeps
/// the press and takes the release where it went. Fails when a refilled frame
/// keeps `pressed` (another name).
#[test]
fn a_row_moving_under_a_press_clicks_no_other_name() {
    let mut f = Fix::new();
    f.show(&[(1, "a"), (2, "b")]);
    let at = centre(f.sender(0));
    f.t.input(crate::game::GameInput::PointerMoved(at));
    assert_eq!(f.button(at, true), []);
    f.show(&[(3, "c"), (1, "a"), (2, "b")]);
    assert_eq!(f.button(at, false), []);
    f.t.input(crate::game::GameInput::PointerMoved(at));
    assert_eq!(f.button(at, true), []);
    f.show(&[(6, "f"), (3, "c"), (1, "a"), (2, "b")]);
    let moved = centre(f.sender(1));
    f.t.input(crate::game::GameInput::PointerMoved(moved));
    assert_eq!(f.button(moved, false), [TradeWindowAction::Author(1)]);
    f.t.input(crate::game::GameInput::PointerMoved(at));
    // Row 0 is post 6 now; pressed, it goes and others take its place.
    assert_eq!(f.button(at, true), []);
    f.show(&[(4, "d"), (5, "e")]);
    assert_eq!(f.button(at, false), []);
}

/// The window with a strip of the favor (`56m 30s`) and three prices, and
/// resources that measure them.
fn with_strip() -> (Tree, crate::game::Resources, TradeWindow) {
    use super::{StripFavor, StripView};
    let mut t = crate::game::test_support::tree([1280, 800]);
    let mut res = crate::game::test_support::resources();
    crate::game::test_support::insert_ascii_faces(&mut res);
    let mut w = TradeWindow::open(&mut t, "Trade", "Search", "Powered by site");
    w.add_strip(&mut t, "Whose favor", StringKey::Id(0));
    let favor = StripFavor {
        label: Some(StringKey::Eden {
            text: eden_client::eden_text::EdenText::TradeFavorNone,
            num: None,
        }),
        value: "56m 30s".to_owned(),
        held: true,
    };
    let prices = ["22k", "170g", "1.70k"].map(|p| (None, p.to_owned()));
    let view = StripView {
        favor: Some(favor),
        prices: prices.to_vec(),
    };
    w.set_strip(&mut t, Some(view));
    w.measure_strip(&mut t, &mut res);
    (t, res, w)
}

/// The strip stands between the search row and the list, its parts from the
/// right edge without overlap; hidden, the list has its place back.
/// Catches a strip over the rows, and a list that stays moved.
#[test]
fn the_strip_stands_over_the_list() {
    let (mut t, _, mut w) = with_strip();
    let strip = w.strip.as_ref().unwrap();
    let (row, button) = (t.rect(strip.row).unwrap(), t.rect(strip.button).unwrap());
    let [label, value] = [strip.label, strip.value].map(|id| t.rect(id).unwrap());
    let list = t.rect(w.list).unwrap();
    assert!(row.y >= t.rect(w.search).unwrap().bottom() && row.bottom() <= list.y);
    assert!((button.right() - row.w).abs() < 1e-3, "{button:?}");
    assert!(label.x >= 0.0 && label.right() <= value.x && value.right() <= button.x);
    let texts = strip.prices.iter().map(|p| t.rect(p.text).unwrap());
    assert!(texts.clone().all(|r| r.w > 0.0 && r.right() <= button.w));
    w.set_strip(&mut t, None);
    let alone = t.rect(w.list).unwrap();
    assert!(alone.y < list.y && (alone.bottom() - list.bottom()).abs() < 1e-3);
}

/// A narrower window drops the prices first, then the favor's name; the
/// time stays. Catches parts over each other, or the time dropped.
#[test]
fn a_narrow_strip_drops_the_prices_then_the_name() {
    let (mut t, mut res, mut w) = with_strip();
    let mut seen = Vec::new();
    for width in (20_u16..=600).rev().step_by(10) {
        let strip = w.strip.as_mut().unwrap();
        let r = t.rect(strip.row).unwrap();
        let narrow = crate::game::Rect::new(r.x, r.y, f32::from(width), r.h);
        crate::game::toolbox::put(&mut t, strip.row, narrow);
        strip.measure(&mut t, &mut res);
        let shown = [strip.button, strip.label, strip.value].map(|id| t.visible(id));
        if seen.last() != Some(&shown) {
            seen.push(shown);
        }
    }
    assert_eq!(
        seen,
        [
            [true, true, true],
            [false, true, true],
            [false, false, true]
        ]
    );
}

/// The prices are one button; its list drops under it, on the screen, and
/// stays through the button's own press and a changed price; a press
/// outside closes it.
/// Catches a list the button's press closes (it would open again at once), and
/// one torn off by a new price.
#[test]
fn the_prices_drop_the_list() {
    let (mut t, mut res, mut w) = with_strip();
    let button = w.prices_button().unwrap();
    let at = t.abs_rect(button).unwrap();
    let on = [at.x + at.w / 2.0, at.y + at.h / 2.0];
    let pressed = click(&mut t, on);
    assert_eq!(pressed, [Notify::Activated(button)], "icons take no press");
    assert_eq!(
        w.on_notify(&mut t, Notify::Activated(button)),
        Some(TradeWindowAction::Prices)
    );
    let tab = eden_client::qol::material_prices::Tab::Common;
    let mut popup = w.drop_prices(&mut t, tab).unwrap();
    popup.measure(&mut t, &mut res);
    let r = t.rect(popup.frame()).unwrap();
    assert!(
        r.y >= at.bottom() && r.bottom() <= 800.0 && r.x >= 0.0,
        "{r:?}"
    );
    assert!((r.right() - at.right()).abs() < 1e-3, "{r:?} under {at:?}");
    let mut view = w.strip(&t).unwrap().clone();
    view.prices[1].1 = "1.25k".to_owned();
    w.set_strip(&mut t, Some(view));
    w.measure_strip(&mut t, &mut res);
    assert!(popup.is_open(&t), "a new price");
    assert_eq!(click(&mut t, on), [Notify::Activated(button)]);
    assert!(popup.is_open(&t), "the button's press is the host's");
    click(&mut t, [2.0, 798.0]);
    assert!(!popup.is_open(&t), "a press outside");
}
