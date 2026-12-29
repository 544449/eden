//! The Hero window (`H`): the attributes, factions, titles and account
//! ladder.
//!
//! Title `0x2c2`, toggle action **`0x8a`** (the default binds put it on `H`;
//! GWCA `OpenHero`). Default rect `550,100 320x400`, lock `tr`, min
//! `280x250`.
//!
//! The desktop window (the mobile page stands with Skills and Attributes in
//! one window, without the doll: [`HeroWindow::open_in`]):
//!
//! - the controlled agent's doll ([`Portrait`], viewport [`PORTRAIT_DOLL`]);
//! - the player's name (text style 8) and the profession line (style 7): the
//!   string `0x2ff` of both professions, else the primary's name alone;
//! - the XP bar and two [`pages::StatLine`]s ([`pages`]);
//! - the page control with the tabs [`TABS`].
//!
//! The Factions page is [`pages::FactionEntry`] rows; the Titles page's rows
//! are [`titles`] in [`HeroWindow::titles_body`] (the host fills them from
//! `StoC` 243–246); the Account ladder page is [`account`] (`StoC` 48–50). The
//! client keeps the selected page for the session; here it is the first.
//! **Pending**: the badges beside the name (one per flag bit 1/2/4).
//!
//! Layout (desktop): the doll 52 × 52 at the top left, 10 left of the name and
//! 8 from the top to it; the name right of the doll at its native size, the
//! badges right of the name (`x + nameW + 2`); then, 2 below the doll or the
//! name block, whichever is taller, the stats docked across the top, 4, and
//! the page control filling the rest. Each page sits in a page item
//! (`super::widgets::page_item::PageItem`: the 134720 panel, the page inside its
//! `{8, 12, 8, 8}` client border; tabs under the panel, the active one over it),
//! as every page control's pages do.
//!
//! Source: GWCA names, as labels only.
//!
//! Source: GWCA names, as labels only.

use eden_client::ui_strings::StringKey;

pub mod account;
pub mod pages;
pub mod titles;

use pages::{FACTIONS, FactionEntry, STATS, StatBar, StatLine};

use super::skills_window::parts::{BOX_BORDER, BorderBox, DOLL_BOX_ART};
use super::strings::TextSlot;
use super::text::{LabelText, LayoutFlags, effect};
use super::widgets::label::Label;
use super::widgets::page_item::{PageItem, page_item_client, page_tab_layer};
use super::widgets::scroll_view::ScrollView;
use super::widgets::tab::{TAB_SIDE, Tab};
use super::widgets::window_frame::{Window, client_border, style};
use super::{
    Blend, Control, DrawList, FrameId, FrameSpec, FrameView, Nonclient, Notify, Rect, Resources,
    TextSource, Tree, Unit, ViewportId, skin,
};

/// The bound action that toggles it (GWCA `OpenHero`).
pub const TOGGLE_ACTION: u16 = 0x8a;
/// The window's title.
pub const TITLE: u32 = 0x2c2;
/// The window's child code.
pub const CHILD_CODE: u32 = 0x1b;
/// The form key.
pub const FRAME_NAME: &str = "Attributes";
/// Caption, close box, resizable, and the pin when pinning is on.
pub const WINDOW_STYLE: u32 =
    style::CAPTION | style::BUTTON_AREA | style::resizable([true, true]) | style::PIN;
/// `[GmView-Dialog]` `Attributes`: `550,100 320x400`, lock `tr`, at 1024 × 768.
pub const DEFAULT_RECT: Rect = Rect::new(550.0, 100.0, 320.0, 400.0);
/// Its least size.
pub const MIN_SIZE: [Unit; 2] = [280.0, 250.0];
/// The design width the default rect is written against.
const DESIGN_W: Unit = 1024.0;
/// Lock `tr` as frame anchors.
const ANCHOR: u32 = super::layout::frame_flags::RIGHT | super::layout::frame_flags::TOP;
/// The key its place is saved under.
const PREF_WINDOW: super::layout::WindowKey = super::layout::WindowKey(0x3a);
/// The tabs' labels, in page order (Factions, Titles, the account ladder).
pub const TABS: [u32; 3] = [0x6b93, 0x6b94, 0xf0db];
/// The mobile page's first tab, the skills'.
const SKILLS_TAB: u32 = 0xd3be;
/// The mobile page's name is this much narrower than its column.
const COLUMN_NAME_ROOM: Unit = 16.0;
/// The doll's scene (Eden's numbering).
pub const PORTRAIT_DOLL: ViewportId = ViewportId(0x1b00);
/// The doll's side.
const DOLL: Unit = 52.0;
/// The gap after the doll.
const DOLL_GAP: Unit = 10.0;
/// The name's top.
const NAME_TOP: Unit = 8.0;
/// The gap under the taller of the doll and the name block.
const UNDER_DOLL: Unit = 2.0;
/// The tab strip (as the Options window's).
const TAB_STRIP_X: Unit = 8.0;
const TAB_HEIGHT: Unit = 26.0;
/// The page area reaches this far up into the tab strip.
const PAGE_OVERLAP: Unit = 2.0;
/// The account ladder page's index in [`TABS`] (its view's border not known).
const LADDER_PAGE: usize = 2;
/// Text style 8, the name's.
const NAME_STYLE: u32 = 8;
/// The name's colour: text style 8's own (`0xffffeab8`).
const NAME_COLOUR: [u8; 4] = [0xff, 0xea, 0xb8, 0xff];
/// A tab's width before its label lands (a stand-in until the label is
/// measured).
const TAB_FALLBACK_W: Unit = 90.0;
/// The Titles page's index in [`TABS`].
const TITLES_PAGE: usize = 1;
/// Text style 7, the profession line's.
const PROFESSION_STYLE: u32 = 7;
/// Between the name and the profession line.
const NAME_PROFESSION_GAP: Unit = 6.0;
/// The string that joins two professions, "a/b".
const PROFESSION_PAIR: u32 = 0x2ff;
/// The gap under the stats pane, which is docked straight after
/// [`UNDER_DOLL`]; the page fills the rest.
const STATS_TRIM: Unit = 4.0;
/// Between the two stat lines (the client places them at their native widths;
/// that width is not known, so each takes half the pane less this).
const STAT_GAP: Unit = 8.0;

/// What the stats pane and the Factions page show: the player's stats, the
/// four faction maxima (`StoC` 234–237), and the mission's campaign.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HeroStats {
    /// The displayed values of character stat ids `0..15`.
    pub values: [i32; STATS],
    /// Kurzick, Luxon, Balthazar, Imperial maxima (0 until the server says).
    pub faction_max: [u32; FACTIONS],
    /// The mission's campaign, when known.
    pub campaign: Option<u32>,
}

/// The doll: the scene and, over it, the border [`DOLL_BOX_ART`].
///
/// The border over the doll draws the 144524 template over the whole rect, not
/// the 134698 box, and leaves no client border. There is no background, so the
/// window's body shows behind the model, as in the commander panel
/// (`hero_panel::CommanderDoll`).
#[derive(Debug, Default)]
pub struct Portrait {
    /// The scene, drawn when the composition root loaded one.
    pub doll: Option<ViewportId>,
}

impl Control for Portrait {
    fn kind(&self) -> &'static str {
        "agent_doll"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        if let Some(id) = self.doll {
            out.push_viewport(id, view.scale.to_device(view.rect));
        }
        skin::nine_slice(
            out,
            res,
            DOLL_BOX_ART,
            view.rect,
            view.scale,
            [255; 4],
            Blend::Alpha,
        );
    }
}

/// The Factions and Titles pages' list: a view filling the page inside the
/// 134698 box, its rows inside `BOX_BORDER`.
#[derive(Debug, Default)]
struct PageView;

impl Control for PageView {
    fn kind(&self) -> &'static str {
        "page_view"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        BorderBox.draw(view, out, res);
    }
}

/// The width a view at `rect` leaves content `height` tall: all of it, or
/// the part left of the bar and its gap once the content is taller.
fn content_width(rect: Rect, height: Unit) -> Unit {
    ScrollView::new(height).content_rect(rect).w
}

/// View `view` at `rect` over content `height` tall: its range and its bar.
fn fit_view(tree: &mut Tree, view: FrameId, rect: Rect, height: Unit) {
    if let Some(v) = tree.control_mut::<ScrollView>(view) {
        v.set_content_height(height);
        v.fit(rect);
    }
}

/// The page body: drawn by the tabs' art only (its pages are Pending).
#[derive(Debug, Default)]
struct PageBody;

impl Control for PageBody {
    fn kind(&self) -> &'static str {
        "page"
    }

    fn draw(&self, _view: &FrameView<'_>, _out: &mut DrawList, _res: &mut Resources) {}
}

/// What a notify did to the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeroWindowNotify {
    /// Not this window's.
    Pass(Notify),
    /// Taken (a tab).
    Consumed,
    /// The close box.
    Closed,
}

/// The open window.
#[derive(Debug)]
pub struct HeroWindow {
    /// The window.
    pub window: FrameId,
    portrait: FrameId,
    name: FrameId,
    page: FrameId,
    tabs: Vec<FrameId>,
    /// One page item per page (the panel and its
    /// client border, `super::widgets::page_item::PageItem`), the active one shown.
    items: Vec<FrameId>,
    /// One body per [`TABS`] page, in its item's client rect.
    bodies: Vec<FrameId>,
    /// The mobile page's first tab's body, for the skills; `None`: the
    /// desktop's window, which has no such tab.
    skills: Option<FrameId>,
    active: usize,
    /// The profession line.
    profession: FrameId,
    /// The XP bar and its two stats.
    xp: FrameId,
    lines: [FrameId; 2],
    /// The Factions page's view and its rows, by faction id.
    factions_view: FrameId,
    factions: Vec<FrameId>,
    /// The shown factions, in list order.
    shown: Vec<usize>,
    /// The account page's view (the page's view, module docs) and
    /// its frames ([`account`]).
    account_view: Option<FrameId>,
    account: Option<account::AccountPage>,
    /// The least width set from the tab row (0: none yet).
    least_w: std::cell::Cell<Unit>,
}

impl HeroWindow {
    /// Opens it at its default place (lock `tr`: the right edge keeps its
    /// distance); `pinning` shows the pin.
    pub fn open(tree: &mut Tree, pinning: bool) -> Self {
        let root = tree.root();
        let screen = tree.scale().screen;
        let h = DEFAULT_RECT.h.min(screen[1]);
        let mut rect = super::layout::dialog_default(
            DEFAULT_RECT,
            ANCHOR,
            [DESIGN_W, super::layout::DIALOG_DESIGN[1]],
            screen,
            [DEFAULT_RECT.w, h],
        );
        rect.x = rect.x.max(0.0);
        let style = if pinning {
            WINDOW_STYLE
        } else {
            WINDOW_STYLE & !style::PIN
        };
        let mut spec = FrameSpec::new(
            rect,
            Box::new(Window::new(
                LabelText::client(TITLE),
                TextSource::Runtime,
                style,
                [0; 4],
            )),
        );
        spec.nonclient = Some(Nonclient::new(
            Rect::new(0.0, 0.0, 0.0, client_border(style)[1]),
            super::window_styles::WindowKind::Dialog(0x1b),
            MIN_SIZE,
        ));
        let window = tree.add(root, spec);
        tree.set_identity(window, Some(CHILD_CODE), Some(FRAME_NAME));
        tree.anchor_window(window, PREF_WINDOW, ANCHOR);
        let out = Self::build(tree, window, &TABS);
        out.layout(tree, None);
        tree.raise_top_level(window);
        out
    }

    /// The mobile page: its parts in `window`, which is the Skills window,
    /// with the skills' tab first and shown.
    pub fn open_in(tree: &mut Tree, window: FrameId) -> Self {
        let [factions, titles, account] = TABS;
        Self::build(tree, window, &[SKILLS_TAB, factions, titles, account])
    }

    /// The frames in `window`; `labels` are the tabs', [`TABS`] last.
    #[allow(clippy::too_many_lines, reason = "one window build, child by child")]
    fn build(tree: &mut Tree, window: FrameId, labels: &[u32]) -> Self {
        let zero = Rect::default();
        let joined = labels.len() > TABS.len();
        let portrait = tree.add(
            window,
            FrameSpec::new(
                zero,
                Box::new(Portrait {
                    doll: Some(PORTRAIT_DOLL),
                }),
            ),
        );
        tree.set_identity(portrait, Some(4), None);
        tree.set_mouse_enabled(portrait, false);
        tree.set_visible(portrait, !joined);
        let page = tree.add(window, FrameSpec::new(zero, Box::new(PageBody)));
        tree.set_identity(page, Some(5), None);
        let tabs: Vec<FrameId> = labels
            .iter()
            .enumerate()
            .map(|(i, &id)| {
                tree.add(
                    page,
                    FrameSpec::new(
                        zero,
                        Box::new(Tab::new(LabelText::client(id), TextSource::Runtime, i == 0)),
                    ),
                )
            })
            .collect();
        for (i, &t) in tabs.iter().enumerate() {
            tree.set_layer(t, page_tab_layer(i == 0));
        }
        // Each page in a page item: the panel, the page inside its client border.
        let items: Vec<FrameId> = labels
            .iter()
            .enumerate()
            .map(|(i, _)| {
                let item = tree.add(page, FrameSpec::new(zero, Box::new(PageItem)));
                tree.set_mouse_enabled(item, false);
                tree.set_visible(item, i == 0);
                item
            })
            .collect();
        let skills = items.first().filter(|_| joined).map(|&item| {
            let body = tree.add(item, FrameSpec::new(zero, Box::new(PageBody)));
            tree.set_mouse_enabled(body, false);
            body
        });
        let bodies: Vec<FrameId> = items
            .iter()
            .skip(usize::from(joined))
            .enumerate()
            .map(|(i, &item)| {
                let control: Box<dyn Control> = if i == LADDER_PAGE {
                    Box::new(PageBody)
                } else {
                    Box::new(PageView)
                };
                let body = tree.add(item, FrameSpec::new(zero, control));
                tree.set_mouse_enabled(body, false);
                body
            })
            .collect();
        // The Factions rows scroll in the page's view ([`PageView`]).
        let factions_body = bodies.first().copied().unwrap_or(page);
        let factions_view = tree.add(
            factions_body,
            FrameSpec::new(zero, Box::new(ScrollView::new(0.0))),
        );
        let factions: Vec<FrameId> = (0..FACTIONS)
            .map(|f| {
                let id = tree.add(
                    factions_view,
                    FrameSpec::new(zero, Box::new(FactionEntry::new(f))),
                );
                tree.set_mouse_enabled(id, false);
                id
            })
            .collect();
        let account_view = bodies
            .get(LADDER_PAGE)
            .map(|&body| tree.add(body, FrameSpec::new(zero, Box::new(ScrollView::new(0.0)))));
        let account = account_view.map(|view| account::AccountPage::open(tree, view));
        let xp = tree.add(
            window,
            FrameSpec::new(zero, Box::new(StatBar::new(pages::XP_SKIN))),
        );
        tree.set_identity(xp, Some(3), None);
        tree.set_mouse_enabled(xp, false);
        let lines = pages::STATS_PANE.map(|stat| {
            let id = tree.add(window, FrameSpec::new(zero, Box::new(StatLine::new(stat))));
            tree.set_mouse_enabled(id, false);
            id
        });
        let profession = tree.add(
            window,
            FrameSpec::new(
                zero,
                // No colour of its own: text style 7's.
                Box::new(Label::new(
                    LabelText::Client(TextSlot::new(StringKey::Id(TITLE))),
                    TextSource::Runtime,
                    PROFESSION_STYLE,
                    effect::SHADOW,
                    LayoutFlags(LayoutFlags::NO_WRAP),
                )),
            ),
        );
        tree.set_identity(profession, Some(8), None);
        tree.set_mouse_enabled(profession, false);
        tree.set_visible(profession, false);
        let name = tree.add(
            window,
            FrameSpec::new(
                zero,
                Box::new(
                    Label::new(
                        LabelText::Client(TextSlot::new(StringKey::Id(TITLE))),
                        TextSource::Runtime,
                        NAME_STYLE,
                        effect::SHADOW,
                        LayoutFlags(LayoutFlags::NO_WRAP),
                    )
                    .with_colour(NAME_COLOUR),
                ),
            ),
        );
        tree.set_identity(name, Some(6), None);
        tree.set_mouse_enabled(name, false);
        tree.set_visible(name, false);
        Self {
            window,
            portrait,
            name,
            page,
            tabs,
            items,
            bodies,
            skills,
            active: 0,
            profession,
            xp,
            lines,
            factions_view,
            factions,
            shown: vec![pages::FACTION_BALTHAZAR],
            account_view,
            account,
            least_w: std::cell::Cell::new(0.0),
        }
    }

    /// The skills' tab's body on the mobile page.
    #[must_use]
    pub const fn skills_body(&self) -> Option<FrameId> {
        self.skills
    }

    /// The player's coded name (`None` hides the line until it is known).
    pub fn set_name(&self, tree: &mut Tree, name: Option<StringKey>) {
        if let Some(key) = name
            && let Some(l) = tree.control_mut::<Label>(self.name)
        {
            l.set_key(key);
        }
        tree.set_visible(self.name, name.is_some());
    }

    /// Shows the controlled agent's professions; `None` or primary 0 hides
    /// the line.
    pub fn set_profession(&self, tree: &mut Tree, professions: Option<(u8, u8)>) {
        let name = |p: u8| eden_client::profession_string_id(p).filter(|_| p != 0);
        let key =
            professions.and_then(
                |(primary, secondary)| match (name(primary), name(secondary)) {
                    (Some(p), Some(s)) => StringKey::nested(PROFESSION_PAIR, &[p, s]),
                    (Some(p), None) => Some(StringKey::Id(p)),
                    (None, _) => None,
                },
            );
        if let Some(key) = key
            && let Some(l) = tree.control_mut::<Label>(self.profession)
        {
            l.set_key(key);
        }
        tree.set_visible(self.profession, key.is_some());
    }

    /// Fills the stats pane (the XP bar and the two stats) and the Factions
    /// page, each frame.
    pub fn set_stats(&mut self, tree: &mut Tree, stats: &HeroStats) {
        let get = |s: usize| stats.values.get(s).copied().unwrap_or(0);
        let xp = get(pages::STAT_EXPERIENCE).unsigned_abs();
        // The same range the level progress frame uses
        // (`player_stats::xp_bar`).
        let (max, curr) = eden_client::player_stats::xp_bar(xp);
        if let Some(bar) = tree.control_mut::<StatBar>(self.xp) {
            bar.set(max, curr, StringKey::numbered(pages::XP_TEXT, &[xp]));
        }
        for (&id, stat) in self.lines.iter().zip(pages::STATS_PANE) {
            if let Some(l) = tree.control_mut::<StatLine>(id) {
                l.set_value(get(stat));
            }
        }
        for (f, &id) in self.factions.iter().enumerate() {
            let curr = pages::FACTION_STATS
                .get(f)
                .map_or(0, |&s| get(s).unsigned_abs());
            let max = stats.faction_max.get(f).copied().unwrap_or(0);
            if let Some(e) = tree.control_mut::<FactionEntry>(id) {
                e.set(curr, max);
            }
        }
        let shown = pages::shown_factions(&stats.values, stats.campaign);
        if shown != self.shown {
            self.shown = shown;
            self.layout_factions(tree);
        }
    }

    /// Fills the account page.
    pub fn set_account(&self, tree: &mut Tree, view: &account::AccountView) {
        if let Some(p) = &self.account {
            p.set(tree, view);
        }
    }

    /// Shows page `i` of [`TABS`] (a tab's click; the shots).
    pub fn select(&mut self, tree: &mut Tree, i: usize) {
        let skip = usize::from(self.skills.is_some());
        if let Some(&t) = self.tabs.iter().skip(skip).nth(i) {
            let _ = self.notify(tree, Notify::CheckedOn(t));
        }
    }

    /// The Titles page's body, for the title rows when their data lands
    /// (`StoC` 244, the display select `CtoS` 88).
    #[must_use]
    pub fn titles_body(&self) -> Option<FrameId> {
        self.bodies.get(TITLES_PAGE).copied()
    }

    /// Shows the toggle's key name after the caption.
    pub fn set_hotkey(&self, tree: &mut Tree, key: Option<LabelText>) {
        if let Some(w) = tree.control_mut::<Window>(self.window) {
            w.set_title_hotkey(key);
        }
    }

    /// The tab shown.
    #[must_use]
    pub const fn active(&self) -> usize {
        self.active
    }

    /// A notify for the window.
    pub fn notify(&mut self, tree: &mut Tree, n: Notify) -> HeroWindowNotify {
        if let Notify::CloseClicked(id) = n
            && id == self.window
        {
            return HeroWindowNotify::Closed;
        }
        if let Notify::CheckedOn(id) | Notify::Activated(id) = n
            && let Some(i) = self.tabs.iter().position(|&t| t == id)
        {
            self.active = i;
            for (j, &t) in self.tabs.iter().enumerate() {
                if let Some(tab) = tree.control_mut::<Tab>(t) {
                    tab.set_checked(j == i);
                }
                tree.set_layer(t, page_tab_layer(j == i));
            }
            for (j, &b) in self.items.iter().enumerate() {
                tree.set_visible(b, j == i);
            }
            return HeroWindowNotify::Consumed;
        }
        HeroWindowNotify::Pass(n)
    }

    /// Places every frame for the window's size; `res` measures the tabs'
    /// labels once they land (else each takes `TAB_FALLBACK_W`).
    pub fn layout(&self, tree: &mut Tree, mut res: Option<&mut Resources>) {
        let Some(frame) = tree.rect(self.window) else {
            return;
        };
        let [left, top, right, bottom] = tree.content_inset(self.window);
        let w = (frame.w - left - right).max(0.0);
        let h = (frame.h - top - bottom).max(0.0);
        tree.set_rect(self.portrait, Rect::new(left, top, DOLL, DOLL));
        let nx = left + DOLL + DOLL_GAP;
        let text_block = self.layout_name(tree, [nx, top], (left + w - nx).max(0.0));
        // Below the taller of the doll and the name block, then 2: the stats
        // docked across the full width, then 4, then the page.
        let sy = top + DOLL.max(text_block) + UNDER_DOLL;
        let py = self.layout_stats(tree, [left, sy], w, res.as_deref_mut()) + STATS_TRIM;
        let page = Rect::new(left, py, w, (top + h - py).max(0.0));
        let measured = res.is_some();
        self.layout_page(tree, page, res.as_deref_mut());
        // OURS: the window's least width holds the tab row (the client's
        // `SizeMin` cuts it in longer languages); a narrower window grows to
        // it, its left edge kept.
        let strip = self
            .tabs
            .last()
            .and_then(|&t| tree.rect(t))
            .map_or(0.0, |r| r.x + r.w);
        let least = (left + strip + right).max(MIN_SIZE[0]);
        if !measured || (self.least_w.get() - least).abs() < 0.01 {
            return;
        }
        self.least_w.set(least);
        tree.set_min_size(self.window, [least, MIN_SIZE[1]]);
        if frame.w < least {
            tree.set_rect(self.window, Rect::new(frame.x, frame.y, least, frame.h));
            self.layout(tree, res);
        }
    }

    /// The mobile page's head at `at`, `width` wide: the name, the profession
    /// and the stats. Returns where it ends.
    pub fn layout_column(&self, tree: &mut Tree, at: [Unit; 2], width: Unit) -> Unit {
        let [x, y] = at;
        let text_w = (width - COLUMN_NAME_ROOM).max(0.0);
        let text_block = self.layout_name(tree, [x + DOLL_GAP, y], text_w);
        self.layout_stats(tree, [x, y + text_block + UNDER_DOLL], width, None)
    }

    /// The name and the profession from `at`, `width` wide; returns their
    /// height with the room over them.
    fn layout_name(&self, tree: &mut Tree, at: [Unit; 2], width: Unit) -> Unit {
        let [nx, top] = at;
        // The name then the profession, each at its native height, 6 apart.
        let text_h = |style| super::screens::char_select::text_height(style, tree.scale());
        let (name_h, prof_h) = (text_h(NAME_STYLE), text_h(PROFESSION_STYLE));
        tree.set_rect(self.name, Rect::new(nx, top + NAME_TOP, width, name_h));
        tree.set_rect(
            self.profession,
            Rect::new(
                nx,
                top + NAME_TOP + name_h + NAME_PROFESSION_GAP,
                width,
                prof_h,
            ),
        );
        NAME_TOP + name_h + NAME_PROFESSION_GAP + prof_h
    }

    /// The stats from `at`, `sw` wide; returns where they end.
    fn layout_stats(
        &self,
        tree: &mut Tree,
        at: [Unit; 2],
        sw: Unit,
        mut res: Option<&mut Resources>,
    ) -> Unit {
        let [sx, ly] = at;
        // The bar across the pane's bottom, the two stats at the left and right
        // just above it, no gap; the pane is as tall as both.
        let scale = *tree.scale();
        let bar_h = pages::bar_h(&scale);
        let line_h = pages::line_h(&scale);
        // Each line at its native width (half the pane less [`STAT_GAP`] until
        // its texts land), so a value box sits just after its label.
        let half = ((sw - STAT_GAP) * 0.5).max(0.0);
        let [l0, l1] = self.lines;
        let mut native = |id: FrameId| {
            res.as_deref_mut()
                .and_then(|r| {
                    tree.control_mut::<StatLine>(id)
                        .and_then(|l| l.native_width(r, &scale))
                })
                .map_or(half, |w| w.min(half))
        };
        let (w0, w1) = (native(l0), native(l1));
        tree.set_rect(l0, Rect::new(sx, ly, w0, line_h));
        tree.set_rect(l1, Rect::new(sx + sw - w1, ly, w1, line_h));
        tree.set_rect(self.xp, Rect::new(sx, ly + line_h, sw, bar_h));
        ly + line_h + bar_h
    }

    /// The tabs and their pages in `page`.
    pub fn layout_page(&self, tree: &mut Tree, page: Rect, mut res: Option<&mut Resources>) {
        tree.set_rect(self.page, page);
        let scale = *tree.scale();
        let mut x = TAB_STRIP_X;
        for &t in &self.tabs {
            let measured = res.as_deref_mut().and_then(|r| {
                tree.control_mut::<Tab>(t)
                    .and_then(|tab| tab.native_width(r, &scale, t))
            });
            let tw = measured.unwrap_or(TAB_FALLBACK_W).max(2.0 * TAB_SIDE);
            tree.set_rect(t, Rect::new(x, 0.0, tw, TAB_HEIGHT.min(page.h)));
            x += tw;
        }
        // Each page fills the rest under the strip, `PAGE_OVERLAP` up into
        // it.
        let page_top = (TAB_HEIGHT - PAGE_OVERLAP).max(0.0);
        let item = Rect::new(0.0, page_top, page.w, (page.h - page_top).max(0.0));
        for &i in &self.items {
            tree.set_rect(i, item);
        }
        // Each page inside its item's client border.
        let body = page_item_client(item.w, item.h);
        for &b in self.bodies.iter().chain(&self.skills) {
            tree.set_rect(b, body);
        }
        self.layout_factions(tree);
        let [bl, bt, br, bb] = BOX_BORDER;
        if let (Some(p), Some(view)) = (&self.account, self.account_view) {
            // The ladder page's view over the whole body; its frames laid
            // out again at the width left of the bar once they are taller.
            let all = Rect::new(0.0, 0.0, body.w, body.h);
            tree.set_rect(view, all);
            let width = |w: Unit| (w - bl - br).max(0.0);
            let mut total = p.layout(tree, [bl, bt], width(all.w), res.as_deref_mut()) + bb;
            let narrow = content_width(all, total);
            if narrow < all.w {
                total = p.layout(tree, [bl, bt], width(narrow), res) + bb;
            }
            fit_view(tree, view, all, total);
        }
    }

    /// The Factions page's rows in its body.
    fn layout_factions(&self, tree: &mut Tree) {
        let Some(body) = self.bodies.first().and_then(|&b| tree.rect(b)) else {
            return;
        };
        let scale = *tree.scale();
        // The Factions list: the view inside the box's border, the shown rows
        // stacked in list order from its top, each as tall as its place (first
        // or last) asks, left of the bar when they are taller than the view.
        let [bl, bt, br, bb] = BOX_BORDER;
        let inside = Rect::new(
            bl,
            bt,
            (body.w - bl - br).max(0.0),
            (body.h - bt - bb).max(0.0),
        );
        tree.set_rect(self.factions_view, inside);
        let n = self.shown.len();
        let heights: Vec<Unit> = (0..n)
            .map(|row| pages::entry_h(&scale, row == 0, row.saturating_add(1) == n))
            .collect();
        let total: Unit = heights.iter().sum();
        let row_w = content_width(inside, total);
        let mut y = 0.0;
        for ((row, &f), h) in self.shown.iter().enumerate().zip(heights) {
            let Some(&id) = self.factions.get(f) else {
                continue;
            };
            if let Some(e) = tree.control_mut::<FactionEntry>(id) {
                e.set_list_flags(row == 0, row.saturating_add(1) == n);
            }
            tree.set_rect(id, Rect::new(0.0, y, row_w, h));
            y += h;
        }
        fit_view(tree, self.factions_view, inside, total);
        for (f, &id) in self.factions.iter().enumerate() {
            tree.set_visible(id, self.shown.contains(&f));
        }
    }

    /// Closes it.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.window);
    }
}

#[cfg(test)]
mod tests {
    use super::{FACTIONS, HeroStats, HeroWindow, MIN_SIZE, STATS, ScrollView, pages};
    use crate::game::{GameInput, Rect, overflow};

    /// The portrait has no background of its own: with no art loaded it adds no
    /// quad, only its scene, the first thing it draws. Fails with the posse's
    /// solid `0xff100060` back.
    #[test]
    fn the_portrait_has_no_background() {
        use super::Portrait;
        use crate::game::{Control, DeviceRect, DrawList, FrameId, FrameView};
        let tree = crate::game::test_support::tree([1280, 800]);
        let mut res = crate::game::test_support::resources();
        let mut out = DrawList::new(DeviceRect {
            x: 0.0,
            y: 0.0,
            w: 1280.0,
            h: 800.0,
        });
        let portrait = Portrait {
            doll: Some(super::PORTRAIT_DOLL),
        };
        let view = FrameView::new(FrameId(1), Rect::new(10.0, 10.0, 52.0, 52.0), tree.scale());
        portrait.draw(&view, &mut out, &mut res);
        assert!(out.draws().is_empty(), "{} draws", out.draws().len());
        let (_, viewports, _) = out.into_parts();
        assert_eq!(viewports.len(), 1);
        assert_eq!(
            viewports.first().map(|v| v.at),
            Some(0),
            "nothing behind the scene"
        );
    }

    /// The stats pane: each value sits in a box ([`pages::value_box`], at least
    /// 23 + 12 wide) at the right of its line, each line at its native width
    /// (Level at the left, Skill Points at the right edge) and as tall as the box
    /// inside the line's border, the bar under them. Fails if the value is drawn
    /// bare (no box art), the lines take half the pane each, or the line is the
    /// old 18.
    #[test]
    fn the_stat_values_sit_in_boxes_after_their_labels() {
        use std::sync::Arc;

        use eden_client::ui_strings::{Landed, StringKey, UiText};

        use super::super::skills_window::parts::BOX_ART;
        use super::{STAT_GAP, StatLine, Unit};
        use crate::game::ui_art::RichText;
        use crate::game::{Control, DrawList, FrameView, Resources};

        let land = |res: &mut Resources, key: StringKey, text: &str| {
            let _ = res.strings().get(key);
            let epoch = res.strings().epoch();
            res.strings().land(Landed {
                key,
                epoch,
                result: Ok(Arc::new(UiText::from_rich(RichText::from_text(text)))),
            });
        };
        let mut res = crate::game::test_support::resources();
        crate::game::test_support::insert_ascii_faces(&mut res);
        res.insert_image(crate::game::ui_art::UiImage {
            file_id: BOX_ART,
            width: 32,
            height: 32,
            rgba: vec![0xff; 32 * 32 * 4].into(),
        });
        let mut tree = crate::game::test_support::tree([1280, 800]);
        let mut w = HeroWindow::open(&mut tree, false);
        let mut values = [0; STATS];
        values[pages::STATS_PANE[0]] = 20;
        w.set_stats(
            &mut tree,
            &HeroStats {
                values,
                ..HeroStats::default()
            },
        );
        for (stat, text) in pages::STATS_PANE
            .into_iter()
            .zip(["Level:", "Skill Points:"])
        {
            land(&mut res, StringKey::Id(pages::stat_label(stat)), text);
        }
        for (v, text) in [(20, "20"), (0, "0")] {
            land(&mut res, pages::stat_value(v).expect("a key"), text);
        }
        w.layout(&mut tree, Some(&mut res));
        let scale = *tree.scale();
        let [l0, l1] = w.lines;
        let (r0, r1) = (
            tree.rect(l0).unwrap_or_default(),
            tree.rect(l1).unwrap_or_default(),
        );
        let bar = tree.rect(w.xp).unwrap_or_default();
        let line_h = pages::line_h(&scale);
        assert!(line_h > 18.0, "{line_h}");
        assert_eq!((r0.h, r1.h), (line_h, line_h));
        assert_eq!(bar.y, r0.bottom(), "the bar under the lines");
        assert_eq!(r0.x, bar.x, "Level at the left");
        assert_eq!(r1.right(), bar.right(), "Skill Points at the right");
        let half = (bar.w - STAT_GAP) * 0.5;
        assert!(r0.w < half && r1.w < half, "{r0:?} {r1:?} {half}");
        // The box: the art drawn at the line's right, inside its border.
        let art = res.image(BOX_ART).expect("art").0.texture_id();
        let line = tree.control_mut::<StatLine>(l0).expect("the line");
        let view = FrameView::new(l0, r0, &scale);
        let mut out = DrawList::new(scale.to_device(r0));
        line.draw(&view, &mut out, &mut res);
        let xs: Vec<f32> = out
            .into_draws()
            .iter()
            .filter(|d| d.mesh.texture_id == art)
            .flat_map(|d| d.mesh.vertices.iter().map(|v| v.pos.x))
            .collect();
        assert!(!xs.is_empty(), "the value box is drawn");
        let right = xs.iter().copied().fold(f32::MIN, f32::max);
        let left = xs.iter().copied().fold(f32::MAX, f32::min);
        let device = |x: Unit| scale.to_device(Rect::new(x, 0.0, 0.0, 0.0)).x;
        let edge = device(r0.right() - pages::STAT_BORDER);
        assert!((right - edge).abs() < 0.5, "{right} {edge}");
        let least = device(pages::VALUE_MIN_W + 12.0) - device(0.0);
        assert!(right - left >= least - 0.5, "{left} {right} {least}");
    }

    /// Each page is inside a page item (the panel), 8 in and 12 down; the
    /// account page's stat list is at its native width, at least 120, not the
    /// page's, so "Reward Points:" has its value beside it.
    #[test]
    fn pages_sit_in_page_items_and_the_ladder_stat_is_native_width() {
        let mut tree = crate::game::test_support::tree([1280, 800]);
        let w = HeroWindow::open(&mut tree, false);
        w.layout(&mut tree, None);
        for (&item, &body) in w.items.iter().zip(&w.bodies) {
            assert_eq!(tree.parent(body), Some(item));
            let (i, b) = (
                tree.abs_rect(item).unwrap_or_default(),
                tree.abs_rect(body).unwrap_or_default(),
            );
            assert_eq!((b.x - i.x, b.y - i.y), (8.0, 12.0), "{i:?} {b:?}");
        }
        let account = w.account.expect("the ladder page");
        let stat = tree.rect(account.stat_frame()).unwrap_or_default();
        let view = tree
            .rect(w.account_view.expect("its view"))
            .unwrap_or_default();
        assert!(view.w > 120.0, "{view:?}");
        assert_eq!(stat.w, 120.0);
    }

    /// **The window's least width holds its tab row**: with long tab labels the
    /// window's minimum grows to the row and a narrower window widens to it;
    /// short labels keep the form's `SizeMin`. Catches the minimum left at
    /// `SizeMin`.
    #[test]
    fn the_window_is_never_narrower_than_its_tab_row() {
        use std::sync::Arc;

        use eden_client::ui_strings::{Landed, StringKey, UiText};

        use crate::game::{Resources, ui_art::RichText};

        let land = |res: &mut Resources, id: u32, text: &str| {
            let key = StringKey::Id(id);
            let _ = res.strings().get(key);
            let epoch = res.strings().epoch();
            res.strings().land(Landed {
                key,
                epoch,
                result: Ok(Arc::new(UiText::from_rich(RichText::from_text(text)))),
            });
        };
        let mut res = crate::game::test_support::resources();
        crate::game::test_support::insert_ascii_faces(&mut res);
        let mut tree = crate::game::test_support::tree([1280, 800]);
        let w = HeroWindow::open(&mut tree, false);
        for (id, text) in super::TABS.into_iter().zip(["A", "B", "C"]) {
            land(&mut res, id, text);
        }
        w.layout(&mut tree, Some(&mut res));
        assert_eq!(tree.resize_min(w.window)[0], MIN_SIZE[0], "short labels");
        for (id, text) in super::TABS.into_iter().zip([
            "Fraktionsruf_und_Verbuendete",
            "Titel_und_Auszeichnungen",
            "Accountweite_Rangliste",
        ]) {
            land(&mut res, id, text);
        }
        let at = tree.rect(w.window).expect("the window");
        tree.set_window_rect(w.window, Rect::new(at.x, at.y, MIN_SIZE[0], MIN_SIZE[1]));
        w.layout(&mut tree, Some(&mut res));
        let strip = w
            .tabs
            .last()
            .and_then(|&t| tree.rect(t))
            .map(|r| r.x + r.w)
            .expect("the tabs");
        let [left, _, right, _] = tree.content_inset(w.window);
        let least = left + strip + right;
        assert!(least > MIN_SIZE[0], "the labels are long: {least}");
        assert!((tree.resize_min(w.window)[0] - least).abs() < 0.01);
        let now = tree.rect(w.window).expect("the window");
        assert!((now.w - least).abs() < 0.01, "{} vs {least}", now.w);
    }

    /// The Factions rows are a scrolled list, and the ladder page is one too: at
    /// the window's minimum every row stays inside the window (the view clips)
    /// and can be scrolled to. Fails with the rows straight in the page body, or
    /// no range.
    #[test]
    fn the_factions_and_ladder_pages_scroll_at_the_minimum() {
        let mut tree = crate::game::test_support::tree([1280, 800]);
        let mut w = HeroWindow::open(&mut tree, false);
        // Every faction shown (the Factions campaign).
        w.set_stats(
            &mut tree,
            &HeroStats {
                values: [0; STATS],
                faction_max: [1; FACTIONS],
                campaign: Some(pages::FACTIONS_CAMPAIGN),
            },
        );
        let at = tree.rect(w.window).expect("the window");
        tree.set_window_rect(w.window, Rect::new(at.x, at.y, MIN_SIZE[0], MIN_SIZE[1]));
        let _ = tree.input(GameInput::PointerLeft);
        w.layout(&mut tree, None);
        let mut views = vec![w.factions_view];
        views.extend(w.account_view);
        for page in 0..super::TABS.len() {
            w.select(&mut tree, page);
            // Unmeasured (no fonts), the tabs take their stand-in width.
            let found: Vec<_> = overflow::census(&mut tree, &[])
                .into_iter()
                .filter(|o| !w.tabs.contains(&o.frame))
                .collect();
            assert_eq!(found, Vec::new(), "page {page}");
        }
        let rows: f32 = (0..FACTIONS)
            .map(|r| pages::entry_h(tree.scale(), r == 0, r + 1 == FACTIONS))
            .sum();
        let v = tree
            .control_mut::<ScrollView>(w.factions_view)
            .expect("the view");
        assert!(
            (v.content_height() - rows).abs() < 0.01,
            "{}",
            v.content_height()
        );
        for view in views {
            assert!(tree.clips_children(view));
        }
    }
}
