//! The Bundle HUD control ([`BundleButton`]), the held bundle's "Drop Item"
//! button.

use eden_client::ui_strings::StringKey;

use super::item_drop::button;
use super::{
    Control, DrawList, FrameId, FrameSpec, FrameView, Notify, Rect, Resources, Tree, Unit,
};

/// The Bundle control's default rect at 1024 × 768 (`[GmView]` `Bundle = 422,650,180,0,b`,
/// code `0x0b`, anchor `b`): centred across, its distance to the bottom kept. The form's
/// height is 0; the button's native height stands in.
pub const BUNDLE_RECT: Rect = Rect::new(422.0, 650.0, 180.0, 0.0);
/// The layout's reference size (`[GmView]` `DefSize`).
const REFERENCE: [Unit; 2] = [1024.0, 768.0];
/// The button's label, "Drop Item".
pub const BUNDLE_LABEL: u32 = 0x2fa;

/// The bundle's own frame: it draws nothing; its child is the button.
#[derive(Debug)]
struct BundleFrame;

impl Control for BundleFrame {
    fn kind(&self) -> &'static str {
        "bundle"
    }

    fn draw(&self, _: &FrameView<'_>, _: &mut DrawList, _: &mut Resources) {}
}

/// The Bundle HUD control: one
/// generic text button, enabled and shown while the controlled character
/// holds a bundle (slot 0 an item of type 6), disabled and hidden otherwise.
///
/// Eden's divergences: no 0.15 s fade (it snaps); the click's order (`CtoS 46`)
/// is the host's.
#[derive(Debug)]
pub struct BundleButton {
    /// The window.
    pub window: FrameId,
    /// The button.
    pub button: FrameId,
}

impl BundleButton {
    /// Creates the control, hidden and disabled.
    pub fn open(tree: &mut Tree) -> Self {
        let root = tree.root();
        let screen = tree.rect(root).unwrap_or_default();
        let h = super::screens::logout::BUTTON_H;
        let rect = Rect::new(
            screen.w * 0.5 - (REFERENCE[0] * 0.5 - BUNDLE_RECT.x),
            (screen.h - (REFERENCE[1] - BUNDLE_RECT.y) - h).max(0.0),
            BUNDLE_RECT.w,
            h,
        );
        // Locks `b`: the bottom kept, centred across on a resize.
        let window = tree.add_anchored(
            root,
            FrameSpec::new(rect, Box::new(BundleFrame)),
            super::layout::frame_flags::BOTTOM,
        );
        tree.set_identity(window, Some(0x0b), Some("Bundle"));
        // Its saved row, preference-window id `0x03`.
        tree.set_hud_key(window, super::layout::hud::BUNDLE);
        let button = button(
            tree,
            window,
            StringKey::Id(BUNDLE_LABEL),
            BUNDLE_LABEL,
            Rect::new(0.0, 0.0, BUNDLE_RECT.w, h),
        );
        let out = Self { window, button };
        out.set_held(tree, false);
        out
    }

    /// Shows and enables it while a bundle is held.
    pub fn set_held(&self, tree: &mut Tree, held: bool) {
        tree.set_enabled(self.button, held);
        tree.set_visible(self.window, held);
    }

    /// Whether `n` is the button's click (`0x31` code 7).
    #[must_use]
    pub fn clicked(&self, n: Notify) -> bool {
        matches!(n, Notify::Activated(id) if id == self.button)
    }

    /// Removes the control.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.window);
    }
}
