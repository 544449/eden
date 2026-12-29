//! The ready button at the left of a player row: the button of the ready drop
//! menu.
//!
//! | Here | Client |
//! |---|---|
//! | [`READY_SIZE`] | `{23, 23}` |
//! | the art | backgrounds 293022 (24² cells in 64², 3), icons 301079 (22² in 256 × 64, 21), highlight 152636 (32²) |
//! | the cells | background disabled 0 / up 1 (lit from above) / pushed 2 (lit from below); icon 19 ready, 20 not ready; the tip `0x1018d` / `0x10bfb` |
//! | [`MENU`] | item 1 `0x1018d` signals ready, item 2 `0x10bfb` not ready |
//!
//! Eden's divergences: the menu is a plain drop list (no item icons, cells 19
//! and 17), and the tip is not drawn. The highlight's texture op `0xe` is
//! `DESTCOLOR/SRCCOLOR` ([`Blend::Mod2x`], every hover overlay's), not
//! additive.

use super::super::skin::{self, ImageCell};
use super::super::widgets::button::{ButtonState, Press};
use super::super::{Blend, Control, DrawList, FrameEvent, FrameView, Notify, Resources, Unit};

/// The button's side.
pub const READY_SIZE: Unit = 23.0;
/// The background image list.
pub const BACKGROUNDS: u32 = 293_022;
/// The icon image list.
pub const ICONS: u32 = 301_079;
/// The hover highlight.
pub const HIGHLIGHT: u32 = 152_636;
/// Background cells: disabled, up, pushed.
const BG_DISABLED: u32 = 0;
/// See [`BG_DISABLED`].
const BG_UP: u32 = 1;
/// See [`BG_DISABLED`].
const BG_PUSHED: u32 = 2;
/// The icon when the member is ready (a green tick).
pub const ICON_READY: u32 = 19;
/// The icon when not (a red bar).
pub const ICON_NOT_READY: u32 = 20;
/// The menu's items: "Ready" (signal 1), "Not Ready" (signal 0).
pub const MENU: [u32; 2] = [0x1018d, 0x10bfb];
/// [`BACKGROUNDS`]' cell and sheet, texels.
const BG_CELL: [u32; 2] = [24, 24];
/// See [`BG_CELL`].
const BG_SHEET: [u32; 2] = [64, 64];
/// [`ICONS`]' cell and sheet, texels (the invite "+" shares them).
pub const ICON_CELL: [u32; 2] = [22, 22];
/// See [`ICON_CELL`].
pub const ICON_SHEET: [u32; 2] = [256, 64];
/// The art's own colour.
pub const UNTINTED: [u8; 4] = [0xff; 4];

/// Another member's tick in their bar: image list 301080, 32² cells in 128 ×
/// 32, cell [`TICK_CELL`] over the frame; size `{24, 24}`.
pub const TICK_ART: u32 = 301_080;
/// See [`TICK_ART`].
pub const TICK_CELL: u32 = 1;
/// See [`TICK_ART`].
pub const TICK_CELL_SIZE: [u32; 2] = [32, 32];
/// See [`TICK_ART`].
pub const TICK_SHEET: [u32; 2] = [128, 32];
/// See [`TICK_ART`].
pub const TICK_SIZE: Unit = 24.0;

/// The [`BACKGROUNDS`] cell of a button.
pub(crate) const fn background(enabled: bool, down: bool) -> u32 {
    match (enabled, down) {
        (false, _) => BG_DISABLED,
        (true, false) => BG_UP,
        (true, true) => BG_PUSHED,
    }
}

/// The ready button. It shows the member's flag; on the local player's row
/// a click opens [`MENU`] (`Notify::Activated`).
#[derive(Debug, Default)]
pub struct ReadyButton {
    ready: bool,
    state: ButtonState,
}

impl ReadyButton {
    /// A button showing `ready`.
    pub fn new(ready: bool) -> Self {
        Self {
            ready,
            state: ButtonState::default(),
        }
    }

    /// Shows `ready`.
    pub fn set_ready(&mut self, ready: bool) {
        self.ready = ready;
    }

    /// The flag shown.
    pub fn ready(&self) -> bool {
        self.ready
    }
}

impl Control for ReadyButton {
    fn kind(&self) -> &'static str {
        "party_ready"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let bg = ImageCell {
            index: background(view.enabled, self.state.press == Press::Down),
            cell: BG_CELL,
            sheet: BG_SHEET,
        };
        let icon = ImageCell {
            index: if self.ready {
                ICON_READY
            } else {
                ICON_NOT_READY
            },
            cell: ICON_CELL,
            sheet: ICON_SHEET,
        };
        for (art, c) in [(BACKGROUNDS, bg), (ICONS, icon)] {
            skin::image(
                out,
                res,
                art,
                Some(c),
                view.rect,
                view.scale,
                UNTINTED,
                Blend::Alpha,
            );
        }
        if view.enabled && self.state.hovered {
            skin::image(
                out,
                res,
                HIGHLIGHT,
                None,
                view.rect,
                view.scale,
                UNTINTED,
                Blend::Mod2x,
            );
        }
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        self.state
            .on(ev, view.enabled)
            .then_some(Notify::Activated(view.id))
    }
}

#[cfg(test)]
mod tests {
    use super::background;

    /// The art's cells: 0 grey, 1 lit from above, 2 lit from below. A button
    /// nobody presses is lit from above, as the client's picture has it.
    ///
    /// Fails when cells 1 and 2 are exchanged.
    #[test]
    fn a_button_at_rest_is_lit_from_above() {
        assert_eq!(background(true, false), 1);
        assert_eq!(background(true, true), 2);
        assert_eq!(background(false, true), 0);
    }
}
