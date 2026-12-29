//! The Skills window's popup menus: the templates, sort and view-mode
//! buttons' and, in a sealed mission, the pool button's.
//!
//! - [`MenuPopup`]: the menu a press on a button opens under it
//! - a row: an entry: its icon button and its text
//! - [`sort_items`], [`view_items`], [`sealed_items`]: the sort, view and pool menus' entries, in
//!   their order
//! - [`menu_icon_cell`]: icon id → cell of 277156 (the hovered cell is the next one)
//! - [`template_items`]: the templates menu's entries; one is disabled on map 1
//!
//! A sort pick sets the sort method, a view pick the view mode, a template
//! pick opens its template dialog.
//!
//! The popup wears the tooltip's skin and border. A row is [`ROW_H`] tall
//! ([`ROW_MARGIN`], [`TEXT_GAP`]); it has no selection art of its own, and the
//! current entry is unmarked. The templates icons are cells `2n` / `2n + 1` of
//! 265579 ([`STORAGE_ICON_STRIDE`]).
//!
//! The popup is anchored left and top at its native size; its width is its
//! widest entry ([`MenuPopup::native_width`], the Skills window's menus re-fit
//! each frame; [`WIDTH`] until the texts land).
//!
//! Eden's divergences: the popup opens below the button, left edges aligned,
//! or above when it does not fit (assumed).

use eden_client::ui_art::{RichText, RunContent};
use eden_client::ui_strings::StringKey;

use super::super::skin;
use super::super::strings::{TextSlot, shown};
use super::super::text::{SlotValue, effect};
use super::super::widgets::drop_list::SELECTION;
use super::super::widgets::tooltip;
use super::super::{
    Blend, Control, DrawList, FrameEvent, FrameId, FrameView, Notify, Rect, Resources, Unit,
};
use super::parts::{ImageList, LABEL, LineStyle, line_slots};

/// One menu entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MenuItem {
    /// The value a pick reports.
    pub value: u32,
    /// The icon's cell in the menu's image list.
    pub icon: u32,
    /// The entry's text.
    pub text: StringKey,
    /// Enabled or disabled when added.
    pub enabled: bool,
}

/// Which button a menu belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuKind {
    /// The templates button.
    Templates,
    /// The sort button.
    Sort,
    /// The view-mode button.
    View,
    /// The pool button of a sealed mission: the whole pool, or what
    /// the character can equip of it.
    Sealed,
    /// An Inventory dialog visibility button's menu.
    Visibility,
    /// A guild roster row's menu: no icons
    /// (`crate::game::guild_window`).
    GuildMember,
    /// A friends list row's action menu,
    /// one text entry per action: no icons (`crate::game::friends_window`).
    FriendAction,
    /// The world map's context menu (**OURS**, GWToolbox's
    /// `WorldMapContextMenu`: the custom marker; `crate::game::world_map::MapMenu`):
    /// no icons.
    MapMarker,
    /// The Hotkeys window's "Create Hotkey" popup (**OURS**,
    /// GWToolbox's `ImGui::BeginPopup("Create Hotkey")`): no icons.
    HotkeyCreate,
    /// A Hero Builds editor row's build menu
    /// (**OURS**, GWToolbox's `ImGui::BeginPopup("##build_menu")`): no icons.
    HeroBuild,
}

/// An icon id's cell in
/// 277156 (`None` past 16).
#[must_use]
pub const fn menu_icon_cell(icon: u32) -> Option<u32> {
    Some(match icon {
        0 => 0x10,
        1 => 0xe,
        2 => 0xc,
        3 => 9,
        4 => 7,
        5 => 0x12,
        6 => 0x14,
        7 => 0x16,
        8 => 0x18,
        9 => 0x1a,
        10 => 0x1c,
        11 => 0x1e,
        12 => 4,
        13 => 2,
        14 => 0,
        15 => 0x22,
        16 => 0x20,
        _ => return None,
    })
}

/// Skill-list sort method's count (a sort method is below it).
pub const SORT_METHODS: u32 = 8;
/// Each sort method's icon id: attribute, chapter, cost,
/// elite status, profession, recharge, skill type, warm-up (in method order).
pub const SORT_ICONS: [u32; 8] = [5, 6, 7, 2, 8, 9, 10, 11];
/// Each sort method's name.
pub const SORT_NAMES: [u32; 8] = [
    0x385, 0xe1d4, 0xe1d6, 0xe9db, 0xe1d8, 0xe1df, 0xe1e1, 0xe1e3,
];
/// Each sort method's tip.
pub const SORT_TIPS: [u32; 8] = [
    0xe1d3, 0xe1d5, 0xe1d7, 0xe9dc, 0xe1d9, 0xe1e0, 0xe1e2, 0xe1e4,
];
/// The sort menu's order.
pub const SORT_ORDER: [u32; 8] = [0, 4, 6, 2, 7, 5, 3, 1];
/// Skill-list sort method `0`: by attribute.
pub const SORT_BY_ATTRIBUTE: u32 = 0;
/// Each view mode's name: 84² icons, 44² icons, the list.
pub const VIEW_NAMES: [u32; 3] = [0xe199, 0xe19b, 0xe197];
/// Each view mode's tip.
pub const VIEW_TIPS: [u32; 3] = [0xe19a, 0xe19c, 0xe198];
/// A view mode's icon id is the mode + 12.
pub const VIEW_ICON_BASE: u32 = 12;
/// The view menu's order.
pub const VIEW_ORDER: [u32; 3] = [2, 1, 0];
/// The pool menu: `(value, icon id, name)`, the whole pool
/// first.
const SEALED_ENTRIES: [(u32, u32, u32); 2] = [(1, 15, 0x1_5bee), (0, 16, 0x1_5bf0)];
/// The skill templates' entries:
/// `(value, icon, text, the dialog needs an outpost)`.
pub const TEMPLATE_ENTRIES: [(u32, u32, u32, bool); 4] = [
    (1, 1, 0xd4b7, true),
    (3, 2, 0xd4b9, false),
    (2, 3, 0xd4b8, false),
    (0, 4, 0xea31, false),
];
/// The template dialogs a template pick opens, by the entry's value
/// (`super::super::templates::Dialog`).
pub const TEMPLATE_MESSAGES: [u32; 4] = [0x1000_01cc, 0x1000_01c9, 0x1000_01ca, 0x1000_01cb];
/// Templates menu icon `n`'s cells in 265579 are `2n` and, lit, `2n + 1`.
pub const STORAGE_ICON_STRIDE: u32 = 2;
/// The map's value that disables the outpost-only entry.
pub const TEMPLATE_DISABLE_MAP: u32 = 1;

/// The sort menu's entries.
#[must_use]
pub fn sort_items() -> Vec<MenuItem> {
    SORT_ORDER
        .iter()
        .filter_map(|&m| {
            let at = usize::try_from(m).ok()?;
            Some(MenuItem {
                value: m,
                icon: menu_icon_cell(*SORT_ICONS.get(at)?)?,
                text: StringKey::Id(*SORT_NAMES.get(at)?),
                enabled: true,
            })
        })
        .collect()
}

/// The view menu's entries.
#[must_use]
pub fn view_items() -> Vec<MenuItem> {
    VIEW_ORDER
        .iter()
        .filter_map(|&v| {
            Some(MenuItem {
                value: v,
                icon: menu_icon_cell(VIEW_ICON_BASE.saturating_add(v))?,
                text: StringKey::Id(*VIEW_NAMES.get(usize::try_from(v).ok()?)?),
                enabled: true,
            })
        })
        .collect()
}

/// The pool menu's entries.
#[must_use]
pub fn sealed_items() -> Vec<MenuItem> {
    SEALED_ENTRIES
        .iter()
        .filter_map(|&(value, icon, text)| {
            Some(MenuItem {
                value,
                icon: menu_icon_cell(icon)?,
                text: StringKey::Id(text),
                enabled: true,
            })
        })
        .collect()
}

/// The pool button's icon cell: the entry shown now.
#[must_use]
pub fn sealed_icon(all: bool) -> u32 {
    sealed_items()
        .into_iter()
        .find(|item| item.value == u32::from(all))
        .map_or(0, |item| item.icon)
}

/// The templates menu's entries, for the map = `map`.
#[must_use]
pub fn template_items(map: Option<u32>) -> Vec<MenuItem> {
    TEMPLATE_ENTRIES
        .iter()
        .map(|&(value, icon, text, outpost)| MenuItem {
            value,
            // Cell `icon · 2` (lit: `+ 1`).
            icon: icon.saturating_mul(STORAGE_ICON_STRIDE),
            text: StringKey::Id(text),
            enabled: !(outpost && map == Some(TEMPLATE_DISABLE_MAP)),
        })
        .collect()
}

/// An entry button's native size: 23 ×
/// 23.
pub const BUTTON: Unit = 23.0;
/// A row's height: the taller
/// of the button (23) and the one-line text (23 at the default scale).
pub const ROW_H: Unit = BUTTON;
/// A row's margin: 2 off both ends…
pub const ROW_MARGIN: Unit = 2.0;
/// …the button left and centred, then 4 before the text (the
/// rest).
pub const TEXT_GAP: Unit = 4.0;
/// The popup's inset around its rows: the
/// tooltip's border.
pub const INSET: [Unit; 4] = tooltip::BORDER;
/// The popup's width. Assumed (its native width, the widest row plus [`INSET`],
/// needs the texts measured).
pub const WIDTH: Unit = 220.0;
/// A disabled entry's text…
const GREY: [u8; 4] = [0xa0, 0xa0, 0xa0, 0xff];
/// …enabled text, and under the pointer (with the button's highlight:
/// enabled and hovered).
const TEXT: [u8; 4] = [0xf0, 0xf0, 0xf0, 0xff];

/// A separator's band (**OURS**: `ImGui::Separator`, a line with an item
/// spacing each side) and its line.
pub const SEPARATOR_H: Unit = 9.0;
const SEPARATOR: Unit = 1.0;
/// The line: the disabled text's grey, half seen (**OURS**).
const SEPARATOR_COLOUR: [u8; 4] = [0xa0, 0xa0, 0xa0, 0x80];

/// The popup's size for `count` rows.
#[must_use]
pub fn popup_size(count: usize) -> [Unit; 2] {
    popup_size_rows(count, ROW_H)
}

/// The popup's size for `count` rows `row_h` tall.
#[must_use]
pub fn popup_size_rows(count: usize, row_h: Unit) -> [Unit; 2] {
    let rows = Unit::from(u16::try_from(count).unwrap_or(u16::MAX));
    let [_, top, _, bottom] = INSET;
    [WIDTH, top + bottom + rows * row_h]
}

/// The open menu.
#[derive(Debug)]
pub struct MenuPopup {
    kind: MenuKind,
    items: Vec<MenuItem>,
    texts: Vec<TextSlot>,
    icons: ImageList,
    owner: FrameId,
    picked: Option<u32>,
    /// The entry button's native side (the owner's class: [`BUTTON`] for the
    /// Skills window's, 24 for the visibility button's menu).
    button: Unit,
    /// The entries a separator line sits above (**OURS**, GWToolbox's
    /// `ImGui::Separator` in its own menus).
    separators: Vec<usize>,
}

impl MenuPopup {
    /// A menu of `items` for `owner`'s button. `_current` (the owner's
    /// value) is not drawn: an entry shows selection art only while hovered,
    /// and is styled by enabled and hovered only.
    #[must_use]
    pub fn new(
        kind: MenuKind,
        owner: FrameId,
        items: Vec<MenuItem>,
        icons: ImageList,
        _current: Option<u32>,
    ) -> Self {
        let texts = items.iter().map(|i| TextSlot::new(i.text)).collect();
        Self {
            kind,
            items,
            texts,
            icons,
            owner,
            picked: None,
            button: BUTTON,
            separators: Vec::new(),
        }
    }

    /// The same menu with a separator line above each of the entries
    /// `above` ([`SEPARATOR_H`] each).
    #[must_use]
    pub fn with_separators(mut self, above: &[usize]) -> Self {
        self.separators = above.to_vec();
        self
    }

    /// The separators above entry `i` (its own included) times their height.
    fn separators_to(&self, i: usize) -> Unit {
        let n = self.separators.iter().filter(|&&s| s <= i).count();
        Unit::from(u16::try_from(n).unwrap_or(u16::MAX)) * SEPARATOR_H
    }

    /// The same menu with entry buttons `side` square. A row is the taller of
    /// the button and the line.
    #[must_use]
    pub const fn with_button(mut self, side: Unit) -> Self {
        self.button = side;
        self
    }

    /// A row's height.
    #[must_use]
    pub const fn row_h(&self) -> Unit {
        self.button.max(ROW_H)
    }

    /// The popup's size.
    #[must_use]
    pub fn size(&self) -> [Unit; 2] {
        let [w, h] = popup_size_rows(self.items.len(), self.row_h());
        [w, h + self.separators_to(usize::MAX)]
    }

    /// Which button.
    #[must_use]
    pub const fn kind(&self) -> MenuKind {
        self.kind
    }

    /// The button it drops from.
    #[must_use]
    pub const fn owner(&self) -> FrameId {
        self.owner
    }

    /// The value picked, once.
    pub fn take_picked(&mut self) -> Option<u32> {
        self.picked.take()
    }

    /// The popup's native width once every entry's text has landed: the
    /// widest entry (`2 + button + 4 + text + 2`) plus the tooltip border's
    /// sides; `None` while a text is pending.
    pub fn native_width(&self, res: &mut Resources, scale: &super::super::UiScale) -> Option<Unit> {
        let mut widest: Unit = 0.0;
        for slot in &self.texts {
            let w = with_entry(slot, res, |rich, slots, generation, res| {
                let req = super::super::text::TextRequest {
                    text: rich,
                    rect: Rect::new(0.0, 0.0, 0.0, 0.0),
                    style: u32::MAX,
                    extra_effects: effect::SOFT_SHADOW,
                    colour: None,
                    flags: super::super::text::LayoutFlags(
                        super::super::text::LayoutFlags::NO_WRAP,
                    ),
                    hovered_anchor: None,
                    slots,
                    frame: self.owner,
                    generation,
                };
                super::super::text::measure(res, &req, scale)[0]
            })?;
            widest = widest.max(2.0 * ROW_MARGIN + self.button + TEXT_GAP + w);
        }
        let [left, _, right, _] = INSET;
        Some(widest + left + right)
    }

    /// Re-sizes the open popup `popup` to its [`Self::native_width`] (the
    /// [`WIDTH`] stand-in until its texts land). Call each frame.
    pub fn fit_width(tree: &mut super::super::Tree, res: &mut Resources, popup: FrameId) {
        let scale = *tree.scale();
        let Some(w) = tree
            .control_mut::<Self>(popup)
            .and_then(|p| p.native_width(res, &scale))
        else {
            return;
        };
        if let Some(r) = tree.rect(popup)
            && (r.w - w).abs() > Unit::EPSILON
        {
            tree.set_popup_width(popup, w);
        }
    }

    /// Entry `i`'s text as drawn, its wire runs filled; `None` while it is
    /// pending.
    pub fn entry_text(&self, i: usize, res: &mut Resources) -> Option<String> {
        with_entry(self.texts.get(i)?, res, |rich, slots, _, _| {
            rich.runs
                .iter()
                .map(|run| match &run.content {
                    RunContent::Text(c) => c.iter().collect(),
                    RunContent::Slot(n) => slots
                        .get(usize::from(*n))
                        .map_or_default(|s| s.literal().to_owned()),
                })
                .collect()
        })
    }

    fn row(&self, r: Rect, i: usize) -> Rect {
        let gaps = self.separators_to(i);
        let i = Unit::from(u16::try_from(i).unwrap_or(u16::MAX));
        let [left, top, right, _] = INSET;
        let h = self.row_h();
        Rect::new(
            r.x + left,
            r.y + top + i * h + gaps,
            (r.w - left - right).max(0.0),
            h,
        )
    }

    fn row_at(&self, r: Rect, p: [Unit; 2]) -> Option<usize> {
        (0..self.items.len()).find(|&i| self.row(r, i).hit(p))
    }
}

/// An entry's runs with the values its wire runs fill (an
/// `(action, name)` entry's name is a slot) and the band
/// generation, for the draw and the measure alike; `None` while pending.
fn with_entry<R>(
    slot: &TextSlot,
    res: &mut Resources,
    f: impl FnOnce(&RichText, &[SlotValue<'_>], u32, &mut Resources) -> R,
) -> Option<R> {
    let (text, generation) = shown(slot, res.strings())?;
    let slots = text.slots();
    Some(f(text.rich(), &slots, generation, res))
}

impl Control for MenuPopup {
    fn kind(&self) -> &'static str {
        "drop_menu"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        // The tooltip's skin, no fill.
        let r = tooltip::draw_box(out, res, view.rect, view.scale, [0xff; 4], None);
        let hot = view.pointer.and_then(|p| self.row_at(r, p));
        for &s in &self.separators {
            let row = self.row(r, s);
            let y = row.y - f32::midpoint(SEPARATOR_H, SEPARATOR);
            let line = Rect::new(row.x + ROW_MARGIN, y, row.w - 2.0 * ROW_MARGIN, SEPARATOR);
            skin::solid(out, line, view.scale, SEPARATOR_COLOUR);
        }
        for (i, (item, slot)) in self.items.iter().zip(&self.texts).enumerate() {
            let row = self.row(r, i);
            // Only the hovered entry gets the highlighted selection art,
            // its rect grown by 2; the current entry gets none.
            if hot == Some(i) {
                const GROW: Unit = 2.0;
                let at = Rect::new(
                    row.x - GROW,
                    row.y - GROW,
                    row.w + 2.0 * GROW,
                    row.h + 2.0 * GROW,
                );
                skin::nine_slice(
                    out,
                    res,
                    SELECTION[0],
                    at,
                    view.scale,
                    [0xff; 4],
                    Blend::Alpha,
                );
            }
            // The button's highlight (its hovered icon cell) and the cream
            // text while enabled and under the pointer.
            let lit = item.enabled && hot == Some(i);
            let side = self.button;
            let icon = Rect::new(row.x + ROW_MARGIN, row.y + (row.h - side) * 0.5, side, side);
            let cell = if lit {
                item.icon.saturating_add(1)
            } else {
                item.icon
            };
            // A zero-side entry button has no icon (the guild menu's).
            if side > 0.0 {
                self.icons.draw(cell, icon, view, out, res);
            }
            let x = icon.x + side + TEXT_GAP;
            let colour = match (item.enabled, lit) {
                (false, _) => GREY,
                (true, true) => LABEL,
                (true, false) => TEXT,
            };
            let style = LineStyle {
                style: u32::MAX,
                effects: effect::SOFT_SHADOW,
                colour,
                flags: super::super::text::LayoutFlags::V_CENTRE,
            };
            let at = Rect::new(x, row.y, (row.x + row.w - ROW_MARGIN - x).max(0.0), row.h);
            with_entry(slot, res, |rich, slots, generation, res| {
                line_slots(rich, slots, generation, at, style, view, out, res);
            });
        }
    }

    /// A release on an enabled row picks it.
    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        let FrameEvent::Press(local) = ev else {
            return None;
        };
        let p = [view.rect.x + local[0], view.rect.y + local[1]];
        let i = self.row_at(view.rect, p)?;
        let item = self.items.get(i).filter(|item| item.enabled)?;
        self.picked = Some(item.value);
        Some(Notify::Activated(view.id))
    }
}

#[cfg(test)]
#[path = "menu_tests.rs"]
mod tests;
