//! The mission map window (`U`): the standard window chrome around a content
//! frame that draws what the host computes with
//! `eden_client::maps::mission_map` and queues its mouse
//! ([`super::world_map::WorldMapFrame`], shared with the world map).
//!
//! - Default rect `0,60 256×256`, anchored `lt`, minimum `128×160` (forms file
//!   `MapWindow`).
//! - A close box, caption and resizing in both axes; the pin shows while dialog
//!   pinning is on ([`MissionMapWindow::show_pin`]).
//! - Title: string `0xd9e8` with `699` as `%str1%` and the zone name as
//!   `%str2%`, or `699` alone without a name (the nesting as
//!   [`StringKey::nested`]).
//! - The map clips at the frame (Eden's [`WorldMapFrame::map_window`]).
//!
//! It moves by its caption and resizes by its grip; the map content is anchored
//! to all four edges, so it re-fits to the new rect.
//!
//! The close box asks the host to close ([`MissionMapWindow::take_closed`]), as
//! the client's `U` does.

use eden_client::ui_strings::StringKey;

use super::inspect::TextSource;
use super::layout::frame_flags;
use super::strings::TextSlot;
use super::text::LabelText;
use super::tree::spec::Nonclient;
use super::widgets::window_frame::{Window, client_border, style};
use super::world_map::{WorldMapDraw, WorldMapFrame, WorldMapInput};
use super::{FrameId, FrameSpec, Rect, Tree, Unit};

/// Forms file 96337 `[GmView-Dialog]` `MapWindow = 0, 60, 256, 256, lt, 128,
/// 160`: the default rect at 1024 × 768…
pub const DEFAULT_RECT: Rect = Rect::new(0.0, 60.0, 256.0, 256.0);
/// …and its minimum size.
pub const MIN_SIZE: [Unit; 2] = [128.0, 160.0];
/// Resizable in both axes.
const RESIZE_BOTH: [bool; 2] = [true, true];
/// Preference-window id `0x46`.
pub const PREF_WINDOW: super::layout::WindowKey = super::layout::WindowKey(0x46);
/// The window's style.
pub const WINDOW_STYLE: u32 = style::CAPTION | style::BUTTON_AREA | style::resizable(RESIZE_BOTH);
/// The title text.
pub const TITLE: u32 = 699;
/// The title format with the zone name.
pub const TITLE_FORMAT: u32 = 0xd9e8;

/// The open window: its chrome and its content frame.
#[derive(Debug)]
pub struct MissionMapWindow {
    /// The window frame.
    pub window: FrameId,
    /// The content frame (the map).
    pub content: FrameId,
}

impl MissionMapWindow {
    /// Opens the window at its default rect (kept to the left and top),
    /// titled with the zone's name id if it has one.
    pub fn open(tree: &mut Tree, zone_name: Option<u32>) -> Self {
        let key = zone_name
            .and_then(|name| StringKey::nested(TITLE_FORMAT, &[TITLE, name]))
            .unwrap_or(StringKey::Id(TITLE));
        let chrome = Window::new(
            LabelText::Client(TextSlot::new(key)),
            TextSource::Authored(TITLE),
            WINDOW_STYLE,
            [0; 4],
        )
        .named("mission_map_window");
        // A plain rect, not an anchored position: the tree re-resolves an
        // anchored frame from its position on every relayout, which undid
        // each caption drag and grip resize. `lt` keeps the default where
        // a plain rect is anyway (left and top edges).
        let window = super::widgets::window_frame::add_window(
            tree,
            DEFAULT_RECT,
            Box::new(chrome),
            Nonclient::new(
                // The caption band: the dialog's top client border, as the
                // Skills window's and the quest log's.
                Rect::new(0.0, 0.0, 0.0, client_border(WINDOW_STYLE)[1]),
                super::window_styles::WindowKind::Dialog(0x2a),
                MIN_SIZE,
            ),
            None,
            "MapWindow",
        );
        // `[GmView-Dialog]` `MapWindow` lock `lt`,
        // preference-window id `0x46`: placed from its
        // saved row, saved on a drop, re-resolved on a resize.
        tree.anchor_window(window, PREF_WINDOW, frame_flags::LEFT | frame_flags::TOP);
        let [w, h] = tree.content_size(window);
        let content = tree.add_anchored(
            window,
            FrameSpec::new(
                Rect::new(0.0, 0.0, w, h),
                Box::new(WorldMapFrame::map_window()),
            ),
            frame_flags::LEFT | frame_flags::RIGHT | frame_flags::TOP | frame_flags::BOTTOM,
        );
        Self { window, content }
    }

    /// Whether both frames are still this window's.
    pub fn is_live(&self, tree: &mut Tree) -> bool {
        tree.control_mut::<Window>(self.window).is_some()
            && tree.control_mut::<WorldMapFrame>(self.content).is_some()
    }

    /// The pin: kept only while dialog pinning is on.
    pub fn show_pin(&self, tree: &mut Tree, shown: bool) {
        if let Some(c) = tree.control_mut::<Window>(self.window) {
            c.show_pin(shown);
        }
    }

    /// The title's hotkey: the key name drawn `" [key]"` after the title.
    pub fn set_title_hotkey(&self, tree: &mut Tree, key: Option<LabelText>) {
        if let Some(c) = tree.control_mut::<Window>(self.window) {
            c.set_title_hotkey(key);
        }
    }

    /// Whether the title carries a hotkey ([`Self::set_title_hotkey`]).
    pub fn has_title_hotkey(&self, tree: &mut Tree) -> bool {
        tree.control_mut::<Window>(self.window)
            .is_some_and(|c| c.title_hotkey().is_some())
    }

    /// The window was closed (close box or Escape) since the last call.
    pub fn take_closed(&self, tree: &mut Tree) -> bool {
        tree.take_closed(self.window)
    }

    /// The content's mouse since the last call.
    pub fn take_inputs(&self, tree: &mut Tree) -> Vec<WorldMapInput> {
        super::world_map::WorldMap {
            frame: self.content,
        }
        .take_inputs(tree)
    }

    /// The content's picture.
    pub fn set_draw(&self, tree: &mut Tree, draw: WorldMapDraw) {
        super::world_map::WorldMap {
            frame: self.content,
        }
        .set_draw(tree, draw);
    }

    /// Removes the window.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.window);
    }
}

#[cfg(test)]
mod tests {
    use super::super::Control;
    use super::super::widgets::window_frame::{pin_box, style};
    use super::*;

    /// The pin shows only while the host asks for it (dialog pinning): a press
    /// on its box is then the window's own. Fails when `show_pin` does nothing.
    #[test]
    fn the_pin_follows_dialog_pinning() {
        let mut tree = crate::game::test_support::tree([1280, 800]);
        let w = MissionMapWindow::open(&mut tree, None);
        let size = [DEFAULT_RECT.w, DEFAULT_RECT.h];
        let pin = pin_box(WINDOW_STYLE | style::PIN, size[0]).expect("a pin box");
        let at = [pin.x + pin.w * 0.5, pin.y + pin.h * 0.5];
        let claims = |tree: &mut Tree| {
            tree.control_mut::<Window>(w.window)
                .expect("chrome")
                .claims_point(at, size)
        };
        assert!(!claims(&mut tree), "no pin without the pref");
        w.show_pin(&mut tree, true);
        assert!(claims(&mut tree));
        w.show_pin(&mut tree, false);
        assert!(!claims(&mut tree));
    }

    /// The window takes the mobile menu's frame, title and place, and the
    /// map fills what that frame leaves.
    ///
    /// Fails when the chrome has no `window_mut` (not dressed).
    #[test]
    fn the_mission_map_is_a_page_of_the_mobile_menu() {
        use super::super::mobile_hud::menu::{dress, rect};
        let mut tree = crate::game::test_support::tree([1280, 800]);
        let w = MissionMapWindow::open(&mut tree, None);
        assert!(dress(&mut tree, w.window, TITLE, None));
        let at = tree.rect(w.window).expect("placed");
        assert_eq!(at, rect(tree.scale().screen, DEFAULT_RECT.w));
        let [left, top, right, bottom] = tree.content_inset(w.window);
        let map = tree.rect(w.content).expect("placed");
        assert_eq!([map.w, map.h], [at.w - left - right, at.h - top - bottom]);
    }
}
