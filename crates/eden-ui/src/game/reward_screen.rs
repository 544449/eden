//! The client's full-screen reward screen (the rules, timings and offsets are
//! `eden_client::qol::reward_screen`'s).
//!
//! - **The frame**: over the whole screen, made when absent; it takes no mouse.
//! - **The two texts**: the completion notes and the rewards blurb, neither
//!   taking the mouse. A new message replaces the old text and its timer; the
//!   new one fades in over a second, and seven seconds later fades out over a
//!   second and goes.
//! - **Layout**: each text at its native size, centred across; the notes 70
//!   above the bottom letterbox bar, the rewards 60 under the top one
//!   ([`super::cinematic::bar_height`]).
//! - Once a second, when the model and both texts are gone, the frame goes.
//!
//! Assumed: the texts use the default text style.
//!
//! **The model**: the frame slots scene
//! [`REWARD_MODEL`] over its whole rect, under the texts, from
//! [`RewardScreen::start_model`] until its sequence ends; the composition root
//! builds and animates the scene (`eden-cli` `ui_viewport_scene::reward_model`).

use eden_client::qol::reward_screen::{
    FADE, IDLE_POLL, Step, TEXT_HOLD, Timers, notes_y, rewards_y,
};

use super::cinematic::bar_height;
use super::layout::frame_flags;
use super::measure::{Measure, label_size};
use super::text::{LabelText, LayoutFlags};
use super::tree::{FADE_DESTROY, FADE_FROM_SOURCE};
use super::widgets::label::Label;
use super::{
    Control, DrawList, FrameId, FrameSpec, FrameView, Rect, Resources, TextSource, Tree, ViewportId,
};

/// The screen's frame name (**OURS**).
pub const FRAME_NAME: &str = "RewardScreen";
/// The frame's layer.
pub const LAYER: i32 = 6;
/// The texts' style: the default (assumed).
const STYLE: u32 = u32::MAX;

/// The model's viewport scene (**OURS**).
pub const REWARD_MODEL: ViewportId = ViewportId(0x2200);

/// The screen's frame: the model's scene over the whole frame while it is
/// up, under the texts.
#[derive(Debug, Default)]
struct Area {
    /// The model is up ([`RewardScreen::start_model`] until timer 0).
    model: bool,
}

impl Control for Area {
    fn kind(&self) -> &'static str {
        "reward_screen"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, _res: &mut Resources) {
        if self.model {
            out.push_viewport(REWARD_MODEL, view.scale.to_device(view.rect));
        }
    }
}

/// One child: its frame and text (for its native size).
#[derive(Debug)]
struct Child {
    frame: FrameId,
    text: LabelText,
}

/// The shown screen.
#[derive(Debug)]
pub struct RewardScreen {
    /// Its frame.
    pub frame: FrameId,
    /// The notes and the rewards texts.
    children: [Option<Child>; 2],
    timers: Timers,
    /// Whether the model is up (timer 0 not yet run).
    model: bool,
    /// Seconds since it was made.
    t: f32,
    /// Timer 3's next run.
    poll: f32,
}

impl RewardScreen {
    /// Makes the screen over `parent`, with its once-a-second poll.
    pub fn open(tree: &mut Tree, parent: FrameId) -> Self {
        let size = tree.content_size(parent);
        let all = frame_flags::LEFT | frame_flags::RIGHT | frame_flags::TOP | frame_flags::BOTTOM;
        let frame = tree.add_anchored(
            parent,
            FrameSpec::new(
                Rect::new(0.0, 0.0, size[0], size[1]),
                Box::new(Area::default()),
            ),
            all,
        );
        tree.set_identity(frame, None, Some(FRAME_NAME));
        tree.set_mouse_enabled(frame, false);
        tree.set_layer(frame, LAYER);
        Self {
            frame,
            children: [None, None],
            timers: Timers::default(),
            model: false,
            t: 0.0,
            poll: IDLE_POLL,
        }
    }

    /// One message: the animation start (`model`: the sequence's seconds,
    /// `None` without a drawn model), the completion notes (`notes`) and
    /// the rewards (`rewards`, the blurb). Each replaces its text and
    /// timer.
    pub fn show(
        &mut self,
        tree: &mut Tree,
        model: Option<f32>,
        notes: Option<LabelText>,
        rewards: Option<LabelText>,
    ) {
        self.set_model(tree, model);
        let t = self.t;
        for (index, text) in [notes, rewards].into_iter().enumerate() {
            if let Some(old) = self.children.get_mut(index).and_then(Option::take) {
                tree.remove(old.frame);
            }
            let hold = t + TEXT_HOLD;
            match index {
                0 => self.timers.notes = text.as_ref().map(|_| hold),
                _ => self.timers.rewards = text.as_ref().map(|_| hold),
            }
            let Some(text) = text else {
                continue;
            };
            let label = Label::new(text.clone(), TextSource::Runtime, STYLE, 0, LayoutFlags(0));
            let id = tree.add(self.frame, FrameSpec::new(Rect::default(), Box::new(label)));
            tree.set_mouse_enabled(id, false);
            tree.fade(id, 0.0, 1.0, FADE, FADE_FROM_SOURCE);
            if let Some(slot) = self.children.get_mut(index) {
                *slot = Some(Child { frame: id, text });
            }
        }
    }

    /// The model is drawn from now on, for `seconds` (its sequence's length).
    /// Eden builds the model off the frame, so it comes after [`Self::show`]
    /// (**Eden's**).
    pub fn start_model(&mut self, tree: &mut Tree, seconds: f32) {
        self.set_model(tree, Some(seconds));
    }

    /// The model up for `seconds` from now, or down; the frame draws its
    /// scene while it is up.
    fn set_model(&mut self, tree: &mut Tree, seconds: Option<f32>) {
        self.model = seconds.is_some();
        self.timers.model = seconds.map(|s| self.t + s);
        self.mark_model(tree);
    }

    /// The frame's control draws the scene while [`Self::model`] is up.
    fn mark_model(&self, tree: &mut Tree) {
        if let Some(area) = tree.control_mut::<Area>(self.frame) {
            area.model = self.model;
        }
    }

    /// The notes and rewards frames, if up (a probe).
    #[must_use]
    pub fn children(&self) -> [Option<FrameId>; 2] {
        [
            self.children[0].as_ref().map(|c| c.frame),
            self.children[1].as_ref().map(|c| c.frame),
        ]
    }

    /// Whether the model is still up (a probe).
    #[must_use]
    pub const fn model_up(&self) -> bool {
        self.model
    }

    /// Runs the timers `dt` seconds on; `false` once the frame is gone.
    pub fn advance(&mut self, tree: &mut Tree, dt: f32) -> bool {
        if tree.rect(self.frame).is_none() {
            return false;
        }
        self.t += dt.max(0.0);
        for step in self.timers.due(self.t) {
            let index = match step {
                Step::ModelDone => {
                    self.model = false;
                    self.mark_model(tree);
                    continue;
                }
                Step::NotesOut => 0,
                Step::RewardsOut => 1,
            };
            if let Some(c) = self.children.get(index).and_then(Option::as_ref) {
                tree.fade(c.frame, 1.0, 0.0, FADE, FADE_DESTROY);
            }
        }
        for slot in &mut self.children {
            if slot.as_ref().is_some_and(|c| tree.rect(c.frame).is_none()) {
                *slot = None;
            }
        }
        while self.t >= self.poll {
            self.poll += IDLE_POLL;
            if !self.model && self.children.iter().all(Option::is_none) {
                tree.remove(self.frame);
                return false;
            }
        }
        true
    }

    /// Removes it at once (a screen reset, or GWToolbox's switch).
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.frame);
    }

    /// Places each text at its native size, centred across, the notes over the
    /// bottom bar, the rewards under the top one. A text still pending
    /// measures 0.
    #[allow(clippy::many_single_char_names, reason = "the client's rect terms")]
    pub fn layout(&self, tree: &mut Tree, res: &mut Resources) {
        let Some(frame) = tree.rect(self.frame) else {
            return;
        };
        let scale = *tree.scale();
        let border = bar_height([frame.w, frame.h]);
        for (index, child) in self.children.iter().enumerate() {
            let Some(c) = child else {
                continue;
            };
            let [w, h] =
                label_size(res, &scale, &c.text, &[], Measure::line(STYLE)).unwrap_or([0.0, 0.0]);
            let y = if index == 0 {
                notes_y(frame.h, border, h)
            } else {
                rewards_y(border)
            };
            let r = Rect::new(frame.w * 0.5 - w * 0.5, y, w, h);
            if tree.rect(c.frame) != Some(r) {
                tree.set_rect(c.frame, r);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, reason = "test fixtures")]

    use super::*;
    use crate::game::test_support::unit_tree as tree;
    use eden_client::ui_art::RichText;

    fn text(s: &str) -> LabelText {
        LabelText::Authored(RichText::from_text(s))
    }

    fn step(s: &mut RewardScreen, t: &mut Tree, secs: f32) -> bool {
        let alive = s.advance(t, secs);
        t.advance(secs);
        alive
    }

    /// The rewards child fades in, holds seven seconds, fades out over one
    /// and goes; with no model and no notes, timer 3 then destroys the
    /// frame. Fails when the out fade has no `FADE_DESTROY` (the frame never
    /// goes).
    #[test]
    fn the_rewards_fade_in_hold_and_the_screen_goes() {
        let mut t = tree();
        let root = t.root();
        let mut s = RewardScreen::open(&mut t, root);
        assert_eq!(t.layer(s.frame), LAYER);
        s.show(
            &mut t,
            None,
            None,
            Some(text("You have earned 10 experience!")),
        );
        let [notes, rewards] = s.children();
        assert!(notes.is_none());
        let rewards = rewards.expect("child 1");
        assert!(t.is_fading(rewards), "fades in");
        assert!(step(&mut s, &mut t, 1.0));
        assert_eq!(t.opacity(rewards), 1.0);
        assert!(step(&mut s, &mut t, 5.9));
        assert!(!t.is_fading(rewards), "held");
        assert!(step(&mut s, &mut t, 0.2));
        assert!(t.is_fading(rewards), "out at seven seconds");
        assert!(step(&mut s, &mut t, 1.1));
        let mut alive = true;
        for _ in 0..3 {
            alive = step(&mut s, &mut t, 1.0);
        }
        assert!(!alive, "the idle poll destroyed it");
        assert!(t.rect(s.frame).is_none());
    }

    /// The frame follows the screen (a new UI scale), so the rewards stay
    /// centred, 60 under the top bar. Fails when the frame is added unanchored
    /// (it keeps the old width).
    #[test]
    fn the_screen_follows_a_resize() {
        let mut t = tree();
        let root = t.root();
        let mut s = RewardScreen::open(&mut t, root);
        s.show(&mut t, None, None, Some(text("x")));
        let mut scale = *t.scale();
        scale.screen = [1600.0, 900.0];
        t.set_scale(scale);
        assert_eq!(t.rect(s.frame).map(|r| (r.w, r.h)), Some((1600.0, 900.0)));
        let mut res = crate::game::test_support::stepped_resources();
        s.layout(&mut t, &mut res);
        let r = t.rect(s.children()[1].expect("child 1")).expect("laid out");
        assert!((r.x + r.w * 0.5 - 800.0).abs() < 0.01, "{r:?}");
        assert!((r.y - (bar_height([1600.0, 900.0]) + 60.0)).abs() < 0.01);
    }

    /// The frame slots the model's scene over the whole
    /// screen once the model starts, once a frame, and not after timer 0.
    /// Catches no slot while the model is up, a second slot of the scene, or a
    /// slot after its sequence ends.
    #[test]
    fn the_model_scene_draws_over_the_screen_until_its_sequence_ends() {
        let mut t = tree();
        let root = t.root();
        let mut res = crate::game::test_support::stepped_resources();
        let mut s = RewardScreen::open(&mut t, root);
        s.show(&mut t, None, None, Some(text("a")));
        let slots = |t: &mut Tree, res: &mut Resources| {
            t.frame(res)
                .viewports
                .iter()
                .map(|v| (v.id, v.rect.w, v.rect.h))
                .collect::<Vec<_>>()
        };
        assert!(slots(&mut t, &mut res).is_empty(), "not built yet");
        s.start_model(&mut t, 2.0);
        assert!(s.model_up());
        assert_eq!(
            slots(&mut t, &mut res),
            [(REWARD_MODEL, 1280.0, 800.0)],
            "one slot over the screen"
        );
        assert!(step(&mut s, &mut t, 1.0));
        assert_eq!(slots(&mut t, &mut res).len(), 1);
        assert!(step(&mut s, &mut t, 1.1));
        assert!(!s.model_up(), "timer 0");
        assert!(slots(&mut t, &mut res).is_empty(), "the model closed");
    }

    /// The model keeps the frame up past its children; a new message
    /// replaces a child (the old one goes at once). Fails when the poll does
    /// not read the model.
    #[test]
    fn the_model_holds_the_frame_and_a_new_message_replaces_a_child() {
        let mut t = tree();
        let root = t.root();
        let mut s = RewardScreen::open(&mut t, root);
        s.show(&mut t, Some(12.0), None, Some(text("a")));
        let first = s.children()[1].expect("child 1");
        s.show(&mut t, Some(12.0), None, Some(text("b")));
        assert!(t.rect(first).is_none(), "the old child went");
        assert!(s.children()[1].is_some_and(|c| c != first));
        for _ in 0..10 {
            assert!(step(&mut s, &mut t, 1.0), "the model holds it");
        }
        assert!(s.children()[1].is_none(), "the child is gone");
        assert!(s.model_up());
        step(&mut s, &mut t, 1.0);
        assert!(!step(&mut s, &mut t, 1.0), "the model done, then the poll");
    }
}
