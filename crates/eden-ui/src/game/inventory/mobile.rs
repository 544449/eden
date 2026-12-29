//! The parts the mobile interface's inventory page has beside the desktop's:
//! the tapped item's description and the list of what can be done with it
//! ([`ItemPanel`]), in the page's middle column. The Skills page shows its
//! skill's description in the same box ([`AboutBox`]).

use eden_client::ui_strings::StringKey;

use super::super::measure::{Measure, label_size};
use super::super::strings::TextSlot;
use super::super::text::{LabelText, effect};
use super::super::widgets::button::{Button, ButtonSkin, CHECK_BORDER_SUM, check_native_height};
use super::super::widgets::item_tip::ItemTipText;
use super::super::widgets::scroll_bar::{BAR_WIDTH, CONTENT_GAP};
use super::super::widgets::scroll_view::ScrollView;
use super::super::widgets::skill_tooltip::SkillTipText;
use super::super::widgets::tooltip;
use super::super::{
    Control, DrawList, FrameId, FrameSpec, FrameView, Notify, Rect, Resources, TextSource, Tree,
    Unit,
};
use super::storage;

/// Between the panel's parts and between two buttons.
pub const GAP: Unit = 5.0;
/// Above Destroy, which stands apart.
const DESTROY_GAP: Unit = 10.0;
/// A list wider than this has its buttons inset by [`INSET_SHARE`] a side.
const INSET_FROM: Unit = 100.0;
/// The share of the list's width left free on each side.
const INSET_SHARE: f32 = 0.02;
/// The description takes at most this share of the panel's height.
const ABOUT_SHARE: f32 = 0.5;

/// Something to do with the chosen item, or with the storage or the unclaimed
/// items, whose pages have the last ones only.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemAction {
    /// Use, the same as a double click.
    Use,
    /// Equip.
    Equip,
    /// Unequip, into the first free bag slot.
    Unequip,
    /// Identify with the kit.
    Identify {
        /// The kit's item id.
        kit: u32,
    },
    /// Salvage with the kit: "Use" and its name.
    Salvage {
        /// The kit's item id.
        kit: u32,
    },
    /// Drop it on the ground.
    Drop,
    /// Destroy it, after a question.
    Destroy,
    /// Put it into the storage.
    Store,
    /// Take it out of the storage or the unclaimed items.
    Withdraw,
    /// Deposit gold, after the amount's prompt.
    DepositGold,
    /// Withdraw gold, after the amount's prompt.
    WithdrawGold,
    /// Put every carried material into the storage.
    DepositMaterials,
    /// Take all unclaimed items.
    TakeAll,
}

impl ItemAction {
    /// The button's client string; salvage's names the kit as its first
    /// text.
    #[must_use]
    pub const fn text(self) -> u32 {
        match self {
            Self::Use => 0x1_380c,
            Self::Equip => 0x1_3af1,
            Self::Unequip => 0x1_3af2,
            Self::Identify { .. } => 0x1_380d,
            Self::Salvage { .. } => 0x1_3812,
            Self::Drop => 0x1_3813,
            Self::Destroy => 0x1_3814,
            Self::Store => 0x1_3af3,
            Self::Withdraw => 0x1_3af4,
            Self::DepositGold => storage::text::DEPOSIT,
            Self::WithdrawGold => storage::text::WITHDRAW,
            Self::DepositMaterials => storage::text::DEPOSIT_MATERIALS,
            Self::TakeAll => 0x323,
        }
    }
}

/// What an [`AboutBox`] describes.
#[derive(Debug)]
pub enum About {
    /// An item.
    Item(ItemTipText),
    /// A skill.
    Skill(SkillTipText),
}

impl About {
    const fn height(&self) -> Unit {
        match self {
            Self::Item(t) => t.height(),
            Self::Skill(t) => t.height(),
        }
    }
}

/// The description's texts.
#[derive(Debug, Default)]
struct AboutText(Option<About>);

impl Control for AboutText {
    fn kind(&self) -> &'static str {
        "item_about"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        match &self.0 {
            Some(About::Item(t)) => t.draw(view.rect, out, res, view.scale),
            Some(About::Skill(t)) => t.draw(view.rect, out, res, view.scale),
            None => {}
        }
    }
}

/// A description in the tooltip's skin, in place of the tip over the
/// pointer. It scrolls when it does not fit; the client cuts it off
/// (**OURS**).
#[derive(Debug)]
pub struct AboutBox {
    frame: FrameId,
    view: FrameId,
    text: FrameId,
    /// What it describes, and the box's width: either one's change drops
    /// `narrow`.
    key: (u32, Unit),
    /// The texts leave room for the scroll bar.
    narrow: bool,
}

impl AboutBox {
    /// Adds the box under `parent`, hidden.
    pub fn open(tree: &mut Tree, parent: FrameId) -> Self {
        let mut add = |parent: FrameId, control: Box<dyn Control>| {
            tree.add(parent, FrameSpec::new(Rect::default(), control))
        };
        let frame = add(parent, Box::new(tooltip::TipBox));
        let view = add(frame, Box::new(ScrollView::new(0.0)));
        let text = add(view, Box::<AboutText>::default());
        tree.set_visible(frame, false);
        Self {
            frame,
            view,
            text,
            key: (0, 0.0),
            narrow: false,
        }
    }

    /// The texts' width for `subject` in a box `width` wide.
    pub fn text_width(&mut self, subject: u32, width: Unit) -> Unit {
        if self.key != (subject, width) {
            self.key = (subject, width);
            self.narrow = false;
        }
        let [left, _, right, _] = tooltip::BORDER;
        let bar = if self.narrow {
            BAR_WIDTH + CONTENT_GAP
        } else {
            0.0
        };
        (width - left - right - bar).max(1.0)
    }

    /// The height the box takes for `about`.
    #[must_use]
    pub const fn height(about: &About) -> Unit {
        let [_, top, _, bottom] = tooltip::BORDER;
        about.height() + top + bottom
    }

    /// Shows `about` in the box at `rect`.
    pub fn show(&mut self, tree: &mut Tree, about: About, rect: Rect) {
        let [left, top, right, bottom] = tooltip::BORDER;
        let height = about.height();
        tree.set_visible(self.frame, true);
        place(tree, self.frame, rect);
        let view = Rect::new(
            left,
            top,
            (rect.w - left - right).max(0.0),
            (rect.h - top - bottom).max(0.0),
        );
        place(tree, self.view, view);
        place(tree, self.text, Rect::new(0.0, 0.0, view.w, height));
        if let Some(v) = tree.control_mut::<ScrollView>(self.view) {
            v.set_content_height(height);
            self.narrow |= v.shows_bar(view.h);
        }
        if let Some(t) = tree.control_mut::<AboutText>(self.text) {
            t.0 = Some(about);
        }
    }

    /// Hides the box.
    pub fn hide(&self, tree: &mut Tree) {
        tree.set_visible(self.frame, false);
    }

    /// Whether it shows something.
    #[must_use]
    pub fn shown(&self, tree: &Tree) -> bool {
        tree.visible(self.frame)
    }
}

/// The page's middle column: the description on top, the action list under
/// it, which scrolls when it does not fit.
#[derive(Debug)]
pub struct ItemPanel {
    about: AboutBox,
    list: FrameId,
    list_box: FrameId,
    buttons: Vec<(FrameId, ItemAction)>,
    rect: Rect,
}

impl ItemPanel {
    /// Adds the empty panel under `window`.
    pub(super) fn open(tree: &mut Tree, window: FrameId) -> Self {
        let about = AboutBox::open(tree, window);
        let mut add = |parent: FrameId, control: Box<dyn Control>| {
            tree.add(parent, FrameSpec::new(Rect::default(), control))
        };
        let list = add(window, Box::new(ScrollView::new(0.0)));
        let list_box = add(list, Box::new(tooltip::TipBox));
        tree.set_visible(list, false);
        Self {
            about,
            list,
            list_box,
            buttons: Vec::new(),
            rect: Rect::default(),
        }
    }

    /// The panel's place in the window.
    pub(super) const fn place(&mut self, rect: Rect) {
        self.rect = rect;
    }

    /// The width of the description's texts for `item`.
    pub fn text_width(&mut self, item: u32) -> Unit {
        self.about.text_width(item, self.rect.w)
    }

    /// The list's buttons anew, with their labels.
    pub fn set_actions(&mut self, tree: &mut Tree, actions: &[(ItemAction, StringKey)]) {
        for (id, _) in self.buttons.drain(..) {
            tree.remove(id);
        }
        for &(action, label) in actions {
            let button = Button::new(
                LabelText::Client(TextSlot::new(label)),
                TextSource::Runtime,
                ButtonSkin::Check,
            );
            let spec = FrameSpec::new(Rect::default(), Box::new(button));
            self.buttons.push((tree.add(self.list_box, spec), action));
        }
        if let Some(v) = tree.control_mut::<ScrollView>(self.list) {
            v.set_pos(0);
        }
    }

    /// Greys the list's buttons that `can` refuses.
    pub fn enable(&self, tree: &mut Tree, can: impl Fn(ItemAction) -> bool) {
        for &(id, action) in &self.buttons {
            tree.set_enabled(id, can(action));
        }
    }

    /// Whether the list has the buttons of `actions`.
    #[must_use]
    pub fn lists(&self, actions: &[ItemAction]) -> bool {
        self.buttons.iter().map(|(_, a)| a).eq(actions)
    }

    /// The action a notify pressed.
    #[must_use]
    pub fn pressed(&self, n: Notify) -> Option<ItemAction> {
        let Notify::Activated(id) = n else {
            return None;
        };
        let hit = self.buttons.iter().find(|(b, _)| *b == id);
        hit.map(|&(_, action)| action)
    }

    /// Shows `about`, and the list while `listed`: run each frame, as the
    /// texts land later than the item is chosen.
    pub fn fit(
        &mut self,
        tree: &mut Tree,
        res: &mut Resources,
        about: Option<ItemTipText>,
        listed: bool,
    ) {
        let panel = self.rect;
        let mut y = panel.y;
        if let Some(text) = about {
            let about = About::Item(text);
            let h = AboutBox::height(&about).min(panel.h * ABOUT_SHARE);
            let at = Rect::new(panel.x, y, panel.w, h);
            self.about.show(tree, about, at);
            y += h + GAP;
        } else {
            self.about.hide(tree);
        }
        let listed = listed && !self.buttons.is_empty();
        tree.set_visible(self.list, listed);
        if !listed {
            return;
        }
        let view = Rect::new(panel.x, y, panel.w, (panel.bottom() - y).max(0.0));
        place(tree, self.list, view);
        // Laid out at the full width first, then again beside the bar.
        let mut height = self.fit_buttons(tree, res, view.w);
        let mut width = view.w;
        if let Some(v) = tree.control_mut::<ScrollView>(self.list) {
            v.set_content_height(height);
            width = v.content_rect(view).w;
        }
        if width < view.w {
            height = self.fit_buttons(tree, res, width);
            if let Some(v) = tree.control_mut::<ScrollView>(self.list) {
                v.set_content_height(height);
            }
        }
        place(
            tree,
            self.list_box,
            Rect::new(0.0, 0.0, width, height.max(view.h)),
        );
    }

    /// Stacks the buttons in a box `width` wide; the height they need.
    fn fit_buttons(&self, tree: &mut Tree, res: &mut Resources, width: Unit) -> Unit {
        let [left, top, right, bottom] = tooltip::BORDER;
        let inner = (width - left - right).max(0.0);
        let inset = if inner > INSET_FROM {
            inner * INSET_SHARE
        } else {
            0.0
        };
        let w = (inner - 2.0 * inset).max(0.0);
        let scale = *tree.scale();
        let least = check_native_height(&scale);
        let wrap = Measure::wrapped(u32::MAX, (w - CHECK_BORDER_SUM[0]).max(1.0))
            .effects(effect::SOFT_SHADOW);
        let mut y = top;
        for (i, &(id, action)) in self.buttons.iter().enumerate() {
            if i > 0 {
                y += if action == ItemAction::Destroy {
                    DESTROY_GAP
                } else {
                    GAP
                };
            }
            let label = tree
                .control_mut::<Button>(id)
                .and_then(|b| label_size(res, &scale, b.label(), &[], wrap));
            let h = label.map_or(least, |[_, h]| least.max(h + CHECK_BORDER_SUM[1]));
            place(tree, id, Rect::new(left + inset, y, w, h));
            y += h;
        }
        y + bottom
    }
}

/// `id` at `rect`, left alone when it is there already.
fn place(tree: &mut Tree, id: FrameId, rect: Rect) {
    if tree.rect(id) != Some(rect) {
        tree.set_rect(id, rect);
    }
}
