//! The mark over a party leader's head in an outpost: the party's size in cyan beside a small
//! figure, or for a player alone their professions and level ("Mo/A20") in white.
//!
//! It is either the figure and the number, or the profession tag; its size is the text plus 4 each
//! way, 17 wider and at least 16 + 4 tall with the figure; the text sits 2 from the left and the
//! figure 1 past it, both centred down. It draws no backing, sits over the head (12 above the name
//! anchor), joins the tags' overlap avoidance and takes a click for its agent as a clickable tag
//! does. Assumed: it does not fade with distance.

use eden_client::ui_strings::StringKey;

use super::super::inspect::TextSource;
use super::super::measure::{Measure, label_size};
use super::super::party::profession_tag;
use super::super::skin;
use super::super::text::{self, LabelText, LayoutFlags, TextRequest};
use super::super::tree::{
    Tree, control::Control, control::FrameView, input::ButtonEvent, input::MouseButton,
    input::Notify, spec::FrameSpec,
};
use super::super::{Blend, DrawList, FrameId, Rect, Resources, Unit};

/// The mark's id base: `agent + 0x4000000`.
pub const MARK_ID_BASE: u32 = 0x400_0000;
/// The frame's layer.
pub const MARK_LAYER: i32 = -8;
/// The figure: 16 × 16, already cyan.
pub const FIGURE_ART: u32 = 9125;
/// The figure's side.
pub const FIGURE: Unit = 16.0;
/// Between the text and the figure.
const FIGURE_GAP: Unit = 1.0;
/// The text's distance from the frame's left.
const TEXT_LEFT: Unit = 2.0;
/// What the frame adds to its content, each way.
const PAD: Unit = 4.0;
/// The number's colour.
pub const PARTY_COLOUR: [u8; 4] = [0, 0xff, 0xff, 0xff];
/// The profession tag's colour.
pub const ALONE_COLOUR: [u8; 4] = [0xff; 4];
/// `%num1%`.
const NUMBER: u32 = 4;
/// The text's style and effects.
const STYLE: u32 = 0;
const EFFECTS: u32 = eden_client::agent_text::NAME_EFFECTS;

/// What a mark shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PartyMark {
    /// A party of this many (two or more).
    Party(u32),
    /// A player alone: primary, secondary, level.
    Alone(u8, u8, u32),
}

impl PartyMark {
    fn key(self) -> Option<StringKey> {
        match self {
            Self::Party(size) => StringKey::numbered(NUMBER, &[size]),
            Self::Alone(primary, secondary, level) => profession_tag(primary, secondary, level),
        }
    }

    const fn figure(self) -> bool {
        matches!(self, Self::Party(_))
    }
}

/// The frame's size for its text's native size.
#[must_use]
pub fn mark_size(text: [Unit; 2], figure: bool) -> [Unit; 2] {
    let [w, h] = text;
    if figure {
        [w + FIGURE_GAP + FIGURE + PAD, h.max(FIGURE) + PAD]
    } else {
        [w + PAD, h + PAD]
    }
}

/// The text's and the figure's rects in a frame at `frame`.
#[must_use]
pub fn mark_rects(frame: Rect, text: [Unit; 2]) -> [Rect; 2] {
    let [w, h] = text;
    [
        Rect::new(frame.x + TEXT_LEFT, frame.y + (frame.h - h) * 0.5, w, h),
        Rect::new(
            frame.x + TEXT_LEFT + w + FIGURE_GAP,
            frame.y + (frame.h - FIGURE) * 0.5,
            FIGURE,
            FIGURE,
        ),
    ]
}

/// One mark's frame.
#[derive(Debug)]
pub(super) struct Mark {
    pub(super) agent: u32,
    shown: PartyMark,
    label: LabelText,
    text: [Unit; 2],
}

impl Mark {
    /// The frame's size once its text measures.
    pub(super) fn measure(
        &mut self,
        res: &mut Resources,
        scale: &super::super::UiScale,
    ) -> Option<[Unit; 2]> {
        let measure = Measure::line(STYLE).effects(EFFECTS);
        self.text = label_size(res, scale, &self.label, &[], measure).filter(|s| s[0] > 0.0)?;
        Some(mark_size(self.text, self.shown.figure()))
    }
}

/// Adds `agent`'s mark, hidden until it is placed; `None` for professions
/// the client has no abbreviation for.
pub(super) fn add(tree: &mut Tree, agent: u32, shown: PartyMark) -> Option<FrameId> {
    let mark = Mark {
        agent,
        shown,
        label: LabelText::Client(super::TextSlot::new(shown.key()?)),
        text: [0.0; 2],
    };
    let frame = tree.add(tree.root(), FrameSpec::new(Rect::default(), Box::new(mark)));
    tree.set_identity(frame, Some(MARK_ID_BASE.wrapping_add(agent)), None);
    tree.set_layer(frame, MARK_LAYER);
    tree.set_visible(frame, false);
    Some(frame)
}

impl Control for Mark {
    fn kind(&self) -> &'static str {
        "party_mark"
    }

    fn text_source(&self) -> TextSource {
        TextSource::Runtime
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let [line, figure] = mark_rects(view.rect, self.text);
        if let Some((now, generation)) = self.label.resolve(res) {
            let slots = now.slots();
            let req = TextRequest {
                text: now.rich(),
                rect: line,
                style: STYLE,
                extra_effects: EFFECTS,
                colour: Some(if self.shown.figure() {
                    PARTY_COLOUR
                } else {
                    ALONE_COLOUR
                }),
                flags: LayoutFlags(LayoutFlags::NO_WRAP),
                hovered_anchor: None,
                slots: &slots,
                frame: view.id,
                generation,
            };
            let _ = text::frame_layer_text(out, res, &req, view);
        }
        if self.shown.figure() {
            skin::image(
                out,
                res,
                FIGURE_ART,
                None,
                figure,
                view.scale,
                [0xff; 4],
                Blend::Alpha,
            );
        }
    }

    /// No, as the name tags.
    fn takes_wheel(&self) -> bool {
        false
    }

    fn button(&mut self, _: &FrameView<'_>, ev: ButtonEvent) -> Option<Notify> {
        (ev.button == MouseButton::Primary && ev.pressed).then_some(Notify::ClickAgent {
            agent: self.agent,
            double: ev.double,
        })
    }
}
