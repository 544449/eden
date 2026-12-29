//! The strip between the Trade window's search row and its list, after the
//! bar of the feed's website: how long the favor lasts, then the trader's
//! price of a few materials. The prices are one button, which drops the
//! whole price list ([`PricesPopup`]) over the posts.
//!
//! All of it stands at the right edge. In a window too narrow for it the
//! prices go first, then the favor's name; the time stays.
//!
//! Eden-original layout.

use eden_client::qol::material_prices::{ItemIcon, Tab};
use eden_client::ui_art::RichText;
use eden_client::ui_strings::StringKey;

use super::super::material_prices::{BUY_COLOUR, IconCell, PricesPane, SIZE as LIST_SIZE};
use super::super::measure::Measure;
use super::super::toolbox::{put, screen_room};
use super::super::tree::spec::keep_in;
use super::super::widgets::drop_list::DROP_LIST_BODY;
use super::super::widgets::label::Label;
use super::super::widgets::tooltip::{TipPlacement, draw_label_tip_in, side};
use super::super::{
    Blend, Control, DrawList, FrameEvent, FrameId, FrameSpec, FrameView, Notify, Rect, Resources,
    TextSource, Tree, Unit, skin,
};
use super::{AGE_COLOUR, ANCHOR, GAP, LabelText, ONE_LINE, WIDE, empty_label, landed_size};

/// Between the favor and the prices, and between two prices.
const PART_GAP: Unit = 12.0;
/// Around the prices, inside their button.
const PAD: Unit = 6.0;
/// The button's ground, and while the pointer is on it or its list is open.
const GROUND: [[u8; 4]; 2] = [[0xff, 0xff, 0xff, 0x10], [0xff, 0xff, 0xff, 0x28]];
/// The dropped list's border `[left, top, right, bottom]`, and the least it
/// is high when little room is under the strip.
const LIST_BORDER: [Unit; 4] = [8.0, 6.0, 8.0, 8.0];
const LIST_MIN_H: Unit = 260.0;

/// What the strip shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StripView {
    /// The favor; `None` while nothing is known of it.
    pub favor: Option<StripFavor>,
    /// The materials with a price, in order.
    pub prices: Vec<(Option<ItemIcon>, String)>,
}

/// The strip's favor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StripFavor {
    /// Its name, or that there is none.
    pub label: Option<StringKey>,
    /// The time left, or the achievements done (empty: nothing).
    pub value: String,
    /// The favor is held.
    pub held: bool,
}

/// The favor's ground: takes no click, shows whose favor it is.
#[derive(Debug)]
struct FavorHint {
    tip: LabelText,
}

/// The prices' button.
#[derive(Debug)]
struct PriceButton {
    tip: LabelText,
    pressed: bool,
}

/// `tip` under `view`, over every frame.
fn draw_tip(view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources, tip: &LabelText) {
    let under = TipPlacement {
        anchor: side::LEFT | side::BOTTOM,
        pivot: side::LEFT | side::TOP,
        offset: [0.0, 0.0],
    };
    let [w, h] = view.scale.screen;
    let screen = Rect::new(0.0, 0.0, w, h);
    let tip = std::slice::from_ref(tip);
    draw_label_tip_in(out, res, view.scale, view.rect, &under, screen, tip);
}

impl Control for FavorHint {
    fn kind(&self) -> &'static str {
        "trade_favor"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        if view.hovered {
            draw_tip(view, out, res, &self.tip);
        }
    }
}

impl Control for PriceButton {
    fn kind(&self) -> &'static str {
        "trade_prices"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let [plain, lit] = GROUND;
        let ground = if view.hovered || view.popup_open {
            lit
        } else {
            plain
        };
        skin::solid(out, view.rect, view.scale, ground);
        if view.hovered && !view.popup_open {
            draw_tip(view, out, res, &self.tip);
        }
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        match ev {
            FrameEvent::Press(_) => self.pressed = true,
            FrameEvent::Release { inside } => {
                let click = std::mem::take(&mut self.pressed) && inside;
                return click.then_some(Notify::Activated(view.id));
            }
            FrameEvent::Enter | FrameEvent::Leave | FrameEvent::Drag(_) => {}
        }
        None
    }
}

/// The strip's row: nothing drawn, its parts are its children.
#[derive(Debug)]
struct Row;

impl Control for Row {
    fn kind(&self) -> &'static str {
        "trade_strip"
    }

    fn draw(&self, _: &FrameView<'_>, _: &mut DrawList, _: &mut Resources) {}
}

/// One price: its icon and text in the button.
#[derive(Clone, Copy, Debug)]
pub(super) struct Price {
    icon: FrameId,
    pub(super) text: FrameId,
}

/// The strip's frames.
#[derive(Debug)]
pub(super) struct Strip {
    /// Its row in the window.
    pub(super) row: FrameId,
    hint: FrameId,
    pub(super) label: FrameId,
    pub(super) value: FrameId,
    pub(super) button: FrameId,
    pub(super) prices: Vec<Price>,
    view: StripView,
    /// The widest time shown under this label: the label stays in its place
    /// while the seconds run.
    value_w: Unit,
    /// The scale and faces `value_w` was measured at.
    metrics: Option<([f32; 2], u64)>,
}

fn child(tree: &mut Tree, parent: FrameId, control: Box<dyn Control>, mouse: bool) -> FrameId {
    let id = tree.add_anchored(parent, FrameSpec::new(Rect::default(), control), ANCHOR);
    tree.set_mouse_enabled(id, mouse);
    id
}

fn text(tree: &mut Tree, parent: FrameId) -> FrameId {
    child(tree, parent, Box::new(empty_label(ONE_LINE)), false)
}

/// `id`'s one-line width once its text has landed.
fn width(tree: &mut Tree, res: &mut Resources, id: FrameId) -> Option<Unit> {
    let scale = *tree.scale();
    let label = tree.control_mut::<Label>(id)?;
    let [w, _] = landed_size(res, &scale, Label::text(label), Measure::line(u32::MAX))?;
    Some(w.ceil())
}

impl Strip {
    /// The hidden strip at `rect` in `window`: `favor_tip` over the favor,
    /// `prices_tip` over the prices.
    pub(super) fn new(
        tree: &mut Tree,
        window: FrameId,
        rect: Rect,
        favor_tip: &str,
        prices_tip: StringKey,
    ) -> Self {
        let row = tree.add_anchored(window, FrameSpec::new(rect, Box::new(Row)), WIDE);
        tree.set_mouse_enabled(row, false);
        let hint = FavorHint {
            tip: LabelText::Authored(RichText::from_text(favor_tip)),
        };
        let button = PriceButton {
            tip: LabelText::Client(super::TextSlot::new(prices_tip)),
            pressed: false,
        };
        let hint = child(tree, row, Box::new(hint), true);
        let out = Self {
            row,
            hint,
            label: text(tree, row),
            value: text(tree, row),
            button: child(tree, row, Box::new(button), true),
            prices: Vec::new(),
            view: StripView::default(),
            value_w: 0.0,
            metrics: None,
        };
        for id in [row, out.hint, out.label, out.value, out.button] {
            tree.set_visible(id, false);
        }
        out
    }

    /// Shows `view` ([`Self::measure`] places it).
    pub(super) fn set(&mut self, tree: &mut Tree, view: StripView) {
        if view == self.view {
            return;
        }
        if view.favor.as_ref().map(|f| (f.label, f.held))
            != self.view.favor.as_ref().map(|f| (f.label, f.held))
        {
            self.value_w = 0.0;
        }
        if let Some(favor) = &view.favor {
            if let Some(l) = tree.control_mut::<Label>(self.label) {
                l.set_key(favor.label.unwrap_or(StringKey::Id(0)));
                l.set_colour((!favor.held).then_some(AGE_COLOUR));
            }
            if let Some(l) = tree.control_mut::<Label>(self.value) {
                l.set_authored(&favor.value);
                l.set_colour(Some(if favor.held { BUY_COLOUR } else { AGE_COLOUR }));
            }
        }
        if view.prices != self.view.prices {
            for p in self.prices.drain(..) {
                tree.remove(p.icon);
                tree.remove(p.text);
            }
            for (icon, price) in &view.prices {
                let icon = child(tree, self.button, Box::new(IconCell::new(*icon)), false);
                let label = Label::new(
                    LabelText::Authored(RichText::from_text(price)),
                    TextSource::Runtime,
                    u32::MAX,
                    0,
                    ONE_LINE,
                );
                let text = child(tree, self.button, Box::new(label), false);
                self.prices.push(Price { icon, text });
            }
        }
        self.view = view;
    }

    /// Places the parts from the right edge, as many as there is room for
    /// (each frame with the resources).
    pub(super) fn measure(&mut self, tree: &mut Tree, res: &mut Resources) {
        let Some(row) = tree.rect(self.row).filter(|_| tree.visible(self.row)) else {
            return;
        };
        let metrics = (
            [tree.scale().px_per_unit, tree.scale().font_unit],
            res.faces_version,
        );
        if self.metrics.replace(metrics) != Some(metrics) {
            self.value_w = 0.0;
        }
        let h = row.h;
        let texts: Vec<Unit> = self
            .prices
            .iter()
            .map(|p| width(tree, res, p.text).unwrap_or(0.0))
            .collect();
        // Each price: its icon, as wide as the row is high, and its text.
        let mut prices_w = 0.0;
        for w in &texts {
            prices_w += if prices_w > 0.0 { PART_GAP } else { 2.0 * PAD } + h + GAP + w;
        }
        let (label_w, value_w) = match &self.view.favor {
            Some(_) => {
                let label = width(tree, res, self.label).unwrap_or(0.0);
                self.value_w = self
                    .value_w
                    .max(width(tree, res, self.value).unwrap_or(0.0));
                (label, self.value_w)
            }
            None => (0.0, 0.0),
        };
        let gap = |a: Unit, b: Unit, gap: Unit| if a > 0.0 && b > 0.0 { gap } else { 0.0 };
        let name_w = label_w + gap(label_w, value_w, GAP);
        let favor_w = name_w + value_w;
        let full = favor_w + gap(favor_w, prices_w, PART_GAP) + prices_w;
        let with_prices = prices_w > 0.0 && full <= row.w;
        let with_name = label_w > 0.0 && favor_w <= row.w;
        let button_x = row.w - prices_w;
        let right = if with_prices && favor_w > 0.0 {
            button_x - PART_GAP
        } else {
            row.w
        };
        let value_x = (right - value_w).max(0.0);
        let label_x = value_x - name_w;
        let left = if with_name { label_x } else { value_x };
        let favor = value_w > 0.0 || with_name;
        let show = |tree: &mut Tree, id: FrameId, on: bool, x: Unit, w: Unit| {
            if on {
                put(tree, id, Rect::new(x, 0.0, w, h));
            }
            if tree.visible(id) != on {
                tree.set_visible(id, on);
            }
        };
        show(tree, self.hint, favor, left, right - left);
        show(tree, self.label, with_name, label_x, label_w);
        show(tree, self.value, value_w > 0.0, value_x, value_w);
        // Under an open list the button keeps its rect: the list hangs on it.
        let kept = tree
            .popup_of(self.button)
            .and_then(|_| tree.rect(self.button))
            .filter(|_| with_prices);
        if kept.is_none() {
            show(tree, self.button, with_prices, button_x, prices_w);
        }
        let mut x = kept.map_or(0.0, |r| r.w - prices_w) + PAD;
        for (p, w) in self.prices.iter().zip(texts) {
            put(tree, p.icon, Rect::new(x, 0.0, h, h));
            x += h + GAP;
            put(tree, p.text, Rect::new(x, 0.0, w, h));
            x += w + PART_GAP;
        }
    }

    /// What it shows.
    pub(super) const fn view(&self) -> &StripView {
        &self.view
    }
}

/// The dropped list's body: the drop list's art on black, its content inside a
/// border.
#[derive(Debug)]
struct ListBody;

impl Control for ListBody {
    fn kind(&self) -> &'static str {
        "trade_price_list"
    }

    fn client_border(&self) -> Option<[Unit; 4]> {
        Some(LIST_BORDER)
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let white = [u8::MAX; 4];
        let r = view.rect;
        // The art lets the posts under it show through.
        skin::solid(out, r, view.scale, [0, 0, 0, u8::MAX]);
        skin::nine_slice(out, res, DROP_LIST_BODY, r, view.scale, white, Blend::Alpha);
    }
}

/// The price list dropped from the strip, a popup: a press outside it or
/// Escape closes it, as a drop list's.
#[derive(Debug)]
pub struct PricesPopup {
    owner: FrameId,
    frame: FrameId,
    /// The list, as in its own window.
    pub pane: PricesPane,
}

/// The list's rect, its content `content_w` wide: under `owner`, their right
/// edges in line, inside the screen; as high as the room under it, at least
/// [`LIST_MIN_H`].
fn list_rect(owner: Rect, content_w: Unit, room: Rect) -> Rect {
    let [left, top, right, bottom] = LIST_BORDER;
    let w = (content_w + left + right).min(room.w);
    let under = room.bottom() - owner.bottom();
    let h = (LIST_SIZE[1] + top + bottom)
        .min(under.max(LIST_MIN_H))
        .min(room.h);
    keep_in(Rect::new(owner.right() - w, owner.bottom(), w, h), room)
}

impl PricesPopup {
    /// Drops the list from `owner` on `tab`'s table; `None` without an owner
    /// on screen.
    pub(super) fn open(tree: &mut Tree, owner: FrameId, tab: Tab) -> Option<Self> {
        let at = tree.abs_rect(owner)?;
        let rect = list_rect(at, LIST_SIZE[0], screen_room(tree.scale()));
        let frame = tree.open_popup(owner, [rect.w, rect.h], Box::new(ListBody))?;
        tree.set_rect(frame, rect);
        tree.set_toolbox_look(frame);
        let pane = PricesPane::open(tree, frame, tab);
        Some(Self { owner, frame, pane })
    }

    /// Whether the tree still has it open.
    #[must_use]
    pub fn is_open(&self, tree: &Tree) -> bool {
        tree.popup_of(self.owner) == Some(self.frame)
    }

    /// The list fitted to its tabs (each frame with the resources).
    pub fn measure(&mut self, tree: &mut Tree, res: &mut Resources) {
        let room = screen_room(tree.scale());
        let [left, _, right, _] = LIST_BORDER;
        if let Some(tabs) = self.pane.measure(tree, res, room.w - left - right)
            && let Some(owner) = tree.abs_rect(self.owner)
        {
            let rect = list_rect(owner, tabs.max(LIST_SIZE[0]), room);
            if tree.rect(self.frame) != Some(rect) {
                tree.set_rect(self.frame, rect);
            }
        }
    }

    /// Closes it.
    pub fn close(self, tree: &mut Tree) {
        tree.close_popup(self.frame);
    }

    /// Its frame (tests).
    #[must_use]
    pub const fn frame(&self) -> FrameId {
        self.frame
    }
}
