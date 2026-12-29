#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test fixtures")]

use eden_client::ui_art::RichText;

use super::*;
use crate::game::test_support;

fn text(s: &str) -> LabelText {
    LabelText::Authored(RichText::from_text(s))
}

fn model(page: u32, owned: bool, title: &str) -> CipherModel {
    CipherModel {
        page,
        owned,
        title: Some(text(title)),
        body: Some(text("The page's text.")),
    }
}

/// A cipher at page 3, in the book, open: `512 × 490` centred (the frame
/// reaching the page's right); the model the left half, the strip at
/// `(128, 20)` `128` wide, the page from the strip's right edge less half a
/// unit `384 × 450`, the bookmark `139` in from its right, its bottom `400`
/// up from the foot (54 from the top); inside the page's border the title
/// over the text, the remove button at the foot. The bookmark closes, the
/// button removes page 3. **Fails if** a piece moves (the bookmark read
/// from the top, the border dropped) or the button removes another page.
#[test]
fn the_page_unrolls_right_of_the_strip_and_removes_itself() {
    let mut res = test_support::resources();
    test_support::insert_ascii_faces(&mut res);
    let mut t = test_support::tree([1280, 800]);
    let mut w = CipherWindow::open(&mut t, model(3, true, "A page"));
    w.layout(&mut t, &mut res);
    let win = t.rect(w.window).expect("window");
    assert_eq!((win.x, win.y, win.w, win.h), (384.0, 155.0, 639.5, 490.0));
    let (model, page, body) = w.frames();
    let m = t.rect(model).expect("model");
    assert_eq!((m.x, m.y, m.w, m.h), (0.0, 0.0, 256.0, 490.0));
    let (strip, title) = w.strip_and_title();
    let strip = t.rect(strip).expect("strip");
    assert_eq!(
        (strip.x, strip.y, strip.w, strip.h),
        (128.0, TOP, 128.0, 450.0)
    );
    let p = t.rect(page).expect("page");
    assert_eq!((p.x, p.y, p.w, p.h), (255.5, TOP, 384.0, 450.0));
    let close = t.rect(w.close).expect("close");
    assert_eq!((close.x, close.y), (255.5 + 384.0 - 139.0, 54.0));
    let title = t.rect(title.expect("title")).expect("title");
    let remove = t.rect(w.remove()).expect("remove");
    let view = t.rect(body.expect("body")).expect("view");
    let [left, foot, right, top] = PAGE_BORDER;
    assert_eq!(
        (title.x, title.y, title.w),
        (left, top, 384.0 - left - right)
    );
    assert!(
        (remove.y + remove.h - (450.0 - foot)).abs() < 1e-3,
        "{remove:?}"
    );
    assert!(title.y + title.h <= view.y, "the title above the text");
    assert!(view.y + view.h <= remove.y, "the button at the foot");
    assert!(remove.w >= BUTTON_MIN_W);
    assert!(t.is_enabled(w.remove()));
    assert_eq!(w.notify(Notify::Activated(w.close)), BookNotify::Close);
    assert_eq!(
        w.notify(Notify::Activated(w.remove())),
        BookNotify::RemovePage(3)
    );
}

/// No page in the book: page 1 shown, its remove button off.
#[test]
fn without_a_page_the_remove_button_is_off() {
    let mut t = test_support::tree([1280, 800]);
    let w = CipherWindow::open(
        &mut t,
        CipherModel {
            page: 1,
            ..CipherModel::default()
        },
    );
    assert_eq!(w.page(), 1);
    assert!(!t.is_enabled(w.remove()));
}

/// The advance's geometry: open, the strip `w/4` and the page `0.75 w`;
/// at `0.875` the strip half wide, its view `-16`, the page whole at its
/// right; at `0.375` no strip, the page half wide seen from its middle.
/// **Fails if** the strip and the page do not roll in that order.
#[test]
fn the_strip_rolls_in_before_the_page() {
    let at = |x: f32| {
        Roll {
            x,
            target: x,
            v: 0.0,
        }
        .geometry(512.0)
    };
    let open = at(1.0);
    assert_eq!(
        (open.strip_w, open.page_x, open.page_w),
        (128.0, 255.5, 384.0)
    );
    assert_eq!((open.strip_shift, open.page_shift), (0.0, 0.0));
    let half = at(0.875);
    assert_eq!((half.strip_w, half.strip_shift), (64.0, -16.0));
    assert_eq!(
        (half.page_x, half.page_w, half.page_shift),
        (191.5, 384.0, 0.0)
    );
    let low = at(0.375);
    assert_eq!(low.strip_w, 0.0);
    assert_eq!(
        (low.page_x, low.page_w, low.page_shift),
        (127.5, 192.0, -192.0)
    );
}

/// Remove: the page rolls up (a turn for the model), and the next page
/// swaps in below `0.1`, unrolling back open; the window fades in.
/// **Fails if** the page swaps before it rolls up, or the roll never
/// settles open.
#[test]
fn a_new_page_swaps_in_rolled_up_and_unrolls() {
    let mut res = test_support::resources();
    test_support::insert_ascii_faces(&mut res);
    let mut t = test_support::tree([1280, 800]);
    let mut w = CipherWindow::open(&mut t, model(3, true, "Three"));
    assert_eq!(t.next_tick(), Some(0.0), "the fade in");
    w.layout(&mut t, &mut res);
    let _ = t.advance(1.0);
    w.roll_up(&mut t);
    assert!(w.take_rolled());
    assert!(!w.take_rolled());
    w.set_page(&mut t, model(2, true, "Two"));
    assert!(!w.take_rolled(), "already rolling up");
    w.layout(&mut t, &mut res);
    assert_eq!(w.page(), 3, "not yet rolled up");
    let mut swapped_at = None;
    for _ in 0..600 {
        let _ = t.advance(1.0 / 60.0);
        let before = w.open_amount(&mut t);
        w.layout(&mut t, &mut res);
        if swapped_at.is_none() && w.page() == 2 {
            swapped_at = Some(before);
        }
    }
    let at = swapped_at.expect("swapped");
    assert!(at < SWAP_BELOW, "swapped at {at}");
    assert_eq!(w.open_amount(&mut t), 1.0, "settled open");
    assert!(t.is_enabled(w.remove()));
}
