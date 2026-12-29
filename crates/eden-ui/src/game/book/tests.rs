#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test fixtures")]

use eden_client::ui_art::RichText;

use super::*;
use crate::game::test_support;

fn text(s: &str) -> LabelText {
    LabelText::Authored(RichText::from_text(s))
}

fn model(pages: u32) -> BookModel {
    let entry = |page| TocEntry {
        page,
        title: Some(text("A page")),
        add: match page {
            1 => AddPage::Owned,
            2 => AddPage::Addable(77),
            _ => AddPage::Hidden,
        },
    };
    BookModel {
        title: Some(text("A book")),
        image: Some(1),
        subtitle: Some(2),
        left: (1..pages.min(10)).map(entry).collect(),
        right: (pages.min(10)..pages.min(19)).map(entry).collect(),
        numbered: true,
        pages: pages.saturating_sub(1),
        open: None,
        mission: None,
        flip_from: None,
    }
}

/// The book of [`model`] open at `page`.
fn open_at(pages: u32, page: u32) -> BookModel {
    BookModel {
        open: Some(OpenPage {
            page,
            title: Some(text("A page")),
            body: Some(text("The page's text.")),
            picture: Some(3),
            owned: true,
            add: AddPage::Owned,
            remove: false,
        }),
        ..model(pages)
    }
}

/// The book open on `m`, laid out with its text measured.
fn laid_out(m: BookModel) -> (Tree, BookWindow) {
    let mut res = test_support::resources();
    test_support::insert_ascii_faces(&mut res);
    let mut t = test_support::tree([1280, 800]);
    let w = BookWindow::open(&mut t, m);
    w.layout(&mut t, &mut res);
    (t, w)
}

/// The book of [`model`] open at its page 2, not in the book (its item
/// `77` carried), with the remove and Enter Mission buttons asked for.
fn open_empty() -> BookModel {
    let mut m = open_at(7, 2);
    if let Some(o) = m.open.as_mut() {
        o.owned = false;
        o.add = AddPage::Addable(77);
        o.remove = true;
    }
    m.mission = Some(false);
    m
}

/// The empty page (not in the book): no title or text; the page number at
/// the foot; 100 down the `103 x 101` picture centred, 20, the text, 20,
/// then the add button and its text centred across as one row, the button
/// adding the page. The left page: the Enter Mission button at the foot
/// (at least 100 wide, centred, disabled here), no remove button (the
/// page is not in the book). **Fails if** the empty page draws the owned
/// page's frames, or its rows move.
#[test]
fn the_empty_page_shows_its_picture_text_and_add_row() {
    let mut res = test_support::resources();
    test_support::insert_ascii_faces(&mut res);
    let mut t = test_support::tree([1280, 800]);
    let w = BookWindow::open(&mut t, open_empty());
    w.layout(&mut t, &mut res);
    let right = &w.pages[1];
    assert!(right.title.is_none() && right.body.is_none());
    let empty = right.empty.as_ref().expect("empty page");
    let art = t.rect(empty.art).expect("art");
    let x0 = BOOKMARK_OVERHANG + PAGE_W + PAGE_BORDER[1][0];
    let inner = PAGE_W - PAGE_BORDER[1][0] - PAGE_BORDER[1][2];
    assert_eq!((art.w, art.h), (EMPTY_SIZE[0], EMPTY_SIZE[1]));
    assert!(
        (art.y - (PAGE_BORDER[1][3] + EMPTY_TOP)).abs() < 1e-3,
        "{art:?}"
    );
    assert!(
        (art.x - (x0 + (inner - art.w) * 0.5)).abs() < 1e-3,
        "{art:?}"
    );
    let text = t.rect(empty.text.0).expect("text");
    assert!(
        (text.y - (art.y + art.h + EMPTY_GAP)).abs() < 1e-3,
        "{text:?}"
    );
    let (add, (add_text, _)) = empty.add.as_ref().expect("add row");
    let add_at = t.rect(*add).expect("add");
    let label_at = t.rect(*add_text).expect("add text");
    assert!(
        (add_at.y - (text.y + text.h + EMPTY_GAP)).abs() < 1e-3,
        "{add_at:?}"
    );
    assert!(
        (label_at.x - (add_at.x + ADD_BUTTON + ADD_GAP)).abs() < 1e-3,
        "{label_at:?}"
    );
    let row = (add_at.x - x0, x0 + inner - (label_at.x + label_at.w));
    assert!((row.0 - row.1).abs() < 1e-3, "{row:?}");
    assert_eq!(w.notify(Notify::Activated(*add)), BookNotify::AddPage(2));
    let number = t
        .rect(right.number.as_ref().expect("number").0)
        .expect("number");
    assert!(
        (number.y + number.h - (SPREAD[1] - PAGE_BORDER[1][1])).abs() < 1e-3,
        "{number:?}"
    );
    let left = &w.pages[0];
    assert!(left.image.is_none());
    assert_eq!(left.buttons.len(), 1);
    let (mission, text_id) = left.buttons[0];
    assert_eq!(text_id, ENTER_MISSION_TEXT);
    let mission_at = t.rect(mission).expect("mission");
    let [l0, foot, r0, _] = PAGE_BORDER[0];
    assert!(
        mission_at.w >= BUTTON_MIN_W
            && (mission_at.y + mission_at.h - (SPREAD[1] - foot)).abs() < 1e-3,
        "{mission_at:?}"
    );
    assert!(
        (mission_at.x - (BOOKMARK_OVERHANG + l0 + (PAGE_W - l0 - r0 - mission_at.w) * 0.5)).abs()
            < 1e-3,
        "{mission_at:?}"
    );
    assert!(!t.is_enabled(mission));
    assert_eq!(
        w.notify(Notify::Activated(mission)),
        BookNotify::EnterMission
    );
}

/// An owned page with the remove flag: the remove button stacks over Enter
/// Mission at the left page's foot and asks to remove its page. **Fails if** the
/// buttons swap or the remove notify loses its page.
#[test]
fn an_owned_page_stacks_remove_over_enter_mission() {
    let mut res = test_support::resources();
    test_support::insert_ascii_faces(&mut res);
    let mut t = test_support::tree([1280, 800]);
    let mut m = open_at(7, 3);
    if let Some(o) = m.open.as_mut() {
        o.remove = true;
    }
    m.mission = Some(true);
    let w = BookWindow::open(&mut t, m);
    w.layout(&mut t, &mut res);
    let left = &w.pages[0];
    let ids: Vec<u32> = left.buttons.iter().map(|b| b.1).collect();
    assert_eq!(ids, [ENTER_MISSION_TEXT, REMOVE_TEXT]);
    let mission = t.rect(left.buttons[0].0).expect("mission");
    let remove = t.rect(left.buttons[1].0).expect("remove");
    assert!(
        (remove.y + remove.h - mission.y).abs() < 1e-3,
        "{remove:?} {mission:?}"
    );
    assert_eq!(
        w.notify(Notify::Activated(left.buttons[1].0)),
        BookNotify::RemovePage(3)
    );
    assert!(w.pages[1].empty.is_none());
}

/// The cover is the image frame's `240 × 330`, so the subtitle under it
/// stays on the right page. **Fails if** the cover takes its texture's size
/// again (the subtitle then lands below the book).
#[test]
fn the_cover_is_240_by_330_and_the_subtitle_stays_on_the_page() {
    let (t, w) = laid_out(model(7));
    let cover = t.rect(w.pages[1].image.expect("cover")).expect("cover");
    assert_eq!((cover.w, cover.h), (COVER[0], COVER[1]));
    let [l0, foot, r0, _] = PAGE_BORDER[1];
    let inner = PAGE_W - l0 - r0;
    assert!(
        (cover.x - (BOOKMARK_OVERHANG + PAGE_W + l0 + (inner - COVER[0]) * 0.5)).abs() < 1e-3,
        "{cover:?}"
    );
    let sub = t
        .rect(w.pages[1].subtitle.as_ref().expect("subtitle").0)
        .expect("subtitle");
    assert!(sub.y + sub.h <= SPREAD[1] - foot, "{sub:?}");
}

/// An entry's title turns to its page; the add button asks for its page
/// and is enabled only with a page item; the contents bookmark is off.
/// **Fails if** a link maps to the wrong page or an owned page's button
/// takes clicks.
#[test]
fn an_entry_turns_to_its_page_and_its_add_button_adds_it() {
    let mut t = test_support::tree([1280, 800]);
    let w = BookWindow::open(&mut t, model(7));
    let row = |i: usize| &w.pages[0].rows[i];
    let title = row(2).title.as_ref().expect("title").0;
    assert_eq!(w.notify(Notify::Activated(title)), BookNotify::Goto(3));
    assert_eq!(
        w.notify(Notify::Activated(row(1).add)),
        BookNotify::AddPage(2)
    );
    assert!(t.is_enabled(row(1).add));
    assert!(!t.is_enabled(row(0).add) && !t.is_enabled(row(2).add));
    assert_eq!(w.notify(Notify::Activated(w.contents)), BookNotify::Goto(0));
}

/// An open page: the book's name and the picture on the left, the title,
/// text and number on the right; the contents bookmark is on; a right
/// corner turns on, a left one back, not past the last page. **Fails if**
/// the turns run past the book or the number leaves the foot.
#[test]
fn an_open_page_shows_its_picture_text_and_number_and_turns_at_the_corners() {
    let (mut t, w) = laid_out(open_at(7, 3));
    assert!(t.is_enabled(w.contents));
    let pic = t.rect(w.pages[0].image.expect("picture")).expect("picture");
    assert_eq!((pic.w, pic.h), (COVER[0], COVER[1]));
    let n = t
        .rect(w.pages[1].number.as_ref().expect("number").0)
        .expect("number");
    assert!(
        (n.y + n.h - (SPREAD[1] - PAGE_BORDER[1][1])).abs() < 1e-3,
        "{n:?}"
    );
    let body = t
        .rect(w.pages[1].body.as_ref().expect("body").0)
        .expect("body");
    assert!(body.y + body.h <= n.y, "{body:?} {n:?}");
    let turn = |on| Notify::Selected {
        id: w.window,
        index: u32::from(on),
    };
    assert_eq!(w.notify(turn(true)), BookNotify::Goto(4));
    assert_eq!(w.notify(turn(false)), BookNotify::Goto(2));
    let last = BookWindow::open(&mut t, open_at(7, 6));
    assert_eq!(last.notify(turn_of(&last, true)), BookNotify::Pass);
    assert_eq!(corner([10.0, 440.0]), Some(false));
    assert_eq!(corner([500.0, 10.0]), Some(true));
    assert_eq!(corner([300.0, 200.0]), None);
}

fn turn_of(w: &BookWindow, on: bool) -> Notify {
    Notify::Selected {
        id: w.window,
        index: u32::from(on),
    }
}

/// The spread sits in the screen's middle; the close bookmark hangs off the
/// right page at `506, 380`, the contents one off the left at `-58, 380`
/// (disabled on the contents), y up from the foot: both 34 from the top;
/// the close bookmark closes. **Fails if** the bookmarks swap or drop to
/// the foot (y read from the top).
#[test]
fn the_bookmarks_hang_off_the_spread_and_close_closes() {
    let (t, w) = laid_out(model(7));
    let r = t.rect(w.window).expect("window");
    assert_eq!((r.w, r.h), (512.0 + 2.0 * BOOKMARK_OVERHANG, 450.0));
    assert!((r.x + r.w * 0.5 - 640.0).abs() <= 1.0, "{r:?}");
    let close = t.rect(w.close).expect("close");
    assert_eq!(
        (close.x, close.y, close.w, close.h),
        (BOOKMARK_OVERHANG + 506.0, 34.0, 64.0, 36.0)
    );
    let contents = t.rect(w.contents).expect("contents");
    assert_eq!((contents.x, contents.y), (0.0, 34.0));
    assert!(!t.is_enabled(w.contents));
    assert_eq!(w.notify(Notify::Activated(w.close)), BookNotify::Close);
}

/// Six pages list on the left; the right page lists nothing, so it shows
/// the cover image and subtitle. Inside the left page's border: the book's
/// name at the top from the left, the rule under it, an entry's number
/// ending at the right and its title after the add button and 2. **Fails
/// if** the border is dropped (the name back on the page's edge) or the
/// rule leaves the name.
#[test]
fn the_left_page_lists_the_pages_and_the_right_shows_the_cover() {
    let (t, w) = laid_out(model(7));
    let [left, right] = &w.pages;
    assert_eq!(left.rows.len(), 6);
    assert!(right.rows.is_empty());
    assert!(left.image.is_none() && right.image.is_some() && right.subtitle.is_some());
    let [l0, _, r0, top] = PAGE_BORDER[0];
    let row = &left.rows[0];
    let n = t
        .rect(row.number.as_ref().expect("number").0)
        .expect("number");
    assert!(
        (n.x + n.w - (BOOKMARK_OVERHANG + PAGE_W - r0)).abs() < 1e-3,
        "{n:?}"
    );
    let title = t.rect(row.title.as_ref().expect("title").0).expect("title");
    assert!(
        (title.x - (BOOKMARK_OVERHANG + l0 + ADD_BUTTON + 2.0)).abs() < 1e-3,
        "{title:?}"
    );
    let heading = t
        .rect(left.title.as_ref().expect("heading").0)
        .expect("heading");
    assert_eq!(
        (heading.x, heading.y, heading.w),
        (BOOKMARK_OVERHANG + l0, top, PAGE_W - l0 - r0)
    );
    let rule = t.rect(left.rule.expect("rule")).expect("rule");
    assert_eq!(
        (rule.y, rule.w, rule.h),
        (heading.y + heading.h, heading.w, Rule::H)
    );
    assert!(title.y > rule.y + rule.h, "the list sits under the rule");
    let second = t
        .rect(left.rows[1].title.as_ref().expect("title").0)
        .expect("title");
    assert!(second.y > title.y, "rows stack down");
}

/// The entries stack at the add button's 22 plus the entry's 4 above and
/// below: 30 apart, as the client's.
#[test]
fn the_entries_stack_thirty_apart() {
    let (t, w) = laid_out(model(3));
    let add = |i: usize| t.rect(w.pages[0].rows[i].add).expect("add");
    let (a, b) = (add(0), add(1));
    assert!(
        (b.y - a.y - (ADD_BUTTON + 2.0 * ENTRY_MARGIN)).abs() < 1e-3,
        "{a:?} {b:?}"
    );
}

/// An entry's title is a text button: underlined, as the client's.
#[test]
fn an_entry_title_is_underlined() {
    let (mut t, w) = laid_out(model(3));
    let id = w.pages[0].rows[0].title.as_ref().expect("title").0;
    let b = t.control_mut::<TextButton>(id).expect("text button");
    assert_eq!(
        b.label.extra_effects() & crate::game::text::effect::UNDERLINE,
        crate::game::text::effect::UNDERLINE
    );
}

/// Eighteen pages fill both lists: no cover on the right.
#[test]
fn a_long_book_lists_on_both_pages() {
    let mut t = test_support::tree([1280, 800]);
    let w = BookWindow::open(&mut t, model(19));
    assert_eq!((w.pages[0].rows.len(), w.pages[1].rows.len()), (9, 9));
    assert!(w.pages[1].image.is_none());
}

/// A scroll: `400 x 500` centred on the screen, its text 80 in at the top
/// and foot and 30 at the sides, the close bookmark at `(391, 450)` y up
/// from the foot (14 from the top) closing it; no text, no text frame.
/// **Fails if** the inset or the bookmark moves.
#[test]
fn a_scroll_insets_its_text_and_closes_at_its_bookmark() {
    let mut res = test_support::resources();
    let mut t = test_support::tree([1280, 800]);
    let s = ScrollWindow::open(&mut t, Some(text("A scroll.")));
    s.layout(&mut t, &mut res);
    let win = t.rect(s.window).expect("window");
    assert_eq!((win.x, win.y, win.h), (440.0, 150.0, SCROLL[1]));
    let body = t.rect(s.body().expect("body")).expect("body");
    assert_eq!((body.x, body.y, body.w, body.h), (30.0, 80.0, 340.0, 340.0));
    let close = t.rect(s.close).expect("close");
    assert_eq!((close.x, close.y), (SCROLL_CLOSE_AT[0], 14.0));
    assert_eq!(s.notify(Notify::Activated(s.close)), BookNotify::Close);
    assert_eq!(s.notify(Notify::Activated(s.window)), BookNotify::Pass);
    let empty = ScrollWindow::open(&mut t, None);
    assert!(empty.body().is_none());
}

/// A scroll's text runs in a view: short, it wraps at the view's whole
/// width; taller than the view, it wraps less the bar and scrolls.
/// **Fails if** a long text is cut at the view instead of scrolling.
#[test]
fn a_long_scroll_text_scrolls_in_its_view() {
    use super::super::widgets::scroll_bar::{BAR_WIDTH, CONTENT_GAP};
    let mut res = test_support::resources();
    test_support::insert_ascii_faces(&mut res);
    let mut t = test_support::tree([1280, 800]);
    let short = ScrollWindow::open(&mut t, Some(text("A scroll.")));
    short.layout(&mut t, &mut res);
    let r = t.rect(short.body_text().expect("text")).expect("text");
    assert_eq!(r.w, 340.0);
    assert!(r.h > 0.0 && r.h < 340.0);
    short.close(&mut t);
    let long = "Words of an old scroll, line after line. ".repeat(80);
    let s = ScrollWindow::open(&mut t, Some(text(&long)));
    s.layout(&mut t, &mut res);
    let r = t.rect(s.body_text().expect("text")).expect("text");
    assert_eq!(r.w, 340.0 - BAR_WIDTH - CONTENT_GAP);
    assert!(r.h > 340.0, "taller than the view: {}", r.h);
    let view = t.control_mut::<ScrollView>(s.body().expect("view"));
    assert!(view.is_some());
}

/// A window opened on a turn from the contents to page 1 sweeps its sheet
/// over the spread, plays the page sound with its first frame and then
/// sleeps; no turn, no sheet. **Fails if** the turn never settles or
/// sounds twice.
#[test]
fn a_turn_sweeps_its_sheet_and_sounds_once() {
    let mut res = test_support::resources();
    let mut t = test_support::tree([1280, 800]);
    let still = BookWindow::open(&mut t, open_at(7, 1));
    assert_eq!(t.next_tick(), None);
    still.close(&mut t);
    let turn = BookModel {
        flip_from: Some(0),
        ..open_at(7, 1)
    };
    let w = BookWindow::open(&mut t, turn);
    w.layout(&mut t, &mut res);
    let sheet = *t.children(w.window).last().expect("sheet");
    let r = t.rect(sheet).expect("sheet");
    assert_eq!(
        (r.x, r.y, r.w, r.h),
        (BOOKMARK_OVERHANG, 0.0, SPREAD[0], SPREAD[1])
    );
    assert_eq!(t.next_tick(), Some(0.0));
    assert_eq!(t.frame(&mut res).sounds, [flip::SOUND_TURN]);
    for _ in 0..60 {
        t.advance(1.0 / 60.0);
    }
    assert_eq!(t.next_tick(), None);
    assert_eq!(t.frame(&mut res).sounds, Vec::<UiSound>::new());
}

/// A turn back from page 1 to the contents held with its corner at 410:
/// the contents' left page shows in place on `[0, 205)`, its right page's
/// last 205 on `[205, 410)` (its page shifted 51 left), page 1's right page
/// beside it on `[410, 512)`, page 1's left page nowhere; at rest the
/// pages show whole again. **Fails if** a face shows its page unshifted or
/// the page turned from covers the sheet.
#[test]
fn a_held_turn_shows_both_spreads_in_their_views() {
    let mut res = test_support::resources();
    let mut t = test_support::tree([1280, 800]);
    let to = BookModel {
        flip_from: Some(1),
        ..model(7)
    };
    let w = BookWindow::open_turning(&mut t, to, Some(open_at(7, 1)));
    w.hold_turn(&mut t, 410.0);
    w.layout(&mut t, &mut res);
    let o = BOOKMARK_OVERHANG;
    let view = |t: &mut Tree, f: FrameId| {
        let r = t.rect(f).expect("view");
        let origin = t.control_mut::<PageClip>(f).expect("clip").origin;
        (r.x, r.w, origin, t.shown(f))
    };
    assert_eq!(view(&mut t, w.clips[0]), (o, 205.0, 0.0, true));
    assert_eq!(view(&mut t, w.clips[1]), (o + 205.0, 205.0, -51.0, true));
    let from = w.from.as_ref().expect("from").clips;
    assert!(
        !view(&mut t, from[0]).3,
        "page 1's left page is under the sheet"
    );
    assert_eq!(view(&mut t, from[1]), (o + 410.0, 102.0, -154.0, true));
    // The contents' title sits in its view's page, shifted with it.
    let title = w.pages[1].title.as_ref().expect("title").0;
    assert_eq!(t.rect(title).expect("title").x, -51.0 + PAGE_BORDER[1][0]);
    // Let go, the turn ends and the views are whole.
    let w2 = BookWindow::open(&mut t, model(7));
    w2.layout(&mut t, &mut res);
    assert_eq!(
        view(&mut t, w2.clips[1]),
        (0.0, 2.0 * o + SPREAD[0], o + PAGE_W, true)
    );
}
