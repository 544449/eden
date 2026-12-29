//! The static text label ([`Label`]) and its text without anchors
//! ([`without_anchors`]).

use eden_client::ui_strings::StringKey;

use crate::game::strings::TextSlot;
use crate::game::text::{self, LabelText, LayoutFlags, TextRequest};
use crate::game::ui_art::RichText;
use crate::game::{Control, DrawList, FrameView, Resources, TextSource};

/// A static text frame: one [`TextRequest`] over the frame rect.
///
/// A link draws in its hover colour while the pointer is over its rect.
#[derive(Debug)]
pub struct Label {
    text: LabelText,
    source: TextSource,
    style: u32,
    extra_effects: u32,
    flags: LayoutFlags,
    colour: Option<[u8; 4]>,
    /// [`Label::without_anchors`].
    strip_anchors: bool,
    /// [`Label::clipped`].
    clips: bool,
}

/// `text` without its `<a>` runs: what a text block whose links are made
/// into controls draws (the NPC dialog's body). Assumed: a break written before an
/// anchor goes with it.
#[must_use]
pub fn without_anchors(text: &RichText) -> std::borrow::Cow<'_, RichText> {
    if text.anchors.is_empty() {
        return std::borrow::Cow::Borrowed(text);
    }
    std::borrow::Cow::Owned(RichText {
        runs: text
            .runs
            .iter()
            .filter(|r| r.style.anchor.is_none())
            .cloned()
            .collect(),
        anchors: Vec::new(),
    })
}

impl Label {
    /// A label (authored, or a client string) in `style` (`u32::MAX` = frame
    /// default) with `extra_effects`.
    pub fn new(
        text: impl Into<LabelText>,
        source: TextSource,
        style: u32,
        extra_effects: u32,
        flags: LayoutFlags,
    ) -> Self {
        Self {
            text: text.into(),
            source,
            style,
            extra_effects,
            flags,
            colour: None,
            strip_anchors: false,
            clips: false,
        }
    }

    /// The effects added to the style's.
    #[cfg(test)]
    pub(crate) const fn extra_effects(&self) -> u32 {
        self.extra_effects
    }

    /// Clips its text at its own rect: text wider
    /// than the frame stops at its edge, whole, with no ellipsis.
    #[must_use]
    pub const fn clipped(mut self) -> Self {
        self.clips = true;
        self
    }

    /// Draws its text without the `<a>` runs ([`without_anchors`]): the
    /// parent makes controls of them.
    #[must_use]
    pub const fn without_anchors(mut self) -> Self {
        self.strip_anchors = true;
        self
    }

    /// Its text style (`u32::MAX` = the frame's default).
    #[must_use]
    pub const fn style(&self) -> u32 {
        self.style
    }

    /// Its base colour, over the style's.
    #[must_use]
    pub fn with_colour(mut self, colour: [u8; 4]) -> Self {
        self.colour = Some(colour);
        self
    }

    /// Its base colour (tests).
    #[cfg(test)]
    pub(in crate::game) const fn colour(&self) -> Option<[u8; 4]> {
        self.colour
    }

    /// Sets the base colour, or back to the style's colour with `None`.
    pub fn set_colour(&mut self, colour: Option<[u8; 4]>) {
        self.colour = colour;
    }

    /// Sets the client string `key`. The slot is kept, as
    /// [`Window::set_title_key`](super::window_frame::Window::set_title_key) keeps its own, so
    /// the band generation moves on.
    pub fn set_key(&mut self, key: StringKey) {
        match &mut self.text {
            LabelText::Client(slot) => {
                if slot.key() != key {
                    slot.set_key(key);
                }
            }
            text => *text = LabelText::Client(TextSlot::new(key)),
        }
    }

    /// The text set to `text`, authored at runtime and not parsed (a host's
    /// line: the voice log).
    pub fn set_authored(&mut self, text: &str) {
        let rich = RichText::from_text(text);
        if !matches!(&self.text, LabelText::Authored(r) if *r == rich) {
            self.text = LabelText::Authored(rich);
        }
    }

    /// Its text, for measuring through the slot that draws it (a
    /// clone of a client slot does not see the landed text the drawn one
    /// holds).
    #[must_use]
    pub const fn text(&self) -> &LabelText {
        &self.text
    }

    /// Its client string's key (`None`: authored text), a
    /// probe.
    #[must_use]
    pub fn text_key(&self) -> Option<StringKey> {
        match &self.text {
            LabelText::Client(slot) => Some(slot.key()),
            LabelText::Authored(_) | LabelText::Piece(_) => None,
        }
    }

    /// Whether its text has a link, which needs the pointer (hover colour).
    /// A label without one is a plain text frame, which the client
    /// mouse-disables. Only authored text is checked: a client string's links
    /// are not drawn hot.
    pub fn has_links(&self) -> bool {
        self.text.authored().is_some_and(|t| !t.anchors.is_empty())
    }

    fn request<'a>(
        &self,
        text: &'a RichText,
        generation: u32,
        view: &FrameView<'_>,
        hovered_anchor: Option<u16>,
    ) -> TextRequest<'a> {
        TextRequest {
            text,
            rect: view.rect,
            style: self.style,
            extra_effects: self.extra_effects,
            colour: self.colour,
            flags: self.flags,
            hovered_anchor,
            slots: &[],
            frame: view.id,
            generation,
        }
    }

    /// The anchor under the pointer: the layout's anchor rects, hit-tested
    /// before drawing. Authored text only.
    fn hot_anchor(&self, view: &FrameView<'_>, out: &DrawList, res: &mut Resources) -> Option<u16> {
        let p = view.pointer?;
        let text = self.text.authored()?;
        if !text.runs.iter().any(|r| r.style.anchor.is_some()) {
            return None;
        }
        text::anchors(out, res, &self.request(text, 0, view, None), view.scale).anchor_at(p)
    }
}

impl Control for Label {
    fn kind(&self) -> &'static str {
        "label"
    }

    fn text_source(&self) -> TextSource {
        self.source
    }

    fn clips_self(&self) -> bool {
        self.clips
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        self.draw_with(view, out, res, 0);
    }
}

impl Label {
    /// Draws it with `effects` added to its own (an underline while the
    /// pointer is on it).
    pub(crate) fn draw_with(
        &self,
        view: &FrameView<'_>,
        out: &mut DrawList,
        res: &mut Resources,
        effects: u32,
    ) {
        let hot = self.hot_anchor(view, out, res);
        let Some((now, generation)) = self.text.resolve(res) else {
            return;
        };
        let slots = now.slots();
        let rich = if self.strip_anchors {
            without_anchors(now.rich())
        } else {
            std::borrow::Cow::Borrowed(now.rich())
        };
        let req = TextRequest {
            slots: &slots,
            extra_effects: self.extra_effects | effects,
            ..self.request(&rich, generation, view, hot)
        };
        text::frame_text(out, res, &req, view);
    }
}
