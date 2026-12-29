//! The player-trade window (style [`WINDOW_STYLE`], placed by form [`FORM`] /
//! [`PROMPT_FORM`]).
//!
//! It is titled with the partner's name. An incoming request shows the prompt
//! ([`text::PROMPT`], Decline, View), else the trade controls:
//!
//! | Part | Here |
//! |---|---|
//! | the partner's offer label | the partner label |
//! | the partner's gold ("(Gold)") | [`GoldDisplay::bare`] |
//! | the status with the item count, while the partner has not submitted | the status |
//! | the partner's cart, once submitted | the partner's [`CartFrame`] |
//! | a red warning over the cart, after a changed offer | the warning |
//! | my offer label | my label |
//! | the gold I offer | [`GoldEdit`] |
//! | my cart | my [`CartFrame`] |
//! | Submit Offer / Change Offer, Cancel, Accept | the buttons |
//!
//! The layout: half a text line between groups; the partner label left and
//! its gold right (height at least 14), only once the partner submitted; the
//! status full width; the cart; my label left and the gold edit right; my
//! cart; the buttons at least 100 wide and at their native height, right to
//! left Cancel, Modify, Accept; the prompt's View / Decline the same. A cart:
//! half a line in from every side, the item-name line, the slots left to right
//! ([`SLOT_SIZE`]), half a line under them. A submitted offer's cart draws a
//! white 50% fill from under the name line down, so the slots stand inside it.
//!
//! A stack of 2 or more asks how many first: adding it to the cart opens the
//! quantity prompt (texts [`text::OFFER_OK`] / [`text::OFFER_PROMPT`]) instead
//! of adding; the host opens it as `item_split::QuantityBox::open_with`.
//!
//! Eden's divergences, recorded: the quantity prompt is the item drop's centred
//! modal box (where the client puts it is not known); the accept confirmation
//! and the customised / dedicated item warnings are `Pending`; the text height
//! is the default style's.

use eden_client::ui_forms::UiForms;
use eden_client::ui_strings::StringKey;

use super::super::forms::{FormSpace, SafeZone, default_rect};
use super::super::measure::{Measure, label_size};
use super::super::screens::char_select::text_height;
use super::super::skin;
use super::super::strings::TextSlot;
use super::super::text::{LabelText, LayoutFlags};
use super::super::widgets::button::{Button, ButtonSkin};
use super::super::widgets::label::Label;
use super::super::widgets::tooltip;
use super::super::widgets::window_frame::{Window, client_border};
use super::super::{
    Control, DrawList, FrameEvent, FrameId, FrameSpec, FrameView, Nonclient, Notify, Rect,
    Resources, TextSource, Tree, Unit,
};
use super::gold::{GOLD_LABEL, GoldDisplay, GoldEdit};
use super::{DRAG_START, SlotItem, draw_slot};

/// The window's style.
pub const WINDOW_STYLE: u32 = 0x141;
/// The trade form and its control.
pub const FORM: &str = "GmView-Trade";
/// The prompt's form.
pub const PROMPT_FORM: &str = "GmView-Trade-Prompt";
/// Both forms' control.
const FORM_CONTROL: &str = "DlgTrade";
/// The trade cart's slots.
pub const CART_SLOTS: usize = 7;
/// The trade slot's native size.
pub const SLOT_SIZE: [Unit; 2] = [52.0, 64.0];
/// The buttons' width.
pub const BUTTON_W: Unit = 100.0;
/// The partner gold's least height (`14`).
const GOLD_H: Unit = 14.0;
/// The gold edit's design size.
const GOLD_EDIT: [Unit; 2] = [146.0, 20.0];
/// A submitted cart's fill (`0x80ffffff`).
const SUBMITTED_FILL: [u8; 4] = [0xff, 0xff, 0xff, 0x80];
/// The warning's colour (red).
const WARN_COLOUR: [u8; 4] = [0xff, 0x40, 0x40, 0xff];

/// The client strings.
pub mod text {
    /// "Trade with %str1%".
    pub const TITLE: u32 = 0x44b;
    /// "%str1%'s Offer:".
    pub const PARTNER_OFFER: u32 = 0x450;
    /// "The offer from %str1% is being changed. %num1% item(s)…".
    pub const PARTNER_CHANGING: u32 = 0x451;
    /// "%str1% has yet to make an offer. %num1% item(s)…".
    pub const PARTNER_PENDING: u32 = 0x1_1f38;
    /// "Your Offer:".
    pub const PLAYER_OFFER: u32 = 0x452;
    /// "Submit Offer".
    pub const SUBMIT: u32 = 0x453;
    /// "Change Offer".
    pub const CHANGE: u32 = 0x44e;
    /// "Accept".
    pub const ACCEPT: u32 = 0x23;
    /// "Cancel".
    pub const CANCEL: u32 = 0x18;
    /// "%str1% would like to trade with you."
    pub const PROMPT: u32 = 0x454;
    /// "View".
    pub const VIEW: u32 = 0x455;
    /// "Decline".
    pub const DECLINE: u32 = 0x13;
    /// "This offer has been changed. Please check it carefully."
    pub const WARN: u32 = 0x9e12;
    /// The offer quantity prompt's OK.
    pub const OFFER_OK: u32 = 0x449;
    /// Its prompt text.
    pub const OFFER_PROMPT: u32 = 0x44a;
}

/// The partner's name in the window's strings, as wire keys the caller
/// composed (the string `id` with the name), or `None` while unknown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TradeNames {
    /// [`text::TITLE`].
    pub title: Option<StringKey>,
    /// [`text::PARTNER_OFFER`].
    pub partner_offer: Option<StringKey>,
    /// [`text::PARTNER_CHANGING`] or [`text::PARTNER_PENDING`], with the count.
    pub status: Option<StringKey>,
    /// [`text::PROMPT`].
    pub prompt: Option<StringKey>,
    /// The names of my offered items (`eden_client::inventory::trade::cart_text`).
    pub my_items: Option<StringKey>,
    /// ... and of the partner's.
    pub partner_items: Option<StringKey>,
}

/// The composed key, or the bare string `id` while it is not there.
fn key(composed: Option<StringKey>, id: u32) -> StringKey {
    composed.unwrap_or(StringKey::Id(id))
}

/// [`key`] as a label.
fn label(composed: Option<StringKey>, id: u32) -> LabelText {
    LabelText::Client(TextSlot::new(key(composed, id)))
}

/// One cart: the item-name line and seven slots.
#[derive(Debug, Default)]
pub struct CartFrame {
    items: Vec<Option<SlotItem>>,
    partner: bool,
    /// The offer is submitted: the fill shows.
    submitted: bool,
    /// The half-line inset.
    inset: Unit,
    /// The names' height.
    line: Unit,
    press: Option<(usize, [Unit; 2], [Unit; 2])>,
    drop: Option<(usize, [Unit; 2])>,
}

impl CartFrame {
    /// Slot `i`'s rect, frame-local.
    fn slot_rect(&self, i: usize) -> Rect {
        #[allow(clippy::cast_precision_loss, reason = "under 8")]
        let x = self.inset + i as Unit * SLOT_SIZE[0];
        Rect::new(x, self.inset * 2.0 + self.line, SLOT_SIZE[0], SLOT_SIZE[1])
    }

    /// The submitted fill in the cart's `rect`: all under the names.
    fn fill_rect(&self, rect: Rect) -> Rect {
        let top = self.inset + self.line;
        Rect::new(rect.x, rect.y + top, rect.w, (rect.h - top).max(0.0))
    }

    /// The cart's height for a text `line` and its names' height.
    fn height(line: Unit, names: Unit) -> Unit {
        line * 0.5 * 3.0 + names + SLOT_SIZE[1]
    }

    /// The occupied slot under `local`.
    fn item_at(&self, local: [Unit; 2]) -> Option<usize> {
        (0..CART_SLOTS)
            .find(|&i| self.rect_hit(i, local) && self.items.get(i).is_some_and(Option::is_some))
    }

    fn rect_hit(&self, i: usize, local: [Unit; 2]) -> bool {
        self.slot_rect(i).hit(local)
    }
}

impl Control for CartFrame {
    fn kind(&self) -> &'static str {
        "trade_cart"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let r = view.rect;
        if self.submitted {
            skin::solid(out, self.fill_rect(r), view.scale, SUBMITTED_FILL);
        }
        for i in 0..CART_SLOTS {
            let rect = self.slot_rect(i).translate([r.x, r.y]);
            draw_slot(
                self.items.get(i).and_then(Option::as_ref),
                None,
                super::SLOT_IMAGE_FLAGS,
                rect,
                out,
                res,
                view.scale,
            );
        }
    }

    /// My cart's items drag out (a revoke when they land elsewhere).
    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        match ev {
            FrameEvent::Press(local) if !self.partner => {
                let abs = [view.rect.x + local[0], view.rect.y + local[1]];
                self.press = self.item_at(local).map(|i| (i, abs, abs));
                None
            }
            FrameEvent::Drag(abs) => {
                if let Some(p) = self.press.as_mut() {
                    p.2 = abs;
                }
                None
            }
            FrameEvent::Release { .. } => {
                let (slot, from, to) = self.press.take()?;
                ((to[0] - from[0]).hypot(to[1] - from[1]) >= DRAG_START).then(|| {
                    self.drop = Some((slot, to));
                    Notify::Activated(view.id)
                })
            }
            _ => None,
        }
    }
}

/// The status's box (the tooltip skin).
#[derive(Debug)]
struct StatusBox;

impl Control for StatusBox {
    fn kind(&self) -> &'static str {
        "trade_status"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        tooltip::draw_box(out, res, view.rect, view.scale, [255; 4], None);
    }
}

/// What the trade window shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools, reason = "independent session flags")]
pub struct TradeView {
    /// My offered items, as the server acked them.
    pub mine: Vec<SlotItem>,
    /// The partner's items (once they submitted).
    pub partner: Vec<SlotItem>,
    /// The partner's gold.
    pub partner_gold: u32,
    /// The partner submitted.
    pub partner_submitted: bool,
    /// The partner's offer changed since it was first shown.
    pub partner_changed: bool,
    /// I submitted.
    pub submitted: bool,
    /// Accept is possible (both submitted, nothing pending).
    pub can_accept: bool,
    /// An order awaits its ack.
    pub busy: bool,
    /// The names.
    pub names: TradeNames,
    /// The character's gold, the gold edit's spin maximum
    /// (Assumed: the character's, not the storage's).
    pub own_gold: u32,
}

/// What a notify did.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TradeNotify {
    /// Not the window's.
    Pass(Notify),
    /// Handled.
    Consumed,
    /// The prompt's View.
    View,
    /// The prompt's Decline, Cancel, Escape or the close box.
    Cancel,
    /// `BtnModify` with the gold edit's amount: Submit Offer, or Change Offer
    /// once submitted.
    Modify(u32),
    /// Accept.
    Accept,
    /// My cart's slot `slot` dragged out to `point`.
    Revoke {
        /// The slot.
        slot: usize,
    },
}

/// The prompt's or the trade controls' frames.
#[derive(Debug)]
enum Controls {
    Prompt {
        text: FrameId,
        decline: FrameId,
        view: FrameId,
    },
    Trade(Box<TradeControls>),
}

#[derive(Debug)]
struct TradeControls {
    partner_label: FrameId,
    partner_gold: FrameId,
    status_box: FrameId,
    status: FrameId,
    partner_cart: FrameId,
    /// The names over the partner's cart and over mine.
    names: [FrameId; 2],
    warn: FrameId,
    player_label: FrameId,
    gold: GoldEdit,
    cart: FrameId,
    modify: FrameId,
    cancel: FrameId,
    accept: FrameId,
}

/// The open window.
#[derive(Debug)]
pub struct TradeWindow {
    /// The dialog.
    pub window: FrameId,
    controls: Controls,
    /// [`TradeView::own_gold`], the gold edit's maximum.
    gold_max: std::cell::Cell<u32>,
    /// The gold edit's accepted amount.
    gold: std::cell::Cell<u32>,
    /// The measured heights of the partner's names, mine and the status
    /// ([`Self::measure`]).
    heights: std::cell::Cell<[Option<Unit>; 3]>,
}

/// `form`'s `DlgTrade` rect on the screen, `height` tall, and its lock
/// letters as anchor flags (`forms::anchor_flags`).
fn form_rect(
    tree: &Tree,
    forms: &UiForms,
    form: &'static str,
    height: Unit,
) -> Option<(Rect, u32)> {
    let form = forms.form(form)?;
    let ctl = form.control(FORM_CONTROL)?;
    let screen = tree.rect(tree.root()).unwrap_or_default();
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "screen size"
    )]
    let parent = [screen.w.max(0.0) as u32, screen.h.max(0.0) as u32];
    let space = FormSpace {
        parent,
        root: [screen.w, screen.h],
        origin: [0, 0],
        safe: SafeZone::NONE,
    };
    let w = f32::from(ctl.size[0]);
    Some((
        default_rect(form, ctl, &space, [w, height], [0.0, 0.0]),
        super::super::forms::anchor_flags(form, ctl),
    ))
}

impl TradeWindow {
    fn shell(tree: &mut Tree, (rect, flags): (Rect, u32), names: &TradeNames) -> FrameId {
        let [_, top, ..] = client_border(WINDOW_STYLE);
        let mut spec = FrameSpec::new(
            rect,
            Box::new(Window::new(
                label(names.title, text::TITLE),
                TextSource::Authored(text::TITLE),
                WINDOW_STYLE,
                [0; 4],
            )),
        );
        spec.nonclient = Some(Nonclient::new(
            Rect::new(0.0, 0.0, 0.0, top),
            super::super::window_styles::WindowKind::Dialog(0x49),
            [0.0, 0.0],
        ));
        let root = tree.root();
        let window = tree.add(root, spec);
        tree.set_identity(window, None, Some(FORM_CONTROL));
        // The window's place saves under preference-window id `0x5e`, the prompt
        // and the trade controls alike (one dialog), anchored as the form places it.
        tree.anchor_window(window, super::super::layout::WindowKey(0x5e), flags);
        window
    }

    /// The incoming request's prompt.
    pub fn open_prompt(tree: &mut Tree, forms: &UiForms, names: &TradeNames) -> Option<Self> {
        let th = text_height(u32::MAX, tree.scale());
        let [left, top, right, bottom] = client_border(WINDOW_STYLE);
        let (probe, _) = form_rect(tree, forms, PROMPT_FORM, 0.0)?;
        let w = probe.w - left - right;
        let text_h = th * 2.0;
        let h = top + text_h + th * 0.5 + th + bottom + th;
        let placed = form_rect(tree, forms, PROMPT_FORM, h)?;
        let rect = placed.0;
        let window = Self::shell(tree, placed, names);
        let prompt = Label::new(
            label(names.prompt, text::PROMPT),
            TextSource::Authored(text::PROMPT),
            u32::MAX,
            0,
            LayoutFlags(LayoutFlags::H_CENTRE),
        );
        let text = tree.add(
            window,
            FrameSpec::new(Rect::new(left, top, w, text_h), Box::new(prompt)),
        );
        tree.set_mouse_enabled(text, false);
        let by = top + text_h + th * 0.5;
        // Both stand at their native height.
        let bh = super::super::widgets::button::native_height(tree.scale());
        let button = |tree: &mut Tree, x: Unit, id: u32| {
            let b = Button::new(
                LabelText::client(id),
                TextSource::Authored(id),
                ButtonSkin::Standard,
            );
            tree.add(
                window,
                FrameSpec::new(Rect::new(x, by, BUTTON_W, bh), Box::new(b)),
            )
        };
        let decline = button(tree, left + w - BUTTON_W, text::DECLINE);
        let view = button(tree, left + w - 2.0 * BUTTON_W, text::VIEW);
        // At its saved place when it has one.
        let at = tree.rect(window).unwrap_or(rect);
        tree.set_rect(window, Rect::new(at.x, at.y, rect.w, by + bh + bottom));
        tree.raise_top_level(window);
        Some(Self {
            window,
            gold_max: std::cell::Cell::default(),
            gold: std::cell::Cell::default(),
            heights: std::cell::Cell::default(),
            controls: Controls::Prompt {
                text,
                decline,
                view,
            },
        })
    }

    /// The trade controls.
    pub fn open(tree: &mut Tree, forms: &UiForms, view: &TradeView) -> Option<Self> {
        let placed = form_rect(tree, forms, FORM, 0.0)?;
        let window = Self::shell(tree, placed, &view.names);
        let add = |tree: &mut Tree, control: Box<dyn Control>| {
            tree.add(window, FrameSpec::new(Rect::default(), control))
        };
        let flagged = |key: Option<StringKey>, id: u32, flags: u32| {
            Label::new(
                label(key, id),
                TextSource::Authored(id),
                u32::MAX,
                0,
                LayoutFlags(flags),
            )
        };
        let text_label = |key: Option<StringKey>, id: u32, colour: Option<[u8; 4]>| {
            let l = flagged(key, id, LayoutFlags::V_CENTRE);
            Box::new(match colour {
                Some(c) => l.with_colour(c),
                None => l,
            })
        };
        let partner_label = add(
            tree,
            text_label(view.names.partner_offer, text::PARTNER_OFFER, None),
        );
        let partner_gold = add(
            tree,
            Box::new(GoldDisplay::bare(view.partner_gold, Some(GOLD_LABEL))),
        );
        let status_box = add(tree, Box::new(StatusBox));
        let centred = LayoutFlags::H_CENTRE | LayoutFlags::V_CENTRE;
        let status = add(
            tree,
            Box::new(flagged(view.names.status, text::PARTNER_PENDING, centred)),
        );
        let partner_cart = add(
            tree,
            Box::new(CartFrame {
                partner: true,
                ..CartFrame::default()
            }),
        );
        let warn = add(tree, text_label(None, text::WARN, Some(WARN_COLOUR)));
        let player_label = add(tree, text_label(None, text::PLAYER_OFFER, None));
        let gold = GoldEdit::add(tree, window, (10, "GoldEditPlayer"), GOLD_EDIT[0]);
        let cart = add(tree, Box::<CartFrame>::default());
        let names = [(); 2].map(|()| add(tree, Box::new(flagged(None, 0, 0))));
        let button = |tree: &mut Tree, id: u32| {
            let b = Button::new(
                LabelText::client(id),
                TextSource::Authored(id),
                ButtonSkin::Standard,
            );
            add(tree, Box::new(b))
        };
        let modify = button(tree, text::SUBMIT);
        let cancel = button(tree, text::CANCEL);
        let accept = button(tree, text::ACCEPT);
        let [n0, n1] = names;
        for id in [
            partner_label,
            status_box,
            status,
            warn,
            player_label,
            n0,
            n1,
        ] {
            tree.set_mouse_enabled(id, false);
        }
        let out = Self {
            window,
            gold_max: std::cell::Cell::new(view.own_gold),
            gold: std::cell::Cell::default(),
            heights: std::cell::Cell::default(),
            controls: Controls::Trade(Box::new(TradeControls {
                partner_label,
                partner_gold,
                status_box,
                status,
                partner_cart,
                names,
                warn,
                player_label,
                gold,
                cart,
                modify,
                cancel,
                accept,
            })),
        };
        gold_place(tree, forms, &out);
        // The gold edit starts at "0" and "0".
        if let Controls::Trade(c) = &out.controls {
            c.gold.set_amount(tree, 0);
        }
        out.update(tree, view);
        tree.raise_top_level(window);
        Some(out)
    }

    /// Re-projects `view` and lays the window out.
    pub fn update(&self, tree: &mut Tree, view: &TradeView) {
        self.gold_max.set(view.own_gold);
        let Controls::Trade(c) = &self.controls else {
            return;
        };
        // The character's gold changed under the amount.
        if self.gold.get() > view.own_gold {
            self.gold.set(view.own_gold);
            c.gold.set_amount(tree, view.own_gold);
        }
        let th = text_height(u32::MAX, tree.scale());
        let half = th * 0.5;
        let Some(frame) = tree.rect(self.window) else {
            return;
        };
        let [left, top, right, bottom] = client_border(WINDOW_STYLE);
        let w = frame.w - left - right;
        let mut y = top;
        let shown = |tree: &mut Tree, id: FrameId, on: bool| tree.set_visible(id, on);
        // The partner's label and gold, once they submitted; only shown parts
        // take room.
        shown(tree, c.partner_label, view.partner_submitted);
        shown(tree, c.partner_gold, view.partner_submitted);
        if view.partner_submitted {
            let row = th.max(GOLD_H);
            tree.set_rect(c.partner_label, Rect::new(left, y, w, row));
            tree.set_rect(c.partner_gold, Rect::new(left, y, w, GOLD_H));
            y += row + half;
        }
        // The status until the partner submits, then their cart.
        let [partner_h, my_h, status_h] = self.heights.get();
        let names_h = [partner_h.unwrap_or(th), my_h.unwrap_or(th)];
        let names_w = (w - th).max(0.0);
        let cart_h = CartFrame::height(th, names_h[0]);
        shown(tree, c.status_box, !view.partner_submitted);
        shown(tree, c.status, !view.partner_submitted);
        shown(
            tree,
            c.names[0],
            view.partner_submitted && view.names.partner_items.is_some(),
        );
        shown(tree, c.names[1], view.names.my_items.is_some());
        shown(tree, c.partner_cart, view.partner_submitted);
        shown(tree, c.warn, view.partner_submitted && view.partner_changed);
        if view.partner_submitted {
            tree.set_rect(c.partner_cart, Rect::new(left, y, w, cart_h));
            tree.set_rect(
                c.names[0],
                Rect::new(left + half, y + half, names_w, names_h[0]),
            );
            let under = half * 2.0 + names_h[0];
            tree.set_rect(c.warn, Rect::new(left, y + under, w, cart_h - under));
            y += cart_h;
        } else {
            let [bl, bt, br, bb] = tooltip::BORDER;
            let text_h = status_h.unwrap_or(th * 2.0);
            let boxed = Rect::new(left, y, w, text_h + bt + bb);
            tree.set_rect(c.status_box, boxed);
            tree.set_rect(
                c.status,
                Rect::new(left + bl, y + bt, (w - bl - br).max(0.0), text_h),
            );
            y += boxed.h;
        }
        y += half;
        // My label and gold edit.
        let row = th.max(GOLD_EDIT[1]);
        tree.set_rect(c.player_label, Rect::new(left, y, w - GOLD_EDIT[0], row));
        tree.set_rect(
            c.gold.group,
            Rect::new(left + w - GOLD_EDIT[0], y, GOLD_EDIT[0], GOLD_EDIT[1]),
        );
        y += row + half;
        let cart_h = CartFrame::height(th, names_h[1]);
        tree.set_rect(c.cart, Rect::new(left, y, w, cart_h));
        tree.set_rect(
            c.names[1],
            Rect::new(left + half, y + half, names_w, names_h[1]),
        );
        y += cart_h;
        // The buttons, right to left, at their native height
        // (width at least 100).
        let button_h = super::super::widgets::button::native_height(tree.scale());
        let mut x = left + w;
        for id in [c.cancel, c.modify, c.accept] {
            x -= BUTTON_W;
            tree.set_rect(id, Rect::new(x, y, BUTTON_W, button_h));
        }
        y += button_h;
        tree.set_rect(
            self.window,
            Rect::new(frame.x, frame.y, frame.w, y + bottom),
        );
        Self::fill(tree, c, view, names_h);
        self.set_names(tree, &view.names);
    }

    /// `view` into the controls, `names_h` the heights of the partner's names
    /// and mine.
    fn fill(tree: &mut Tree, c: &TradeControls, view: &TradeView, names_h: [Unit; 2]) {
        let half = text_height(u32::MAX, tree.scale()) * 0.5;
        if let Some(g) = tree.control_mut::<GoldDisplay>(c.partner_gold) {
            g.set_amount(view.partner_gold);
        }
        if let Some(l) = tree.control_mut::<Label>(c.partner_label) {
            l.set_key(key(view.names.partner_offer, text::PARTNER_OFFER));
        }
        if let Some(l) = tree.control_mut::<Label>(c.status) {
            l.set_key(key(view.names.status, text::PARTNER_PENDING));
        }
        let carts = [
            (c.partner_cart, &view.partner, view.partner_submitted),
            (c.cart, &view.mine, view.submitted),
        ];
        for ((id, items, submitted), line) in carts.into_iter().zip(names_h) {
            if let Some(cart) = tree.control_mut::<CartFrame>(id) {
                cart.items = (0..CART_SLOTS).map(|i| items.get(i).copied()).collect();
                cart.submitted = submitted;
                cart.inset = half;
                cart.line = line;
            }
        }
        for (id, names) in c
            .names
            .into_iter()
            .zip([view.names.partner_items, view.names.my_items])
        {
            if let (Some(l), Some(k)) = (tree.control_mut::<Label>(id), names) {
                l.set_key(k);
            }
        }
        if let Some(b) = tree.control_mut::<Button>(c.modify) {
            b.set_label_id(if view.submitted {
                text::CHANGE
            } else {
                text::SUBMIT
            });
        }
        tree.set_enabled(c.modify, !view.busy);
        tree.set_enabled(c.accept, view.can_accept);
        c.gold.set_enabled(tree, !view.submitted);
    }

    /// Measures the wrapped names and the status; `true` when a height changed
    /// (then [`Self::update`] lays the window out again).
    pub fn measure(&self, tree: &mut Tree, res: &mut Resources) -> bool {
        let Controls::Trade(c) = &self.controls else {
            return false;
        };
        let scale = *tree.scale();
        let [partner, mine] = c.names;
        let heights = [partner, mine, c.status].map(|id| {
            let w = tree.rect(id).filter(|r| r.w > 0.0 && tree.visible(id))?.w;
            let l = tree.control_mut::<Label>(id)?;
            let size = label_size(
                res,
                &scale,
                Label::text(l),
                &[],
                Measure::wrapped(u32::MAX, w),
            )?;
            Some(size[1]).filter(|&h| h > 0.0)
        });
        self.heights.replace(heights) != heights
    }

    /// The window's names arrived: the title and the labels follow.
    pub fn set_names(&self, tree: &mut Tree, names: &TradeNames) {
        if let Some(w) = tree.control_mut::<Window>(self.window) {
            w.set_title_key(key(names.title, text::TITLE));
        }
        if let Controls::Prompt { text: prompt, .. } = self.controls
            && let Some(l) = tree.control_mut::<Label>(prompt)
        {
            l.set_key(key(names.prompt, text::PROMPT));
        }
    }

    /// My cart, for drops onto it.
    #[must_use]
    pub fn cart_under(&self, tree: &Tree, point: [Unit; 2]) -> bool {
        match &self.controls {
            Controls::Trade(c) => tree.abs_rect(c.cart).is_some_and(|r| r.hit(point)),
            Controls::Prompt { .. } => false,
        }
    }

    /// Whether this is the prompt.
    #[must_use]
    pub const fn is_prompt(&self) -> bool {
        matches!(self.controls, Controls::Prompt { .. })
    }

    /// A notify.
    pub fn notify(&self, tree: &mut Tree, n: Notify) -> TradeNotify {
        match (&self.controls, n) {
            (_, Notify::EscapeClosed(f)) if f == self.window => TradeNotify::Cancel,
            (Controls::Prompt { decline, view, .. }, Notify::Activated(f)) => {
                if f == *decline {
                    TradeNotify::Cancel
                } else if f == *view {
                    TradeNotify::View
                } else {
                    TradeNotify::Pass(n)
                }
            }
            (Controls::Trade(c), Notify::Activated(f)) => {
                if f == c.cancel {
                    TradeNotify::Cancel
                } else if f == c.accept {
                    TradeNotify::Accept
                } else if f == c.modify {
                    TradeNotify::Modify(c.gold.amount(tree))
                } else if f == c.cart {
                    match tree
                        .control_mut::<CartFrame>(c.cart)
                        .and_then(|k| k.drop.take())
                    {
                        Some((slot, point))
                            if !tree.abs_rect(c.cart).is_some_and(|r| r.hit(point)) =>
                        {
                            TradeNotify::Revoke { slot }
                        }
                        _ => TradeNotify::Consumed,
                    }
                } else {
                    TradeNotify::Pass(n)
                }
            }
            // The gold edit changed: a typed amount past the
            // character's gold is refused, the edits rewritten to the last one.
            (Controls::Trade(c), Notify::EditChanged(f)) if c.gold.owns(f) => {
                let typed = c.gold.amount(tree);
                if typed <= self.gold_max.get() {
                    self.gold.set(typed);
                } else {
                    c.gold.set_amount(tree, self.gold.get());
                }
                TradeNotify::Consumed
            }
            // ... and its spin buttons, within the character's gold.
            (Controls::Trade(c), n) if c.gold.owns_spin(n) => {
                if let Some(v) = c.gold.spin(tree, n, [0, self.gold_max.get()]) {
                    self.gold.set(v);
                }
                TradeNotify::Consumed
            }
            _ => TradeNotify::Pass(n),
        }
    }

    /// Closes the window.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.window);
    }
}

/// Places the gold edit's children once the window is up.
fn gold_place(tree: &mut Tree, forms: &UiForms, window: &TradeWindow) {
    if let Controls::Trade(c) = &window.controls {
        c.gold.place(tree, forms);
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "test fixtures")]

    use super::super::super::test_support::tree;
    use super::super::super::widgets::edit_box::EditBox;
    use super::*;

    /// The form the window is placed by, its gold edit's children included.
    fn open(t: &mut Tree, view: &TradeView) -> TradeWindow {
        let forms = "[GmView-Trade]
DefSize=1000,700
DlgTrade=280,90,400,0,lt
";
        let forms = UiForms::parse(forms.as_bytes()).unwrap();
        TradeWindow::open(t, &forms, view).unwrap()
    }

    fn controls(w: &TradeWindow) -> &TradeControls {
        match &w.controls {
            Controls::Trade(c) => c,
            Controls::Prompt { .. } => panic!("the trade controls"),
        }
    }

    /// The gold edit starts at 0 (not empty), steps within the character's
    /// gold, puts back the last amount when more is typed, and follows the
    /// gold down. Fails when no amount is set at the open, or the typed one is
    /// left alone.
    #[test]
    fn the_offered_gold_stays_within_the_characters() {
        let mut t = tree([1280, 800]);
        let mut view = TradeView {
            own_gold: 1_500,
            ..TradeView::default()
        };
        let w = open(&mut t, &view);
        let c = controls(&w);
        for id in c.gold.edits {
            let e = t.control_mut::<EditBox>(id).unwrap();
            assert_eq!(e.number(), Some(0));
        }
        let [plat, gold] = c.gold.spins;
        let up = |id| Notify::Selected {
            id,
            index: super::super::gold::spin::UP,
        };
        for (id, want) in [(plat, 1_000), (gold, 1_001), (plat, 1_500), (gold, 1_500)] {
            assert_eq!(w.notify(&mut t, up(id)), TradeNotify::Consumed);
            assert_eq!(c.gold.amount(&mut t), want);
        }
        let edited = Notify::EditChanged(c.gold.edits[0]);
        for (typed, want) in [(700, 700), (9_000, 700)] {
            c.gold.set_amount(&mut t, typed);
            assert_eq!(w.notify(&mut t, edited), TradeNotify::Consumed);
            assert_eq!(c.gold.amount(&mut t), want, "typed {typed}");
        }
        view.own_gold = 300;
        w.update(&mut t, &view);
        assert_eq!(c.gold.amount(&mut t), 300);
    }

    /// A submitted cart's fill reaches half a line over its slots and under
    /// them; mine fills once I submit. Longer names push the slots down and
    /// the window grows with them. Fails when the fill starts at the slots'
    /// top, or one line is always reserved.
    #[test]
    fn a_submitted_carts_fill_holds_its_slots() {
        let mut t = tree([1280, 800]);
        let mut res = crate::game::test_support::resources();
        let view = TradeView {
            submitted: true,
            partner_submitted: true,
            names: TradeNames {
                my_items: Some(StringKey::Id(text::PARTNER_PENDING)),
                ..TradeNames::default()
            },
            ..TradeView::default()
        };
        let w = open(&mut t, &view);
        let c = controls(&w);
        let half = text_height(u32::MAX, t.scale()) * 0.5;
        for id in [c.partner_cart, c.cart] {
            let rect = t.rect(id).unwrap();
            let k = t.control_mut::<CartFrame>(id).unwrap();
            assert!(k.submitted);
            let slot = k.slot_rect(0);
            let fill = k.fill_rect(Rect::new(0.0, 0.0, rect.w, rect.h));
            assert_eq!(slot.y - fill.y, half, "over");
            assert_eq!(fill.y + fill.h - (slot.y + slot.h), half, "under");
        }
        let before = [c.cart, w.window].map(|id| t.rect(id).unwrap().h);
        w.heights.set([None, Some(half * 6.0), None]);
        w.update(&mut t, &view);
        let after = [c.cart, w.window].map(|id| t.rect(id).unwrap().h);
        assert_eq!([0, 1].map(|i| after[i] - before[i]), [half * 4.0; 2]);
        // A second measure of the same texts changes nothing.
        let _ = w.measure(&mut t, &mut res);
        w.update(&mut t, &view);
        assert!(!w.measure(&mut t, &mut res));
    }
}
