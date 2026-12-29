//! The observer window (`B`, Observer Mode): the
//! observable games (`413`) grouped by category, as an [`ObserverView`] the
//! host builds, its user actions out as [`ObserverNotify`].
//!
//! | Part | What |
//! |---|---|
//! | [`ObserverWindow`] | `ObserveSelect`: caption, close box, resizable; title `0x33b`, hotkey `B`; `[GmView-Dialog] ObserveSelect = 312,134 400x500` (no anchor: centre-relative), min `300x200` |
//! | what it holds | the help text (`0x33f`); a bordered box (box 134698) with a text while no game is listed (`0x340`); the auto-select; the game list (hidden until there is one); a Close button `0x28` (not on the mobile menu); an Observe button `0x33b`, disabled until a choice |
//! | [`ObserverWindow::layout`] | the help text at the top; a blank line; the auto-select; a blank line; the buttons (bottom-right, right to left) at least 120 wide; the list or the text fills the rest |
//! | the list | a bordered view of the categories, by category code ascending; with no game chosen, the first category's first game is chosen |
//! | a category | the group header with the category's name, open unless pref flag `0x1b + category` is set (categories below 9); under it the games, in order, shown while open; they stack |
//! | a game | `TxtEvent` (events 1–24: the coded event name, text style 7), `TxtTitle` (the coded game name, one line for an event else wrapping, soft shadow), `Icon` (a cell of [`ICON_LIST`], `eden_client::observer::icon_cell`; none without one), `Select` (layer −2); form `[ObGameEntry]` / `[ObGameEntry-SpecialEvent]` `DefSize 200,40`. The title's wire runs (the teams' coded names, a guild's rank) fill its slots; its colour `0xfff0f0f0`, chosen `0xffffeab8` |
//! | [`GameCard`] | `TxtTeam1` / `TxtTeam2` (style 8), `TxtVersus` (`0x341`, soft shadow), `TabardTeam1` / `TabardTeam2` (layers −2 / −1), `TxtMission` (style 7), `TxtTime`, `ImgMission`, all hidden until a game; form `ObGameCard`. A chosen game shows them: each tabard (`eden_client::observer::card_tabards`, `eden_client::tabard`); `TxtTeam1` / `TxtTeam2` the teams' coded names in their colours (`eden_client::observer::card_teams`); `TxtMission` the mission's name; `TxtTime` `0x33d` with the elapsed time, re-set every 30 s (`eden_client::observer::CardClock`); `ImgMission` the mission's thumbnail |
//! | the auto-select | a check button (`0xc550`), checked by pref flag `0x1a`; as tall as the button (and the countdown under it) |
//!
//! Eden's divergences: the auto-select's countdown and automatic observe are
//! not done — the box only toggles; the selected game's card ([`GameCard`])
//! draws all eight parts, but a game of neither one nor two teams shows no
//! names or tabards where the client keeps the last game's; a game row is its
//! form's `DefSize` tall (Assumed); the category's open state is kept for the
//! session, not in the prefs.

use std::collections::BTreeSet;
use std::sync::Arc;

use eden_client::tabard::{self, TeamTabard};
use eden_client::ui_art::UiImage;
use eden_client::ui_forms::UiForms;
use eden_client::ui_strings::StringKey;

use super::forms::plain::PlainForms;
use super::guild_window::parts::{Composite, Item, form_rect};
use super::skills_window::parts::{BOX_BORDER, BorderBox, GroupHeader, ImageList, header_h};
use super::skin;
use super::strings::{Shown, TextSlot, shown, slot_values};
use super::text::{self, LabelText, LayoutFlags, TextRequest, effect};
use super::widgets::button::{self, Button, ButtonSkin};
use super::widgets::check_box::CheckBox;
use super::widgets::drop_list::SELECTION;
use super::widgets::scroll_view::ScrollView;
use super::widgets::window_frame::{Window, client_border, style};
use super::{
    Blend, ButtonEvent, Control, DrawList, FrameEvent, FrameId, FrameSpec, FrameView, MouseButton,
    Nonclient, Notify, Rect, Resources, TextSource, Tree, Unit,
};

/// The window's title (`0x33b`, also the Observe button's).
pub const TITLE: u32 = 0x33b;
/// The bound action that toggles it (the `B` hotkey).
pub const TOGGLE_ACTION: u16 = 0xc2;
/// Its window code.
pub const CHILD_CODE: u32 = 0x2d;
/// The form key.
pub const FRAME_NAME: &str = "ObserveSelect";
/// Caption, close box, resizable.
pub const WINDOW_STYLE: u32 = style::CAPTION | style::BUTTON_AREA | style::resizable([true, true]);
/// `[GmView-Dialog] ObserveSelect`: `312,134 400x500`, no anchor, at 1024 × 768.
pub const DEFAULT_RECT: Rect = Rect::new(312.0, 134.0, 400.0, 500.0);
/// Its `SizeMin`.
pub const MIN_SIZE: [Unit; 2] = [300.0, 200.0];
/// Its preference-window id.
const PREF_WINDOW: super::layout::WindowKey = super::layout::WindowKey(0x48);
/// The help text.
pub const HELP_TEXT: u32 = 0x33f;
/// The text while no game is listed.
const EMPTY_TEXT: u32 = 0x340;
/// The Close button's text.
const CLOSE_TEXT: u32 = 0x28;
/// The auto-select's text.
const AUTO_TEXT: u32 = 0xc550;
/// A button's least width.
const BUTTON_MIN_W: Unit = 120.0;
/// `[ObGameEntry]` `DefSize 200,40`: a game's height (Assumed).
const ENTRY_H: Unit = 40.0;
/// Room for the view's scroll bar (16 wide, 4 off).
const SCROLL_ROOM: Unit =
    super::widgets::scroll_bar::BAR_WIDTH + super::widgets::scroll_bar::CONTENT_GAP;
/// `TxtEvent`'s text style.
const EVENT_STYLE: u32 = 7;
/// A game's `Icon` sheet; the cell is `eden_client::observer::icon_cell`'s.
pub const ICON_LIST: ImageList = ImageList {
    file: 158_156,
    cell: [24, 24],
    sheet: [256, 128],
};
/// `TxtTitle`'s colour, unchosen.
const TITLE_COLOUR: [u8; 4] = [0xf0, 0xf0, 0xf0, 0xff];
/// … chosen.
const CHOSEN_COLOUR: [u8; 4] = [0xff, 0xea, 0xb8, 0xff];
/// The card's form.
const CARD_FORM: &str = "ObGameCard";
/// `[ObGameCard]` `DefSize 232,104`: the card's height (Assumed).
const CARD_H: Unit = 104.0;
/// `TxtVersus`'s text.
const VERSUS_TEXT: u32 = 0x341;
/// The tabards' style: the half-resolution composite.
const TABARD_STYLE: u32 = 0;
/// A tabard's width to height: 1: 2.
const TABARD_ASPECT: Unit = 0.5;
/// `TxtTeam1` / `TxtTeam2`'s text style; no effects.
const TEAM_STYLE: u32 = 8;
/// `TxtMission`'s. `TxtTime` sets none (the control's default).
const MISSION_STYLE: u32 = 7;
/// `TxtTitle` without an event: v-centred, wraps.
const WRAP_CENTRED: LayoutFlags = LayoutFlags(LayoutFlags::V_CENTRE);
/// `TxtEvent`, an event's `TxtTitle`, the card's texts: v-centred, one line.
const LINE_CENTRED: LayoutFlags = LayoutFlags(LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP);

/// Eden's own layout, for a run without the archive.
pub(in crate::game) static PLAIN: PlainForms = PlainForms::new(
    "\
[ObGameEntry] 200 40
*
26 Icon:26 TxtTitle
*
=  Select
[ObGameEntry-SpecialEvent] 200 40
14 Icon:34 TxtEvent
14 Icon:34 TxtTitle
*
=  Select
[ObGameCard] 232 104
16 ImgMission:82 TabardTeam1:~38 TxtTeam1~
16 ImgMission:82 TabardTeam1:~38 TxtVersus~
16 ImgMission:82 TabardTeam2:~38 TxtTeam2~
16 ImgMission:82 TabardTeam2:~38 TxtMission~
16 .:126 TxtTime~",
);

/// One game.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GameView {
    /// The game's id (`CtoS 142`'s).
    pub key: u32,
    /// `TxtTitle`: the coded game name.
    pub title: StringKey,
    /// `TxtEvent` for a special event (events 1–24): the coded event name.
    pub event: Option<StringKey>,
    /// `Icon`'s cell in [`ICON_LIST`]; `None`: no `Icon` child.
    pub icon: Option<u32>,
    /// The card's two tabards (`eden_client::observer::card_tabards`);
    /// `None`: neither is set.
    pub tabards: Option<[TeamTabard; 2]>,
    /// The card's `TxtTeam1` / `TxtTeam2` (`eden_client::observer::
    /// card_teams`); `None`: neither is set.
    pub teams: Option<[CardText; 2]>,
    /// The card's `TxtMission`: the mission's name.
    pub mission: Option<StringKey>,
    /// The card's `ImgMission`: the mission's thumbnail file, 0 for none
    /// (drawn magenta).
    pub thumbnail: u32,
}

/// One of the card's team names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CardText {
    /// The text.
    pub name: StringKey,
    /// The text colour, ARGB.
    pub colour: u32,
}

/// One category.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CategoryView {
    /// The UI category.
    pub key: u32,
    /// The category's name, coded.
    pub header: StringKey,
    /// Open.
    pub open: bool,
    /// The games, in order.
    pub games: Vec<GameView>,
}

/// What the window shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ObserverView {
    /// The categories, in order.
    pub categories: Vec<CategoryView>,
    /// The auto-select box (pref flag `0x1a`).
    pub auto_select: bool,
}

/// What a notify did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObserverNotify {
    /// Not this window's.
    Pass(Notify),
    /// Taken, nothing for the host.
    Consumed,
    /// The close box or the Close button.
    Closed,
    /// A category's header.
    Toggle(u32),
    /// The auto-select box.
    AutoSelect(bool),
    /// Observe: the button, or a game's double click.
    Observe(u32),
}

/// A game row: the selection art when chosen, the texts at their form rects. A
/// press selects, a double press observes.
#[derive(Debug)]
pub struct GameEntry {
    title: TextSlot,
    event: Option<TextSlot>,
    icon: Option<u32>,
    selected: bool,
    title_rect: Rect,
    event_rect: Rect,
    select_rect: Rect,
    icon_rect: Rect,
}

impl GameEntry {
    fn new(v: &GameView) -> Self {
        Self {
            title: TextSlot::new(v.title),
            event: v.event.map(TextSlot::new),
            icon: v.icon,
            selected: false,
            title_rect: Rect::default(),
            event_rect: Rect::default(),
            select_rect: Rect::default(),
            icon_rect: Rect::default(),
        }
    }

    /// The same game's view again: its texts and icon may have moved.
    fn set(&mut self, v: &GameView) {
        if self.title.key() != v.title {
            self.title = TextSlot::new(v.title);
        }
        if self.event.as_ref().map(TextSlot::key) != v.event {
            self.event = v.event.map(TextSlot::new);
        }
        self.icon = v.icon;
    }

    /// One text, laid out by `flags`
    /// ([`WRAP_CENTRED`] / [`LINE_CENTRED`]), in text style `style` with
    /// `effects` and `colour` (`None`: the style's).
    fn line(
        slot: &TextSlot,
        rect: Rect,
        (style, effects, colour, flags): (u32, u32, Option<[u8; 4]>, LayoutFlags),
        view: &FrameView<'_>,
        out: &mut DrawList,
        res: &mut Resources,
    ) {
        let Some((t, generation)) = shown(slot, res.strings()) else {
            return;
        };
        // The coded game name's team names (and their rank) are wire runs:
        // the slots carry them.
        let slots = match &t {
            Shown::Text(resolved) => slot_values(resolved),
            Shown::Digits(_) => Vec::new(),
        };
        let req = TextRequest {
            text: t.rich(),
            rect: rect.translate([view.rect.x, view.rect.y]),
            style,
            extra_effects: effects,
            colour,
            flags,
            hovered_anchor: None,
            slots: &slots,
            frame: view.id,
            generation,
        };
        text::frame_text(out, res, &req, view);
    }
}

/// The selection art grows the frame's rect by 2 on each side.
const SELECTION_GROW: Unit = 2.0;

impl Control for GameEntry {
    fn kind(&self) -> &'static str {
        "observe_game"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        if self.selected || view.hovered {
            let r = self.select_rect.translate([view.rect.x, view.rect.y]);
            let g = SELECTION_GROW;
            let art = if self.selected {
                SELECTION[1]
            } else {
                SELECTION[0]
            };
            skin::nine_slice(
                out,
                res,
                art,
                Rect::new(r.x - g, r.y - g, r.w + 2.0 * g, r.h + 2.0 * g),
                view.scale,
                [0xff; 4],
                Blend::Alpha,
            );
        }
        if let Some(cell) = self.icon {
            let r = self.icon_rect.translate([view.rect.x, view.rect.y]);
            ICON_LIST.draw(cell, r, view, out, res);
        }
        if let Some(e) = &self.event {
            Self::line(
                e,
                self.event_rect,
                (EVENT_STYLE, 0, None, LINE_CENTRED),
                view,
                out,
                res,
            );
        }
        let colour = if self.selected {
            CHOSEN_COLOUR
        } else {
            TITLE_COLOUR
        };
        // One line for an event, else the title wraps in its two-line rect.
        let flags = if self.event.is_some() {
            LINE_CENTRED
        } else {
            WRAP_CENTRED
        };
        Self::line(
            &self.title,
            self.title_rect,
            (u32::MAX, effect::SOFT_SHADOW, Some(colour), flags),
            view,
            out,
            res,
        );
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        matches!(ev, FrameEvent::Press(_)).then_some(Notify::Activated(view.id))
    }

    fn button(&mut self, view: &FrameView<'_>, ev: ButtonEvent) -> Option<Notify> {
        (ev.button == MouseButton::Primary && ev.pressed && ev.double).then_some(Notify::Selected {
            id: view.id,
            index: DOUBLE,
        })
    }
}

/// The chosen game's card: its tabards, the team names, `TxtVersus`, the
/// mission's name, time and thumbnail (`ImgMission`) at `[ObGameCard]`'s rects,
/// shown while a game is chosen. Each tabard is an image
/// (`TeamTabard::render_with`, upright by `tabard::portrait`), staged under its
/// [`TeamTabard::ui_key`] when laid out with the resources.
#[derive(Debug, Default)]
pub struct GameCard {
    tabards: Option<[TeamTabard; 2]>,
    tabard_rects: [Rect; 2],
    versus_rect: Rect,
    versus: Option<TextSlot>,
    /// `TxtTeam1` / `TxtTeam2` with their RGBA.
    teams: Option<[(TextSlot, [u8; 4]); 2]>,
    team_rects: [Rect; 2],
    mission: Option<TextSlot>,
    mission_rect: Rect,
    time: Option<TextSlot>,
    time_rect: Rect,
    /// `ImgMission`'s file while a game is chosen.
    thumbnail: Option<u32>,
    thumbnail_rect: Rect,
    /// Keys already staged with the resources.
    staged: BTreeSet<u32>,
}

/// ARGB as RGBA.
const fn rgba(argb: u32) -> [u8; 4] {
    let [a, r, g, b] = argb.to_be_bytes();
    [r, g, b, a]
}

impl GameCard {
    /// Renders and stages the tabards not staged yet (a key is stable per
    /// tabard, so a tabard renders once per window).
    fn stage(&mut self, res: &mut Resources) {
        let Some(teams) = self.tabards else {
            return;
        };
        for team in teams {
            let key = team.ui_key(TABARD_STYLE);
            if !self.staged.insert(key) {
                continue;
            }
            let image = team.render_with(TABARD_STYLE, |file_id| {
                res.pixels(file_id).map(|i| tabard::EmblemImage {
                    width: i.width,
                    height: i.height,
                    pixels: i.rgba.to_vec(),
                })
            });
            if let Some(image) = image.map(|i| tabard::portrait(&i)) {
                res.insert_image(UiImage {
                    file_id: key,
                    width: image.width,
                    height: image.height,
                    rgba: Arc::from(image.pixels),
                });
            }
        }
    }
}

impl Control for GameCard {
    fn kind(&self) -> &'static str {
        "observe_game_card"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let Some(teams) = self.tabards else {
            return;
        };
        // `TabardTeam1` at layer −2 under `TabardTeam2` at −1.
        for (team, rect) in teams.iter().zip(self.tabard_rects) {
            let key = team.ui_key(TABARD_STYLE);
            if self.staged.contains(&key) {
                skin::image(
                    out,
                    res,
                    key,
                    None,
                    rect.translate([view.rect.x, view.rect.y]),
                    view.scale,
                    [0xff; 4],
                    Blend::Alpha,
                );
            }
        }
        // Then the other parts at layer 0; every
        // text is one line (`TxtVersus`'s h-centre is moot in a rect sized by
        // its text).
        if let Some(teams) = &self.teams {
            for ((slot, colour), rect) in teams.iter().zip(self.team_rects) {
                GameEntry::line(
                    slot,
                    rect,
                    (TEAM_STYLE, 0, Some(*colour), LINE_CENTRED),
                    view,
                    out,
                    res,
                );
            }
        }
        if let Some(versus) = &self.versus {
            GameEntry::line(
                versus,
                self.versus_rect,
                (u32::MAX, effect::SOFT_SHADOW, None, LINE_CENTRED),
                view,
                out,
                res,
            );
        }
        if let Some(mission) = &self.mission {
            GameEntry::line(
                mission,
                self.mission_rect,
                (MISSION_STYLE, 0, None, LINE_CENTRED),
                view,
                out,
                res,
            );
        }
        if let Some(time) = &self.time {
            GameEntry::line(
                time,
                self.time_rect,
                (u32::MAX, 0, None, LINE_CENTRED),
                view,
                out,
                res,
            );
        }
        if let Some(file) = self.thumbnail {
            let r = self.thumbnail_rect.translate([view.rect.x, view.rect.y]);
            super::world_map_info::draw_thumbnail(file, r, view, out, res);
        }
    }
}

/// `Notify::Selected`'s index for a game row's double press.
const DOUBLE: u32 = 1;

/// One category's frames.
#[derive(Debug)]
struct CategoryFrames {
    key: u32,
    header: FrameId,
    /// `(row, game id)`.
    games: Vec<(FrameId, u32)>,
}

/// The open window.
#[derive(Debug)]
pub struct ObserverWindow {
    /// The window.
    pub window: FrameId,
    body: FrameId,
    help: FrameId,
    empty_box: FrameId,
    empty_text: FrameId,
    auto: FrameId,
    close: FrameId,
    observe: FrameId,
    list_box: FrameId,
    list: FrameId,
    /// The chosen game's card.
    card: FrameId,
    categories: Vec<CategoryFrames>,
    view: ObserverView,
    /// The chosen game.
    selected: Option<u32>,
    /// An observe went out (cleared by [`Self::observe_failed`]).
    pending: bool,
}

/// A frame of `control` under `parent`, at the origin until laid out.
fn child(tree: &mut Tree, parent: FrameId, control: Box<dyn Control>) -> FrameId {
    tree.add(parent, FrameSpec::new(Rect::default(), control))
}

/// A standard button labelled `id`.
fn text_button(id: u32) -> Box<dyn Control> {
    Box::new(Button::new(
        LabelText::client(id),
        TextSource::Authored(id),
        ButtonSkin::Standard,
    ))
}

/// The frame shape: each category's game keys.
fn shape(categories: &[CategoryView]) -> Vec<(u32, Vec<u32>)> {
    categories
        .iter()
        .map(|c| (c.key, c.games.iter().map(|g| g.key).collect()))
        .collect()
}

impl ObserverWindow {
    /// Opens it showing `view`.
    #[allow(clippy::too_many_lines, reason = "one window build, part by part")]
    pub fn open(tree: &mut Tree, view: &ObserverView) -> Self {
        let root = tree.root();
        let screen = tree.scale().screen;
        let h = DEFAULT_RECT.h.min(screen[1]);
        let mut rect = super::layout::dialog_default(
            DEFAULT_RECT,
            0,
            super::layout::DIALOG_DESIGN,
            screen,
            [DEFAULT_RECT.w, h],
        );
        rect.x = rect.x.max(0.0);
        rect.y = rect.y.max(0.0);
        let mut spec = FrameSpec::new(
            rect,
            Box::new(Window::new(
                LabelText::client(TITLE),
                TextSource::Authored(TITLE),
                WINDOW_STYLE,
                [0; 4],
            )),
        );
        spec.nonclient = Some(Nonclient::new(
            Rect::new(0.0, 0.0, 0.0, client_border(WINDOW_STYLE)[1]),
            super::window_styles::WindowKind::Dialog(0x2d),
            MIN_SIZE,
        ));
        let window = tree.add(root, spec);
        tree.set_identity(window, Some(CHILD_CODE), Some(FRAME_NAME));
        tree.anchor_window(window, PREF_WINDOW, 0);
        let body = child(tree, window, Box::new(Composite::default()));
        tree.set_identity(body, Some(0), None);
        // The help text (wraps).
        let help = child(
            tree,
            body,
            Box::new(Composite {
                items: vec![Item::new(StringKey::Id(HELP_TEXT)).flags(0)],
                ..Composite::default()
            }),
        );
        tree.set_identity(help, Some(0), None);
        tree.set_mouse_enabled(help, false);
        // The no-game text in its box.
        let empty_box = child(tree, body, Box::new(BorderBox));
        tree.set_identity(empty_box, Some(2), None);
        let empty_text = child(
            tree,
            empty_box,
            Box::new(Composite {
                items: vec![Item::new(StringKey::Id(EMPTY_TEXT)).flags(0)],
                ..Composite::default()
            }),
        );
        tree.set_mouse_enabled(empty_text, false);
        // The auto-select.
        let auto = child(
            tree,
            body,
            Box::new(CheckBox::new(
                LabelText::client(AUTO_TEXT),
                TextSource::Authored(AUTO_TEXT),
                view.auto_select,
            )),
        );
        tree.set_identity(auto, Some(5), None);
        // The game list (hidden until a list).
        let list_box = child(tree, body, Box::new(BorderBox));
        tree.set_identity(list_box, Some(1), None);
        let list = child(tree, list_box, Box::new(ScrollView::new(0.0)));
        // The card is beside the bordered view, not inside its border.
        let card = child(tree, body, Box::new(GameCard::default()));
        tree.set_mouse_enabled(card, false);
        tree.set_visible(list_box, false);
        // The Close and Observe buttons.
        let close = child(tree, body, text_button(CLOSE_TEXT));
        tree.set_identity(close, Some(3), None);
        let observe = child(tree, body, text_button(TITLE));
        tree.set_identity(observe, Some(4), None);
        tree.set_enabled(observe, false);
        let mut out = Self {
            window,
            body,
            help,
            empty_box,
            empty_text,
            auto,
            close,
            observe,
            list_box,
            list,
            card,
            categories: Vec::new(),
            view: ObserverView::default(),
            selected: None,
            pending: false,
        };
        out.update(tree, view);
        out.layout(tree, None, None);
        tree.raise_top_level(window);
        out
    }

    /// The toggle's key name after the caption.
    pub fn set_hotkey(&self, tree: &mut Tree, key: Option<LabelText>) {
        if let Some(w) = tree.control_mut::<Window>(self.window) {
            w.set_title_hotkey(key);
        }
    }

    /// Re-projects `view` (the list shows while it has a game, the no-game text
    /// otherwise; a chosen game that left is dropped).
    pub fn update(&mut self, tree: &mut Tree, view: &ObserverView) {
        if *view == self.view {
            return;
        }
        let old = std::mem::replace(&mut self.view, view.clone());
        if let Some(c) = tree.control_mut::<CheckBox>(self.auto) {
            c.set_checked(view.auto_select);
        }
        if shape(&old.categories) == shape(&view.categories) {
            for (frames, c) in self.categories.iter().zip(&view.categories) {
                if let Some(h) = tree.control_mut::<GroupHeader>(frames.header) {
                    h.name.set_client(c.header);
                    h.open = c.open;
                }
                for (&(row, _), g) in frames.games.iter().zip(&c.games) {
                    if let Some(e) = tree.control_mut::<GameEntry>(row) {
                        e.set(g);
                    }
                }
            }
        } else {
            for c in self.categories.drain(..) {
                tree.remove(c.header);
                for (row, _) in c.games {
                    tree.remove(row);
                }
            }
            for c in &view.categories {
                let header = child(
                    tree,
                    self.list,
                    Box::new(GroupHeader {
                        name: LabelText::Client(TextSlot::new(c.header)),
                        open: c.open,
                        fixed: false,
                    }),
                );
                let games = c
                    .games
                    .iter()
                    .map(|g| (child(tree, self.list, Box::new(GameEntry::new(g))), g.key))
                    .collect();
                self.categories.push(CategoryFrames {
                    key: c.key,
                    header,
                    games,
                });
            }
        }
        let any = view.categories.iter().any(|c| !c.games.is_empty());
        if self.selected.is_some_and(|s| {
            !view
                .categories
                .iter()
                .any(|c| c.games.iter().any(|g| g.key == s))
        }) {
            self.selected = None;
        }
        // With no game chosen the first shown category's first game is chosen,
        // open or shut, so the card always shows a game.
        if self.selected.is_none() {
            self.selected = view
                .categories
                .iter()
                .find_map(|c| c.games.first())
                .map(|g| g.key);
        }
        tree.set_visible(self.list_box, any);
        tree.set_visible(self.empty_box, !any);
        self.mark(tree);
        self.layout(tree, None, None);
    }

    /// The chosen row's art and the Observe button (enabled with a choice
    /// and no observe pending).
    fn mark(&self, tree: &mut Tree) {
        for c in &self.categories {
            for &(row, key) in &c.games {
                if let Some(e) = tree.control_mut::<GameEntry>(row) {
                    e.selected = self.selected == Some(key);
                }
            }
        }
        tree.set_enabled(self.observe, self.selected.is_some() && !self.pending);
        let chosen = self.selected.and_then(|key| {
            self.view
                .categories
                .iter()
                .find_map(|c| c.games.iter().find(|g| g.key == key))
        });
        if let Some(card) = tree.control_mut::<GameCard>(self.card) {
            card.tabards = chosen.and_then(|g| g.tabards);
            card.versus = chosen.map(|_| TextSlot::new(StringKey::Id(VERSUS_TEXT)));
            card.teams = chosen
                .and_then(|g| g.teams)
                .map(|t| t.map(|c| (TextSlot::new(c.name), rgba(c.colour))));
            card.mission = chosen.and_then(|g| g.mission).map(TextSlot::new);
            card.thumbnail = chosen.map(|g| g.thumbnail);
            if chosen.is_none() {
                card.time = None;
            }
        }
    }

    /// The chosen game, if any.
    #[must_use]
    pub const fn chosen(&self) -> Option<u32> {
        self.selected
    }

    /// The card's `TxtTime` (the host keeps the clock,
    /// `eden_client::observer::CardClock`).
    pub fn set_card_time(&self, tree: &mut Tree, time: Option<StringKey>) {
        if let Some(card) = tree.control_mut::<GameCard>(self.card)
            && card.time.as_ref().map(TextSlot::key) != time
        {
            card.time = time.map(TextSlot::new);
        }
    }

    /// Chooses `key` as a row's press does; a key not listed chooses nothing.
    pub fn select(&mut self, tree: &mut Tree, key: u32) {
        let listed = self
            .view
            .categories
            .iter()
            .any(|c| c.games.iter().any(|g| g.key == key));
        self.selected = listed.then_some(key);
        self.mark(tree);
    }

    /// Places every frame for the window's current size.
    #[allow(clippy::too_many_lines, reason = "the window size, step by step")]
    pub fn layout(
        &self,
        tree: &mut Tree,
        given: Option<&UiForms>,
        mut res: Option<&mut Resources>,
    ) {
        let Some(frame) = tree.rect(self.window) else {
            return;
        };
        let measured = res.is_some();
        let scale = *tree.scale();
        let line = super::screens::char_select::text_height(u32::MAX, &scale);
        let [left, top, right, bottom] = tree.content_inset(self.window);
        let w = (frame.w - left - right).max(0.0);
        let h = (frame.h - top - bottom).max(0.0);
        tree.set_rect(self.body, Rect::new(left, top, w, h));
        // The help text at the top, its wrapped height.
        let help_h = res
            .as_deref_mut()
            .and_then(|r| {
                tree.control_mut::<Composite>(self.help)
                    .and_then(|c| c.items.first().and_then(|i| i.measure(w, &scale, r)))
            })
            .unwrap_or(line);
        tree.set_rect(self.help, Rect::new(0.0, 0.0, w, help_h));
        if let Some(c) = tree.control_mut::<Composite>(self.help)
            && let Some(item) = c.items.first_mut()
        {
            item.rect = Rect::new(0.0, 0.0, w, help_h);
        }
        let mut y = help_h + line;
        // The auto-select, the button's height.
        let auto_h = button::check_native_height(&scale);
        tree.set_rect(self.auto, Rect::new(0.0, y, w, auto_h));
        y += auto_h + line;
        // The buttons, bottom-right, right to left. The mobile menu's window
        // has no Close button (its close box closes it).
        let mobile = tree.is_mobile();
        tree.set_visible(self.close, !mobile);
        let button_h = button::native_height(&scale);
        let mut x = w;
        let buttons: &[FrameId] = if mobile {
            &[self.observe]
        } else {
            &[self.close, self.observe]
        };
        for &b in buttons {
            let bw = BUTTON_MIN_W.min(x);
            x -= bw;
            tree.set_rect(b, Rect::new(x, h - button_h, bw, button_h));
        }
        // The list or the no-game text fills the rest.
        let rest = Rect::new(0.0, y, w, (h - button_h - y).max(0.0));
        let inset = |r: Rect| {
            let [bl, bt, br, bb] = BOX_BORDER;
            Rect::new(bl, bt, (r.w - bl - br).max(0.0), (r.h - bt - bb).max(0.0))
        };
        let empty_inner = inset(rest);
        tree.set_rect(self.empty_box, rest);
        tree.set_rect(self.empty_text, empty_inner);
        if let Some(c) = tree.control_mut::<Composite>(self.empty_text)
            && let Some(item) = c.items.first_mut()
        {
            item.rect = Rect::new(0.0, 0.0, empty_inner.w, empty_inner.h);
        }
        let root = [scale.screen[0], scale.screen[1]];
        let forms = PLAIN.or(given, CARD_FORM);
        // Over the list's whole rect: the card (bottom, full width) at its
        // measured height, hidden when that is over half the frame's height;
        // then the bordered view, filling the rest down to the card. The card
        // is outside the view's border.
        let any = self.view.categories.iter().any(|c| !c.games.is_empty());
        let card_shown = CARD_H <= rest.h * 0.5;
        tree.set_visible(self.card, any && card_shown);
        let card_h = if card_shown { CARD_H } else { 0.0 };
        tree.set_rect(
            self.card,
            Rect::new(rest.x, rest.y + rest.h - card_h, rest.w, card_h),
        );
        let view_box = Rect::new(rest.x, rest.y, rest.w, (rest.h - card_h).max(0.0));
        tree.set_rect(self.list_box, view_box);
        let inner = inset(view_box);
        tree.set_rect(self.list, inner);
        let place = |ctl: &'static str| {
            form_rect(forms, CARD_FORM, ctl, [rest.w, CARD_H], [0.0, 0.0], root)
        };
        // A tabard's form width is 0: 1: 2 at the form's height.
        let tabard_rect = |ctl: &'static str| {
            place(ctl).map_or_else(Rect::default, |r| {
                Rect::new(r.x, r.y, r.h * TABARD_ASPECT, r.h)
            })
        };
        let tabard_rects = [tabard_rect("TabardTeam1"), tabard_rect("TabardTeam2")];
        let versus = place("TxtVersus").unwrap_or_default();
        // The texts' form height is 0: one line of their style.
        let text_rect = |ctl: &'static str, style: u32| {
            let placed = place(ctl).unwrap_or_default();
            Rect::new(
                placed.x,
                placed.y,
                placed.w,
                super::screens::char_select::text_height(style, &scale),
            )
        };
        let team_rects = [
            text_rect("TxtTeam1", TEAM_STYLE),
            text_rect("TxtTeam2", TEAM_STYLE),
        ];
        let mission_rect = text_rect("TxtMission", MISSION_STYLE);
        let time_rect = text_rect("TxtTime", u32::MAX);
        let thumbnail_rect = place("ImgMission").unwrap_or_default();
        if let Some(card) = tree.control_mut::<GameCard>(self.card) {
            card.tabard_rects = tabard_rects;
            card.team_rects = team_rects;
            card.mission_rect = mission_rect;
            card.time_rect = time_rect;
            card.thumbnail_rect = thumbnail_rect;
            // `TxtVersus` is `0, 0` in the form: sized by its text.
            card.versus_rect = Rect::new(versus.x, versus.y, (rest.w - versus.x).max(0.0), line);
            if let Some(r) = res {
                card.stage(r);
            }
        }
        // The categories: the header, then (open) the games.
        let width = (inner.w - SCROLL_ROOM).max(0.0);
        let mut cy = 0.0;
        for (frames, c) in self.categories.iter().zip(&self.view.categories) {
            tree.set_rect(frames.header, Rect::new(0.0, cy, width, header_h(tree)));
            cy += header_h(tree);
            for (&(row, _), g) in frames.games.iter().zip(&c.games) {
                tree.set_visible(row, c.open);
                if !c.open {
                    continue;
                }
                tree.set_rect(row, Rect::new(0.0, cy, width, ENTRY_H));
                cy += ENTRY_H;
                let form = if g.event.is_some() {
                    "ObGameEntry-SpecialEvent"
                } else {
                    "ObGameEntry"
                };
                let place = |ctl: &'static str| {
                    form_rect(forms, form, ctl, [width, ENTRY_H], [0.0, 0.0], root)
                };
                let (title, event, select, icon) = (
                    place("TxtTitle"),
                    place("TxtEvent"),
                    place("Select"),
                    place("Icon"),
                );
                if let Some(e) = tree.control_mut::<GameEntry>(row) {
                    e.title_rect = title.unwrap_or(Rect::new(0.0, 0.0, width, ENTRY_H));
                    e.event_rect = event.unwrap_or_default();
                    e.select_rect = select.unwrap_or(Rect::new(0.0, 0.0, width, ENTRY_H));
                    e.icon_rect = icon.unwrap_or_default();
                }
            }
        }
        if let Some(v) = tree.control_mut::<ScrollView>(self.list) {
            v.set_content_height(cy);
            // A tree shut at the list's end: the list ends there at once.
            // Unmeasured, the view is a little too tall and would move it.
            if measured {
                v.fit(inner);
            }
        }
    }

    /// The games' scrolled list.
    #[cfg(any(test, feature = "test-support"))]
    pub const fn list(&self) -> FrameId {
        self.list
    }

    /// An observe did not go through; the button again.
    pub fn observe_failed(&mut self, tree: &mut Tree) {
        self.pending = false;
        self.mark(tree);
    }

    /// A notify from the tree.
    pub fn notify(&mut self, tree: &mut Tree, n: Notify) -> ObserverNotify {
        match n {
            Notify::CloseClicked(id) if id == self.window => return ObserverNotify::Closed,
            Notify::CheckedOn(id) if id == self.auto => return ObserverNotify::AutoSelect(true),
            Notify::CheckedOff(id) if id == self.auto => return ObserverNotify::AutoSelect(false),
            Notify::Selected { id, index: DOUBLE } => {
                // A double press clicks Observe, live only while enabled.
                let key = self
                    .categories
                    .iter()
                    .find_map(|c| c.games.iter().find(|(f, _)| *f == id).map(|g| g.1));
                if key.is_some() && key == self.selected && tree.is_enabled(self.observe) {
                    return self.observe(tree);
                }
                return ObserverNotify::Consumed;
            }
            _ => {}
        }
        let Notify::Activated(id) = n else {
            return ObserverNotify::Pass(n);
        };
        if id == self.close {
            return ObserverNotify::Closed;
        }
        if id == self.observe {
            return self.observe(tree);
        }
        if let Some(c) = self.categories.iter().find(|c| c.header == id) {
            return ObserverNotify::Toggle(c.key);
        }
        if let Some(key) = self
            .categories
            .iter()
            .find_map(|c| c.games.iter().find(|(f, _)| *f == id).map(|g| g.1))
        {
            // The selection.
            self.selected = Some(key);
            self.mark(tree);
            return ObserverNotify::Consumed;
        }
        ObserverNotify::Pass(n)
    }

    /// Observe: pending, the button off.
    fn observe(&mut self, tree: &mut Tree) -> ObserverNotify {
        let Some(game) = self.selected.filter(|_| !self.pending) else {
            return ObserverNotify::Consumed;
        };
        self.pending = true;
        self.mark(tree);
        ObserverNotify::Observe(game)
    }

    /// Closes it.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.window);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `guild_background(0)[0]`: the base a team without a cape draws.
    const BACKGROUND_SET_0: u32 = 90_043;

    fn tree() -> Tree {
        crate::game::test_support::stepped_tree([1280, 720])
    }

    fn view(tabards: Option<[TeamTabard; 2]>) -> ObserverView {
        let game = |key| GameView {
            key,
            title: StringKey::Id(1),
            event: None,
            icon: None,
            tabards: None,
            teams: None,
            mission: None,
            thumbnail: 0,
        };
        ObserverView {
            categories: vec![CategoryView {
                key: 7,
                header: StringKey::Id(2),
                open: true,
                games: vec![GameView { tabards, ..game(1) }, game(2)],
            }],
            auto_select: false,
        }
    }

    /// A refresh with no game chosen takes the first category's first game,
    /// shut or open; a chosen game that left is replaced; a game still listed
    /// stays chosen.
    #[test]
    fn a_refresh_without_a_choice_chooses_the_first_game() {
        let mut tree = tree();
        let mut w = ObserverWindow::open(&mut tree, &ObserverView::default());
        assert_eq!(w.chosen(), None, "no game, no choice");
        let mut v = view(None);
        v.categories[0].open = false;
        w.update(&mut tree, &v);
        assert_eq!(w.chosen(), Some(1), "the shut category's first game");
        assert!(tree.is_enabled(w.observe));
        w.select(&mut tree, 2);
        v.categories[0].games.remove(0);
        w.update(&mut tree, &v);
        assert_eq!(w.chosen(), Some(2), "a listed choice stays");
        v.categories[0].games[0].key = 3;
        w.update(&mut tree, &v);
        assert_eq!(w.chosen(), Some(3), "a departed choice is replaced");
    }

    /// The card is at the bottom of the list's area, full width, OUTSIDE the
    /// bordered view, which fills down to the card's top; with no room (card
    /// over half the height) the view takes it all. Fails when the card is
    /// inside the view's border.
    #[test]
    fn the_bordered_list_runs_down_to_the_card_beside_it() {
        let mut tree = tree();
        let w = ObserverWindow::open(&mut tree, &view(None));
        let list = tree.rect(w.list_box).expect("list box");
        let card = tree.rect(w.card).expect("card");
        assert!(tree.visible(w.card));
        assert_eq!(tree.parent(w.card), Some(w.body), "not under the border");
        assert_eq!((card.x, card.w, card.h), (list.x, list.w, CARD_H));
        assert_eq!(list.y + list.h, card.y, "the list runs down to the card");
        let empty = tree.rect(w.empty_box).expect("no-game box");
        assert_eq!(
            card.y + card.h,
            empty.y + empty.h,
            "both end at the buttons"
        );
        // Shrunk until the card is over half: hidden, the list takes it all.
        let frame = tree.rect(w.window).expect("window");
        tree.set_rect(w.window, Rect::new(frame.x, frame.y, frame.w, 300.0));
        w.layout(&mut tree, None, None);
        let list = tree.rect(w.list_box).expect("list box");
        let empty = tree.rect(w.empty_box).expect("no-game box");
        assert!(!tree.visible(w.card));
        assert_eq!(list, empty, "the whole band");
    }

    /// The chosen game's card renders its two tabards upright at half res
    /// and stages them under their keys; a game without tabards clears it.
    #[test]
    fn the_chosen_games_card_stages_its_tabards() {
        let teams = [
            TeamTabard {
                colour: 4,
                tabard: None,
            },
            TeamTabard {
                colour: tabard::DEFAULT_TEAM_COLOUR,
                tabard: None,
            },
        ];
        let mut tree = tree();
        let mut w = ObserverWindow::open(&mut tree, &view(Some(teams)));
        let mut res = crate::game::test_support::resources();
        res.insert_image(UiImage {
            file_id: BACKGROUND_SET_0,
            width: 256,
            height: 128,
            rgba: Arc::from(vec![0x80; 256 * 128 * 4]),
        });
        w.select(&mut tree, 1);
        w.layout(&mut tree, None, Some(&mut res));
        for team in teams {
            let staged = res.pixels(team.ui_key(TABARD_STYLE)).expect("staged");
            assert_eq!(
                (staged.width, staged.height),
                (64, 128),
                "upright, half res"
            );
        }
        let card = tree.control_mut::<GameCard>(w.card).expect("the card");
        assert_eq!(card.tabards, Some(teams));
        let [first, second] = card.tabard_rects;
        assert_eq!(first.w, first.h * TABARD_ASPECT);
        assert!(
            first.h > 0.0 && second.y >= first.bottom(),
            "{first:?} {second:?}"
        );
        w.select(&mut tree, 2);
        let card = tree.control_mut::<GameCard>(w.card).expect("the card");
        assert_eq!(card.tabards, None);
        assert!(card.versus.is_some(), "a chosen game shows TxtVersus");
    }

    /// The chosen game's card takes its team names (RGBA of their ARGB),
    /// mission name and thumbnail at the form's rects; the host's time
    /// stays until another choice clears it.
    #[test]
    fn the_chosen_games_card_shows_its_texts() {
        let teams = [
            CardText {
                name: StringKey::Id(10),
                colour: 0xff99_ccff,
            },
            CardText {
                name: StringKey::Id(11),
                colour: 0xfff0_f0f0,
            },
        ];
        let mut v = view(None);
        v.categories[0].games[0] = GameView {
            teams: Some(teams),
            mission: Some(StringKey::Id(12)),
            thumbnail: 0x2_8283,
            ..v.categories[0].games[0]
        };
        let mut tree = tree();
        let mut w = ObserverWindow::open(&mut tree, &v);
        w.select(&mut tree, 1);
        assert_eq!(w.chosen(), Some(1));
        w.set_card_time(&mut tree, Some(StringKey::Id(13)));
        w.layout(&mut tree, None, None);
        let card = tree.control_mut::<GameCard>(w.card).expect("the card");
        let [(one, c1), (_, c2)] = card.teams.as_ref().expect("the names");
        assert_eq!(one.key(), StringKey::Id(10));
        assert_eq!(
            (*c1, *c2),
            ([0x99, 0xcc, 0xff, 0xff], [0xf0, 0xf0, 0xf0, 0xff])
        );
        assert_eq!(
            card.mission.as_ref().map(TextSlot::key),
            Some(StringKey::Id(12))
        );
        assert_eq!(
            card.time.as_ref().map(TextSlot::key),
            Some(StringKey::Id(13))
        );
        assert_eq!(card.thumbnail, Some(0x2_8283));
        let (picture, team, time) = (card.thumbnail_rect, card.team_rects[0], card.time_rect);
        assert!(
            picture.w > 0.0 && team.x > picture.right(),
            "{picture:?} {team:?}"
        );
        assert!(time.y > team.y && time.y < CARD_H, "{time:?}");
        w.select(&mut tree, 2);
        let card = tree.control_mut::<GameCard>(w.card).expect("the card");
        assert!(card.teams.is_none() && card.mission.is_none());
        assert_eq!(card.thumbnail, Some(0), "game 2 has no thumbnail file");
        assert!(card.time.is_some(), "the host re-sets the time");
        w.select(&mut tree, 99);
        let card = tree.control_mut::<GameCard>(w.card).expect("the card");
        assert!(card.time.is_none() && card.thumbnail.is_none());
    }

    /// On the mobile menu the window has no Close button: Observe stands at the
    /// bottom right alone; on the desktop both stand there.
    #[test]
    fn the_mobile_menu_has_no_close_button() {
        let mut tree = tree();
        let w = ObserverWindow::open(&mut tree, &view(None));
        assert!(tree.visible(w.close), "the desktop's Close");
        let desktop = tree.rect(w.observe).expect("Observe");
        tree.set_mobile_places(&[]);
        w.layout(&mut tree, None, None);
        assert!(!tree.visible(w.close), "no Close on the mobile menu");
        let mobile = tree.rect(w.observe).expect("Observe");
        assert!(mobile.x > desktop.x, "Observe takes Close's place");
    }

    /// The categories' group headers are the mobile form's on the mobile
    /// interface (33 high), the desktop's (25) else.
    #[test]
    fn the_group_headers_grow_on_the_mobile_interface() {
        use super::super::skills_window::parts::{HEADER_H, HEADER_H_MOBILE};
        let mut tree = tree();
        let w = ObserverWindow::open(&mut tree, &view(None));
        let header = w.categories[0].header;
        assert_eq!(tree.rect(header).map(|r| r.h), Some(HEADER_H));
        tree.set_mobile_places(&[]);
        w.layout(&mut tree, None, None);
        assert_eq!(tree.rect(header).map(|r| r.h), Some(HEADER_H_MOBILE));
    }
}
