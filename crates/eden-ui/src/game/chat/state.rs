//! The chat window's state:
//! what each state shows, the window's background, and the `BtnStateSwitch`
//! that opens and closes it.
//!
//! - **The background** is template [`BORDER_ART`] over the whole window, untinted — **in the open
//!   states only** — and a client border of [`CLIENT_BORDER`] **in every state**. So the log never
//!   moves when the window opens or closes.
//! - **The button** draws one cell of [`BUTTON_ART`]:
//!   [`ChatState::button_cell`]. Its click toggles closed ↔ open
//!   ([`ChatState::toggled`]).

use super::super::skin::{self, ImageCell};
use super::super::widgets::button::ButtonState;
use super::super::{Blend, Control, DrawList, FrameEvent, FrameView, Notify, Resources, Unit};

/// The background's template: the translucent grey rounded box, 32×32.
pub const BORDER_ART: u32 = 134_697;
/// The client border: `[left, top, right, bottom]`, whatever the state.
pub const CLIENT_BORDER: [Unit; 4] = [6.0, 4.0, 6.0, 4.0];
/// `BtnStateSwitch`'s image list file.
pub const BUTTON_ART: u32 = 143_014;
/// Its cell, texels.
const BUTTON_CELL: [u32; 2] = [40, 32];
/// Its sheet, texels (`{64,64}`).
const BUTTON_SHEET: [u32; 2] = [64, 64];
/// The art's own colour: untinted.
const UNTINTED: [u8; 4] = [0xFF; 4];

/// Chat state, the `ChatState` pref. The client names no enumerators; these are what each one does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ChatState {
    /// 0: closed — the log alone, no background.
    Closed,
    /// 1: the full window.
    #[default]
    Open,
    /// 2: the one-line input a key opens from closed.
    Quick,
    /// 3: open, the mobile layout's variant.
    OpenStyled,
    /// 4: rage mode (open).
    Rage,
}

impl ChatState {
    /// The pref value as a state; `None` past 4.
    #[must_use]
    pub const fn from_pref(value: u32) -> Option<Self> {
        Some(match value {
            0 => Self::Closed,
            1 => Self::Open,
            2 => Self::Quick,
            3 => Self::OpenStyled,
            4 => Self::Rage,
            _ => return None,
        })
    }

    /// The pref value.
    #[must_use]
    pub const fn pref(self) -> u32 {
        match self {
            Self::Closed => 0,
            Self::Open => 1,
            Self::Quick => 2,
            Self::OpenStyled => 3,
            Self::Rage => 4,
        }
    }

    /// The full window (states 1, 3, 4): background, client border, filters.
    #[must_use]
    pub const fn is_full(self) -> bool {
        matches!(self, Self::Open | Self::OpenStyled | Self::Rage)
    }

    /// The button's click: any open state closes; a closed chat opens to 3 when `styled` (the
    /// mobile layout), else 1.
    #[must_use]
    pub const fn toggled(self, styled: bool) -> Self {
        match self {
            Self::Closed if styled => Self::OpenStyled,
            Self::Closed => Self::Open,
            _ => Self::Closed,
        }
    }

    /// `BtnStateSwitch`'s cell, `{0, 1, 1, 1, 1}[state]`.
    #[must_use]
    pub const fn button_cell(self) -> u32 {
        match self {
            Self::Closed => 0,
            _ => 1,
        }
    }
}

/// Which of the inner frame's children a state shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "one flag per child, as the client sets them"
)]
pub struct Shown {
    /// `Filters` (4).
    pub filters: bool,
    /// `EditMessage` (2).
    pub edit_message: bool,
    /// `EditName` (3): the whisper tab only.
    pub edit_name: bool,
    /// `Tabs` (6).
    pub tabs: bool,
    /// `Log` (5): always.
    pub log: bool,
}

/// What `state` shows on a tab (`whisper`: tab 5).
#[must_use]
pub const fn shown(state: ChatState, whisper: bool) -> Shown {
    let input = !matches!(state, ChatState::Closed);
    Shown {
        filters: state.is_full(),
        edit_message: input,
        edit_name: input && whisper,
        tabs: input,
        log: true,
    }
}

/// The chat frame: the translucent box in the full states, nothing otherwise.
#[derive(Debug, Default)]
pub(super) struct ChatFrame {
    /// Whether the box is drawn.
    pub(super) full: bool,
}

impl Control for ChatFrame {
    fn kind(&self) -> &'static str {
        "chat"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        if self.full {
            skin::nine_slice(
                out,
                res,
                BORDER_ART,
                view.rect,
                view.scale,
                UNTINTED,
                Blend::Alpha,
            );
        }
    }

    /// Closed and quick answer the hit test with "nothing": the window body
    /// passes the pointer to the world; only its shown children (the button,
    /// quick's tabs and edit) still take it.
    fn hit_test(&self, _local: [Unit; 2], _size: [Unit; 2]) -> bool {
        self.full
    }
}

/// `BtnStateSwitch`: one cell of [`BUTTON_ART`] for the state (none before the first state), a push
/// on click.
#[derive(Debug, Default)]
pub(super) struct StateSwitch {
    /// `None`: nothing drawn.
    pub(super) state: Option<ChatState>,
    press: ButtonState,
}

impl Control for StateSwitch {
    fn kind(&self) -> &'static str {
        "chat_state_button"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let Some(state) = self.state else {
            return;
        };
        let cell = ImageCell {
            index: state.button_cell(),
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
            UNTINTED,
            Blend::Alpha,
        );
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        self.press
            .on(ev, view.enabled)
            .then_some(Notify::Activated(view.id))
    }
}
