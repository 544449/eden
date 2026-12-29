//! The observer's `ObserveAuto` box: a bordered frame at the top right with
//! the auto-viewpoint check box (`0x33c`) and the hide-interface check box
//! (`0xc551`).
//!
//! | Rule | Here | Status |
//! |---|---|---|
//! | `[GmView] ObserveAuto = 990,30 0x0 tr`, observer preference-window id `0x13` | [`ObserveAuto::open`] | |
//! | The frame is the translucent grey box, insets 6, 4 | [`ObserveAuto`]'s draw, [`INSETS`] | |
//! | A check box labelled `0x33c`, ticked when the observer camera mode and its pref are on | [`ObserveAuto::open`] | |
//! | The hide-interface check box labelled `0xc551`, ticked when its pref is on | [`ObserveAuto::open`] | |
//! | Its label counts the last 10 s down: the label, a space, `MM:SS` | [`ObserveAuto::set_countdown`] | |
//! | Its size: the client sizes the frame by its children | [`SIZE`], [`ROW_H`] | **OURS** |
//!
//! The ticks are the host's (`CtoS 32` and the prefs; the idle hide).

use eden_client::ui_strings::StringKey;

use super::text::LabelText;
use super::widgets::check_box::CheckBox;
use super::{
    Control, DrawList, FrameId, FrameSpec, FrameView, Notify, Rect, Resources, TextSource, Tree,
    Unit,
};

/// The frame name (`[GmView]` key).
pub const FRAME_NAME: &str = "ObserveAuto";
/// The auto-viewpoint check box's label.
pub const AUTO_TEXT: u32 = 0x33c;
/// The hide-interface check box's label.
pub const HIDE_TEXT: u32 = 0xc551;
/// The border's insets: left / right 6, top / bottom 4.
pub const INSETS: [Unit; 2] = [6.0, 4.0];
/// **OURS**: one check box row's height.
pub const ROW_H: Unit = 22.0;
/// **OURS**: the box's size (the client sizes it by its children): the
/// longest translation holds its countdown on one line.
pub const SIZE: [Unit; 2] = [210.0, 2.0 * ROW_H + 2.0 * INSETS[1]];
/// `[GmView]`'s top-right corner at 1024 × 768: right 34, top 30.
const CORNER: [Unit; 2] = [1024.0 - 990.0, 30.0];
/// Its layer (as the observer's other HUD pieces).
const LAYER: i32 = -4;

/// The border box.
#[derive(Debug)]
struct Box_;

impl Control for Box_ {
    fn kind(&self) -> &'static str {
        "observe_auto"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        super::skin::nine_slice(
            out,
            res,
            super::chat::BORDER_ART,
            view.rect,
            view.scale,
            [0xff; 4],
            super::Blend::Alpha,
        );
    }

    fn client_border(&self) -> Option<[Unit; 4]> {
        Some([INSETS[0], INSETS[1], INSETS[0], INSETS[1]])
    }
}

/// A tick or untick on one of the box's check boxes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tick {
    /// The auto-viewpoint box.
    Auto(bool),
    /// The hide-interface box.
    Hide(bool),
}

/// The box and its check boxes.
#[derive(Debug)]
pub struct ObserveAuto {
    frame: FrameId,
    auto: FrameId,
    hide: FrameId,
}

impl ObserveAuto {
    /// Creates the box at its default place under the root, the check boxes
    /// ticked as `auto` and `hide`.
    pub fn open(tree: &mut Tree, auto: bool, hide: bool) -> Self {
        let root = tree.root();
        let screen = tree.rect(root).unwrap_or_default();
        let rect = Rect::new(
            (screen.w - CORNER[0] - SIZE[0]).max(0.0),
            CORNER[1],
            SIZE[0],
            SIZE[1],
        );
        let flags = super::layout::frame_flags::RIGHT | super::layout::frame_flags::TOP;
        let frame = tree.add_anchored(root, FrameSpec::new(rect, Box::new(Box_)), flags);
        tree.set_identity(frame, None, Some(FRAME_NAME));
        tree.set_hud_key(frame, super::layout::hud::observer::OBSERVE_AUTO);
        tree.set_layer(frame, LAYER);
        // Inside the client border, one row each.
        let row = |i: Unit| {
            Rect::new(
                INSETS[0],
                INSETS[1] + i * ROW_H,
                SIZE[0] - 2.0 * INSETS[0],
                ROW_H,
            )
        };
        let mut check = |r: Rect, text: u32, ticked: bool| {
            tree.add(
                frame,
                FrameSpec::new(
                    r,
                    Box::new(CheckBox::new(
                        LabelText::client(text),
                        TextSource::Authored(text),
                        ticked,
                    )),
                ),
            )
        };
        let auto = check(row(0.0), AUTO_TEXT, auto);
        let hide = check(row(1.0), HIDE_TEXT, hide);
        Self { frame, auto, hide }
    }

    /// Removes the box.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.frame);
    }

    /// The hide-interface check box's label with `seconds` left on its
    /// countdown; `None`: the label alone.
    pub fn set_countdown(&self, tree: &mut Tree, seconds: Option<u32>) {
        if let Some(check) = tree.control_mut::<CheckBox>(self.hide) {
            check.set_client_label(seconds.map_or(StringKey::Id(HIDE_TEXT), |s| {
                StringKey::clock(Some(HIDE_TEXT), s)
            }));
        }
    }

    /// A notify from one of the check boxes.
    #[must_use]
    pub fn notify(&self, n: Notify) -> Option<Tick> {
        let (id, on) = match n {
            Notify::CheckedOn(id) => (id, true),
            Notify::CheckedOff(id) => (id, false),
            _ => return None,
        };
        if id == self.auto {
            Some(Tick::Auto(on))
        } else if id == self.hide {
            Some(Tick::Hide(on))
        } else {
            None
        }
    }

    /// The auto-viewpoint check box's frame.
    #[must_use]
    pub const fn auto(&self) -> FrameId {
        self.auto
    }

    /// The hide-interface check box's frame.
    #[must_use]
    pub const fn hide(&self) -> FrameId {
        self.hide
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The box sits right 34, top 30, its check boxes one row each inside
    /// the client.
    #[test]
    fn the_box_sits_at_the_top_right_with_its_check_boxes_inside() {
        let mut tree = crate::game::test_support::stepped_tree([1024, 768]);
        let hud = ObserveAuto::open(&mut tree, true, false);
        let r = tree.rect(hud.frame).unwrap_or_default();
        assert_eq!((r.x + r.w, r.y), (990.0, 30.0));
        let w = SIZE[0] - 12.0;
        assert_eq!(tree.rect(hud.auto), Some(Rect::new(6.0, 4.0, w, ROW_H)));
        assert_eq!(
            tree.rect(hud.hide),
            Some(Rect::new(6.0, 4.0 + ROW_H, w, ROW_H))
        );
        assert_eq!(
            hud.notify(Notify::CheckedOff(hud.auto)),
            Some(Tick::Auto(false))
        );
        assert_eq!(
            hud.notify(Notify::CheckedOn(hud.hide)),
            Some(Tick::Hide(true))
        );
        assert_eq!(hud.notify(Notify::CheckedOn(hud.frame)), None);
    }
}
