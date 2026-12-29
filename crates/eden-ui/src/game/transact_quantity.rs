//! GWToolbox's "Transaction quantity" prompt (`InventoryManager.cpp`
//! 2078-2135): "Enter quantity to buy:" (or "sell:"), the quantity box
//! with its "-" and "+" steps (`InputInt(.., 1, 1)`, focused), "Continue"
//! (Enter too) and "Cancel"; while it runs, "Buying items..." (or
//! "Selling items...") and "Cancel".
//!
//! The host (`eden-cli` `hud::vendor`) owns the transaction.
//!
//! Eden-original glue.

use eden_client::eden_text::EdenText;
use eden_client::ui_art::RichText;

use super::form::Form;
use super::layout::frame_flags;
use super::text::{LabelText, LayoutFlags};
use super::widgets::button::{Button, ButtonSkin, style};
use super::widgets::edit_box::{EditBox, EditStyle};
use super::widgets::label::Label;
use super::{FrameId, FrameSpec, Notify, Rect, TextSource, Tree, Unit};

/// The window's frame name.
pub const FRAME_NAME: &str = "EdenTransactQuantity";
/// `WindowPadding`, units.
const PAD: Unit = 8.0;
/// An item spacing.
const GAP: Unit = super::form::ROW_GAP;
/// The content's width, units (**OURS**: GWToolbox auto-sizes).
const WIDTH: Unit = 300.0;
/// The quantity box's width: a number field for [`QTY_CHARS`] digits
/// (**OURS**, as the Materials window's quantity box), the steps beside it.
const QTY_W: Unit = 100.0;
/// A step button's width ("-", "+").
const STEP_W: Unit = 32.0;
/// `Button("Continue")` / `Button("Cancel")`'s width (**OURS**).
const BUTTON_W: Unit = 110.0;
/// The running prompt's `Button("Cancel", ImVec2(120, 0))`.
const RUNNING_CANCEL_W: Unit = 120.0;
/// The box's most digits.
const QTY_CHARS: u32 = 6;
/// The edit box's digits-only style bit.
const EDIT_DIGITS: u32 = 0x80_0000;
/// The toolbox tables' window style (caption, close box).
const WINDOW_STYLE: u32 = super::daily_quests::WINDOW_STYLE;

/// What a notify did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransactNotify {
    /// Not the prompt's.
    Pass(Notify),
    /// Taken (a step, an edit).
    Consumed,
    /// "Continue" with the box's quantity.
    Continue(u32),
    /// "Cancel" or the close box.
    Cancel,
}

/// The open prompt.
#[derive(Debug)]
pub struct TransactPrompt {
    /// The window.
    pub window: FrameId,
    qty: Option<FrameId>,
    steps: Option<[FrameId; 2]>,
    go: Option<FrameId>,
    cancel: FrameId,
    /// The quantity it opened with (an edit below 1 is 1).
    first: u32,
}

fn button(label: LabelText) -> Button {
    Button::new(label, TextSource::Runtime, ButtonSkin::Standard)
}

fn open_window(tree: &mut Tree, h: Unit) -> FrameId {
    use super::widgets::window_frame::{Window, client_border};
    let [left, top, right, bottom] = client_border(WINDOW_STYLE);
    let size = [left + WIDTH + right, top + h + bottom];
    let screen = tree.scale().screen;
    let mut spec = FrameSpec::new(
        Rect::new(
            ((screen[0] - size[0]) * 0.5).trunc(),
            ((screen[1] - size[1]) * 0.5).trunc(),
            size[0],
            size[1],
        ),
        Box::new(Window::new(
            LabelText::eden(EdenText::TransactTitle),
            TextSource::Runtime,
            WINDOW_STYLE,
            [0; 4],
        )),
    );
    spec.modal = true;
    let root = tree.root();
    let window = tree.add(root, spec);
    tree.set_identity(window, None, Some(FRAME_NAME));
    window
}

fn line(tree: &mut Tree, window: FrameId, rect: Rect, text: EdenText) {
    let label = Label::new(
        LabelText::eden(text),
        TextSource::Runtime,
        u32::MAX,
        0,
        LayoutFlags(LayoutFlags::NO_WRAP | LayoutFlags::V_CENTRE),
    );
    let id = tree.add_anchored(
        window,
        FrameSpec::new(rect, Box::new(label)),
        frame_flags::LEFT | frame_flags::TOP,
    );
    tree.set_mouse_enabled(id, false);
}

impl TransactPrompt {
    /// The quantity prompt: to sell when `selling`, at `first`.
    pub fn open(tree: &mut Tree, selling: bool, first: u32) -> Self {
        let form = Form::at(tree.scale());
        let pitch = form.pitch();
        let window = open_window(tree, PAD + 3.0 * pitch - GAP + PAD);
        let top = frame_flags::LEFT | frame_flags::TOP;
        let inner = WIDTH - 2.0 * PAD;
        let ask = if selling {
            EdenText::TransactAskSell
        } else {
            EdenText::TransactAskBuy
        };
        line(tree, window, form.row(PAD, PAD, inner), ask);
        let y = PAD + pitch;
        let box_w = QTY_W.min(inner - 2.0 * (STEP_W + GAP));
        let mut edit = EditBox::new();
        edit.set_style(EditStyle::from_bits(EDIT_DIGITS));
        edit.set_max_char_count(QTY_CHARS + 1);
        edit.set_number(first);
        let qty = tree.add_anchored(
            window,
            FrameSpec::new(form.edit(form.row(PAD, y, box_w)), Box::new(edit)),
            top,
        );
        let steps = ["-", "+"].map(|s| {
            let x = if s == "-" {
                PAD + box_w + GAP
            } else {
                PAD + box_w + GAP + STEP_W + GAP
            };
            let b = button(LabelText::Authored(RichText::from_text(s)));
            tree.add_anchored(
                window,
                FrameSpec::new(form.row(x, y, STEP_W), Box::new(b)),
                top,
            )
        });
        let y = y + pitch;
        let go = button(LabelText::eden(EdenText::TransactContinue)).with_style(style::DEFAULT);
        let go = tree.add_anchored(
            window,
            FrameSpec::new(form.row(PAD, y, BUTTON_W), Box::new(go)),
            top,
        );
        let cancel = tree.add_anchored(
            window,
            FrameSpec::new(
                form.row(PAD + BUTTON_W + GAP, y, BUTTON_W),
                Box::new(button(LabelText::eden(EdenText::TransactCancel))),
            ),
            top,
        );
        // `SetFocusID`: the box takes the keys.
        tree.set_key_focus_frame(qty);
        Self {
            window,
            qty: Some(qty),
            steps: Some(steps),
            go: Some(go),
            cancel,
            first,
        }
    }

    /// The running prompt: "Selling items..." (or "Buying") and "Cancel".
    pub fn open_running(tree: &mut Tree, selling: bool) -> Self {
        let form = Form::at(tree.scale());
        let pitch = form.pitch();
        let window = open_window(tree, PAD + 2.0 * pitch - GAP + PAD);
        let text = if selling {
            EdenText::TransactSelling
        } else {
            EdenText::TransactBuying
        };
        line(tree, window, form.row(PAD, PAD, WIDTH - 2.0 * PAD), text);
        let cancel = tree.add_anchored(
            window,
            FrameSpec::new(
                form.row(PAD, PAD + pitch, RUNNING_CANCEL_W),
                Box::new(button(LabelText::eden(EdenText::TransactCancel))),
            ),
            frame_flags::LEFT | frame_flags::TOP,
        );
        Self {
            window,
            qty: None,
            steps: None,
            go: None,
            cancel,
            first: 0,
        }
    }

    /// Whether this is the running prompt.
    #[must_use]
    pub const fn running(&self) -> bool {
        self.qty.is_none()
    }

    /// The box's quantity: as typed, an edit below 1 being 1.
    fn quantity(&self, tree: &mut Tree) -> u32 {
        let n = self
            .qty
            .and_then(|q| tree.control_mut::<EditBox>(q))
            .map_or(self.first, |e| e.number().unwrap_or(0));
        if n == self.first {
            n
        } else {
            eden_client::qol::bulk_transact::edited_amount(n)
        }
    }

    /// Routes `n`.
    pub fn notify(&self, tree: &mut Tree, n: Notify) -> TransactNotify {
        match n {
            Notify::Activated(id) if Some(id) == self.go => {
                TransactNotify::Continue(self.quantity(tree))
            }
            Notify::Activated(id) if id == self.cancel => TransactNotify::Cancel,
            Notify::CloseClicked(id) | Notify::EscapeClosed(id) if id == self.window => {
                TransactNotify::Cancel
            }
            Notify::Activated(id) if self.steps.is_some_and(|s| s.contains(&id)) => {
                let up = self.steps.is_some_and(|s| s[1] == id);
                let n = self.quantity(tree);
                let n = if up {
                    n.saturating_add(1)
                } else {
                    n.saturating_sub(1)
                };
                if let Some(e) = self.qty.and_then(|q| tree.control_mut::<EditBox>(q)) {
                    e.set_number(eden_client::qol::bulk_transact::edited_amount(n));
                }
                TransactNotify::Consumed
            }
            Notify::EditChanged(id) if Some(id) == self.qty => TransactNotify::Consumed,
            _ => TransactNotify::Pass(n),
        }
    }

    /// The box, "-", "+", "Continue" and "Cancel", for tests.
    #[must_use]
    pub const fn parts(
        &self,
    ) -> (
        Option<FrameId>,
        Option<[FrameId; 2]>,
        Option<FrameId>,
        FrameId,
    ) {
        (self.qty, self.steps, self.go, self.cancel)
    }

    /// Closes it.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.window);
    }
}
