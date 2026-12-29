//! The hero commander button at the left of the local player's hero rows.
//!
//! - The button is made only for the player's own heroes; it is checked while
//!   the hero's commander panel is open, and sits left, centred down.
//! - Native size [`SIDE`] square; image list cell `checked as u32` on layer 0,
//!   and while the mouse is over it the highlight cell 0 on layer 2.
//! - [`ART`], 20 × 20 cells in 64 × 32, op 7; [`HIGHLIGHT`], 32 × 32, op `0xe`.
//!
//! The hero button, its number and its press:
//!
//! - **The number.** The button's text is the string `(4, 1, slot + 1)`, the slot
//!   being the first free of the player's seven. It is drawn one unit lower, style 5,
//!   on layer 6, white, `0xffffff00` under the mouse, `0xffa0a0a0` disabled.
//! - **The check.** The button is checked while the hero's commander panel is
//!   open.
//! - **The click.** Opens the hero's commander panel, or closes it (the close
//!   is assumed).
//!
//! Assumed: the text is centred. How a removed hero renumbers the others is not
//! known: Eden numbers the row's heroes in party order.

use eden_client::ui_strings::StringKey;

use super::super::skin::{self, ImageCell};
use super::super::strings::TextSlot;
use super::super::text::{self, LabelText, LayoutFlags, TextRequest};
use super::super::widgets::button::ButtonState;
use super::super::{
    Blend, Control, DrawList, FrameEvent, FrameView, Notify, Rect, Resources, Unit,
};
use super::ready;

/// The number string `(4, 1, n)`.
pub const NUMBER: u32 = 4;
/// The number's text style.
pub const NUMBER_STYLE: u32 = 5;
/// The text's colours: normal, under the mouse, disabled (`0xffffffff`,
/// `0xffffff00`, `0xffa0a0a0`).
const NUMBER_COLOUR: [u8; 4] = [0xff, 0xff, 0xff, 0xff];
const NUMBER_HOVER: [u8; 4] = [0xff, 0xff, 0x00, 0xff];
const NUMBER_DISABLED: [u8; 4] = [0xa0, 0xa0, 0xa0, 0xff];
/// The text sits one unit lower than the frame.
const NUMBER_DROP: Unit = 1.0;

/// The button's art file.
pub const ART: u32 = 229_442;
/// The highlight's art file.
pub const HIGHLIGHT: u32 = 134_700;
/// [`ART`]'s cell, texels.
const CELL: [u32; 2] = [20, 20];
/// [`ART`]'s sheet, texels.
const SHEET: [u32; 2] = [64, 32];
/// The cell while the commander panel is closed (`checked` 0).
const CELL_UNCHECKED: u32 = 0;
/// The cell while it is open (`checked` 1).
const CELL_CHECKED: u32 = 1;
/// The native side.
pub const SIDE: Unit = 20.0;

/// One commander button.
#[derive(Debug, Default)]
pub struct CommanderButton {
    state: ButtonState,
    /// The button is checked: the hero's commander panel is open.
    pub checked: bool,
    /// The hero's slot + 1 drawn as the string `(4, 1, n)`.
    number: Option<(u32, LabelText)>,
    /// The hero's agent, for the click.
    pub agent: Option<u32>,
}

impl CommanderButton {
    /// Sets the hero's slot (0-based); the text is `slot + 1`.
    pub fn set_slot(&mut self, slot: u32) {
        let n = slot.saturating_add(1);
        if self.number.as_ref().is_some_and(|(m, _)| *m == n) {
            return;
        }
        let key = StringKey::numbered(NUMBER, &[n]).unwrap_or(StringKey::Id(NUMBER));
        self.number = Some((n, LabelText::Client(TextSlot::new(key))));
    }

    /// The number drawn, once set.
    #[must_use]
    pub fn number(&self) -> Option<u32> {
        self.number.as_ref().map(|(n, _)| *n)
    }
}

impl Control for CommanderButton {
    fn kind(&self) -> &'static str {
        "party_commander"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let cell = ImageCell {
            index: if self.checked {
                CELL_CHECKED
            } else {
                CELL_UNCHECKED
            },
            cell: CELL,
            sheet: SHEET,
        };
        skin::image(
            out,
            res,
            ART,
            Some(cell),
            view.rect,
            view.scale,
            ready::UNTINTED,
            Blend::Alpha,
        );
        if self.state.hovered {
            skin::image(
                out,
                res,
                HIGHLIGHT,
                None,
                view.rect,
                view.scale,
                ready::UNTINTED,
                Blend::Mod2x,
            );
        }
        // The number, on layer 6 (over the highlight).
        if let Some((n, label)) = &self.number
            && let Some((now, generation)) = label.resolve(res)
        {
            let colour = if !view.enabled {
                NUMBER_DISABLED
            } else if self.state.hovered {
                NUMBER_HOVER
            } else {
                NUMBER_COLOUR
            };
            let r = view.rect;
            let req = TextRequest {
                text: now.rich(),
                rect: Rect::new(r.x, r.y + NUMBER_DROP, r.w, r.h),
                style: NUMBER_STYLE,
                extra_effects: 0,
                colour: Some(colour),
                flags: LayoutFlags(
                    LayoutFlags::H_CENTRE | LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP,
                ),
                hovered_anchor: None,
                slots: &[],
                frame: view.id,
                generation: generation.wrapping_add(*n),
            };
            text::frame_text(out, res, &req, view);
        }
    }

    /// A click: `Activated` (the host opens or closes the hero's commander
    /// panel).
    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        self.state
            .on(ev, view.enabled)
            .then_some(Notify::Activated(view.id))
    }
}
