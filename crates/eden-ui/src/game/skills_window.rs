//! The Skills and Attributes window (`K`):
//! a projection of `eden_client::skills_window`'s sheet as a
//! [`SkillsWindowView`].
//!
//! - [`SkillsWindow`]: the Skills window: a floating dialog with form `DeckBuilder`; caption
//!   `(0xca3c, 10, 0x8c2e, 11, name)` + `"  [K]"`
//! - the posse row: the posse roster ([`PosseRoster`], shared with the Inventory)
//! - the gap: a rule ([`parts::Gap`])
//! - the templates button: the templates menu button ([`parts::MenuButton`])
//! - the profession row: the label `0xac81` (style 8, `0xffffeab8`) and the drop list
//!   ([`DropList`])
//! - the attributes group: a bordered box ([`parts::BorderBox`]): the header `0xe189 {avail,
//!   total}` ([`parts::GroupHeader`]) and the attribute rows of form `[Attributes-ListItem]`
//!   ([`parts::ArrowButton`] ×2, [`parts::LevelBox`], the name)
//! - the skills group: the pane toggle ([`parts::Grip`]), the bar and the skill list
//! - the skill list: the text header ("`<name>`'s Skills"), the sort and view mode buttons, and the
//!   bordered view holding the skill groups (header `0xe9b9 {name, count}` + the entries)
//!
//! Layout, top to bottom (the window's size): the posse docked top,
//! 3, the gap (3 + 1 + 4), the profession row (templates at `x = 1`, the label
//! `10` after it, the drop list `5` after the label, filling; centred on the
//! row), the attributes group docked top, 6, then the skills group filling.
//! Inside the skills group: the bar docked at the bottom its native height
//! (eight slots across, at most half the group), the grip centred on the bar's
//! top edge, 2, the list filling above. Inside the list: the view-mode then the
//! sort button stacked from the top-right, the title 4 down at the top-left, 2
//! under the taller of them the bordered view. A group: its 25-unit header,
//! then its entries indented 10. A list-mode entry (26 tall): 1 off the bottom;
//! the icon `h − 2` square 1 from the left; the stat columns 35 wide from 2 off
//! the right (recharge, activation, cost, then the sacrifice / upkeep /
//! overcast one); the name 3 after the icon, 8 from the top.
//!
//! **Eden's**, recorded: the posse cells draw the roster's backgrounds and,
//! over them, a 3D doll scene per agent ([`POSSE_DOLLS`]; the composition
//! root loads each agent it can decode, players only so far, framed on the
//! head); the templates, sort and view buttons open their popup menus
//! ([`menu`]: the client's entries, icons and order; a view pick switches
//! among 84² icons, 44² icons and the list, a sort pick moves the button,
//! a template pick opens its dialog, [`super::templates`]); the profession label is as wide as
//! its measured text ([`SkillsWindow::measure`]), a stand-in width until the string lands.

pub mod card;
pub mod described;
pub mod menu;
pub mod parts;
#[cfg(test)]
mod tests;

use eden_client::skillbar::press::BarKind;
use eden_client::skillbar::{MapKind, SkillId, SkillRow};
use eden_client::skills_window::{GroupKey, text};
use eden_client::ui_forms::{UiForms, locks};
use eden_client::ui_strings::StringKey;
use eden_client::world::AgentId;

use super::hero_window::{HeroWindow, HeroWindowNotify};
use super::inventory::mobile::{About, AboutBox};
use super::inventory::posse::{self, PosseRoster, PosseView};
use super::skillbar::SkillBarUi;
use super::skillbar::slot::{draw_inaccessible, draw_skill_icon};
use super::skin::{self, ImageCell};
use super::strings::TextSlot;
use super::text::{LabelText, LayoutFlags, effect};
use super::widgets::drop_list::{self, DropList, DropListPopup, SELECTION};
use super::widgets::label::Label;
use super::widgets::scroll_view::ScrollView;
use super::widgets::skill_tooltip::{
    STAT_ICONS, STAT_STYLE, SkillTipText, StatType, number, stats_for,
};
use super::widgets::window_frame::{Window, client_border, style};
use super::{
    Blend, Control, DrawList, FrameEvent, FrameId, FrameSpec, FrameView, Nonclient, Notify, Rect,
    Resources, TextSource, Tree, UiScale, Unit,
};
use parts::{
    ARROW_SIDE_MOBILE, ArrowButton, BOX_BORDER, BorderBox, GAP_LINE, GAP_MARGINS, GRIP_SIZE, Gap,
    Grip, GroupHeader, HelpBox, ImageList, LevelBox, MENU_SIZE, MenuButton, STYLE_HEADER,
    VerticalGap, header_h,
};
pub use parts::{LABEL, LEVEL_COLOURS};

/// The window's style: caption, close box, resizable both ways, and the pin
/// ([`style::PIN`]) when pref `0x67` `DialogPinning` is set ([`window_style`]).
pub const WINDOW_STYLE: u32 =
    style::CAPTION | style::BUTTON_AREA | style::resizable([true, true]) | style::PIN;
/// `[GmView-Dialog]`'s `DeckBuilder` key: `272,128 480x640`, lock `b`,
/// at 1024 × 768.
pub const DEFAULT_RECT: Rect = Rect::new(272.0, 128.0, 480.0, 640.0);
/// Its `SizeMin`: `250x500`.
pub const MIN_SIZE: [Unit; 2] = [250.0, 500.0];
/// The design height the default rect is written against (forms file 96337
/// `[UiGame]` `DefSize = 1024, 768`).
const DESIGN_H: Unit = 768.0;
/// Lock `b` as frame anchors.
const ANCHOR: u32 = super::layout::frame_flags::BOTTOM;
/// Its saved placement's key.
const PREF_WINDOW: super::layout::WindowKey = super::layout::WindowKey(0x3c);

/// The window's style, without the pin unless `pinning` (pref
/// `0x67`).
#[must_use]
pub const fn window_style(pinning: bool) -> u32 {
    if pinning {
        WINDOW_STYLE
    } else {
        WINDOW_STYLE & !style::PIN
    }
}

/// The gap under the posse.
const POSSE_GAP: Unit = 3.0;
/// The templates button's x in the row (`left + 1`).
const TEMPLATES_X: Unit = 1.0;
/// The label's x past the templates button (`+ w7 + 10`).
const TEMPLATES_GAP: Unit = 10.0;
/// The drop list's x past the label (`+ label.w + 5`).
const LABEL_GAP: Unit = 5.0;
/// The profession label's width until its string has landed and measured
/// ([`SkillsWindow::measure`]; the client places it at its native size).
/// A placeholder for the first frames only.
const LABEL_W: Unit = 86.0;
/// The drop list's height: the bar art's (134713 is 128 × 32), as the
/// character-select form's drop lists are sized. Assumed to be the native
/// height. At 24 the text rect (`DROP_BAR_BORDER`'s 11 + 9) was 4 high and
/// clipped the text.
const DROP_H: Unit = super::screens::char_select::DROP_LIST_H;
/// The posse dolls' scenes: cell `i` draws viewport `POSSE_DOLLS + i`
/// (`posse::doll_viewport`; the frame code `0x1d` in the high byte, Eden's
/// numbering).
pub const POSSE_DOLLS: super::ViewportId = super::ViewportId(0x1d00);
/// The gap under the attributes group.
const GROUP_GAP: Unit = 6.0;
/// Forms file 96337 `[Attributes-ListItem]` `DefSize = 200, 16`: the row pitch.
const ATTR_ROW_H: Unit = 16.0;
/// `[Attributes-ListItem]` `BtnDec = 0, 0, 25, 16, lt`.
const BTN_DEC: Rect = Rect::new(0.0, 0.0, 25.0, 16.0);
/// `[Attributes-ListItem]` `BtnInc = 33, 0, 25, 16, lt`.
const BTN_INC: Rect = Rect::new(33.0, 0.0, 25.0, 16.0);
/// `[Attributes-ListItem]` `Level = 66, 1, 28, 14, lt`.
const LEVEL: Rect = Rect::new(66.0, 1.0, 28.0, 14.0);
/// `[Attributes-ListItem]` `Name = 99, 1, 101, 16, ltr`: from 99 to the
/// right edge.
const NAME_X: Unit = 99.0;
/// `[Attributes-ListItem]` `Name`'s top.
const NAME_Y: Unit = 1.0;
/// The mobile page's attribute column: this share of the page's width…
const MOBILE_COLUMN: f32 = 1.0 / 3.0;
/// …at least this wide, with this much free right of it.
const MOBILE_COLUMN_MIN: Unit = 50.0;
const MOBILE_COLUMN_GAP: Unit = 8.0;
/// Between the mobile page's profession row and its attributes.
const MOBILE_ROW_GAP: Unit = 4.0;
/// The mobile page's description takes this share of the height, with this
/// much free above it.
const MOBILE_ABOUT: f32 = 0.25;
const MOBILE_ABOUT_GAP: Unit = 6.0;
/// The mobile attribute row's form.
const MOBILE_ROW_FORM: &str = "Attributes-ListItem-Mobile";

/// The mobile page's posse's width and its attribute column's right end, in
/// a page `w` by `h`.
fn mobile_column(w: Unit, h: Unit) -> [Unit; 2] {
    let posse = posse::column_width(h);
    let column = (w * MOBILE_COLUMN).max(MOBILE_COLUMN_MIN);
    let start = posse + 2.0 * POSSE_GAP + VerticalGap::WIDTH;
    [posse, start + column]
}

/// An attribute row's places: the name runs on to the right edge.
#[derive(Clone, Copy, Debug, PartialEq)]
struct AttributeRow {
    height: Unit,
    dec: Rect,
    inc: Rect,
    level: Rect,
    name: Rect,
}

/// The desktop's row.
const DESKTOP_ROW: AttributeRow = AttributeRow {
    height: ATTR_ROW_H,
    dec: BTN_DEC,
    inc: BTN_INC,
    level: LEVEL,
    name: Rect::new(NAME_X, NAME_Y, 0.0, ATTR_ROW_H),
};

impl AttributeRow {
    /// The mobile row of the forms file.
    fn mobile(forms: &UiForms) -> Option<Self> {
        let form = forms.form(MOBILE_ROW_FORM)?;
        let height = Unit::from(form.def_size[1]);
        let at = |name| {
            let c = form.control(name)?;
            let [left, top] = c.pos.map(Unit::from);
            let [width, tall] = c.size.map(Unit::from);
            let middle = if c.locks & locks::V_CENTRE == 0 {
                0.0
            } else {
                (height - tall) * 0.5
            };
            Some(Rect::new(left, middle + top, width, tall))
        };
        Some(Self {
            height,
            dec: at("BtnDec")?,
            inc: at("BtnInc")?,
            level: at("Level")?,
            name: at("Name")?,
        })
    }
}

/// What only the mobile page has.
#[derive(Debug)]
struct MobileParts {
    /// The Hero window's parts; the skills are its first tab's page.
    hero: HeroWindow,
    /// The line right of the posse.
    gap: FrameId,
    /// The attributes' scroll view.
    rows: FrameId,
    /// The description of the last skill looked at, under the list.
    about: AboutBox,
    row: AttributeRow,
}

/// The gap over the bar.
const BAR_GAP: Unit = 2.0;
/// The gap before the title.
pub(crate) const TITLE_TOP: Unit = 4.0;
/// The title's text style: 8, in its own colour (the labels' cream), with no border.
/// Its height is that style's line (the frame's default text height,
/// `char_select::text_height`).
const TITLE_STYLE: u32 = 8;
/// The gap under the menu buttons, over the bordered view.
pub(crate) const HEADER_GAP: Unit = 2.0;
/// A list group's entries are indented this far from the left.
pub(crate) const GROUP_INDENT: Unit = 10.0;
/// The status text's colour, "(Known)" grey beside the white names.
const STATUS_COLOUR: [u8; 4] = [0xa0, 0xa0, 0xa0, 0xff];
/// A list row's height (list mode).
pub const ENTRY_H: Unit = 26.0;
/// A small icon's side.
const ENTRY_ICON_SMALL: Unit = 44.0;
/// A large icon's side.
const ENTRY_ICON_LARGE: Unit = 84.0;
/// The width of a list row's stat column (a missing one still takes its width).
const STAT_W: Unit = 35.0;
/// The skill stat's icon: 16 × 16 cells in 128 × 32, at its native size.
const STAT_ICON: Unit = 16.0;
/// The stat value sits this far under the column's top, 2 below the column's centre.
const STAT_TEXT_TOP: Unit = 4.0;
/// The list row's bottom trim.
const ENTRY_TRIM_BOTTOM: Unit = 1.0;
/// The gap before the icon.
const ENTRY_ICON_LEFT: Unit = 1.0;
/// The icon's side is the row's height less this; left, vertically centred.
const ENTRY_ICON_INSET: Unit = 2.0;
/// The gap right of the stat columns.
const ENTRY_STATS_RIGHT: Unit = 2.0;
/// The gap before the name.
const NAME_LEFT: Unit = 3.0;
/// The gap right of the name.
const NAME_RIGHT: Unit = 5.0;
/// Room for the scroll bar right of the rows: the bar's width and its gap
/// (`scroll_bar::BAR_WIDTH` + `scroll_bar::CONTENT_GAP`).
const SCROLL_ROOM: Unit =
    super::widgets::scroll_bar::BAR_WIDTH + super::widgets::scroll_bar::CONTENT_GAP;
/// The list's scroll increment.
const LIST_INCREMENT: i32 = 0x40;
/// An entry's name colour: elite (`flags & 4`, `0xffe6b932`).
const NAME_ELITE: [u8; 4] = [0xe6, 0xb9, 0x32, 0xff];
/// An entry's name colour with flag `0x2000000` (`0xffb932e6`).
const NAME_FLAGGED: [u8; 4] = [0xb9, 0x32, 0xe6, 0xff];
/// An entry's name colour otherwise: text style 0's own (`0xfff0f0f0`); only the flag
/// `0x2000000` and elite skills take another.
const NAME_PLAIN: [u8; 4] = [0xf0, 0xf0, 0xf0, 0xff];
/// Skill flag the name draws purple for (`0x2000000`).
const FLAG_PURPLE: u32 = 0x200_0000;
/// The name sits this far under the row's top, at its own size.
const NAME_TOP: Unit = 8.0;
/// The skill name's text style; its
/// height is that style's line (`char_select::text_height`).
const NAME_STYLE: u32 = 0;

/// The menu buttons' backgrounds (path `0x7d9d 0x0104`): 24² cells in 64², in the order
/// disabled 0 / pushed 2 / up 1.
pub(crate) const MENU_BACKGROUND: (ImageList, [u32; 3]) = (
    ImageList {
        file: 293_022,
        cell: [24, 24],
        sheet: [64, 64],
    },
    [0, 2, 1],
);
/// The skill list's menu icons (path `0x3fa3 0x0104`): 24² cells in
/// 256 × 128, 36.
pub(crate) const MENU_ICONS: ImageList = ImageList {
    file: 277_156,
    cell: [24, 24],
    sheet: [256, 128],
};
/// The templates button's backgrounds (path `0x1268 0x0104`): 24² in 64 ×
/// 32, two cells: pushed ([`parts::MenuButton`]) is cell 1 and idle is cell 0,
/// enabled or not — disabled 0 / pushed 1 / up 0.
pub(crate) const TEMPLATES_BACKGROUND: (ImageList, [u32; 3]) = (
    ImageList {
        file: 265_577,
        cell: [24, 24],
        sheet: [64, 32],
    },
    [0, 1, 0],
);
/// The templates button's icons (path `0x126a 0x0104`): 24² in 128 × 64.
pub(crate) const TEMPLATES_ICONS: ImageList = ImageList {
    file: 265_579,
    cell: [24, 24],
    sheet: [128, 64],
};
/// The templates button's idle icon (the blue disk); pushed draws cell 1.
pub(crate) const TEMPLATES_ICON: u32 = 0;
/// The sort button's icon for "by attribute" (the striped bars): method 0's
/// icon id 5 → cell 18 (`menu::menu_icon_cell`).
const SORT_ICON_ATTRIBUTE: u32 = 18;

/// Skill-list view mode: the entries' size query (`0x38`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ViewMode {
    /// 0: 84 × 84 icons in a grid.
    LargeIcons,
    /// 1: 44 × 44 icons in a grid.
    SmallIcons,
    /// 2: one row per skill, 26 tall, with the stats. The default: pref
    /// `0x12`'s.
    #[default]
    List,
}

impl ViewMode {
    /// The view button's icon: icon id `12 + mode`, its cell in `MENU_ICONS` (4, 2, 0).
    #[must_use]
    #[allow(
        clippy::arithmetic_side_effects,
        reason = "a small icon id base plus the mode"
    )]
    pub const fn icon(self) -> u32 {
        match menu::menu_icon_cell(menu::VIEW_ICON_BASE + self.wire()) {
            Some(cell) => cell,
            None => 0,
        }
    }

    /// The skill-list view mode value.
    #[must_use]
    pub const fn wire(self) -> u32 {
        match self {
            Self::LargeIcons => 0,
            Self::SmallIcons => 1,
            Self::List => 2,
        }
    }

    /// The mode for a skill-list view mode value (`None` past 2; 3 is a
    /// 0 × 0 mode the menu does not offer).
    #[must_use]
    pub const fn from_wire(v: u32) -> Option<Self> {
        match v {
            0 => Some(Self::LargeIcons),
            1 => Some(Self::SmallIcons),
            2 => Some(Self::List),
            _ => None,
        }
    }

    /// A grid entry's side, `None` for the
    /// list.
    #[must_use]
    pub const fn grid_side(self) -> Option<Unit> {
        match self {
            Self::LargeIcons => Some(ENTRY_ICON_LARGE),
            Self::SmallIcons => Some(ENTRY_ICON_SMALL),
            Self::List => None,
        }
    }
}

/// The sort button's icon for `method` (skill-list sort method).
#[must_use]
pub fn sort_icon(method: u32) -> u32 {
    usize::try_from(method)
        .ok()
        .and_then(|m| menu::SORT_ICONS.get(m).copied())
        .and_then(menu::menu_icon_cell)
        .unwrap_or(SORT_ICON_ATTRIBUTE)
}

/// One attribute row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AttributeView {
    /// Attribute id (the host's key).
    pub attribute: u8,
    /// The attribute's name string.
    pub name: u32,
    /// The bought rank.
    pub level: u32,
    /// The rank in effect (the box shows it).
    pub effective: u32,
    /// The raise: its cost and whether it is enabled; `None` hides it.
    pub inc: Option<(u32, bool)>,
    /// The lowering's refund; `None` hides it.
    pub dec: Option<u32>,
}

/// One skill entry.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SkillView {
    /// The skill.
    pub skill: SkillId,
    /// Its row (name, flags, costs, icon).
    pub row: SkillRow,
    /// The skill's energy cost.
    pub energy: u32,
    /// Its icon file.
    pub icon: Option<u32>,
    /// It is not accessible here: the lock covers its icon.
    pub locked: bool,
}

impl SkillView {
    /// Its icon in `rect`, under the lock when it has one.
    pub fn draw_icon(&self, rect: Rect, out: &mut DrawList, res: &mut Resources, scale: &UiScale) {
        let cell = u32::from(self.row.is_elite());
        draw_skill_icon(self.icon, cell, rect, [0xff; 4], out, res, scale);
        if self.locked {
            draw_inaccessible(rect, out, res, scale);
        }
    }
}

/// One list group.
#[derive(Clone, Debug, PartialEq)]
pub struct GroupView {
    /// The grouping (the open state's key).
    pub key: GroupKey,
    /// The coded text `(0xe9b9, 10, name, 1, count)`.
    pub heading: StringKey,
    /// The group is open.
    pub open: bool,
    /// The entries, in the host's order.
    pub skills: Vec<SkillView>,
}

/// What the window shows.
#[derive(Clone, Debug, PartialEq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent parts shown or not"
)]
pub struct SkillsWindowView {
    /// The caption (`0x8c2e`, or `0xca3c` with the agent's name).
    pub title: StringKey,
    /// The posse row.
    pub posse: PosseView,
    /// The drop list's entries and the chosen one.
    pub professions: Vec<StringKey>,
    /// The chosen entry.
    pub profession: usize,
    /// The drop list takes clicks (the instance type is 0 and more than
    /// one entry).
    pub profession_enabled: bool,
    /// The attributes header (`0xe189 {avail, total}`).
    pub points: StringKey,
    /// Pref `0xb`: the attribute list is shown.
    pub attributes_open: bool,
    /// The attribute rows.
    pub attributes: Vec<AttributeView>,
    /// The skill list's title (`0xac80 {name}`).
    pub skills_title: StringKey,
    /// The view mode.
    pub view_mode: ViewMode,
    /// Skill-list sort method (the sort button's icon, the menu's mark).
    pub sort_method: u32,
    /// A sealed mission's pool button: whether the whole pool is listed.
    /// `None`: another mission, no button.
    pub sealed: Option<bool>,
    /// The map (the templates menu's outpost-only entry).
    pub mission_map: Option<u32>,
    /// The skill list.
    pub groups: Vec<GroupView>,
    /// Pref `0xc`: the list and the bar are shown; clear, the described bar instead.
    pub skills_open: bool,
    /// The described bar's eight rows ([`described::DescribedBar`]).
    pub described: Vec<described::DescribedSlot>,
    /// A costume mission: only the skills group is shown.
    pub costume_mission: bool,
    /// The help over the bar (skills cannot be equipped here).
    pub bar_help: Option<u32>,
    /// The help in place of the list (it is empty).
    pub list_help: Option<u32>,
}

/// One list entry: list mode draws the hover selection, the icon, the name and the stat
/// columns; small-icon mode the icon. A press picks the skill up.
#[derive(Debug)]
pub struct SkillEntry {
    skill: SkillView,
    name: TextSlot,
    mode: ViewMode,
    /// The list's selection (a selecting list's, e.g. the unlock page's;
    /// the Skills window's entries are never selected).
    selected: bool,
    /// The list-mode status text in place of the stat columns
    /// ("(Unlocked)", "(Known)").
    status: Option<TextSlot>,
}

/// A name and the tag after it.
const NAME_TAG: u32 = 0x7afd;

impl SkillEntry {
    /// An entry for `skill` in `mode`, not selected.
    #[must_use]
    pub fn new(skill: SkillView, mode: ViewMode) -> Self {
        Self {
            skill,
            name: TextSlot::new(StringKey::Id(skill.row.name)),
            mode,
            selected: false,
            status: None,
        }
    }

    /// The status text shown (a probe for tests).
    #[must_use]
    pub fn status(&self) -> Option<StringKey> {
        self.status.as_ref().map(TextSlot::key)
    }

    /// The status text (`None`: the stat columns).
    pub fn set_status(&mut self, status: Option<StringKey>) {
        if self.status.as_ref().map(TextSlot::key) != status {
            self.status = status.map(TextSlot::new);
        }
    }

    /// A tag after the name ("(Unlocked)"), or none.
    pub fn set_name_tag(&mut self, tag: Option<u32>) {
        let name = self.skill.row.name;
        let key = tag
            .and_then(|t| StringKey::nested(NAME_TAG, &[name, t]))
            .unwrap_or(StringKey::Id(name));
        if self.name.key() != key {
            self.name = TextSlot::new(key);
        }
    }

    /// Selects or deselects it.
    pub fn set_selected(&mut self, on: bool) {
        self.selected = on;
    }

    /// Its skill.
    #[must_use]
    pub const fn skill(&self) -> SkillId {
        self.skill.skill
    }

    #[allow(
        clippy::too_many_lines,
        clippy::arithmetic_side_effects,
        reason = "one list draw; `u32::MAX − k` band keys for a handful of stats"
    )]
    fn draw_list(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let r = view.rect;
        let body = Rect::new(r.x, r.y, r.w, (r.h - ENTRY_TRIM_BOTTOM).max(0.0));
        if self.selected {
            // The selected row: the selection art (`selection_art`, the
            // guild page's rows; assumed for this list).
            if let Some(art) = super::widgets::drop_list::selection_art(true, view.hovered) {
                const GROW: Unit = 2.0;
                skin::nine_slice(
                    out,
                    res,
                    art,
                    Rect::new(
                        body.x - GROW,
                        body.y - GROW,
                        body.w + 2.0 * GROW,
                        body.h + 2.0 * GROW,
                    ),
                    view.scale,
                    [0xff; 4],
                    Blend::Alpha,
                );
            }
        } else if view.hovered {
            // Hovered: the highlighted selection template (122679) over the
            // frame's rect grown by 2.
            const GROW: Unit = 2.0;
            skin::nine_slice(
                out,
                res,
                SELECTION[0],
                Rect::new(
                    body.x - GROW,
                    body.y - GROW,
                    body.w + 2.0 * GROW,
                    body.h + 2.0 * GROW,
                ),
                view.scale,
                [0xff; 4],
                Blend::Alpha,
            );
        }
        let side = (body.h - ENTRY_ICON_INSET).max(0.0);
        let icon = Rect::new(
            body.x + ENTRY_ICON_LEFT,
            body.y + (body.h - side) * 0.5,
            side,
            side,
        );
        self.skill.draw_icon(icon, out, res, view.scale);
        // The stat columns, right to left, each 35 wide; or the
        // status text there, in the name's style, right-aligned in two columns
        // (placement assumed).
        let stats = if self.status.is_some() {
            Vec::new()
        } else {
            stats_for(&self.skill.row, self.skill.energy)
        };
        let mut right = body.right() - ENTRY_STATS_RIGHT;
        if let Some((status, generation)) = self
            .status
            .as_ref()
            .and_then(|slot| super::strings::shown(slot, res.strings()))
        {
            let col = Rect::new(right - 2.0 * STAT_W, body.y, 2.0 * STAT_W, body.h);
            right = col.x;
            parts::line(
                status.rich(),
                generation,
                Rect::new(
                    col.x,
                    col.y + STAT_TEXT_TOP,
                    col.w,
                    (col.h - STAT_TEXT_TOP).max(0.0),
                ),
                NAME_STYLE,
                effect::SHADOW,
                STATUS_COLOUR,
                LayoutFlags::RIGHT | LayoutFlags::V_CENTRE,
                view,
                out,
                res,
            );
        }
        let columns: [&[StatType]; 4] = [
            &[StatType::Recharge],
            &[StatType::Activation],
            &[StatType::Energy, StatType::Adrenaline],
            &[StatType::Sacrifice, StatType::Upkeep, StatType::Overcast],
        ];
        for (k, kinds) in (0u32..).zip(columns) {
            if self.status.is_some() {
                break;
            }
            let stat = stats.iter().find(|s| kinds.contains(&s.kind));
            if k == 3 && stat.is_none() {
                break;
            }
            let col = Rect::new(right - STAT_W, body.y, STAT_W, body.h);
            right -= STAT_W;
            let Some(stat) = stat else {
                continue;
            };
            let at = Rect::new(
                col.right() - STAT_ICON,
                col.y + (col.h - STAT_ICON) * 0.5,
                STAT_ICON,
                STAT_ICON,
            );
            let cell = ImageCell {
                index: stat.kind.icon_cell(),
                cell: [16, 16],
                sheet: [128, 32],
            };
            skin::image(
                out,
                res,
                STAT_ICONS,
                Some(cell),
                at,
                view.scale,
                [0xff; 4],
                Blend::Alpha,
            );
            parts::line(
                &stat.value,
                u32::MAX - k,
                Rect::new(
                    col.x,
                    col.y + STAT_TEXT_TOP,
                    (at.x - col.x).max(0.0),
                    (col.h - STAT_TEXT_TOP).max(0.0),
                ),
                STAT_STYLE,
                effect::SHADOW,
                [0xff; 4],
                LayoutFlags::RIGHT | LayoutFlags::V_CENTRE,
                view,
                out,
                res,
            );
        }
        let Some((name, generation)) = super::strings::shown(&self.name, res.strings()) else {
            return;
        };
        let x = icon.right() + NAME_LEFT;
        // The flag `0x2000000` wins over elite.
        let colour = if self.skill.row.flags & FLAG_PURPLE != 0 {
            NAME_FLAGGED
        } else if self.skill.row.is_elite() {
            NAME_ELITE
        } else {
            NAME_PLAIN
        };
        parts::line(
            name.rich(),
            generation,
            Rect::new(
                x,
                body.y + NAME_TOP,
                (right - NAME_RIGHT - x).max(0.0),
                super::screens::char_select::text_height(NAME_STYLE, view.scale),
            ),
            NAME_STYLE,
            effect::SHADOW,
            colour,
            0,
            view,
            out,
            res,
        );
    }
}

impl Control for SkillEntry {
    fn kind(&self) -> &'static str {
        "skill_entry"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        match self.mode {
            ViewMode::List => self.draw_list(view, out, res),
            ViewMode::SmallIcons | ViewMode::LargeIcons => {
                let r = view.rect;
                let icon = Rect::new(r.x + 1.0, r.y + 1.0, r.w - 2.0, r.h - 2.0);
                self.skill.draw_icon(icon, out, res, view.scale);
            }
        }
    }

    /// The left press starts the carry at once, no release needed.
    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        matches!(ev, FrameEvent::Press(_)).then_some(Notify::Activated(view.id))
    }
}

/// What a notify meant to the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkillsWindowNotify {
    /// The close box.
    Closed,
    /// The attributes header: toggle pref `0xb`.
    ToggleAttributes,
    /// An attribute's raise button.
    Raise(u8),
    /// An attribute's lowering button.
    Lower(u8),
    /// A list entry pressed: pick its skill up.
    Pick(SkillId),
    /// A slot of the window's bar.
    Slot(u8),
    /// A posse portrait: whose build the window shows.
    Posse(u32),
    /// The drop list chose entry `n`.
    Profession(usize),
    /// A list group's header.
    ToggleGroup(GroupKey),
    /// The view menu picked a mode (the view mode set).
    ViewPicked(ViewMode),
    /// The sort menu picked a skill-list sort method (the sort method set).
    SortPicked(u32),
    /// The pool menu picked the whole pool, or only what can be equipped.
    SealedPicked(bool),
    /// The templates menu picked entry value `0..4` (a template dialog,
    /// [`menu::TEMPLATE_MESSAGES`]).
    TemplatePicked(u32),
    /// The pane toggle.
    PaneToggle,
    /// The window's own (the drop list opened or closed).
    Consumed,
    /// Not the window's.
    Pass(Notify),
}

/// One attribute row's frames.
#[derive(Debug)]
struct AttributeFrames {
    attribute: u8,
    dec: FrameId,
    inc: FrameId,
    level: FrameId,
    name: FrameId,
}

/// A list row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ListRow {
    Group(GroupKey),
    Skill(SkillId),
}

/// The open window.
#[derive(Debug)]
pub struct SkillsWindow {
    /// The window.
    pub window: FrameId,
    posse: PosseRoster,
    gap: FrameId,
    templates: FrameId,
    label: FrameId,
    profession: FrameId,
    attributes_box: FrameId,
    header: FrameId,
    attributes: Vec<AttributeFrames>,
    skills_title: FrameId,
    sort: FrameId,
    /// A sealed mission's pool button, left of the sort button.
    pub sealed: FrameId,
    view_button: FrameId,
    list_box: FrameId,
    list: FrameId,
    rows: Vec<(FrameId, ListRow)>,
    /// The help over the bar, and the one in place of the list.
    helps: [FrameId; 2],
    /// The window's own bar.
    pub bar: SkillBarUi,
    grip: FrameId,
    /// The view over the described bar, and the bar.
    described_view: FrameId,
    described: FrameId,
    shown: Option<SkillsWindowView>,
    /// The profession label's measured width ([`Self::measure`]).
    label_w: Option<Unit>,
    /// The mobile page's own parts; `None`: the desktop's window.
    mobile: Option<MobileParts>,
    /// What the last [`SkillsWindow::layout`] was for ([`Placed`]).
    placed: Option<Placed>,
}

/// What a layout depends on from outside the window: its rect and inset,
/// and the scale (the text heights). [`SkillsWindow::follow`] lays the
/// window out again only when one of them changed.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Placed {
    rect: Rect,
    inset: [Unit; 4],
    scale: UiScale,
}

impl Placed {
    fn of(tree: &Tree, window: FrameId) -> Option<Self> {
        Some(Self {
            rect: tree.rect(window)?,
            inset: tree.content_inset(window),
            scale: *tree.scale(),
        })
    }
}

/// A label frame: `(style, effects)`.
fn label(
    tree: &mut Tree,
    parent: FrameId,
    key: StringKey,
    (style, effects): (u32, u32),
    colour: [u8; 4],
) -> FrameId {
    let id = tree.add(
        parent,
        FrameSpec::new(
            Rect::default(),
            Box::new(
                Label::new(
                    LabelText::Client(TextSlot::new(key)),
                    TextSource::Runtime,
                    style,
                    effects,
                    LayoutFlags(LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP),
                )
                .with_colour(colour),
            ),
        ),
    );
    tree.set_mouse_enabled(id, false);
    id
}

impl SkillsWindow {
    /// Opens the window for `agent` at its default place (lock `b`: the
    /// bottom edge keeps its distance), `pinning` = pref `0x67`.
    #[allow(clippy::too_many_lines, reason = "one window build, child by child")]
    pub fn open(tree: &mut Tree, agent: AgentId, map: MapKind, pinning: bool) -> Self {
        let root = tree.root();
        let screen = tree.scale().screen;
        let h = DEFAULT_RECT.h.min(screen[1]);
        // Lock `b`: x centre-relative, the bottom gap kept (the form's position).
        let mut rect = super::layout::dialog_default(
            DEFAULT_RECT,
            ANCHOR,
            [super::layout::DIALOG_DESIGN[0], DESIGN_H],
            screen,
            [DEFAULT_RECT.w, h],
        );
        rect.y = rect.y.max(0.0);
        let style = window_style(pinning);
        let mut spec = FrameSpec::new(
            rect,
            Box::new(Window::new(
                LabelText::client(text::TITLE),
                TextSource::Runtime,
                style,
                [0; 4],
            )),
        );
        spec.nonclient = Some(Nonclient::new(
            Rect::new(0.0, 0.0, 0.0, client_border(style)[1]),
            super::window_styles::WindowKind::Dialog(0x1d),
            // The mobile menu gives the page its size.
            if tree.is_mobile() { [0.0; 2] } else { MIN_SIZE },
        ));
        let window = tree.add(root, spec);
        tree.set_identity(window, Some(0x1d), Some("DeckBuilder"));
        tree.anchor_window(window, PREF_WINDOW, ANCHOR);
        let zero = Rect::default();
        let hero = tree.is_mobile().then(|| HeroWindow::open_in(tree, window));
        let add = |tree: &mut Tree, control: Box<dyn Control>| {
            tree.add(window, FrameSpec::new(zero, control))
        };
        // The skills group stands in its tab's page on the mobile page.
        let group = hero
            .as_ref()
            .and_then(HeroWindow::skills_body)
            .unwrap_or(window);
        let add_to_group = |tree: &mut Tree, control: Box<dyn Control>| {
            tree.add(group, FrameSpec::new(zero, control))
        };
        let posse = PosseRoster::open(tree, window);
        posse.set_dolls(tree, Some(POSSE_DOLLS));
        let gap = add(tree, Box::new(Gap));
        tree.set_mouse_enabled(gap, false);
        let templates = add(
            tree,
            Box::new(MenuButton {
                background: TEMPLATES_BACKGROUND,
                icons: TEMPLATES_ICONS,
                icon: TEMPLATES_ICON,
                open: false,
            }),
        );
        let label_frame = label(
            tree,
            window,
            StringKey::Id(text::PROFESSION_LABEL),
            (STYLE_HEADER, effect::SHADOW),
            LABEL,
        );
        let profession = add(
            tree,
            Box::new(DropList::new(
                Vec::<LabelText>::new(),
                TextSource::Runtime,
                0,
            )),
        );
        let attributes_box = add(tree, Box::new(BorderBox));
        tree.set_mouse_enabled(attributes_box, false);
        let header = add(
            tree,
            Box::new(GroupHeader {
                name: LabelText::client(text::NO_AGENT),
                open: true,
                fixed: false,
            }),
        );
        // The title: style 8 in its own colour (the labels' cream);
        // the extra shadow is Eden's (assumed).
        let skills_title = label(
            tree,
            group,
            StringKey::Id(text::NO_AGENT),
            (STYLE_HEADER, effect::SHADOW),
            LABEL,
        );
        let [sealed, sort, view_button] = [
            menu::sealed_icon(false),
            SORT_ICON_ATTRIBUTE,
            ViewMode::List.icon(),
        ]
        .map(|icon| {
            add_to_group(
                tree,
                Box::new(MenuButton {
                    background: MENU_BACKGROUND,
                    icons: MENU_ICONS,
                    icon,
                    open: false,
                }),
            )
        });
        let list_box = add_to_group(tree, Box::new(BorderBox));
        tree.set_mouse_enabled(list_box, false);
        let mut scroll = ScrollView::new(0.0);
        scroll.set_increment(LIST_INCREMENT);
        let list = add_to_group(tree, Box::new(scroll));
        let bar = SkillBarUi::open(tree, group, zero, BarKind::SkillsWindow, map, agent);
        let grip = add_to_group(tree, Box::<Grip>::default());
        let helps = [text::NOT_IN_OUTPOST, text::EMPTY_LIST].map(|key| {
            let id = add_to_group(tree, Box::new(HelpBox::new(key)));
            tree.set_visible(id, false);
            id
        });
        let mut described_scroll = ScrollView::new(0.0);
        described_scroll.set_increment(LIST_INCREMENT);
        let described_view = add_to_group(tree, Box::new(described_scroll));
        let described = tree.add(
            described_view,
            FrameSpec::new(zero, Box::<described::DescribedBar>::default()),
        );
        tree.set_mouse_enabled(described, false);
        tree.set_visible(described_view, false);
        let mobile = hero.map(|hero| {
            // The page has no width of its own: it takes the menu's full one.
            tree.set_default_size(window, [0.0; 2]);
            let line = add(tree, Box::new(VerticalGap));
            tree.set_mouse_enabled(line, false);
            for id in [gap, templates] {
                tree.set_visible(id, false);
            }
            let rows = add(tree, Box::new(ScrollView::new(0.0)));
            MobileParts {
                hero,
                gap: line,
                rows,
                about: AboutBox::open(tree, group),
                row: DESKTOP_ROW,
            }
        });
        let mut out = Self {
            window,
            posse,
            gap,
            templates,
            label: label_frame,
            profession,
            attributes_box,
            header,
            attributes: Vec::new(),
            skills_title,
            sort,
            sealed,
            view_button,
            list_box,
            list,
            rows: Vec::new(),
            helps,
            bar,
            grip,
            described_view,
            described,
            shown: None,
            label_w: None,
            mobile,
            placed: None,
        };
        out.layout(tree);
        out
    }

    /// Whether this is the mobile page.
    #[must_use]
    pub const fn is_mobile(&self) -> bool {
        self.mobile.is_some()
    }

    /// The Hero window's parts of the mobile page.
    pub fn hero(&mut self) -> Option<&mut HeroWindow> {
        Some(&mut self.mobile.as_mut()?.hero)
    }

    /// The mobile page's Titles page (`HeroWindow::titles_body`).
    #[must_use]
    pub fn titles_body(&self) -> Option<FrameId> {
        self.mobile.as_ref()?.hero.titles_body()
    }

    /// The mobile page's tabs at their labels' widths.
    pub fn layout_tabs(&self, tree: &mut Tree, res: &mut Resources) {
        if let (Some(m), Some(page)) = (self.mobile.as_ref(), self.tab_page(tree)) {
            m.hero.layout_page(tree, page, Some(res));
        }
    }

    /// Where the mobile page's tabs and their pages stand.
    fn tab_page(&self, tree: &Tree) -> Option<Rect> {
        let frame = tree.rect(self.window)?;
        let [left, top, right, bottom] = tree.content_inset(self.window);
        let w = (frame.w - left - right).max(0.0);
        let h = (frame.h - top - bottom).max(0.0);
        let x = mobile_column(w, h)[1] + MOBILE_COLUMN_GAP;
        Some(Rect::new(left + x, top, (w - x).max(0.0), h))
    }

    /// The mobile page's attribute rows as the forms file has them.
    pub fn set_row_form(&mut self, tree: &mut Tree, forms: &UiForms) {
        if let (Some(m), Some(row)) = (self.mobile.as_mut(), AttributeRow::mobile(forms))
            && m.row != row
        {
            m.row = row;
            self.layout(tree);
        }
    }

    /// Where the mobile page describes a skill, in the skills' page.
    fn about_rect(&self, tree: &Tree) -> Option<Rect> {
        let page = tree.rect(self.mobile.as_ref()?.hero.skills_body()?)?;
        let h = page.h * MOBILE_ABOUT;
        Some(Rect::new(0.0, page.h - h, page.w, h))
    }

    /// The width of `skill`'s texts on the mobile page; `None` on the
    /// desktop.
    pub fn about_width(&mut self, tree: &Tree, skill: SkillId) -> Option<Unit> {
        let rect = self.about_rect(tree)?;
        let parts = self.mobile.as_mut()?;
        Some(parts.about.text_width(skill.0, rect.w))
    }

    /// Describes a skill on the mobile page.
    pub fn show_about(&mut self, tree: &mut Tree, text: SkillTipText) {
        let Some(rect) = self.about_rect(tree) else {
            return;
        };
        let Some(parts) = self.mobile.as_mut() else {
            return;
        };
        let first = !parts.about.shown(tree);
        parts.about.show(tree, About::Skill(text), rect);
        if first {
            // The skills make room for it.
            self.layout(tree);
        }
    }

    /// The profession label's native size (`0xac81` in style 8 with effects
    /// `0x10`): it is as wide as its text, so the drop list
    /// starts `5` after it. Re-lays the window out when the width changes (the
    /// string landing, a scale or language change).
    #[allow(clippy::float_cmp, reason = "a re-layout on any height change")]
    pub fn measure(&mut self, tree: &mut Tree, res: &mut Resources) {
        let scale = *tree.scale();
        let m = super::measure::Measure::line(STYLE_HEADER).effects(effect::SHADOW);
        let w = super::measure::string_size(res, &scale, text::PROFESSION_LABEL, m)
            .map(|s| s[0])
            .filter(|&w| w > 0.0);
        if w != self.label_w {
            self.label_w = w;
            self.layout(tree);
        }
        // The described bar's rows, as tall as their texts once they land.
        if tree.visible(self.described_view)
            && let Some(r) = tree.rect(self.described)
        {
            let measured = tree
                .control_mut::<described::DescribedBar>(self.described)
                .map(|d| d.measure(res, &scale, r.w));
            if let Some((h, changed)) = measured
                && (changed || h != r.h)
            {
                tree.set_rect(self.described, Rect::new(r.x, r.y, r.w, h));
                if let Some(v) = tree.control_mut::<ScrollView>(self.described_view) {
                    v.set_content_height(h);
                }
            }
        }
        // An open menu takes its native width once its texts land; its
        // button draws pushed while it is open.
        for owner in self.menu_buttons() {
            let popup = tree.popup_of(owner);
            if let Some(popup) = popup {
                menu::MenuPopup::fit_width(tree, res, popup);
            }
            if let Some(b) = tree.control_mut::<MenuButton>(owner) {
                b.open = popup.is_some();
            }
        }
    }

    /// The toggle's key name after the caption.
    pub fn set_hotkey(&self, tree: &mut Tree, key: Option<LabelText>) {
        if let Some(w) = tree.control_mut::<Window>(self.window) {
            w.set_title_hotkey(key);
        }
    }

    /// The shown view, if any.
    #[must_use]
    pub fn view(&self) -> Option<&SkillsWindowView> {
        self.shown.as_ref()
    }

    /// Re-projects `view` (rebuilds the rows that changed).
    pub fn update(&mut self, tree: &mut Tree, view: &SkillsWindowView) {
        if self.shown.as_ref() == Some(view) {
            return;
        }
        let old = self.shown.take();
        if old.as_ref().is_none_or(|o| o.title != view.title)
            && let Some(w) = tree.control_mut::<Window>(self.window)
        {
            w.set_title_key(view.title);
        }
        self.posse.update(tree, &view.posse);
        if old
            .as_ref()
            .is_none_or(|o| o.professions != view.professions || o.profession != view.profession)
            && let Some(d) = tree.control_mut::<DropList>(self.profession)
        {
            let items: Vec<LabelText> = view
                .professions
                .iter()
                .map(|&k| LabelText::Client(TextSlot::new(k)))
                .collect();
            d.set_items(items, view.profession);
        }
        tree.set_enabled(self.profession, view.profession_enabled);
        if let Some(h) = tree.control_mut::<GroupHeader>(self.header) {
            if let LabelText::Client(slot) = &mut h.name
                && slot.key() != view.points
            {
                slot.set_key(view.points);
            }
            h.open = view.attributes_open;
        }
        if let Some(l) = tree.control_mut::<Label>(self.skills_title) {
            l.set_key(view.skills_title);
        }
        for (help, key) in self.helps.into_iter().zip([view.bar_help, view.list_help]) {
            if let (Some(key), Some(h)) = (key, tree.control_mut::<HelpBox>(help)) {
                h.set_text(key);
            }
        }
        for (button, icon) in [
            (self.view_button, view.view_mode.icon()),
            (self.sort, sort_icon(view.sort_method)),
            (self.sealed, menu::sealed_icon(view.sealed == Some(true))),
        ] {
            if let Some(b) = tree.control_mut::<MenuButton>(button) {
                b.icon = icon;
            }
        }
        if old.as_ref().is_none_or(|o| o.attributes != view.attributes) {
            self.rebuild_attributes(tree, &view.attributes);
        }
        if old
            .as_ref()
            .is_none_or(|o| o.groups != view.groups || o.view_mode != view.view_mode)
        {
            self.rebuild_list(tree, &view.groups, view.view_mode);
        }
        // The grip is checked (the "▼" rows) only while the list is hidden
        // (pref `0xc` clear).
        if let Some(g) = tree.control_mut::<Grip>(self.grip) {
            g.checked = !view.skills_open;
        }
        if let Some(d) = tree.control_mut::<described::DescribedBar>(self.described) {
            d.set(&view.described, view.costume_mission);
        }
        self.shown = Some(view.clone());
        self.layout(tree);
    }

    /// The described mode of the skills group: the group's top
    /// raised 2, the grip docked top and centred, 4, the view
    /// filling.
    fn layout_described(&self, tree: &mut Tree, group: Rect) {
        /// The top raised.
        const RAISE: Unit = 2.0;
        /// Under the grip.
        const UNDER_GRIP: Unit = 4.0;
        let top = group.y - RAISE;
        tree.set_rect(
            self.grip,
            Rect::new(
                group.x + (group.w - GRIP_SIZE[0]) * 0.5,
                top,
                GRIP_SIZE[0],
                GRIP_SIZE[1],
            ),
        );
        let view_y = top + GRIP_SIZE[1] + UNDER_GRIP;
        let view = Rect::new(group.x, view_y, group.w, (group.bottom() - view_y).max(0.0));
        tree.set_rect(self.described_view, view);
        let content_w = (view.w - SCROLL_ROOM).max(0.0);
        let content_h = tree.rect(self.described).map_or(0.0, |r| r.h);
        tree.set_rect(self.described, Rect::new(0.0, 0.0, content_w, content_h));
    }

    #[allow(clippy::similar_names, reason = "the paired dec_/inc_ buttons")]
    fn rebuild_attributes(&mut self, tree: &mut Tree, lines: &[AttributeView]) {
        for f in self.attributes.drain(..) {
            for id in [f.dec, f.inc, f.level, f.name] {
                tree.remove(id);
            }
        }
        let (parent, side) = self
            .mobile
            .as_ref()
            .map_or((self.window, parts::ARROW_SIDE), |m| {
                (m.rows, ARROW_SIDE_MOBILE)
            });
        for line in lines {
            let add = |tree: &mut Tree, control: Box<dyn Control>| {
                tree.add(parent, FrameSpec::new(Rect::default(), control))
            };
            let dec_n = line.dec.unwrap_or(0);
            let dec = add(
                tree,
                Box::new(ArrowButton {
                    raise: false,
                    number: number(dec_n),
                    generation: dec_n,
                    side,
                }),
            );
            tree.set_visible(dec, line.dec.is_some());
            let (inc_n, inc_on) = line.inc.unwrap_or((0, false));
            let inc = add(
                tree,
                Box::new(ArrowButton {
                    raise: true,
                    number: number(inc_n),
                    generation: inc_n,
                    side,
                }),
            );
            tree.set_visible(inc, line.inc.is_some());
            tree.set_enabled(inc, inc_on);
            let colour = match line.effective.cmp(&line.level) {
                std::cmp::Ordering::Greater => LEVEL_COLOURS[0],
                std::cmp::Ordering::Equal => LEVEL_COLOURS[1],
                std::cmp::Ordering::Less => LEVEL_COLOURS[2],
            };
            let level = add(
                tree,
                Box::new(LevelBox {
                    number: number(line.effective),
                    generation: line.effective,
                    colour,
                }),
            );
            tree.set_mouse_enabled(level, false);
            // `Name`: `0xffffeab8`, effects `0x40`.
            let name = label(
                tree,
                parent,
                StringKey::Id(line.name),
                (u32::MAX, effect::SOFT_SHADOW),
                LABEL,
            );
            self.attributes.push(AttributeFrames {
                attribute: line.attribute,
                dec,
                inc,
                level,
                name,
            });
        }
    }

    fn rebuild_list(&mut self, tree: &mut Tree, groups: &[GroupView], mode: ViewMode) {
        for (id, _) in self.rows.drain(..) {
            tree.remove(id);
        }
        for g in groups {
            let header = tree.add(
                self.list,
                FrameSpec::new(
                    Rect::default(),
                    Box::new(GroupHeader {
                        name: LabelText::Client(TextSlot::new(g.heading)),
                        open: g.open,
                        fixed: false,
                    }),
                ),
            );
            self.rows.push((header, ListRow::Group(g.key)));
            if !g.open {
                continue;
            }
            for s in &g.skills {
                let entry = tree.add(
                    self.list,
                    FrameSpec::new(Rect::default(), Box::new(SkillEntry::new(*s, mode))),
                );
                self.rows.push((entry, ListRow::Skill(s.skill)));
            }
        }
    }

    /// Places every frame for the window's size (the module docs' order),
    /// the tree re-laid once at the end: each rect set alone re-lays the
    /// whole tree, and the list sets one per row.
    pub fn layout(&mut self, tree: &mut Tree) {
        tree.batch_layout(|tree| self.place(tree));
        self.placed = Placed::of(tree, self.window);
    }

    /// Each frame: [`Self::layout`] when the window's rect, inset or scale
    /// changed since the last one (a drag, a resize, a new scale); every
    /// other change lays it out where it happens. The mobile page follows
    /// its tabs every frame.
    pub fn follow(&mut self, tree: &mut Tree) {
        if self.mobile.is_some() || Placed::of(tree, self.window) != self.placed {
            self.layout(tree);
        }
    }

    #[allow(
        clippy::too_many_lines,
        clippy::similar_names,
        reason = "one layout pass, child by child; the box border's sides"
    )]
    fn place(&mut self, tree: &mut Tree) {
        let Some(frame) = tree.rect(self.window) else {
            return;
        };
        let [left, top, right, bottom] = tree.content_inset(self.window);
        let w = (frame.w - left - right).max(0.0);
        let h = (frame.h - top - bottom).max(0.0);
        let costume_mission = self.shown.as_ref().is_some_and(|s| s.costume_mission);
        for id in [
            self.posse.frame,
            self.label,
            self.profession,
            self.attributes_box,
            self.header,
        ] {
            tree.set_visible(id, !costume_mission);
        }
        if self.mobile.is_some() {
            self.layout_mobile(tree, Rect::new(left, top, w, h));
            return;
        }
        for id in [self.gap, self.templates] {
            tree.set_visible(id, !costume_mission);
        }
        if costume_mission {
            self.layout_attributes(tree, [left, top], w, DESKTOP_ROW);
            self.layout_group(tree, Rect::new(left, top, w, h));
            return;
        }
        let mut y = top;
        // The posse, docked top across the width.
        let posse_h = posse::size(w)[1];
        self.posse.layout(tree, Rect::new(left, y, w, posse_h));
        y += posse_h + POSSE_GAP;
        // The gap.
        let gap_h = GAP_MARGINS[0] + GAP_LINE + GAP_MARGINS[1];
        tree.set_rect(self.gap, Rect::new(left, y, w, gap_h));
        y += gap_h;
        // The profession row: templates, label, drop list, each centred on
        // the tallest native height.
        let label_h = super::screens::char_select::text_height(STYLE_HEADER, tree.scale());
        let row_h = MENU_SIZE.max(DROP_H).max(label_h);
        let centre = |hh: Unit| y + (row_h - hh) * 0.5;
        let tx = left + TEMPLATES_X;
        tree.set_rect(
            self.templates,
            Rect::new(tx, centre(MENU_SIZE), MENU_SIZE, MENU_SIZE),
        );
        let lx = tx + MENU_SIZE + TEMPLATES_GAP;
        let label_w = self.label_w.unwrap_or(LABEL_W).min((w - lx).max(0.0));
        tree.set_rect(self.label, Rect::new(lx, y, label_w, row_h));
        let dx = lx + label_w + LABEL_GAP;
        tree.set_rect(
            self.profession,
            Rect::new(dx, centre(DROP_H), (left + w - dx).max(1e-6), DROP_H),
        );
        y += row_h;
        // The attributes group in its box.
        let open = self.shown.as_ref().is_none_or(|s| s.attributes_open);
        let [bl, bt, br, bb] = BOX_BORDER;
        let rows_h = if open {
            ATTR_ROW_H * count_units(self.attributes.len())
        } else {
            0.0
        };
        let box_h = bt + header_h(tree) + rows_h + bb;
        tree.set_rect(self.attributes_box, Rect::new(left, y, w, box_h));
        let ix = left + bl;
        let iw = (w - bl - br).max(0.0);
        tree.set_rect(self.header, Rect::new(ix, y + bt, iw, header_h(tree)));
        self.layout_attributes(tree, [ix, y + bt + header_h(tree)], iw, DESKTOP_ROW);
        y += box_h + GROUP_GAP;
        // The skills group, filling the rest.
        let group = Rect::new(left, y, w, (top + h - y).max(0.0));
        self.layout_group(tree, group);
    }

    /// The mobile page in `page`: the posse down the left with a line right
    /// of it; a column with the name, the stats and the profession over the
    /// attributes; right of it the tabs, the first with the skills over the
    /// description.
    fn layout_mobile(&mut self, tree: &mut Tree, page: Rect) {
        let [posse_w, column_end] = mobile_column(page.w, page.h);
        let bottom = page.bottom();
        let posse = Rect::new(page.x, page.y, posse_w, page.h);
        self.posse.layout_column(tree, posse);
        let tabs = self.tab_page(tree);
        let (Some(parts), Some(tabs)) = (self.mobile.as_ref(), tabs) else {
            return;
        };
        let line = Rect::new(
            posse.right() + POSSE_GAP,
            page.y,
            VerticalGap::WIDTH,
            page.h,
        );
        tree.set_rect(parts.gap, line);
        let x = line.right() + POSSE_GAP;
        let end = page.x + column_end;
        let top = parts
            .hero
            .layout_column(tree, [x, page.y], (end - x).max(0.0));
        parts.hero.layout_page(tree, tabs, None);
        let label_h = super::screens::char_select::text_height(STYLE_HEADER, tree.scale());
        let row_h = DROP_H.max(label_h);
        let lx = x + TEMPLATES_X + TEMPLATES_GAP;
        let label_w = self.label_w.unwrap_or(LABEL_W).min((end - lx).max(0.0));
        tree.set_rect(self.label, Rect::new(lx, top, label_w, row_h));
        let dx = lx + label_w + LABEL_GAP;
        let drop_y = top + (row_h - DROP_H) * 0.5;
        let drop = Rect::new(dx, drop_y, (end - dx).max(1e-6), DROP_H);
        tree.set_rect(self.profession, drop);
        let y = top + row_h + MOBILE_ROW_GAP;
        let boxed = Rect::new(x, y, (end - x).max(0.0), (bottom - y).max(0.0));
        tree.set_rect(self.attributes_box, boxed);
        let [bl, bt, br, bb] = BOX_BORDER;
        let iw = (boxed.w - bl - br).max(0.0);
        tree.set_rect(self.header, Rect::new(x + bl, y + bt, iw, header_h(tree)));
        let rows_y = y + bt + header_h(tree);
        let view = Rect::new(x + bl, rows_y, iw, (bottom - bb - rows_y).max(0.0));
        tree.set_rect(parts.rows, view);
        let (rows, row) = (parts.rows, parts.row);
        let about = parts.about.shown(tree);
        let mut row_w = iw;
        if let Some(v) = tree.control_mut::<ScrollView>(rows) {
            v.set_content_height(row.height * count_units(self.attributes.len()));
            row_w = v.content_rect(view).w;
        }
        self.layout_attributes(tree, [0.0; 2], row_w, row);
        let skills = parts.hero.skills_body().and_then(|b| tree.rect(b));
        let skills = skills.unwrap_or_default();
        let about_h = if about {
            skills.h * MOBILE_ABOUT + MOBILE_ABOUT_GAP
        } else {
            0.0
        };
        let group = Rect::new(0.0, 0.0, skills.w, (skills.h - about_h).max(0.0));
        self.layout_group(tree, group);
    }

    /// The attribute rows one under another from `at`, `width` wide; hidden
    /// while their group is closed.
    fn layout_attributes(&self, tree: &mut Tree, at: [Unit; 2], width: Unit, row: AttributeRow) {
        let open = (self.shown.as_ref()).is_none_or(|s| s.attributes_open && !s.costume_mission);
        let [ix, mut ry] = at;
        for f in &self.attributes {
            if !open {
                for id in [f.dec, f.inc, f.level, f.name] {
                    tree.set_visible(id, false);
                }
                continue;
            }
            let shown = self.shown.as_ref().and_then(|s| {
                s.attributes
                    .iter()
                    .find(|a| a.attribute == f.attribute)
                    .copied()
            });
            tree.set_visible(f.dec, shown.is_some_and(|a| a.dec.is_some()));
            tree.set_visible(f.inc, shown.is_some_and(|a| a.inc.is_some()));
            tree.set_visible(f.level, true);
            tree.set_visible(f.name, true);
            let at = |r: Rect| r.translate([ix, ry]);
            tree.set_rect(f.dec, at(row.dec));
            tree.set_rect(f.inc, at(row.inc));
            tree.set_rect(f.level, at(row.level));
            let name_w = (width - row.name.x).max(0.0);
            tree.set_rect(
                f.name,
                at(Rect::new(row.name.x, row.name.y, name_w, row.name.h)),
            );
            ry += row.height;
        }
    }

    /// The skills group in `group`: the list over the bar, or the described
    /// bar.
    #[allow(
        clippy::too_many_lines,
        reason = "the list and the described bar, both cases"
    )]
    fn layout_group(&mut self, tree: &mut Tree, group: Rect) {
        let [bl, bt, br, bb] = BOX_BORDER;
        // Pref `0xc` shows the list and the bar, clear
        // the described bar.
        let shown = self.shown.as_ref();
        let skills_open = shown.is_none_or(|s| s.skills_open);
        let sealed = shown.is_some_and(|s| s.sealed.is_some());
        let bar_help = shown.is_some_and(|s| s.bar_help.is_some());
        // Its help stands in the whole list's place.
        let list_help = shown.is_some_and(|s| s.list_help.is_some());
        for id in [
            self.list_box,
            self.list,
            self.skills_title,
            self.sort,
            self.view_button,
        ] {
            tree.set_visible(id, skills_open && !list_help);
        }
        tree.set_visible(self.sealed, skills_open && !list_help && sealed);
        tree.set_visible(self.bar.bar, skills_open);
        let [over_bar, over_list] = self.helps;
        tree.set_visible(over_bar, skills_open && bar_help);
        tree.set_visible(over_list, skills_open && list_help);
        tree.set_visible(self.described_view, !skills_open);
        if !skills_open {
            self.layout_described(tree, group);
            return;
        }
        let bar_h = (group.w / 8.0).min(group.h * 0.5).max(0.0);
        let bar = Rect::new(group.x, group.bottom() - bar_h, group.w, bar_h);
        tree.set_rect(self.bar.bar, bar);
        tree.set_rect(over_bar, bar);
        self.bar.relayout(tree);
        tree.set_rect(
            self.grip,
            Rect::new(
                bar.x + (bar.w - GRIP_SIZE[0]) * 0.5,
                bar.y - GRIP_SIZE[1],
                GRIP_SIZE[0],
                GRIP_SIZE[1],
            ),
        );
        // The skill list above the bar.
        let list = Rect::new(
            group.x,
            group.y,
            group.w,
            (bar.y - BAR_GAP - group.y).max(0.0),
        );
        tree.set_rect(over_list, list);
        let title_h = super::screens::char_select::text_height(TITLE_STYLE, tree.scale());
        // Stacked from the right; the pool button only where it shows.
        let mut buttons_x = list.right();
        for (button, shown) in [
            (self.view_button, true),
            (self.sort, true),
            (self.sealed, sealed),
        ] {
            if shown {
                buttons_x -= MENU_SIZE;
                tree.set_rect(button, Rect::new(buttons_x, list.y, MENU_SIZE, MENU_SIZE));
            }
        }
        tree.set_rect(
            self.skills_title,
            Rect::new(
                list.x,
                list.y + TITLE_TOP,
                (buttons_x - list.x).max(0.0),
                title_h,
            ),
        );
        // The client: the title does not count, only the buttons.
        let head = MENU_SIZE + HEADER_GAP;
        let boxed = Rect::new(list.x, list.y + head, list.w, (list.h - head).max(0.0));
        tree.set_rect(self.list_box, boxed);
        let inner = Rect::new(
            boxed.x + bl,
            boxed.y + bt,
            (boxed.w - bl - br).max(0.0),
            (boxed.h - bt - bb).max(0.0),
        );
        tree.set_rect(self.list, inner);
        let row_w = (inner.w - SCROLL_ROOM).max(0.0);
        let mode = self
            .shown
            .as_ref()
            .map_or_else(ViewMode::default, |s| s.view_mode);
        let mut cy = 0.0;
        let mut cx = GROUP_INDENT;
        let mut in_grid = false;
        let side = mode.grid_side().unwrap_or(ENTRY_ICON_SMALL);
        for (id, row) in &self.rows {
            match row {
                ListRow::Group(_) => {
                    if in_grid {
                        cy += side;
                        in_grid = false;
                    }
                    tree.set_rect(*id, Rect::new(0.0, cy, row_w, header_h(tree)));
                    cy += header_h(tree);
                    cx = GROUP_INDENT;
                }
                ListRow::Skill(_) => match mode {
                    ViewMode::List => {
                        tree.set_rect(
                            *id,
                            Rect::new(GROUP_INDENT, cy, (row_w - GROUP_INDENT).max(0.0), ENTRY_H),
                        );
                        cy += ENTRY_H;
                    }
                    ViewMode::SmallIcons | ViewMode::LargeIcons => {
                        if in_grid && cx + side > row_w {
                            cy += side;
                            cx = GROUP_INDENT;
                        }
                        tree.set_rect(*id, Rect::new(cx, cy, side, side));
                        cx += side;
                        in_grid = true;
                    }
                },
            }
        }
        if in_grid {
            cy += side;
        }
        if let Some(v) = tree.control_mut::<ScrollView>(self.list) {
            v.set_content_height(cy);
        }
    }

    /// The list's entries, in order.
    pub fn skill_frames(&self) -> impl Iterator<Item = (FrameId, SkillId)> + '_ {
        self.rows.iter().filter_map(|&(id, r)| match r {
            ListRow::Skill(s) => Some((id, s)),
            ListRow::Group(_) => None,
        })
    }

    /// The list's group headers, in order.
    pub fn group_frames(&self) -> impl Iterator<Item = (FrameId, GroupKey)> + '_ {
        self.rows.iter().filter_map(|&(id, r)| match r {
            ListRow::Group(g) => Some((id, g)),
            ListRow::Skill(_) => None,
        })
    }

    /// The list entry under the pointer, if any.
    #[must_use]
    pub fn hovered_skill(&self, tree: &Tree) -> Option<(SkillId, FrameId)> {
        let hovered = tree.hovered()?;
        self.skill_frames()
            .find(|(id, _)| *id == hovered)
            .map(|(id, s)| (s, id))
    }

    /// The bar slot whose rect holds `point` (absolute frame units).
    #[must_use]
    pub fn slot_at(&self, tree: &Tree, point: [Unit; 2]) -> Option<u8> {
        // Another tab stands over the skills.
        if self.mobile.as_ref().is_some_and(|m| m.hero.active() != 0) {
            return None;
        }
        (0u8..)
            .zip(self.bar.slots.iter())
            .find(|&(_, &id)| tree.abs_rect(id).is_some_and(|r| r.hit(point)))
            .map(|(i, _)| i)
    }

    /// The carried icon's side: the bar's slot 0.
    #[must_use]
    pub fn carry_side(&self, tree: &Tree) -> Unit {
        self.bar
            .slots
            .first()
            .and_then(|&id| tree.rect(id))
            .map_or(56.0, |r| r.w.min(r.h))
    }

    /// Whether `id` is this window's drop list or its open list.
    fn owns_drop(&self, tree: &mut Tree, id: FrameId) -> bool {
        id == self.profession
            || tree
                .control_mut::<DropListPopup>(id)
                .is_some_and(|p| p.owner() == self.profession)
    }

    /// The buttons that open a menu.
    const fn menu_buttons(&self) -> [FrameId; 4] {
        [self.templates, self.sort, self.view_button, self.sealed]
    }

    /// The menu button's click: opens `kind`'s menu under its button (a menu
    /// already open there closes instead), the current choice marked.
    pub fn toggle_menu(&mut self, tree: &mut Tree, kind: menu::MenuKind) {
        let shown = self.shown.as_ref();
        let (owner, items, icons, current) = match kind {
            menu::MenuKind::Templates => (
                self.templates,
                menu::template_items(shown.and_then(|s| s.mission_map)),
                TEMPLATES_ICONS,
                None,
            ),
            menu::MenuKind::Sort => (
                self.sort,
                menu::sort_items(),
                MENU_ICONS,
                Some(shown.map_or(menu::SORT_BY_ATTRIBUTE, |s| s.sort_method)),
            ),
            menu::MenuKind::View => (
                self.view_button,
                menu::view_items(),
                MENU_ICONS,
                Some(shown.map_or(ViewMode::default(), |s| s.view_mode).wire()),
            ),
            menu::MenuKind::Sealed => (
                self.sealed,
                menu::sealed_items(),
                MENU_ICONS,
                shown.and_then(|s| s.sealed).map(u32::from),
            ),
            menu::MenuKind::Visibility
            | menu::MenuKind::GuildMember
            | menu::MenuKind::FriendAction
            | menu::MenuKind::MapMarker
            | menu::MenuKind::HotkeyCreate
            | menu::MenuKind::HeroBuild => return,
        };
        if let Some(open) = tree.popup_of(owner) {
            tree.close_popup(open);
            return;
        }
        let size = menu::popup_size(items.len());
        let popup = menu::MenuPopup::new(kind, owner, items, icons, current);
        let _ = tree.open_popup(owner, size, Box::new(popup));
    }

    /// A notify from the tree.
    pub fn notify(&mut self, tree: &mut Tree, n: Notify) -> SkillsWindowNotify {
        if let Some(hero) = self.hero()
            && hero.notify(tree, n) == HeroWindowNotify::Consumed
        {
            return SkillsWindowNotify::Consumed;
        }
        if let Notify::Activated(id) = n
            && self.owns_drop(tree, id)
        {
            return match drop_list::route(tree, n) {
                Some(Notify::Activated(owner)) if owner == self.profession => tree
                    .control_mut::<DropList>(self.profession)
                    .map_or(SkillsWindowNotify::Pass(n), |d| {
                        SkillsWindowNotify::Profession(d.selected())
                    }),
                _ => SkillsWindowNotify::Consumed,
            };
        }
        if let Some(hot_key) = self.bar.pressed(n) {
            return SkillsWindowNotify::Slot(hot_key);
        }
        if let Some(agent) = self.posse.pressed(n) {
            return SkillsWindowNotify::Posse(agent);
        }
        match n {
            Notify::CloseClicked(id) if id == self.window => SkillsWindowNotify::Closed,
            Notify::Activated(id) if id == self.header => SkillsWindowNotify::ToggleAttributes,
            Notify::Activated(id) if id == self.view_button => {
                self.toggle_menu(tree, menu::MenuKind::View);
                SkillsWindowNotify::Consumed
            }
            Notify::Activated(id) if id == self.sort => {
                self.toggle_menu(tree, menu::MenuKind::Sort);
                SkillsWindowNotify::Consumed
            }
            Notify::Activated(id) if id == self.sealed => {
                self.toggle_menu(tree, menu::MenuKind::Sealed);
                SkillsWindowNotify::Consumed
            }
            Notify::Activated(id) if id == self.templates => {
                self.toggle_menu(tree, menu::MenuKind::Templates);
                SkillsWindowNotify::Consumed
            }
            // Its own menus only: another window's drop menu (the world
            // map's marker menu; the unlock page's sort and
            // view menus, the same kinds) is that window's to take.
            Notify::Activated(id)
                if tree
                    .control_mut::<menu::MenuPopup>(id)
                    .is_some_and(|p| self.menu_buttons().contains(&p.owner())) =>
            {
                let Some(popup) = tree.control_mut::<menu::MenuPopup>(id) else {
                    return SkillsWindowNotify::Consumed;
                };
                let (kind, picked) = (popup.kind(), popup.take_picked());
                tree.close_popup(id);
                match (kind, picked) {
                    (menu::MenuKind::View, Some(v)) => ViewMode::from_wire(v)
                        .map_or(SkillsWindowNotify::Consumed, SkillsWindowNotify::ViewPicked),
                    (menu::MenuKind::Sort, Some(m)) => SkillsWindowNotify::SortPicked(m),
                    (menu::MenuKind::Sealed, Some(all)) => {
                        SkillsWindowNotify::SealedPicked(all != 0)
                    }
                    (menu::MenuKind::Templates, Some(v)) => SkillsWindowNotify::TemplatePicked(v),
                    (
                        menu::MenuKind::Visibility
                        | menu::MenuKind::GuildMember
                        | menu::MenuKind::FriendAction
                        | menu::MenuKind::MapMarker
                        | menu::MenuKind::HotkeyCreate
                        | menu::MenuKind::HeroBuild,
                        _,
                    )
                    | (_, None) => SkillsWindowNotify::Consumed,
                }
            }
            Notify::Activated(id) if id == self.grip => SkillsWindowNotify::PaneToggle,
            Notify::Activated(id) => {
                for f in &self.attributes {
                    if f.inc == id {
                        return SkillsWindowNotify::Raise(f.attribute);
                    }
                    if f.dec == id {
                        return SkillsWindowNotify::Lower(f.attribute);
                    }
                }
                match self.rows.iter().find(|(r, _)| *r == id).map(|r| r.1) {
                    Some(ListRow::Skill(s)) => SkillsWindowNotify::Pick(s),
                    Some(ListRow::Group(g)) => SkillsWindowNotify::ToggleGroup(g),
                    None => SkillsWindowNotify::Pass(n),
                }
            }
            other => SkillsWindowNotify::Pass(other),
        }
    }

    /// Closes the window (and an open menu).
    pub fn close(self, tree: &mut Tree) {
        for owner in self.menu_buttons() {
            if let Some(open) = tree.popup_of(owner) {
                tree.close_popup(open);
            }
        }
        tree.remove(self.window);
    }
}

/// `n` as a unit count.
fn count_units(n: usize) -> Unit {
    u16::try_from(n).map_or(Unit::from(u16::MAX), Unit::from)
}
