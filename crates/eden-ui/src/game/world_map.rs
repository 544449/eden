//! The world map frame, over the game view: it draws
//! the tiles and the player icon a host computes with
//! `eden_client::maps::world_map` ([`WorldMapDraw`]), and queues the mouse for the
//! host's `WorldMapView` ([`WorldMapInput`]). The state machine is the
//! client model's; this frame only paints and listens.
//!
//! - The player icon is 32 × 32, centred on the player's map position, texture 23867, turned
//!   to the heading.
//! - The frame covers the whole game view.
//! - Under the tiles is opaque black (**OURS**). Model 72168 is **not** a backdrop: it is a
//!   paper-grain overlay seen zoomed in. It is a quad over the whole world (`cx·512 × cy·512`)
//!   that darkens what is under it, its texture tiled every 192 units, drawn **after** the tile
//!   passes and the tags, coloured `(b, b, b, b)` with `b = zoomBlend · opacity · 255`. The host
//!   passes it (and the cloud shadow) as [`MapQuad`]s at `Blend::Darken`
//!   (`eden_client::maps::clouds`).
//!
//! The location tags' layers arrive as [`MapQuad`]s, the mission map's
//! markers, flags and quest point as [`MapSprite`]s; the info panel is
//! `super::world_map_info`. The pointer between presses is read each tick
//! (`advance`) and queued as a buttonless move.
//!
//! The tags' name labels arrive as [`MapLabel`]s and draw over the rest.
//!
//! The frame's own controls are [`WorldMapControls`]:
//!
//! - Close (string `0x28`; Escape clicks it), Leave Guild Hall (string `0x200`, only in a guild
//!   hall), Mission Map (string `699`, only when the map offers the inset) and the title (style
//!   8: string `0x2b0` with the zone name, then strings `2` and `0x2ba`). Buttons and title are
//!   on layer 2.
//! - Layout: Close then Leave Guild Hall bottom-right, right to left, at least 120 wide, in
//!   `max(safe zone, 4)` from the right; the title centred on the bottom edge, above the buttons
//!   when it would reach them; Mission Map at `(4, 4)`, at least 120 wide (all y up).
//! - String 2 is a line feed, so the title's hint is a second line under the first (Assumed).
//! - Eden's safe-zone margin is 0, so the right inset is 4 (**OURS**, `SafeZone::NONE`, as
//!   `world_map_info`).
//! - The gamepad input guide (only on a zoomable world) is `super::input_guide`, placed by
//!   [`super::input_guide::world_map_rect`].
//!
//! Not drawn yet: the world map's quest point.

mod controls;
mod draw;
mod frame;
mod geometry;
mod labels;
mod menu;
mod panel;

pub use controls::{
    CLOSE_TEXT, ControlsSpec, LEAVE_GUILD_HALL_TEXT, MISSION_MAP_TEXT, MapControl, TITLE_HINT_TEXT,
    TITLE_TEXT, WorldMapControls, code, layout,
};
pub use draw::{
    FogGrid, ICON_SIDE, ICON_TEXTURE, MapArrow, MapDisc, MapIcon, MapLabel, MapMesh, MapPathing,
    MapQuad, MapSprite, MapStrip, MapTip, PROFESSION_ICON_CELLS, PROFESSION_ICONS, SharedQuads,
    WorldMapDraw, WorldMapInput, profession_icon,
};
pub use frame::{INSET_DIALOG_STYLE, WorldMapFrame, content_rect};
pub use labels::label_rect;
pub use menu::{MapMenu, MapMenuPoll};
pub use panel::{EliteFilters, EliteToggle, MapSwitch, PanelSettings};

use crate::game::layout::frame_flags;
use crate::game::{FrameId, FrameSpec, Rect, Tree, Unit};

/// The open world map.
#[derive(Debug)]
pub struct WorldMap {
    /// Its frame.
    pub frame: FrameId,
}

/// The open and close fade's length, seconds.
pub const FADE_SECONDS: Unit = 0.3;

impl WorldMap {
    /// Opens the map over the whole root, fading in from clear over
    /// [`FADE_SECONDS`].
    pub fn open(tree: &mut Tree) -> Self {
        let map = Self::open_opaque(tree);
        tree.set_opacity(map.frame, 0.0);
        map.fade_in(tree);
        map
    }

    /// The frame at once, opaque, with no fade (shot pages).
    pub fn open_opaque(tree: &mut Tree) -> Self {
        let root = tree.root();
        let screen = tree.rect(root).unwrap_or_default();
        let frame = tree.add_anchored(
            root,
            FrameSpec::new(
                Rect::new(0.0, 0.0, screen.w, screen.h),
                Box::new(WorldMapFrame::default()),
            ),
            frame_flags::LEFT | frame_flags::RIGHT | frame_flags::TOP | frame_flags::BOTTOM,
        );
        tree.set_identity(frame, None, Some("WorldMap"));
        // Not UI: the
        // interface toggle leaves the map, not its labels.
        tree.set_ui(frame, false);
        Self { frame }
    }

    /// A map frame over `parent` at `rect` (parent-local, top-down), child
    /// `code`: the world map's mission-map inset (layer 1),
    /// in the dialog chrome
    /// ([`INSET_DIALOG_STYLE`]): the captionless skin round it, its close
    /// box over the map, a click there `Notify::CloseClicked`.
    pub fn open_child(tree: &mut Tree, parent: FrameId, rect: Rect, code: u32) -> Self {
        let control = WorldMapFrame {
            dialog: Some(INSET_DIALOG_STYLE),
            ..WorldMapFrame::default()
        };
        let frame = tree.add(parent, FrameSpec::new(rect, Box::new(control)));
        tree.set_identity(frame, Some(code), Some("MapWindow"));
        // Under the map's buttons and title (layer 2).
        tree.set_layer(frame, INSET_LAYER);
        Self { frame }
    }

    /// Moves the frame (parent-local, top-down) when `rect` differs.
    pub fn set_rect(&self, tree: &mut Tree, rect: Rect) {
        if tree.rect(self.frame).is_some_and(|r| r != rect) {
            tree.set_rect(self.frame, rect);
        }
    }

    /// Whether the frame is still this map's.
    pub fn is_live(&self, tree: &mut Tree) -> bool {
        tree.control_mut::<WorldMapFrame>(self.frame).is_some()
    }

    /// The mouse since the last call, oldest first.
    pub fn take_inputs(&self, tree: &mut Tree) -> Vec<WorldMapInput> {
        tree.control_mut::<WorldMapFrame>(self.frame)
            .map_or_default(|c| std::mem::take(&mut c.inputs))
    }

    /// The pointer over the map, frame-local, top-down; `None` away from it.
    pub fn pointer(&self, tree: &mut Tree) -> Option<[Unit; 2]> {
        tree.control_mut::<WorldMapFrame>(self.frame)
            .and_then(|c| c.pointer)
    }

    /// This frame's picture.
    pub fn set_draw(&self, tree: &mut Tree, draw: WorldMapDraw) {
        if let Some(c) = tree.control_mut::<WorldMapFrame>(self.frame) {
            c.draw = draw;
        }
    }

    /// Removes the frame.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.frame);
    }

    /// Fades toward opaque from the current
    /// opacity (a map reopened while closing turns back and stays).
    pub fn fade_in(&self, tree: &mut Tree) {
        tree.fade(self.frame, 0.0, 1.0, FADE_SECONDS, 0);
    }

    /// The close: fades to clear, the frame removed when
    /// it ends ([`super::tree::FADE_DESTROY`]).
    pub fn fade_out(&self, tree: &mut Tree) {
        tree.fade(
            self.frame,
            1.0,
            0.0,
            FADE_SECONDS,
            super::tree::FADE_DESTROY,
        );
    }
}

/// The inset's frame layer (under the map's own controls).
const INSET_LAYER: i32 = 1;

#[cfg(test)]
mod controls_tests;
