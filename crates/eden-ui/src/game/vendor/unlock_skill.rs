//! The Priest of Balthazar's skill unlock page (service 16) in the merchant
//! window. The rules are `eden_client::vendor::unlock_skill`'s. The skill
//! trainer's page (service 10) is the same list in the same window with its own
//! parts around it ([`UnlockSkillWindow::open_trainer`], [`trainer_layout`]);
//! its rules are `eden_client::vendor::learn_skill`'s.
//!
//! - [`UnlockSkillWindow::open`]: Buy `0x436`, Exit `0x3c7`, the skill list, the balance and
//!   the cost (hidden), the help `0x437` (multi-line), the profession buttons.
//! - [`page_layout`]: the page's layout (below).
//! - the list's title: string `0xe616` with the profession (10); 4 down, the bordered view 2
//!   under it.
//! - the cost's colour: `0xffffeab8`, or `0xfffc423b` when the cost cannot be afforded.
//!
//! `page_layout`, top to bottom: the help, half a text line; the balance
//! (right), 4; the profession buttons left to right (4 apart),
//! then their height and 12; Exit then Buy from the bottom right (at
//! least 100 wide), their height; the cost (right), 5; the account
//! summary (not built); the list in the rest.
//!
//! Eden's divergences, recorded: a window of its own with the merchant
//! window's chrome (one tab); the list
//! keeps its rows in arrival order inside each attribute group
//! (the client sorts groups and rows by name; Eden by the group's sort key
//! and code); the sort and view buttons are the Skills window's
//! (the host keeps the method and the mode as session memory); a
//! selected row draws the selection art (assumed); an unlocked row (flag 1)
//! draws as any other; the account summary
//! is not built (no account feature data). The buttons are at
//! least [`BUTTON_W`] wide, no wider (assumed; the client also takes the text's
//! native width).

use eden_client::ui_forms::UiForms;
use eden_client::ui_strings::StringKey;
use eden_client::vendor::learn_skill::{Training, text as trainer_text};
use eden_client::vendor::unlock_skill::text;

use super::super::dlg_msg::MsgBox;
use super::super::measure::{Measure, label_size};
use super::super::skills_window::card::{CARD_H, CardView, SkillCard};
use super::super::skills_window::menu::{self as skill_menu, MenuKind, MenuPopup};
use super::super::skills_window::parts::{
    BOX_BORDER, BorderBox, GroupHeader, HEADER_H, MENU_SIZE, MenuButton,
};
use super::super::skills_window::{
    ENTRY_H, GROUP_INDENT, HEADER_GAP, MENU_BACKGROUND, MENU_ICONS, SkillEntry, SkillView,
    ViewMode, sort_icon,
};
use super::super::strings::TextSlot;
use super::super::text::{LabelText, LayoutFlags};
use super::super::widgets::button::{self, ButtonState};
use super::super::widgets::label::Label;
use super::super::widgets::scroll_bar::{BAR_WIDTH, CONTENT_GAP};
use super::super::widgets::scroll_view::ScrollView;
use super::super::widgets::tab::Tab;
use super::super::widgets::tooltip::TipSlots;
use super::super::{FrameId, Notify, Rect, TextSource, Tree, UiSound, Unit};
use super::training_cost::CostLine;
use super::unlock_hero::{UnlockHeroFrames, UnlockHeroNotify, UnlockHeroView};
use super::unlock_item::{UnlockItemFrames, UnlockItemNotify, UnlockItemView};
use super::{
    DEFAULT_RECT, GOLD_LABEL, MIN_SIZE, PROFESSION_BUTTON, ProfessionButton, SoundSink, add,
    button, label, open_vendor_frame,
};

/// The buttons' least width.
pub const BUTTON_W: Unit = 100.0;
/// The gap under the balance and between profession buttons.
const GAP: Unit = 4.0;
/// The gap under the profession buttons.
const BUTTONS_GAP: Unit = 12.0;
/// The gap over the cost.
const COST_GAP: Unit = 5.0;
/// The skill trainer's buttons' least height, its cost line's, and the gap
/// between the list and that line.
const TRAINER_BUTTON_H: Unit = 32.0;
const TRAINER_COST_H: Unit = 14.0;
const TRAINER_COST_GAP: Unit = 2.0;
/// The gap above the list's title.
const TITLE_TOP: Unit = 4.0;
/// The title's text style.
const TITLE_STYLE: u32 = 8;

/// One row as the list shows it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RowView {
    /// The skill and its row.
    pub skill: SkillView,
    /// The row is selected.
    pub selected: bool,
    /// The status text in place of the stat columns
    /// (`eden_client::vendor::unlock_skill::row_status`: "(Unlocked)").
    pub status: Option<StringKey>,
}

/// One attribute group of the list: a header with the name and count over its
/// entries; a press on the header opens or closes it.
#[derive(Clone, Debug, PartialEq)]
pub struct GroupRows {
    /// The group's code (its identity, the host's open state's key).
    pub key: u32,
    /// String `0xe9b9` with the name (10) and the count (1).
    pub heading: StringKey,
    /// Open: its rows are listed.
    pub open: bool,
    /// The rows.
    pub rows: Vec<RowView>,
}

/// One frame of the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ListItem {
    /// A group's header.
    Group(u32),
    /// A skill's row.
    Row(u32),
}

/// The cost while a buyable row is selected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CostView {
    /// The cost type's text with the cost (1).
    pub text: StringKey,
    /// The balance covers it.
    pub affordable: bool,
}

/// What the page shows.
#[derive(Clone, Debug, PartialEq)]
pub struct UnlockSkillView {
    /// The NPC's name.
    pub title: StringKey,
    /// String `0x42e` with the balance (1).
    pub balance: StringKey,
    /// The checked profession button.
    pub profession: Option<u8>,
    /// The list's title.
    pub list_title: StringKey,
    /// The list's groups (by attribute), in order.
    pub groups: Vec<GroupRows>,
    /// The skill card's selection;
    /// `None`: a blank card.
    pub card: Option<CardView>,
    /// The cost; `None` hides it.
    pub cost: Option<CostView>,
    /// Buy is enabled.
    pub buy_enabled: bool,
    /// The dialog's tabs, one per service page the NPC opened
    /// (`195`, in arrival order): their captions
    /// (`eden_client::vendor::unlock_skill::tab_caption`); empty: the skill
    /// page's alone.
    pub tabs: Vec<u32>,
    /// The shown page's tab among [`Self::tabs`].
    pub active_tab: usize,
    /// The item page in place of the
    /// skill page; `None`: the skill page.
    pub item: Option<UnlockItemView>,
    /// The hero page in place of the
    /// skill page.
    pub hero: Option<UnlockHeroView>,
    /// The list's sort method (the
    /// sort button's icon and the groups').
    pub sort_method: u32,
    /// The list's view mode (the view button's icon and the
    /// entries').
    pub view_mode: ViewMode,
}

/// A notify the window made of the tree's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnlockSkillNotify {
    /// Not the window's.
    Pass(Notify),
    /// Handled.
    Consumed,
    /// A row picked: its skill.
    Row(u32),
    /// A group's header pressed: open or close it.
    ToggleGroup(u32),
    /// A profession button clicked.
    Profession(u8),
    /// Buy clicked while enabled.
    Buy,
    /// Exit or the close box.
    Exit,
    /// A tab checked: its index among the view's tabs.
    Tab(usize),
    /// The item page's.
    Item(UnlockItemNotify),
    /// The hero page's.
    Hero(UnlockHeroNotify),
    /// A sort method picked from the sort menu.
    SortPicked(u32),
    /// A view mode picked from the view menu.
    ViewPicked(ViewMode),
}

/// The page's rects in its body (the window's client space).
#[derive(Clone, Debug, PartialEq)]
pub struct PageRects {
    /// The help.
    pub help: Rect,
    /// The balance (right-aligned text).
    pub balance: Rect,
    /// The profession buttons, left to right.
    pub professions: Vec<Rect>,
    /// The list (its title and bordered view).
    pub list: Rect,
    /// The cost (right-aligned text).
    pub cost: Rect,
    /// Buy.
    pub buy: Rect,
    /// Exit.
    pub exit: Rect,
}

/// The page's layout in `body`: the help `help_h` tall,
/// the default text `line`, `buttons` profession buttons `side` square, the
/// push buttons `button_h` tall.
#[must_use]
pub fn page_layout(
    body: Rect,
    help_h: Unit,
    line: Unit,
    buttons: usize,
    side: Unit,
    button_h: Unit,
) -> PageRects {
    let mut top = body.y;
    let help = Rect::new(body.x, top, body.w, help_h);
    top += help_h + line * 0.5;
    let balance = Rect::new(body.x, top, body.w, line);
    top += line + GAP;
    let mut x = body.x;
    let professions = (0..buttons)
        .map(|_| {
            let r = Rect::new(x, top, side, side);
            x += side + GAP;
            r
        })
        .collect();
    if buttons > 0 {
        top += side;
    }
    top += BUTTONS_GAP;
    let mut bottom = body.y + body.h - button_h;
    let exit = Rect::new(body.x + body.w - BUTTON_W, bottom, BUTTON_W, button_h);
    let buy = Rect::new(exit.x - BUTTON_W, bottom, BUTTON_W, button_h);
    bottom -= line;
    let cost = Rect::new(body.x, bottom, body.w, line);
    bottom -= COST_GAP;
    let list = Rect::new(body.x, top, body.w, (bottom - top).max(0.0));
    PageRects {
        help,
        balance,
        professions,
        list,
        cost,
        buy,
        exit,
    }
}

/// The skill trainer's layout in `body`: Goodbye then Buy at the bottom right
/// (at least [`TRAINER_BUTTON_H`] tall), the cost line on them, the list in the
/// rest; no help, balance or profession buttons.
#[must_use]
pub fn trainer_layout(body: Rect, line: Unit, button_h: Unit) -> PageRects {
    let button_h = button_h.max(TRAINER_BUTTON_H);
    let line = line.max(TRAINER_COST_H);
    let bottom = body.y + body.h - button_h;
    let exit = Rect::new(body.x + body.w - BUTTON_W, bottom, BUTTON_W, button_h);
    let buy = Rect::new(exit.x - BUTTON_W, bottom, BUTTON_W, button_h);
    let cost = Rect::new(body.x, bottom - line, body.w, line);
    let list_h = (cost.y - TRAINER_COST_GAP - body.y).max(0.0);
    let none = Rect::new(body.x, body.y, 0.0, 0.0);
    PageRects {
        help: none,
        balance: none,
        professions: Vec::new(),
        list: Rect::new(body.x, body.y, body.w, list_h),
        cost,
        buy,
        exit,
    }
}

/// The cost's width beside Buy and Exit.
fn cost_beside_w(body_w: Unit) -> Unit {
    (body_w - 2.0 * BUTTON_W - GAP).max(0.0)
}

/// The open window.
#[derive(Debug)]
pub struct UnlockSkillWindow {
    /// The window.
    pub window: FrameId,
    /// One tab per service page, laid side by side.
    tabs: Vec<FrameId>,
    /// The tabs' captions, as built.
    tab_captions: Vec<u32>,
    /// The tabs' native widths, once measured.
    tab_widths: Option<Vec<Unit>>,
    help: FrameId,
    balance: FrameId,
    professions: Vec<(u8, FrameId)>,
    title: FrameId,
    /// The list's sort and view-mode buttons.
    sort: FrameId,
    view_button: FrameId,
    /// The entries' view mode at the last rebuild.
    mode: ViewMode,
    /// The sort method and view mode the menus mark.
    menu_state: (u32, ViewMode),
    list_box: FrameId,
    list: FrameId,
    /// The list's headers and rows, in order.
    rows: Vec<(FrameId, ListItem)>,
    /// The list's skill card (under the list).
    card: FrameId,
    cost: FrameId,
    /// The skill trainer's cost line; `None`: the Priest's page.
    training: Option<FrameId>,
    buy: FrameId,
    exit: FrameId,
    help_h: Option<Unit>,
    /// The cost's text and, when it does not fit one line of
    /// the body (a long cost, "… 1 Free Basic-Skill Unlock.", at Small), its
    /// height wrapped beside the buttons (`Some(0.0)`: one line fits).
    cost_key: Option<StringKey>,
    cost_h: Option<Unit>,
    /// The error box.
    error: Option<MsgBox>,
    sounds: FrameId,
    /// The size the page was laid out at.
    laid: super::super::window_styles::LaidSize,
    /// The item page's frames.
    item: UnlockItemFrames,
    /// The hero page's frames.
    hero: UnlockHeroFrames,
}

impl UnlockSkillWindow {
    /// Opens the window at the merchant window's place.
    #[must_use]
    pub fn open(tree: &mut Tree, forms: Option<&UiForms>, view: &UnlockSkillView) -> Self {
        Self::open_as(tree, forms, view, None)
    }

    /// Opens it as the skill trainer's: the list, the cost line, Buy and
    /// Goodbye alone. A row whose status is "(Unlocked)" keeps its stats.
    #[must_use]
    pub fn open_trainer(
        tree: &mut Tree,
        forms: Option<&UiForms>,
        view: &UnlockSkillView,
        cost: Training,
    ) -> Self {
        Self::open_as(tree, forms, view, Some(cost))
    }

    /// The trainer's window: [`Self::update`] with the cost line.
    pub fn update_trainer(&mut self, tree: &mut Tree, view: &UnlockSkillView, cost: Training) {
        if let Some(l) = self
            .training
            .and_then(|id| tree.control_mut::<CostLine>(id))
        {
            l.set(cost);
        }
        self.update(tree, view);
    }

    #[allow(
        clippy::too_many_lines,
        reason = "the unlock-skill frame's create: one frame tree built child by child"
    )]
    fn open_as(
        tree: &mut Tree,
        forms: Option<&UiForms>,
        view: &UnlockSkillView,
        cost_line: Option<Training>,
    ) -> Self {
        let window = open_vendor_frame(tree, view.title, (DEFAULT_RECT, MIN_SIZE));
        let help = label(tree, window, StringKey::Id(text::HELP), 0);
        let balance = label(
            tree,
            window,
            view.balance,
            LayoutFlags::RIGHT | LayoutFlags::NO_WRAP | LayoutFlags::V_CENTRE,
        );
        let professions = eden_client::vendor::unlock_skill::PROFESSION_BUTTONS
            .iter()
            .zip(eden_client::vendor::unlock_skill::FIRST_BUTTON_CODE..)
            .map(|(&profession, code)| {
                let id = add(
                    tree,
                    window,
                    Box::new(ProfessionButton {
                        profession,
                        checked: false,
                        state: ButtonState::default(),
                        tip: TipSlots::default(),
                    }),
                );
                tree.set_identity(id, Some(code), None);
                (profession, id)
            })
            .collect();
        let title = add(
            tree,
            window,
            Box::new(Label::new(
                LabelText::Client(TextSlot::new(view.list_title)),
                TextSource::Runtime,
                TITLE_STYLE,
                0,
                LayoutFlags(LayoutFlags::NO_WRAP),
            )),
        );
        tree.set_mouse_enabled(title, false);
        let menu_button = |icon| MenuButton {
            background: MENU_BACKGROUND,
            icons: MENU_ICONS,
            icon,
            open: false,
        };
        let sort = add(
            tree,
            window,
            Box::new(menu_button(sort_icon(view.sort_method))),
        );
        let view_button = add(tree, window, Box::new(menu_button(view.view_mode.icon())));
        let list_box = add(tree, window, Box::new(BorderBox));
        tree.set_mouse_enabled(list_box, false);
        let list = add(tree, window, Box::new(ScrollView::new(0.0)));
        // The skill card, docked under the list.
        let card = add(tree, window, Box::new(SkillCard::new(forms)));
        tree.set_mouse_enabled(card, false);
        let cost = label(
            tree,
            window,
            StringKey::Id(text::BLANK),
            LayoutFlags::RIGHT | LayoutFlags::V_CENTRE,
        );
        let training = cost_line.map(|c| {
            let id = add(tree, window, Box::new(CostLine::new(c)));
            tree.set_mouse_enabled(id, false);
            id
        });
        let caption = if training.is_some() {
            trainer_text::BUY
        } else {
            text::BUY
        };
        let buy = button(tree, window, caption);
        let exit = button(tree, window, super::text::EXIT);
        let sounds = add(tree, window, Box::new(SoundSink::default()));
        tree.set_mouse_enabled(sounds, false);
        let item = UnlockItemFrames::open(tree, window);
        let hero = UnlockHeroFrames::open(tree, window);
        let mut out = Self {
            item,
            hero,
            laid: super::super::window_styles::LaidSize::default(),
            window,
            tabs: Vec::new(),
            tab_captions: Vec::new(),
            tab_widths: None,
            help,
            balance,
            professions,
            title,
            sort,
            view_button,
            mode: view.view_mode,
            menu_state: (view.sort_method, view.view_mode),
            list_box,
            list,
            rows: Vec::new(),
            card,
            cost,
            training,
            buy,
            exit,
            help_h: None,
            cost_key: None,
            cost_h: None,
            error: None,
            sounds,
        };
        out.update(tree, view);
        tree.raise_top_level(window);
        out
    }

    /// Re-projects `view` and lays the page out.
    #[allow(clippy::too_many_lines, reason = "one window's parts, in order")]
    pub fn update(&mut self, tree: &mut Tree, view: &UnlockSkillView) {
        self.sync_tabs(tree, view);
        // One page shows, the other's frames hide.
        self.item.update(tree, view.item.as_ref());
        self.hero.update(tree, view.hero.as_ref());
        let skill = view.item.is_none() && view.hero.is_none();
        // The Priest's own parts.
        let priest = skill && self.training.is_none();
        for id in [self.help, self.balance]
            .into_iter()
            .chain(self.professions.iter().map(|&(_, id)| id))
        {
            tree.set_visible(id, priest);
        }
        let skill_frames = [
            self.title,
            self.sort,
            self.view_button,
            self.list_box,
            self.list,
            self.card,
            self.buy,
        ];
        for id in skill_frames {
            tree.set_visible(id, skill);
        }
        if let Some(l) = tree.control_mut::<Label>(self.balance) {
            l.set_key(view.balance);
            l.set_colour(Some(GOLD_LABEL));
        }
        if let Some(l) = tree.control_mut::<Label>(self.title) {
            l.set_key(view.list_title);
        }
        for &(profession, id) in &self.professions {
            if let Some(b) = tree.control_mut::<ProfessionButton>(id) {
                b.checked = view.profession == Some(profession);
            }
        }
        // The list is rebuilt when its shape changes (a group opened or
        // closed, the skills changed), re-marked otherwise.
        let shape: Vec<ListItem> = view
            .groups
            .iter()
            .flat_map(|g| {
                std::iter::once(ListItem::Group(g.key)).chain(
                    g.rows
                        .iter()
                        .filter(|_| g.open)
                        .map(|r| ListItem::Row(r.skill.skill.0)),
                )
            })
            .collect();
        // The buttons show the method and the mode; a new mode
        // rebuilds the entries.
        if let Some(b) = tree.control_mut::<MenuButton>(self.sort) {
            b.icon = sort_icon(view.sort_method);
        }
        if let Some(b) = tree.control_mut::<MenuButton>(self.view_button) {
            b.icon = view.view_mode.icon();
        }
        self.menu_state = (view.sort_method, view.view_mode);
        let remode = self.mode != view.view_mode;
        self.mode = view.view_mode;
        if remode || self.rows.iter().map(|&(_, i)| i).ne(shape.iter().copied()) {
            for (id, _) in self.rows.drain(..) {
                tree.remove(id);
            }
            for g in &view.groups {
                let header = add(
                    tree,
                    self.list,
                    Box::new(GroupHeader {
                        name: LabelText::Client(TextSlot::new(g.heading)),
                        open: g.open,
                        fixed: false,
                    }),
                );
                self.rows.push((header, ListItem::Group(g.key)));
                if !g.open {
                    continue;
                }
                for v in &g.rows {
                    let id = add(
                        tree,
                        self.list,
                        Box::new(SkillEntry::new(v.skill, view.view_mode)),
                    );
                    self.rows.push((id, ListItem::Row(v.skill.skill.0)));
                }
            }
        }
        // A header keeps its frame while the list's shape holds: its heading
        // and expander follow the view (an empty group toggled, a new count).
        let headers = self
            .rows
            .iter()
            .filter(|(_, i)| matches!(i, ListItem::Group(_)));
        for (&(id, _), g) in headers.zip(&view.groups) {
            if let Some(h) = tree.control_mut::<GroupHeader>(id) {
                h.open = g.open;
                h.name.set_client(g.heading);
            }
        }
        let rows = view.groups.iter().filter(|g| g.open).flat_map(|g| &g.rows);
        let entries = self
            .rows
            .iter()
            .filter(|(_, i)| matches!(i, ListItem::Row(_)));
        // The trainer's "(Unlocked)" skills can be bought: their stats stay.
        let tag = eden_client::vendor::unlock_skill::card_tag(
            eden_client::vendor::learn_skill::FLAG_UNLOCKED,
        );
        let unlocked = tag.map(StringKey::Id);
        for (&(id, _), v) in entries.zip(rows) {
            if let Some(e) = tree.control_mut::<SkillEntry>(id) {
                e.set_selected(v.selected);
                let stats = self.training.is_some() && v.status.is_some() && v.status == unlocked;
                e.set_status(v.status.filter(|_| !stats));
                e.set_name_tag(tag.filter(|_| stats));
            }
        }
        if let Some(c) = tree.control_mut::<SkillCard>(self.card) {
            c.set(view.card);
        }
        tree.set_visible(self.cost, priest && view.cost.is_some());
        if self.cost_key != view.cost.map(|c| c.text) {
            self.cost_key = view.cost.map(|c| c.text);
            // The label draws the old text until the new one lands: the old
            // height holds as long.
            if self.cost_key.is_none() {
                self.cost_h = None;
            }
        }
        if let (Some(c), Some(l)) = (view.cost, tree.control_mut::<Label>(self.cost)) {
            l.set_key(c.text);
            l.set_colour(Some(if c.affordable {
                eden_client::vendor::unlock_skill::COLOUR_AFFORDABLE
            } else {
                eden_client::vendor::unlock_skill::COLOUR_SHORT
            }));
        }
        tree.set_enabled(self.buy, view.buy_enabled);
        self.layout(tree);
    }

    /// The tabs to `view.tabs` (the skill page's alone when it
    /// names none), the skill page's checked.
    fn sync_tabs(&mut self, tree: &mut Tree, view: &UnlockSkillView) {
        let captions: &[u32] = if view.tabs.is_empty() {
            &[text::CAPTION]
        } else {
            &view.tabs
        };
        // Compared by caption, not count: a same-length list of other
        // captions rebuilds too.
        let same = self.tab_captions.as_slice() == captions;
        if !same {
            for id in self.tabs.drain(..) {
                tree.remove(id);
            }
            self.tab_captions = captions.to_vec();
            self.tab_widths = None;
            for &caption in captions {
                let id = add(
                    tree,
                    self.window,
                    Box::new(Tab::new(
                        LabelText::client(caption),
                        TextSource::Authored(caption),
                        false,
                    )),
                );
                self.tabs.push(id);
            }
        }
        for (i, &id) in self.tabs.iter().enumerate() {
            if let Some(t) = tree.control_mut::<Tab>(id) {
                t.set_checked(i == view.active_tab || captions.len() == 1);
            }
        }
    }

    /// The help's wrapped height, then the layout (each frame).
    pub fn measure(&mut self, tree: &mut Tree, res: &mut super::super::Resources) {
        // A grip drag lays the page out again.
        if self.laid.changed(tree, self.window) {
            self.layout(tree);
        }
        let body = self.body(tree);
        super::measure_tabs(tree, res, &self.tabs, &mut self.tab_widths, body);
        let scale = *tree.scale();
        let Some(body) = body.map(|b| self.page(b)) else {
            return;
        };
        let help = LabelText::client(text::HELP);
        let h = label_size(res, &scale, &help, &[], Measure::wrapped(u32::MAX, body.w))
            .map(|s| s[1])
            .filter(|&h| h > 0.0);
        let mut item = self.item.measure(tree, res, body.w) | self.hero.measure(tree, res, body.w);
        if let Some(key) = self.cost_key {
            let text = LabelText::Client(TextSlot::new(key));
            let line = super::super::screens::char_select::text_height(u32::MAX, &scale);
            let wrapped = |res: &mut super::super::Resources, w: Unit| {
                label_size(res, &scale, &text, &[], Measure::wrapped(u32::MAX, w))
                    .map(|s| s[1])
                    .filter(|&h| h > 0.0)
            };
            let cost = wrapped(res, body.w).and_then(|h| {
                if h <= line * 1.5 {
                    Some(0.0)
                } else {
                    wrapped(res, cost_beside_w(body.w))
                }
            });
            if cost.is_some() && cost != self.cost_h {
                self.cost_h = cost;
                item = true;
            }
        }
        if h.is_some() && h != self.help_h {
            self.help_h = h;
            self.layout(tree);
        } else if item {
            self.layout(tree);
        }
        // An open menu takes its native width once its texts
        // land; its button draws pushed while it is open.
        for owner in [self.sort, self.view_button] {
            let popup = tree.popup_of(owner);
            if let Some(popup) = popup {
                MenuPopup::fit_width(tree, res, popup);
            }
            if let Some(b) = tree.control_mut::<MenuButton>(owner) {
                b.open = popup.is_some();
            }
        }
    }

    /// The page's body: the client area under the tab.
    fn body(&self, tree: &Tree) -> Option<Rect> {
        tree.rect(self.window)
            .map(|f| super::tab_body(f, self.tabs.len()))
    }

    /// The page's frames' rect in `body`: under a
    /// shown strip, the whole body without one.
    fn page(&self, body: Rect) -> Rect {
        if super::strip_shown(self.tabs.len()) {
            super::page_top(body)
        } else {
            body
        }
    }

    #[allow(
        clippy::too_many_lines,
        reason = "one pass over the window's rects, top to bottom"
    )]
    fn layout(&self, tree: &mut Tree) {
        self.laid.note(tree, self.window);
        let Some(body) = self.body(tree) else {
            return;
        };
        let scale = *tree.scale();
        let line = super::super::screens::char_select::text_height(u32::MAX, &scale);
        let title_h = super::super::screens::char_select::text_height(TITLE_STYLE, &scale);
        let button_h = button::native_height(&scale);
        // The tabs laid as the merchant window's.
        super::place_tabs(tree, &self.tabs, body, self.tab_widths.as_deref());
        // The page's frames under the tabs.
        let body = self.page(body);
        self.item.layout(tree, body);
        self.hero.layout(tree, body);
        let mut r = if self.training.is_some() {
            trainer_layout(body, line, button_h)
        } else {
            page_layout(
                body,
                self.help_h.unwrap_or(line),
                line,
                self.professions.len(),
                PROFESSION_BUTTON,
                button_h,
            )
        };
        // A cost too long for one line wraps beside the buttons
        // (its line and the buttons' row, left of Buy); more lines than that
        // take the rest from the list.
        if let Some(h) = self.cost_h.filter(|&h| h > 0.0) {
            let room = line + button_h;
            let extra = (h - room).max(0.0);
            r.cost = Rect::new(
                r.cost.x,
                r.cost.y - extra,
                cost_beside_w(body.w),
                room + extra,
            );
            r.list.h = (r.list.h - extra).max(0.0);
        }
        tree.set_rect(self.help, r.help);
        tree.set_rect(self.balance, r.balance);
        for (&(_, id), rect) in self.professions.iter().zip(&r.professions) {
            tree.set_rect(id, *rect);
        }
        tree.set_rect(self.cost, r.cost);
        if let Some(id) = self.training {
            tree.set_rect(id, r.cost);
        }
        tree.set_rect(self.buy, r.buy);
        tree.set_rect(self.exit, r.exit);
        // The list's top:
        // the view button at the top right, the sort button left of it, the
        // title left of both; the bordered view under the buttons' height.
        let view_x = r.list.x + r.list.w - MENU_SIZE;
        tree.set_rect(
            self.view_button,
            Rect::new(view_x, r.list.y, MENU_SIZE, MENU_SIZE),
        );
        tree.set_rect(
            self.sort,
            Rect::new(view_x - MENU_SIZE, r.list.y, MENU_SIZE, MENU_SIZE),
        );
        let title = Rect::new(
            r.list.x,
            r.list.y + TITLE_TOP,
            (r.list.w - 2.0 * MENU_SIZE).max(0.0),
            title_h,
        );
        tree.set_rect(self.title, title);
        let view_top = r.list.y + MENU_SIZE + HEADER_GAP;
        // The card takes the list's bottom [`CARD_H`], the view the rest.
        let bottom = r.list.y + r.list.h;
        let card_h = CARD_H.min((bottom - view_top).max(0.0));
        tree.set_rect(
            self.card,
            Rect::new(r.list.x, bottom - card_h, r.list.w, card_h),
        );
        let boxed = Rect::new(
            r.list.x,
            view_top,
            r.list.w,
            (bottom - card_h - view_top).max(0.0),
        );
        tree.set_rect(self.list_box, boxed);
        let [bl, bt, br, bb] = BOX_BORDER;
        let list = Rect::new(
            boxed.x + bl,
            boxed.y + bt,
            (boxed.w - bl - br).max(0.0),
            (boxed.h - bt - bb).max(0.0),
        );
        tree.set_rect(self.list, list);
        let row_w = (list.w - BAR_WIDTH - CONTENT_GAP).max(0.0);
        // A group's entries are indented (the Skills window's
        // `GROUP_INDENT`); the icon modes lay them in a grid (as the Skills
        // window's list).
        let side = self.mode.grid_side();
        let mut y: Unit = 0.0;
        let mut x = GROUP_INDENT;
        let mut in_grid = false;
        for &(id, item) in &self.rows {
            match (item, side) {
                (ListItem::Group(_), _) => {
                    if in_grid {
                        y += side.unwrap_or(0.0);
                        in_grid = false;
                    }
                    tree.set_rect(id, Rect::new(0.0, y, row_w, HEADER_H));
                    y += HEADER_H;
                    x = GROUP_INDENT;
                }
                (ListItem::Row(_), None) => {
                    tree.set_rect(
                        id,
                        Rect::new(GROUP_INDENT, y, (row_w - GROUP_INDENT).max(0.0), ENTRY_H),
                    );
                    y += ENTRY_H;
                }
                (ListItem::Row(_), Some(side)) => {
                    if in_grid && x + side > row_w {
                        y += side;
                        x = GROUP_INDENT;
                    }
                    tree.set_rect(id, Rect::new(x, y, side, side));
                    x += side;
                    in_grid = true;
                }
            }
        }
        if in_grid {
            y += side.unwrap_or(0.0);
        }
        if let Some(v) = tree.control_mut::<ScrollView>(self.list) {
            v.set_content_height(y);
        }
    }

    /// Scrolls the list to `skill`'s entry.
    pub fn reveal_skill(&self, tree: &mut Tree, skill: u32) {
        if let Some(&(id, _)) = self.rows.iter().find(|r| r.1 == ListItem::Row(skill)) {
            super::reveal_row(tree, self.list, id);
        }
    }

    /// Buy.
    #[must_use]
    pub const fn buy_button(&self) -> FrameId {
        self.buy
    }

    /// The hovered entry's skill and frame, for the skill tip.
    #[must_use]
    pub fn hovered_skill(&self, tree: &Tree) -> Option<(eden_client::skill::SkillId, FrameId)> {
        let hovered = tree.hovered()?;
        self.rows.iter().find_map(|&(id, item)| match item {
            ListItem::Row(skill) if id == hovered => Some((eden_client::skill::SkillId(skill), id)),
            ListItem::Row(_) | ListItem::Group(_) => None,
        })
    }

    /// The item page's frames.
    #[must_use]
    pub const fn item_page(&self) -> &UnlockItemFrames {
        &self.item
    }

    /// The hero page's frames.
    #[must_use]
    pub const fn hero_page(&self) -> &UnlockHeroFrames {
        &self.hero
    }

    /// The tabs, in order.
    #[must_use]
    pub fn tab_frames(&self) -> &[FrameId] {
        &self.tabs
    }

    /// Plays a sound with the window.
    pub fn play(&self, tree: &mut Tree, sound: UiSound) {
        if let Some(s) = tree.control_mut::<SoundSink>(self.sounds) {
            s.sounds.push(sound);
        }
    }

    /// The error box, replacing an earlier one.
    pub fn show_error(&mut self, tree: &mut Tree, text: u32) {
        MsgBox::open_error(&mut self.error, tree, "UnlockSkillError", text);
    }

    /// A notify from the tree.
    pub fn notify(&mut self, tree: &mut Tree, n: Notify) -> UnlockSkillNotify {
        if self.error.as_ref().is_some_and(|b| b.owns(n)) {
            MsgBox::close_in(&mut self.error, tree);
            return UnlockSkillNotify::Consumed;
        }
        match n {
            Notify::CloseClicked(id) if id == self.window => UnlockSkillNotify::Exit,
            Notify::Activated(id) if id == self.exit => UnlockSkillNotify::Exit,
            // A tab asks for its page; the host's next view
            // checks the page it shows (an unbuilt page's tab un-checks).
            Notify::Activated(id) if self.tabs.contains(&id) => UnlockSkillNotify::Consumed,
            Notify::CheckedOn(id) if self.tabs.contains(&id) => {
                if let Some(t) = tree.control_mut::<Tab>(id) {
                    t.set_checked(false);
                }
                let at = self.tabs.iter().position(|&t| t == id).unwrap_or(0);
                UnlockSkillNotify::Tab(at)
            }
            // The sort and view buttons open their menus; a
            // pick in one of this window's menus reports it.
            Notify::Activated(id) if id == self.sort => {
                self.toggle_menu(tree, MenuKind::Sort);
                UnlockSkillNotify::Consumed
            }
            Notify::Activated(id) if id == self.view_button => {
                self.toggle_menu(tree, MenuKind::View);
                UnlockSkillNotify::Consumed
            }
            Notify::Activated(id)
                if tree
                    .control_mut::<MenuPopup>(id)
                    .is_some_and(|p| p.owner() == self.sort || p.owner() == self.view_button) =>
            {
                let Some(popup) = tree.control_mut::<MenuPopup>(id) else {
                    return UnlockSkillNotify::Consumed;
                };
                let (kind, picked) = (popup.kind(), popup.take_picked());
                tree.close_popup(id);
                match (kind, picked) {
                    (MenuKind::Sort, Some(m)) => UnlockSkillNotify::SortPicked(m),
                    (MenuKind::View, Some(v)) => ViewMode::from_wire(v)
                        .map_or(UnlockSkillNotify::Consumed, UnlockSkillNotify::ViewPicked),
                    _ => UnlockSkillNotify::Consumed,
                }
            }
            _ if let Some(i) = self.item.notify(tree, n) => UnlockSkillNotify::Item(i),
            _ if let Some(h) = self.hero.notify(tree, n) => UnlockSkillNotify::Hero(h),
            Notify::Activated(id) if id == self.buy => {
                if tree.is_enabled(id) {
                    UnlockSkillNotify::Buy
                } else {
                    UnlockSkillNotify::Consumed
                }
            }
            Notify::Activated(id) => {
                if let Some(&(p, _)) = self.professions.iter().find(|&&(_, b)| b == id) {
                    return UnlockSkillNotify::Profession(p);
                }
                match self.rows.iter().find(|&&(r, _)| r == id).map(|&(_, i)| i) {
                    Some(ListItem::Row(skill)) => UnlockSkillNotify::Row(skill),
                    Some(ListItem::Group(key)) => UnlockSkillNotify::ToggleGroup(key),
                    None => UnlockSkillNotify::Pass(n),
                }
            }
            _ => UnlockSkillNotify::Pass(n),
        }
    }

    /// Opens `kind`'s menu under its
    /// button (an open one closes instead), the Skills window's entries.
    pub fn toggle_menu(&mut self, tree: &mut Tree, kind: MenuKind) {
        let (owner, items, current) = match kind {
            MenuKind::Sort => (self.sort, skill_menu::sort_items(), Some(self.menu_state.0)),
            MenuKind::View => (
                self.view_button,
                skill_menu::view_items(),
                Some(self.menu_state.1.wire()),
            ),
            _ => return,
        };
        if let Some(open) = tree.popup_of(owner) {
            tree.close_popup(open);
            return;
        }
        let size = skill_menu::popup_size(items.len());
        let popup = MenuPopup::new(kind, owner, items, MENU_ICONS, current);
        let _ = tree.open_popup(owner, size, Box::new(popup));
    }

    /// The sort and view buttons (tests).
    #[must_use]
    pub const fn menu_buttons(&self) -> (FrameId, FrameId) {
        (self.sort, self.view_button)
    }

    /// Closes the window, its box and an open menu.
    pub fn close(mut self, tree: &mut Tree) {
        MsgBox::close_in(&mut self.error, tree);
        for owner in [self.sort, self.view_button] {
            if let Some(open) = tree.popup_of(owner) {
                tree.close_popup(open);
            }
        }
        tree.remove(self.window);
    }
}

#[cfg(test)]
mod tests;
