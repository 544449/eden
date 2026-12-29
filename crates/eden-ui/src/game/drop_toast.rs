//! A one-line notice at the bottom of a window for
//! about three seconds (**OURS**: the client has no such
//! frame), for a texture pack dropped on the login / character select /
//! game window; for a time of the host's own ([`DropToast::open_for`]) also
//! the login screen's answer to the phone's Back. The line is the in-game chat line's text (the host passes
//! it); its colour is a system message's (`CommType::Global`'s base colour,
//! the channel Eden's own chat lines use).
//!
//! - **Open**: a mouse-disabled strip anchored to the parent's bottom edge
//!   (left and right stretch), its one line centred on it.
//! - **Advance**: after its time ([`HOLD_SECS`]) the strip fades out over
//!   [`FADE_SECS`] and is destroyed (the frame fade `(…, FADE_DESTROY)`).
//! - A newer drop replaces the shown one at once.
//!
//! Assumed: the strip's height and bottom margin, the fade time, the body style
//! with a shadow.

use eden_client::chat::CommType;
use eden_client::ui_art::RichText;

use super::layout::frame_flags;
use super::text::{LabelText, LayoutFlags, effect};
use super::tree::FADE_DESTROY;
use super::widgets::label::Label;
use super::{FrameId, FrameSpec, Rect, TextSource, Tree};

/// The strip's frame name.
pub const FRAME_NAME: &str = "EdenDropToast";
/// How long the line shows before it fades, seconds.
pub const HOLD_SECS: f32 = 3.0;
/// The fade out, seconds.
pub const FADE_SECS: f32 = 0.5;
/// The strip's height, units.
const LINE_H: f32 = 24.0;
/// Between the strip and the parent's bottom edge, units.
const BOTTOM_MARGIN: f32 = 12.0;

/// The shown toast.
#[derive(Debug)]
pub struct DropToast {
    /// Its strip.
    pub frame: FrameId,
    /// Seconds since it opened.
    t: f32,
    /// How long it shows before it fades, seconds.
    hold: f32,
    /// Whether the fade out started.
    out: bool,
}

/// `0xAARRGGBB` as RGBA.
fn rgba(argb: u32) -> [u8; 4] {
    let [a, r, g, b] = argb.to_be_bytes();
    [r, g, b, a]
}

impl DropToast {
    /// `line` at the bottom of `parent` for [`HOLD_SECS`].
    pub fn open(tree: &mut Tree, parent: FrameId, line: &str) -> Self {
        Self::open_for(tree, parent, line, HOLD_SECS)
    }

    /// `line` at the bottom of `parent` for `hold` seconds.
    pub fn open_for(tree: &mut Tree, parent: FrameId, line: &str, hold: f32) -> Self {
        let size = tree.content_size(parent);
        let y = (size[1] - LINE_H - BOTTOM_MARGIN).max(0.0);
        let across = frame_flags::LEFT | frame_flags::RIGHT;
        let frame = tree.add_anchored(
            parent,
            FrameSpec::new(
                Rect::new(0.0, y, size[0], LINE_H),
                Box::new(
                    Label::new(
                        LabelText::Authored(RichText::from_text(line)),
                        TextSource::Runtime,
                        super::text::DEFAULT_STYLE,
                        effect::SHADOW,
                        LayoutFlags(
                            LayoutFlags::H_CENTRE | LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP,
                        ),
                    )
                    .with_colour(rgba(CommType::Global.message_colour())),
                ),
            ),
            across | frame_flags::BOTTOM,
        );
        tree.set_identity(frame, None, Some(FRAME_NAME));
        tree.set_mouse_enabled(frame, false);
        Self {
            frame,
            t: 0.0,
            hold,
            out: false,
        }
    }

    /// Runs its clock `dt` seconds on; `false` once it is gone.
    pub fn advance(&mut self, tree: &mut Tree, dt: f32) -> bool {
        if tree.rect(self.frame).is_none() {
            return false;
        }
        self.t += dt.max(0.0);
        if !self.out && self.t >= self.hold {
            self.out = true;
            tree.fade(self.frame, 1.0, 0.0, FADE_SECS, FADE_DESTROY);
        }
        true
    }

    /// Removes it at once (a newer toast, a screen reset).
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.frame);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::test_support::unit_tree as tree;

    /// The strip sits at the bottom, across the window; it holds for three
    /// seconds, then fades and is destroyed. Fails if the fade lacks
    /// `FADE_DESTROY` (the strip stays).
    #[test]
    fn the_toast_sits_at_the_bottom_holds_and_goes() {
        let mut t = tree();
        let root = t.root();
        let mut toast = DropToast::open(&mut t, root, "Texture pack installed: a.tpf (enabled)");
        assert_eq!(t.find_child_by_name(root, FRAME_NAME), Some(toast.frame));
        let r = t.rect(toast.frame).expect("open");
        let size = t.content_size(root);
        assert!(
            r.y + r.h <= size[1] && r.y + r.h > size[1] * 0.9,
            "at the bottom"
        );
        assert!((r.w - size[0]).abs() < 1.0, "across");
        let step = |toast: &mut DropToast, t: &mut Tree, secs: f32| {
            let alive = toast.advance(t, secs);
            t.advance(secs);
            alive
        };
        assert!(step(&mut toast, &mut t, 2.9));
        assert!(!t.is_fading(toast.frame), "held");
        assert!(step(&mut toast, &mut t, 0.2));
        assert!(t.is_fading(toast.frame), "fading at the hold");
        step(&mut toast, &mut t, FADE_SECS + 0.1);
        assert!(!step(&mut toast, &mut t, 0.1), "destroyed");
    }
}
