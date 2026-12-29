//! The party window's hard mode buttons.
//!
//! - Shown when the window is not compact and the player is allowed
//!   hard mode, enabled for the leader while membership is unlocked. No map
//!   gate.
//! - Left to right, centred down: the normal mode button, the hard mode button,
//!   a text label ([`row_rects`]).
//! - A button: native size [`BUTTON_SIDE`] square; art [`BUTTON_ART`], 22 × 22
//!   cells in 128 × 64, op 7; the hover
//!   highlight [`super::ready::HIGHLIGHT`] on layer 5 cell `mode·3 + state`
//!   ([`button_cell`]); a click sets its mode, even the current one.
//! - The label: `0xf149` in hard mode, else `0xfd81` ([`label`]).
//!
//! The 387422 pill (the hard mode toggle button) never shows on the desktop.
//!
//! **Eden's**: the shown mode follows the view's (server) bit, as
//! `PartyWindow::update` sets it; the client's shows the clicked mode at once.
//! The buttons' tips (`0xf149` / `0xfd81`) are not registered.

use super::super::skin::{self, ImageCell};
use super::super::widgets::button::ButtonState;
use super::super::{
    Blend, Control, DrawList, FrameEvent, FrameView, Notify, Rect, Resources, Unit,
};
use super::ready;

/// The hard mode button's art file.
pub const BUTTON_ART: u32 = 293_027;
/// Its sheet, texels.
const BUTTON_SHEET: [u32; 2] = [128, 64];
/// One cell, texels.
const BUTTON_CELL: [u32; 2] = [22, 22];
/// A button's native side.
pub const BUTTON_SIDE: Unit = 24.0;
/// The cells per mode (`mode·3 + state`).
const CELLS_PER_MODE: u32 = 3;
/// The state cell: the mode is the party's.
const STATE_CURRENT: u32 = 1;
/// The state cell: another mode the player may pick.
const STATE_UP: u32 = 0;
/// The state cell: another mode, not the player's to pick.
const STATE_DISABLED: u32 = 2;

/// The label's strings
pub mod text {
    /// Hard mode is on.
    pub const HARD: u32 = 0xf149;
    /// Normal mode.
    pub const NORMAL: u32 = 0xfd81;
}

/// The label's string for the party's mode.
#[must_use]
pub const fn label(hard: bool) -> u32 {
    if hard { text::HARD } else { text::NORMAL }
}

/// The cell for the button of `hard_mode`: the current mode's, else up while
/// `enabled` (leader, unlocked), else disabled.
#[must_use]
pub const fn button_cell(hard_mode: bool, current: bool, enabled: bool) -> u32 {
    let state = if current {
        STATE_CURRENT
    } else if enabled {
        STATE_UP
    } else {
        STATE_DISABLED
    };
    // `bool as u32` (1 for hard): `From` is not const.
    let mode = hard_mode as u32;
    mode.saturating_mul(CELLS_PER_MODE).saturating_add(state)
}

/// In the row `r`: the normal button, the hard button, the label, left to
/// right, each centred down; the label takes the rest of the row's
/// width.
#[must_use]
pub fn row_rects(r: Rect) -> [Rect; 3] {
    let y = r.y + (r.h - BUTTON_SIDE) * 0.5;
    let normal = Rect::new(r.x, y, BUTTON_SIDE, BUTTON_SIDE);
    let hard = Rect::new(r.x + BUTTON_SIDE, y, BUTTON_SIDE, BUTTON_SIDE);
    let x = r.x + 2.0 * BUTTON_SIDE;
    let text = Rect::new(x, r.y, (r.x + r.w - x).max(0.0), r.h);
    [normal, hard, text]
}

/// One hard mode button.
#[derive(Debug)]
pub struct HardModeButton {
    /// Its mode: hard (`true`) or normal.
    hard: bool,
    /// The party's mode is this button's.
    current: bool,
    state: ButtonState,
}

impl HardModeButton {
    /// The button for hard mode (`true`) or normal mode.
    #[must_use]
    pub fn new(hard: bool) -> Self {
        Self {
            hard,
            current: !hard,
            state: ButtonState::default(),
        }
    }

    /// Its mode.
    #[must_use]
    pub fn hard(&self) -> bool {
        self.hard
    }

    /// The party is in hard mode (`hard_mode`) or not.
    pub fn set_party_mode(&mut self, hard_mode: bool) {
        self.current = hard_mode == self.hard;
    }

    /// The cell drawn when `enabled`.
    #[must_use]
    pub fn cell(&self, enabled: bool) -> u32 {
        button_cell(self.hard, self.current, enabled)
    }
}

impl Control for HardModeButton {
    fn kind(&self) -> &'static str {
        "hard_mode_button"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let cell = ImageCell {
            index: self.cell(view.enabled),
            cell: BUTTON_CELL,
            sheet: BUTTON_SHEET,
        };
        skin::image(
            out,
            res,
            BUTTON_ART,
            Some(cell),
            view.rect,
            view.scale,
            ready::UNTINTED,
            Blend::Alpha,
        );
        if view.enabled && self.state.hovered {
            skin::image(
                out,
                res,
                ready::HIGHLIGHT,
                None,
                view.rect,
                view.scale,
                ready::UNTINTED,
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
