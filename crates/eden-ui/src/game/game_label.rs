//! The Game view's full-screen label
//! (the rules and timings are `eden_client::qol::game_label`'s).
//!
//! - **CREATE**: a mouse-disabled frame over its parent with two text
//!   children, the text (code 0, style 10) and the sub text (code 1, the
//!   spec's style), both at opacity 0 and in the spec's colour.
//! - **Timers**: the text fades in at the delay, the sub text a second
//!   later, and the whole label fades out at the hold and goes.
//! - **SIZE**: each child at its native size, centred
//!   across; the sub text above the text with 12 units between, the pair
//!   centred down the frame.

use eden_client::qol::game_label::{LINE_GAP, LabelSpec, Phase, REPLACED_FADE, TEXT_STYLE};

use eden_client::ui_art::RichText;

use super::layout::frame_flags;
use super::measure::{Measure, label_size};
use super::text::{LabelText, LayoutFlags};
use super::tree::FADE_DESTROY;
use super::widgets::label::Label;
use super::{Control, DrawList, FrameId, FrameSpec, FrameView, Rect, Resources, TextSource, Tree};

/// The label's frame name (**OURS**: the client's has none).
pub const FRAME_NAME: &str = "GameLabel";

/// The label's frame: draws nothing (its two lines do).
#[derive(Debug, Default)]
struct Area;

impl Control for Area {
    fn kind(&self) -> &'static str {
        "game_label"
    }

    fn draw(&self, _view: &FrameView<'_>, _out: &mut DrawList, _res: &mut Resources) {}
}

/// One shown label.
#[derive(Debug)]
pub struct GameLabel {
    /// Its frame.
    pub frame: FrameId,
    text: (FrameId, Option<LabelText>),
    sub_text: (FrameId, Option<LabelText>, u32),
    spec: LabelSpec,
    /// Seconds since it was made.
    t: f32,
    /// Timer steps run ([`LabelSpec::due`]).
    done: usize,
}

/// `0xAARRGGBB` as RGBA; 0 leaves the style's (assumed).
fn colour_of(argb: u32) -> Option<[u8; 4]> {
    (argb != 0).then(|| {
        let [a, r, g, b] = argb.to_be_bytes();
        [r, g, b, a]
    })
}

impl GameLabel {
    /// The label of `spec` over `parent`, its lines `text` and `sub_text`
    /// (the host resolved them).
    pub fn open(
        tree: &mut Tree,
        parent: FrameId,
        spec: LabelSpec,
        text: Option<LabelText>,
        sub_text: Option<LabelText>,
    ) -> Self {
        let size = tree.content_size(parent);
        // Anchored, so it follows a resize (a stale size
        // put the lines off centre).
        let all = frame_flags::LEFT | frame_flags::RIGHT | frame_flags::TOP | frame_flags::BOTTOM;
        let frame = tree.add_anchored(
            parent,
            FrameSpec::new(Rect::new(0.0, 0.0, size[0], size[1]), Box::new(Area)),
            all,
        );
        tree.set_identity(frame, None, Some(FRAME_NAME));
        tree.set_mouse_enabled(frame, false);
        let colour = colour_of(spec.colour);
        let child = |tree: &mut Tree, label: &Option<LabelText>, style: u32| {
            let text = label
                .clone()
                .unwrap_or_else(|| LabelText::Authored(RichText::from_text("")));
            let mut l = Label::new(text, TextSource::Runtime, style, 0, LayoutFlags(0));
            if let Some(c) = colour {
                l = l.with_colour(c);
            }
            let id = tree.add(frame, FrameSpec::new(Rect::default(), Box::new(l)));
            tree.set_mouse_enabled(id, false);
            tree.set_opacity(id, 0.0);
            id
        };
        let text_id = child(tree, &text, TEXT_STYLE);
        let sub_id = child(tree, &sub_text, spec.sub_style);
        let sub_style = spec.sub_style;
        Self {
            frame,
            text: (text_id, text),
            sub_text: (sub_id, sub_text, sub_style),
            spec,
            t: 0.0,
            done: 0,
        }
    }

    /// The text and sub text frames (a probe).
    #[must_use]
    pub fn lines(&self) -> [FrameId; 2] {
        [self.text.0, self.sub_text.0]
    }

    /// Runs the timers `dt` seconds on; `false` once the label is gone.
    pub fn advance(&mut self, tree: &mut Tree, dt: f32) -> bool {
        if tree.rect(self.frame).is_none() {
            return false;
        }
        self.t += dt.max(0.0);
        for phase in self.spec.due(self.t, self.done) {
            self.done = self.done.saturating_add(1);
            let fade = self.spec.fade;
            match phase {
                Phase::TextIn => tree.fade(self.text.0, 0.0, 1.0, fade, 0),
                Phase::SubTextIn => tree.fade(self.sub_text.0, 0.0, 1.0, fade, 0),
                Phase::Out => tree.fade(self.frame, 1.0, 0.0, fade, FADE_DESTROY),
            }
        }
        true
    }

    /// A new label replaces this one: it fades out over a second and goes.
    pub fn replace(self, tree: &mut Tree) {
        tree.fade(self.frame, 1.0, 0.0, REPLACED_FADE, FADE_DESTROY);
    }

    /// Removes it at once (a screen reset).
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.frame);
    }

    /// Message `0x37`: each line at its native size, centred across, the
    /// sub text above the text with [`LINE_GAP`] between, the pair centred
    /// down the frame. A line still pending measures 0.
    pub fn layout(&self, tree: &mut Tree, res: &mut Resources) {
        let Some(frame) = tree.rect(self.frame) else {
            return;
        };
        let scale = *tree.scale();
        let mut size = |label: &Option<LabelText>, style: u32| {
            label
                .as_ref()
                .and_then(|l| label_size(res, &scale, l, &[], Measure::line(style)))
                .unwrap_or([0.0, 0.0])
        };
        let n0 = size(&self.text.1, TEXT_STYLE);
        let n1 = size(&self.sub_text.1, self.sub_text.2);
        let sub_y = frame.h * 0.5 - (n1[1] + n0[1] + LINE_GAP) * 0.5;
        let sub = Rect::new(frame.w * 0.5 - n1[0] * 0.5, sub_y, n1[0], n1[1]);
        let text = Rect::new(
            frame.w * 0.5 - n0[0] * 0.5,
            sub_y + n1[1] + LINE_GAP,
            n0[0],
            n0[1],
        );
        for (id, r) in [(self.sub_text.0, sub), (self.text.0, text)] {
            if tree.rect(id) != Some(r) {
                tree.set_rect(id, r);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, reason = "test fixtures")]

    use super::*;
    use crate::game::test_support::unit_tree as tree;
    use eden_client::qol::game_label::mission_label;

    /// The timers: both lines start clear; at the delay the text fades in, a
    /// second later the sub text, at the hold the label fades out and is
    /// destroyed. Fails if the out fade lacks `FADE_DESTROY` (the frame stays).
    #[test]
    fn the_label_fades_in_line_by_line_and_goes() {
        let mut t = tree();
        let root = t.root();
        let spec = mission_label(449, true, 0, Some(0x1234)).expect("a label");
        let mut l = GameLabel::open(
            &mut t,
            root,
            spec,
            Some(LabelText::client(0x1234)),
            Some(LabelText::client(0x333)),
        );
        let [text, sub] = l.lines();
        assert_eq!((t.opacity(text), t.opacity(sub)), (0.0, 0.0));
        let step = |l: &mut GameLabel, t: &mut Tree, secs: f32| {
            let alive = l.advance(t, secs);
            t.advance(secs);
            alive
        };
        assert!(step(&mut l, &mut t, 3.0));
        assert!(t.is_fading(text) && !t.is_fading(sub));
        assert!(step(&mut l, &mut t, 1.0));
        assert!(t.is_fading(sub));
        assert!(step(&mut l, &mut t, 5.0));
        assert!(t.is_fading(l.frame), "out at the hold");
        step(&mut l, &mut t, 2.5);
        assert!(!step(&mut l, &mut t, 0.1), "destroyed");
    }
}
