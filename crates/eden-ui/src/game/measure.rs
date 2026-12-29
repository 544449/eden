//! Native text sizes for placement code: what the frame's native size answers
//! for a text-sized frame (a label, a button, a prompt), measured with the
//! same glyph metrics and layout [`text::measure`] draws with, at the tree's
//! current scale and language.
//!
//! A client string that has not landed has no size: the functions return
//! `None` and the caller keeps its stand-in. Measuring asks for the string,
//! so it lands and a [`TextLanded`](super::strings::TextLanded) follows; the
//! pregame screens re-place on it ([`super::screens::PregameUi::events`]).
//! A failed string measures as its id digits, as it draws.
//!
//! Nothing here returns text; only sizes leave.

use super::text::{self, LabelText, LayoutFlags, SlotValue, TextRequest};
use super::ui_art::RichText;
use super::{FrameId, Rect, Resources, UiScale, Unit};

/// How to measure: the control's base style, its extra effects, and the
/// width it wraps at.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Measure {
    /// The text-style row ([`text::style_row`]); `u32::MAX` = frame default.
    pub style: u32,
    /// Extra the text effects (every button label passes `SOFT_SHADOW`).
    pub effects: u32,
    /// Wrap width; `None` = one line, no wrap.
    pub wrap: Option<Unit>,
    /// The height counts glyph ink hanging below the last line's cell
    /// ([`text::ink_height`]).
    pub ink: bool,
}

impl Measure {
    /// One unwrapped line at `style`, no extra effects.
    pub const fn line(style: u32) -> Self {
        Self {
            style,
            effects: 0,
            wrap: None,
            ink: false,
        }
    }

    /// As [`Self::line`], wrapped at `width`.
    pub const fn wrapped(style: u32, width: Unit) -> Self {
        Self {
            style,
            effects: 0,
            wrap: Some(width),
            ink: false,
        }
    }

    /// With extra `effects`.
    #[must_use]
    pub const fn effects(mut self, effects: u32) -> Self {
        self.effects = effects;
        self
    }

    /// Counting the glyph ink below the last line ([`Self::ink`]).
    #[must_use]
    pub const fn ink(mut self) -> Self {
        self.ink = true;
        self
    }
}

/// `[widest line, block height]` of `rich` with its `slots` filled, frame
/// units. `[0, 0]` when the scale's faces are missing.
pub fn text_size(
    res: &mut Resources,
    scale: &UiScale,
    rich: &RichText,
    slots: &[SlotValue<'_>],
    m: Measure,
) -> [Unit; 2] {
    let flags = if m.wrap.is_some() {
        0
    } else {
        LayoutFlags::NO_WRAP
    };
    let req = TextRequest {
        text: rich,
        rect: Rect::new(0.0, 0.0, m.wrap.unwrap_or(0.0), 0.0),
        style: m.style,
        extra_effects: m.effects,
        colour: None,
        flags: LayoutFlags(flags),
        hovered_anchor: None,
        slots,
        // Band-cache key parts only; measuring bakes nothing.
        frame: FrameId(0),
        generation: 0,
    };
    let size = text::measure(res, &req, scale);
    if m.ink {
        [size[0], text::ink_height(res, &req, scale)]
    } else {
        size
    }
}

/// A label's size ([`LabelText`]): authored text always, a client string
/// once it has landed (`None` while pending; the ask is queued). Empty
/// `slots` take the label's own: a resolved `Wire` string's wire runs
/// (`LabelNow::slots`), as its draw fills them — measured without them a
/// coded name is empty.
pub fn label_size(
    res: &mut Resources,
    scale: &UiScale,
    label: &LabelText,
    slots: &[SlotValue<'_>],
    m: Measure,
) -> Option<[Unit; 2]> {
    let (now, _) = label.resolve(res)?;
    let own = if slots.is_empty() {
        now.slots()
    } else {
        Vec::new()
    };
    let slots = if slots.is_empty() { &own[..] } else { slots };
    Some(text_size(res, scale, now.rich(), slots, m))
}

/// Client string `id`'s size, as [`label_size`] of `LabelText::client(id)`.
pub fn string_size(res: &mut Resources, scale: &UiScale, id: u32, m: Measure) -> Option<[Unit; 2]> {
    label_size(res, scale, &LabelText::client(id), &[], m)
}

/// Column widths that hold their heads: a column narrower than its `need`
/// (its head's width and gap) grows, the room taken from the columns
/// wider than theirs in proportion to that slack; the total stays.
/// GWToolbox's tables (`ImGuiTableFlags_SizingStretchProp`) weight the
/// columns by their contents; its English heads fit the fixed widths that
/// the longer translations do not (**OURS**: the client strings are
/// localised). Short of slack, the columns grow by what there is.
pub fn fit_heads(widths: &mut [Unit], need: &[Unit]) {
    let pairs = || widths.iter().zip(need);
    let short: Unit = pairs().map(|(w, n)| (n - w).max(0.0)).sum();
    let slack: Unit = pairs().map(|(w, n)| (w - n).max(0.0)).sum();
    let take = short.min(slack);
    if take <= 0.0 {
        return;
    }
    for (w, n) in widths.iter_mut().zip(need) {
        if *n > *w {
            *w += (*n - *w) * take / short;
        } else {
            *w -= (*w - *n) * take / slack;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use eden_client::ui_strings::StringKey;

    use super::*;
    use crate::game::scale::{ScaleInputs, UiScaleLevel};

    fn scale() -> UiScale {
        UiScale::new(
            ScaleInputs::desktop(UiScaleLevel::Normal),
            &crate::game::test_support::heights(),
            [1600, 900],
        )
    }

    /// Every glyph 5 wide, spacing 1, cell 12, for every face at language 0.
    fn res() -> Resources {
        let mut res = crate::game::test_support::resources();
        crate::game::test_support::insert_ascii_faces_at(&mut res, scale().text_step(), 12);
        res
    }

    fn land(res: &mut Resources, id: u32, text: &'static str) {
        let text = RichText::plain(text);
        crate::game::test_support::land(res.strings(), StringKey::Id(id), text);
    }

    #[test]
    fn a_label_measures_as_it_draws_and_grows_with_its_text() {
        let (mut res, s) = (res(), scale());
        let m = Measure::line(8);
        let short = text_size(&mut res, &s, &RichText::plain("Sort:"), &[], m);
        let long = text_size(&mut res, &s, &RichText::plain("Sortieren:"), &[], m);
        assert!(short[0] > 0.0 && short[1] > 0.0, "{short:?}");
        assert!(long[0] > short[0], "wider text, wider size");
        assert!((long[1] - short[1]).abs() < 1e-6, "one line either way");
        let wrapped = text_size(
            &mut res,
            &s,
            &RichText::plain("Sort Sort Sort Sort"),
            &[],
            Measure::wrapped(8, short[0] * 1.5),
        );
        assert!(wrapped[1] > short[1], "wrapping adds lines");
    }

    /// **An ink measure holds a glyph hanging past its line's cell**. `q`
    /// reaches row 16 of a 12-row cell: the ink height is the plain one plus
    /// the overhang, and text that stays in its cell measures the same either
    /// way. Fails when the ink measure is ignored (plain height).
    #[test]
    fn an_ink_measure_holds_a_glyph_hanging_past_its_cell() {
        let (mut res, s) = (res(), scale());
        let mut face = (*res.face(0, s.text_step(), 0).expect("the face")).clone();
        if let Some(q) = face.glyphs.get_mut(&'q') {
            q.bearing_y = 8;
        }
        let face = Arc::new(face);
        for f in 0..8 {
            res.insert_face(0, s.text_step(), f, Arc::clone(&face));
        }
        let m = Measure::wrapped(8, 400.0);
        let size =
            |res: &mut Resources, text, m| text_size(res, &s, &RichText::plain(text), &[], m);
        let plain = size(&mut res, "Sort", m);
        assert_eq!(size(&mut res, "Sort", m.ink()), plain, "in its cell");
        let hung = size(&mut res, "Sort q", m.ink());
        let plain_q = size(&mut res, "Sort q", m);
        assert!(
            (hung[1] - (plain_q[1] + 4.0 * s.font_unit)).abs() < 1e-4,
            "{plain_q:?} -> {hung:?}"
        );
    }

    #[test]
    fn a_client_string_has_no_size_until_it_lands_then_follows_the_language() {
        let (mut res, s) = (res(), scale());
        let m = Measure::line(8);
        assert_eq!(string_size(&mut res, &s, 0x8d75, m), None, "pending");
        assert_eq!(
            res.strings().drain_requests(),
            vec![StringKey::Id(0x8d75)],
            "measuring asks for it"
        );
        land(&mut res, 0x8d75, "Sort:");
        let english = string_size(&mut res, &s, 0x8d75, m);
        res.strings().invalidate_all(1);
        assert_eq!(string_size(&mut res, &s, 0x8d75, m), None, "the switch");
        land(&mut res, 0x8d75, "Sortieren nach:");
        let german = string_size(&mut res, &s, 0x8d75, m);
        assert!(
            german.zip(english).is_some_and(|(g, e)| g[0] > e[0]),
            "{english:?} -> {german:?}"
        );
    }

    #[test]
    fn a_head_wider_than_its_column_takes_room_from_the_slack() {
        let mut w = [50.0, 80.0, 80.0, 200.0];
        fit_heads(&mut w, &[30.0, 100.0, 40.0, 60.0]);
        assert!((w[1] - 100.0).abs() < 1e-3, "{w:?}");
        assert!((w.iter().sum::<Unit>() - 410.0).abs() < 1e-3, "total kept");
        assert!(w[0] < 50.0 && w[2] < 80.0 && w[3] < 200.0, "{w:?}");
        let mut fits = [50.0, 80.0];
        fit_heads(&mut fits, &[40.0, 70.0]);
        assert_eq!(fits, [50.0, 80.0], "heads that fit change nothing");
    }
}
