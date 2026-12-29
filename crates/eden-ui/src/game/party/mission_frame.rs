//! The mission button's own frame (`PartyMission`), shown when pref flag `0x6d` is
//! clear: layer 4, title `0x7acd`, placed by the forms file's `GmView-Party`. With
//! the flag set the formation carries the button instead.
//!
//! - The default place is the forms file's row ([`FORM`]): `[GmView-Party]
//!   PartyMission = 0, 54, 170, 70, ht` (fileId 96337): 170 × 70 at
//!   `DefSize` 1024 × 768, centred across (`h`, x an offset from the
//!   centre), 54 from the top (`t`). [`FORM_RECT`] is that rect without a
//!   forms file.
//! - The frame itself takes no mouse; the ready button is there only off a
//!   map.
//! - The start button is docked at the top across the whole width at its native
//!   height (4 lower when the ready button is there; it is not, in an outpost).
//!
//! Eden's divergences: the saved slot `0x15` is not read (the form's default
//! only); the title `0x7acd` is not drawn (the frame has no caption). The
//! button is the party window's (label [`super::mission_label`]).

use eden_client::ui_forms::UiForms;

use super::text;
use crate::game::forms::{SafeZone, add_form_window};
use crate::game::text::LabelText;
use crate::game::widgets::button::{Button, ButtonSkin};
use crate::game::{
    Control, DrawList, FrameId, FrameSpec, FrameView, Notify, Rect, Resources, TextSource, Tree,
    Unit,
};

/// The forms section and control that place the frame.
pub const FORM: (&str, &str) = ("GmView-Party", "PartyMission");
/// `[GmView-Party] PartyMission = 0, 54, 170, 70, ht`: the x offset from the
/// centre, the top, the width and height ([`FORM`]'s row, used without a
/// forms file).
pub const FORM_RECT: [Unit; 4] = [0.0, 54.0, 170.0, 70.0];

/// The frame: no art of its own, no mouse.
#[derive(Debug, Default)]
struct MissionBody;

impl Control for MissionBody {
    fn kind(&self) -> &'static str {
        "party_mission"
    }

    fn draw(&self, _: &FrameView<'_>, _: &mut DrawList, _: &mut Resources) {}
}

/// The open frame and its mission button.
#[derive(Debug)]
pub struct MissionFrame {
    /// The frame (`PartyMission`).
    pub frame: FrameId,
    /// The button.
    pub button: FrameId,
}

impl MissionFrame {
    /// Opens the frame where `forms` places it ([`FORM`]; [`FORM_RECT`]
    /// without one), the button labelled `label` (string id) across its top.
    pub fn open(tree: &mut Tree, forms: Option<&UiForms>, label: u32) -> Self {
        let root = tree.root();
        let screen = tree.rect(root).unwrap_or_default();
        let [fx, fy, fw, fh] = FORM_RECT;
        let spec = FrameSpec::new(
            Rect::new((screen.w - fw) * 0.5 + fx, fy, fw, fh),
            Box::new(MissionBody),
        );
        let placed = match forms.and_then(|f| f.form(FORM.0)) {
            Some(form) => add_form_window(tree, root, spec, form, FORM.1, SafeZone::NONE),
            None => Err(spec),
        };
        let frame = placed.unwrap_or_else(|spec| tree.add(root, spec));
        tree.set_identity(frame, None, Some("PartyMission"));
        tree.set_mouse_enabled(frame, false);
        let w = tree.rect(frame).map_or(fw, |r| r.w);
        let h = crate::game::widgets::button::native_height(tree.scale());
        let button = tree.add(
            frame,
            FrameSpec::new(
                Rect::new(0.0, 0.0, w, h),
                Box::new(Button::new(
                    LabelText::client(label),
                    TextSource::Authored(label),
                    ButtonSkin::Standard,
                )),
            ),
        );
        // The mobile interface places the frame; the button keeps its width.
        if tree.is_mobile() {
            use crate::game::layout::{FramePosition, frame_flags as f};
            let at = FramePosition::from_rect(
                Rect::new(0.0, 0.0, w, h),
                tree.content_size(frame),
                f::LEFT | f::RIGHT | f::TOP,
            );
            tree.set_position(button, at);
            tree.set_hud_key(frame, crate::game::mobile_hud::PARTY_MISSION);
        }
        Self { frame, button }
    }

    /// The button's label.
    pub fn set_label(&self, tree: &mut Tree, label: u32) {
        if let Some(b) = tree.control_mut::<Button>(self.button) {
            b.set_label_id(label);
        }
    }

    /// Whether `n` is the button's click.
    pub fn pressed(&self, n: Notify) -> bool {
        matches!(n, Notify::Activated(id) if id == self.button)
    }

    /// Closes it.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.frame);
    }
}

/// The label a fresh frame shows before the view's ([`text::ENTER_MISSION`]).
pub const DEFAULT_LABEL: u32 = text::ENTER_MISSION;

#[cfg(test)]
mod tests {
    use super::*;

    /// `[GmView-Party] PartyMission = 0, 54, 170, 70, ht` places the frame
    /// centred across, 54 down, 170 × 70; the button is docked across its
    /// top.
    #[test]
    fn the_frame_follows_its_form_row_and_the_button_spans_its_top() {
        let mut tree = crate::game::test_support::tree([1024, 768]);
        let forms =
            UiForms::parse(b"[GmView-Party]\nDefSize=1024,768\nPartyMission=0,54,170,70,ht\n")
                .expect("forms");
        let m = MissionFrame::open(&mut tree, Some(&forms), DEFAULT_LABEL);
        let f = tree.abs_rect(m.frame).unwrap_or_default();
        let screen = tree.rect(tree.root()).unwrap_or_default();
        assert_eq!((f.w, f.h), (170.0, 70.0));
        assert!(
            (f.x + f.w * 0.5 - screen.w * 0.5).abs() <= 1.0,
            "{f:?} {screen:?}"
        );
        assert_eq!(f.y, 54.0);
        let b = tree.abs_rect(m.button).unwrap_or_default();
        assert_eq!((b.x, b.y, b.w), (f.x, f.y, f.w));
    }
}
