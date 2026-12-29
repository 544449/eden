//! What the interface did in a frame, for the log's line about a long one:
//! the parts of the work, each named as it ends ([`part`], [`parts`]), and the text
//! layouts and bands made ([`layout`], [`band`]). Kept per thread; each stage
//! of the frame takes what was done in it ([`take`]).
//!
//! The names are authored (`&'static str`), never runtime text. OURS.

use std::cell::{Cell, RefCell};
use std::time::{Duration, Instant};

/// The work since the last [`take`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Work {
    /// The longest part, and how long it took.
    pub longest: Option<(&'static str, Duration)>,
    /// Texts laid out (a kept layout used again is none).
    pub layouts: u32,
    /// Text bands baked.
    pub bands: u32,
}

impl Work {
    const NONE: Self = Self {
        longest: None,
        layouts: 0,
        bands: 0,
    };

    fn ended(&mut self, name: &'static str, took: Duration) {
        if self.longest.is_none_or(|(_, most)| took > most) {
            self.longest = Some((name, took));
        }
    }
}

thread_local! {
    static WORK: Cell<Work> = const { Cell::new(Work::NONE) };
    /// When the part under way began.
    static BEGAN: Cell<Option<Instant>> = const { Cell::new(None) };
    /// The parts that ended since the last [`take`].
    static PARTS: RefCell<Vec<(&'static str, Duration)>> = const { RefCell::new(Vec::new()) };
}

/// The parts kept between two [`take`]s: more than a frame has, and a bound
/// for a thread that takes no more.
const KEPT: usize = 512;

fn change(f: impl FnOnce(&mut Work)) {
    let mut work = WORK.get();
    f(&mut work);
    WORK.set(work);
}

/// The part `name` ended now. It began where the part before it ended, or at
/// the last [`take`].
pub fn part(name: &'static str) {
    let now = Instant::now();
    if let Some(began) = BEGAN.replace(Some(now)) {
        let took = now.saturating_duration_since(began);
        change(|work| work.ended(name, took));
        PARTS.with_borrow_mut(|parts| {
            if parts.len() < KEPT {
                parts.push((name, took));
            }
        });
    }
}

/// A text was laid out.
pub fn layout() {
    change(|work| work.layouts = work.layouts.saturating_add(1));
}

/// A text band was baked.
pub fn band() {
    change(|work| work.bands = work.bands.saturating_add(1));
}

/// The work since the last call; the next part begins now.
pub fn take() -> Work {
    PARTS.with_borrow_mut(Vec::clear);
    BEGAN.set(Some(Instant::now()));
    WORK.replace(Work::NONE)
}

/// Runs `read` on the parts that ended since the last [`take`], in order,
/// each with its time.
pub fn parts<R>(read: impl FnOnce(&[(&'static str, Duration)]) -> R) -> R {
    PARTS.with_borrow(|parts| read(parts))
}

/// The names of the parts that ended since the last [`take`], in order.
#[cfg(any(test, feature = "test-support"))]
#[must_use]
pub fn names() -> Vec<&'static str> {
    parts(|parts| parts.iter().map(|&(name, _)| name).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The longest part is kept, whatever comes after it. Catches the last or
    /// the first part named in its place.
    #[test]
    fn the_longest_part_is_kept() {
        let ms = Duration::from_millis;
        let mut work = Work::NONE;
        for (name, took) in [("chat", 3), ("options", 9), ("party", 4)] {
            work.ended(name, ms(took));
        }
        assert_eq!(work.longest, Some(("options", ms(9))));
    }

    /// Each stage's work is its own: taken, the counts start at none and the
    /// next part is timed from there. Catches a stage told with the one before
    /// it in its numbers.
    #[test]
    fn taken_work_starts_anew() {
        take();
        layout();
        layout();
        band();
        part("options");
        assert_eq!(names(), ["options"]);
        let work = take();
        assert_eq!((work.layouts, work.bands), (2, 1));
        assert_eq!(work.longest.map(|(name, _)| name), Some("options"));
        assert_eq!(take(), Work::NONE);
        assert_eq!(names(), <[&str; 0]>::default());
    }

    /// A text is counted each time it is laid out: once while its layout is
    /// kept, every time while one of its fonts is missing. Catches the count
    /// left to the kept layouts, which misses a text laid out anew in every
    /// frame.
    #[test]
    fn a_text_without_its_font_counts_every_time() {
        use crate::game::text::{LayoutFlags, TextRequest, measure};
        use crate::game::ui_art::RichText;
        use crate::game::{FrameId, Rect, test_support};
        eden_client::text_styles::use_test_text_styles();
        let mut all = test_support::resources();
        test_support::insert_ascii_faces(&mut all);
        let mut res = test_support::resources();
        res.insert_face(0, 0, 0, all.face(0, 0, 0).unwrap());
        let scale = *test_support::tree([800, 600]).scale();
        // Style 0 is in face 0, style 1 in another.
        for (font_slot, layouts) in [(None, 1), (Some(1), 3)] {
            let mut text = RichText::plain("aa");
            text.runs[0].style.font_slot = font_slot;
            let request = TextRequest {
                text: &text,
                rect: Rect::new(0.0, 0.0, 400.0, 50.0),
                style: 0,
                extra_effects: 0,
                colour: None,
                flags: LayoutFlags(0),
                hovered_anchor: None,
                slots: &[],
                frame: FrameId(7),
                generation: 0,
            };
            take();
            for _ in 0..3 {
                measure(&mut res, &request, &scale);
            }
            assert_eq!(take().layouts, layouts, "{font_slot:?}");
        }
    }
}
