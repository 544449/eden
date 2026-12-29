#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

use super::*;

fn tree() -> Tree {
    crate::game::test_support::tree([1280, 800])
}

fn view() -> HairView {
    HairView {
        picks: [(32, Some(3)), (12, Some(0)), (20, Some(5)), (10, Some(2))],
        height: 0,
        extreme: false,
        helm: true,
        credits: [1, 0],
        changed: false,
        short: false,
    }
}

/// `[GmView-Hair]`: the doll left of the strips; Random, Apply and Cancel
/// side by side; the four strips each at its picker row under its label, of
/// one size, their options square and as high as the strip less its bar,
/// only `count` shown. Apply is disabled while nothing changed.
///
/// Fails when the strips are stacked at one place.
#[test]
fn the_strips_place_by_the_form() {
    let mut t = tree();
    let w = HairStylistWindow::open(&mut t, None, &view());
    let r = |id| t.rect(id).expect("placed");
    let (random, apply, cancel) = (r(w.random), r(w.apply), r(w.cancel));
    assert!(random.right() <= apply.x && apply.right() <= cancel.x);
    let doll = r(w.preview);
    let strips: Vec<[Rect; 2]> = w.strips.iter().map(|s| [r(s.label), r(s.view)]).collect();
    for ([label, a], next) in strips.iter().zip(strips.iter().skip(1).chain(&strips[3..])) {
        assert!(label.bottom() <= a.y && doll.right() <= a.x, "{a:?}");
        let [below, b] = next;
        assert!(a.bottom() <= below.y || a == b, "{a:?} over {below:?}");
        assert_eq!((a.x, a.w, a.h), (b.x, b.w, b.h));
    }
    let tile = r(w.strips[0].tiles[0]);
    assert_eq!(tile.w, tile.h, "square");
    assert!(tile.h < strips[0][1].h, "less the bar");
    assert!(t.visible(w.strips[3].tiles[9]) && !t.visible(w.strips[3].tiles[10]));
    assert!(!t.is_enabled(w.apply), "nothing changed: Apply off");
}

/// On the mobile interface the strips are `[GmView-HairMobile]`'s, beside
/// their labels, and there is no Cancel.
///
/// Fails when mobile places by `[GmView-Hair]`.
#[test]
fn the_mobile_strips_take_the_mobile_form() {
    let mut t = tree();
    t.set_mobile_places(&[]);
    let w = HairStylistWindow::open(&mut t, None, &view());
    assert!(!t.visible(w.cancel), "no Cancel on mobile");
    assert!(beside(&t, &w.strips[2]));
}

/// Whether a strip stands beside its label, as only the mobile layout has it.
#[allow(clippy::float_cmp, reason = "one row, placed at the same height")]
fn beside(t: &Tree, strip: &Strip) -> bool {
    let [label, view] = [strip.label, strip.view].map(|id| t.rect(id).expect("placed"));
    label.y == view.y && label.right() <= view.x
}

/// A press on a face of each strip reports that strip and that option
/// only; the buttons and checks map to their notifies.
///
/// Fails when every face reports strip 0.
#[test]
fn a_face_press_names_its_strip_and_option() {
    let mut t = tree();
    let w = HairStylistWindow::open(&mut t, None, &view());
    for s in 0..4 {
        let id = w.strips[s].tiles[1];
        assert_eq!(
            w.notify(&mut t, Notify::Activated(id)),
            Some(HairNotify::Pick { pick: s, index: 1 })
        );
    }
    let (apply, random, cancel, extreme) = (w.apply, w.random, w.cancel, w.extreme);
    assert_eq!(
        w.notify(&mut t, Notify::Activated(apply)),
        Some(HairNotify::Apply)
    );
    assert_eq!(
        w.notify(&mut t, Notify::Activated(random)),
        Some(HairNotify::Random)
    );
    assert_eq!(
        w.notify(&mut t, Notify::Activated(cancel)),
        Some(HairNotify::Close)
    );
    assert_eq!(
        w.notify(&mut t, Notify::CheckedOn(extreme)),
        Some(HairNotify::Extreme(true))
    );
}

/// The doll grounds keep stepping (their noise drifts, as the roster
/// dolls'): a settled option and the preview ask for the scroll tick; a
/// selection change eases the ground, so the option asks at once.
///
/// Fails when `next_tick` is `None` (the grounds stand still).
#[test]
fn the_grounds_drift_and_the_pick_eases() {
    let mut tile = FaceTile::new(0);
    assert_eq!(
        tile.next_tick(),
        Some(SCROLL_TICK),
        "settled: the noise steps"
    );
    tile.set_selected(true);
    assert_eq!(
        tile.next_tick(),
        Some(0.0),
        "easing toward the pick's ground"
    );
    assert_eq!(PreviewGround::new().next_tick(), Some(SCROLL_TICK));
}

/// The size slider: stop 0 is `-8`, the last `7`.
#[test]
fn the_slider_spans_the_heights() {
    assert_eq!(height_at(0.0), -8);
    assert_eq!(height_at(1.0), 7);
    assert_eq!(height_at(height_t(3)), 3);
}

/// A screen lower than the dialog row's least size (Level4 at 1280 x 800)
/// lays out by the mobile form, its parts shrunk to stay inside the window;
/// a screen that holds the row keeps the desktop form at its size.
///
/// Fails when `compact` takes the mobile interface alone.
#[test]
fn a_small_screen_takes_the_compact_form() {
    let mut t = Tree::new(crate::game::UiScale::new(
        crate::game::ScaleInputs::desktop(crate::game::UiScaleLevel::Level4),
        &crate::game::test_support::heights(),
        [1280, 800],
    ));
    let w = HairStylistWindow::open(&mut t, None, &view());
    let frame = t.rect(w.window).expect("placed");
    assert!(beside(&t, &w.strips[3]), "the mobile form's strip");
    for id in [w.slider, w.random, w.apply, w.preview, w.strips[3].view] {
        let r = t.rect(id).expect("placed");
        assert!(
            r.bottom() <= frame.bottom() + 0.5,
            "inside the window: {r:?} {frame:?}"
        );
        assert!(
            r.right() <= frame.right() + 0.5,
            "inside the window: {r:?} {frame:?}"
        );
    }
    let mut big = tree();
    let w = HairStylistWindow::open(&mut big, None, &view());
    assert!(!beside(&big, &w.strips[3]), "the desktop form's strip");
}
