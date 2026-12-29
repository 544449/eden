//! The Vanquish overlay's skull button on the mission map (GWToolbox's
//! `VanquishMapOverlayWidget::DrawVanquishToggleButton` `:893-917`): one tile
//! at the map's top-left, kept there through a resize, shown only in an
//! explorable area; glowing while the overlay is on; a click flips it (the host
//! writes `EdenPref::VanquishOverlay`). **OURS**: the tile is Eden's icon tile
//! (`main_window::icons`, Font Awesome's skull, GWToolbox's `ICON_FA_SKULL`)
//! instead of an `ImGui` button.
//!
//! Source: placement and behaviour from GWToolbox++
//! `Widgets/VanquishMapOverlayWidget.cpp`.

use super::hero_flags::TILE;
use super::layout::frame_flags;
use super::main_window::draw_symbol;
use super::main_window::icons::{GLOW, Symbol};
use super::mission_map::MissionMapWindow;
use super::{
    Control, DrawList, FrameEvent, FrameId, FrameSpec, FrameView, Notify, Rect, Resources, Tree,
};

/// The button's control.
#[derive(Debug, Default)]
struct SkullTile {
    on: bool,
    shown: bool,
    clicked: bool,
}

impl Control for SkullTile {
    fn kind(&self) -> &'static str {
        "vanquish_button"
    }

    fn claims_point(&self, _local: [super::Unit; 2], _size: [super::Unit; 2]) -> bool {
        self.shown
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        if !self.shown {
            return;
        }
        let state = u32::from(view.hovered)
            | if view.pressed { 2 } else { 0 }
            | if self.on { GLOW } else { 0 };
        draw_symbol(view, out, res, Symbol::SkullRow, state, view.rect);
        // GWToolbox's tooltip (`:911-912`).
        if view.hovered {
            use eden_client::eden_text::EdenText as T;
            let text = if self.on {
                T::VanquishButtonOn
            } else {
                T::VanquishButtonOff
            };
            let key = eden_client::ui_strings::StringKey::Eden { text, num: None };
            super::widgets::tooltip::draw_line_tip(out, res, view.scale, view.rect, &[key]);
        }
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        match ev {
            FrameEvent::Release { inside } if self.shown => {
                self.clicked |= inside;
                inside.then_some(Notify::Activated(view.id))
            }
            _ => None,
        }
    }
}

/// The skull button on a mission map window.
#[derive(Debug)]
pub struct VanquishButton {
    /// Its frame.
    pub frame: FrameId,
}

impl VanquishButton {
    /// The button at `window`'s content top-left, kept there.
    /// In the corner, away from the map's middle, as a hero flag tile
    /// ([`Symbol::SkullRow`]); **OURS** placement.
    pub fn on_mission_map(tree: &mut Tree, window: &MissionMapWindow) -> Self {
        let rect = Rect::new(0.0, 0.0, TILE, TILE);
        let frame = tree.add_anchored(
            window.content,
            FrameSpec::new(rect, Box::new(SkullTile::default())),
            frame_flags::LEFT | frame_flags::TOP,
        );
        Self { frame }
    }

    /// Shown (an explorable area) and lit (the overlay on).
    pub fn set(&self, tree: &mut Tree, shown: bool, on: bool) {
        if let Some(t) = tree.control_mut::<SkullTile>(self.frame) {
            t.shown = shown;
            t.on = on;
        }
    }

    /// Whether it was clicked since the last call.
    pub fn take_click(&self, tree: &mut Tree) -> bool {
        tree.control_mut::<SkullTile>(self.frame)
            .is_some_and(|t| std::mem::take(&mut t.clicked))
    }
}
