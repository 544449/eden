//! The party window while observing: the observe frame and nothing else (no
//! formation, no buttons).
//!
//! | Here | Client |
//! |---|---|
//! | [`ObserveWindow::open`] | the observe view |
//! | the switch | one tab per team's first party, the first selected |
//! | [`ObserveWindow::sync_tabs`] | each tab's face ([`TabFace`]) |
//! | [`ObserveWindow::notify`] | a tab's press: the old tab unchecked, the new checked, the party reported |
//! | [`ObserveWindow::sync_bars`] | rebuilds the roster view for the party |
//! | the title and the tint | follow the picked party |
//! | [`ObserveButton`] | a tab or the button: art, border, a tip above it |
//! | [`ObserveWindow::layout`] | the tabs and button wrapping in rows, then the roster |
//! | [`ObserveWindow::new_window_press`] | the "New Party Window" button's press: its rect in the root frame and the picked party |
//! | [`ObserveWindow::spawn`], [`spawn_rect`], [`may_spawn`] | none once the windows reach the team count; else a party window (code [`SPAWN_CODE`]) at the spawner's size and min size, centred on the button, its top at the button's top, with the party picked |
//!
//! Eden's divergences: a checked tab is drawn where it sits among its siblings, not
//! raised; the face, the icon and the highlight are drawn in the client rect and the
//! frame cell in the frame rect (assumed); Eden's window always shows the title and
//! the tint. The window carries the close box
//! ([`OBSERVE_STYLE`]); the host (`eden-cli` `world_ui::hud::observe_switch`) answers
//! it (the first window hides, a spawned one goes and counts down) and the party key.
//! The roster is a [`ScrollView`] over the bars, with the party window's roster
//! view and row width.

use std::collections::BTreeSet;
use std::sync::Arc;

use eden_client::tabard::{self, GuildTabard, ObserveTabFace, TeamTabard};
use eden_client::ui_art::UiImage;
use eden_client::ui_strings::StringKey;

use super::super::skills_window::parts::header_h;
use super::super::skills_window::parts::{GroupHeader, ImageList};
use super::super::skin;
use super::super::text::LabelText;
use super::super::widgets::button::ButtonState;
use super::super::widgets::scroll_view::ScrollView;
use super::super::widgets::tooltip::{
    TipPlacement, TipSlots, draw_line_tip_kept, side as tip_side,
};
use super::super::widgets::window_frame::{Window, client_border, style};
use super::super::{
    Blend, Control, DrawList, FrameEvent, FrameId, FrameSpec, FrameView, Nonclient, Notify, Rect,
    Resources, TextSource, Tree, Unit,
};
use super::bar::BAR_HEIGHT;
use super::{
    BarView, FORM_DEF_SIZE, FORM_MIN, FORM_RECT, MemberBar, WINDOW_STYLE, roster_row_width,
};

/// The title with no party picked: "Party Members".
pub const NO_PARTY_TITLE: u32 = 0x4b7;
/// The title hotkey is action `0xbf`'s key, shown only in an explorable area.
pub const TITLE_HOTKEY_ACTION: u16 = 0xbf;
/// The tint's alpha over the color.
pub const TINT_ALPHA: u8 = 0xbe;

/// Every button is placed `24 × 24`.
pub const BUTTON_SIZE: Unit = 24.0;
/// … `1` apart, `8` before the "New Party Window" button …
const BUTTON_GAP: Unit = 1.0;
/// See [`BUTTON_GAP`].
const NEW_WINDOW_GAP: Unit = 8.0;
/// … a row wrapping once `x > width − 24`, the next row `25` lower.
const ROW_STEP: Unit = BUTTON_SIZE + BUTTON_GAP;
/// The switch at its size, top-left, then a gap of 8, the roster filling the
/// rest.
const SWITCH_ROSTER_GAP: Unit = 8.0;
/// A tab's frame code: the party id plus this (`party + 1`).
pub const TAB_CODE_BASE: u32 = 1;
/// The "New Party Window" button's frame code.
pub const NEW_WINDOW_CODE: u32 = 0;
/// Its tip, "New Party Window".
pub const NEW_WINDOW_TIP: u32 = 0x4d2;
/// A spawned party window's frame code (the first party window's is `100`).
pub const SPAWN_CODE: u32 = 0x94;
/// The window's style while observing: the party window's with the close
/// box ([`style::BUTTON_AREA`]).
pub const OBSERVE_STYLE: u32 = WINDOW_STYLE | style::BUTTON_AREA;

/// The button image list (file 158269), `128 × 64` in `32 × 32` cells, 6 used,
/// op 7: cells 0–3 a tab's frame (up, checked, pushed, hovered), 4–5 the
/// new-window icon (up, pushed).
const BUTTON_IMAGES: ImageList = ImageList {
    file: 158_269,
    cell: [32, 32],
    sheet: [128, 64],
};
/// … and the highlight (file 152636), `32 × 32`, op `0xe`.
const HIGHLIGHT: u32 = 152_636;
/// The frame cells.
mod cell {
    /// Up.
    pub(super) const UP: u32 = 0;
    /// Checked (the picked tab).
    pub(super) const CHECKED: u32 = 1;
    /// Pushed (the new-window button only).
    pub(super) const PUSHED: u32 = 2;
    /// Under the pointer.
    pub(super) const HOVERED: u32 = 3;
    /// The new-window icon, up.
    pub(super) const ICON: u32 = 4;
    /// The new-window icon, pushed.
    pub(super) const ICON_PUSHED: u32 = 5;
}
/// A checked button draws `4` units larger each side.
const CHECKED_GROWTH: Unit = 4.0;
/// A tab's client border, `2` each side; pushed or checked, its face moves
/// `1` down. The button has none.
const TAB_BORDER: Unit = 2.0;
/// See [`TAB_BORDER`].
const TAB_PRESS_SHIFT: Unit = 1.0;

/// The style word Eden hashes a face's key with (`TeamTabard::ui_key`), so
/// it never shares a key with the game card's tabard of the same team.
const FACE_KEY_STYLE: u32 = 0x0b5e_face;

/// A tab's face.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum TabFace {
    /// The header only (no team-party record yet).
    #[default]
    Plain,
    /// The 2D tabard composite: the party colour and the guild cape.
    Tabard {
        /// The party colour (0 becomes 7 in the composite).
        colour: u32,
        /// The guild cape, if any.
        tabard: Option<GuildTabard>,
    },
}

impl TabFace {
    /// The staged image's key, `None` for [`TabFace::Plain`].
    fn key(self) -> Option<u32> {
        match self {
            Self::Plain => None,
            Self::Tabard { colour, tabard } => {
                Some(TeamTabard { colour, tabard }.ui_key(FACE_KEY_STYLE))
            }
        }
    }
}

/// A party's tab, or the "New Party Window" button.
#[derive(Debug)]
pub struct ObserveButton {
    /// `Some` for a tab: its face; `None` for the new-window button.
    face: Option<TabFace>,
    /// The face's image once staged ([`ObserveWindow::stage`]).
    staged: Option<u32>,
    checked: bool,
    state: ButtonState,
    /// The tip: the party's header, or [`NEW_WINDOW_TIP`].
    tip_key: Option<StringKey>,
    tip: TipSlots,
}

impl ObserveButton {
    fn new(face: Option<TabFace>, tip_key: Option<StringKey>) -> Self {
        Self {
            face,
            staged: None,
            checked: false,
            state: ButtonState::default(),
            tip_key,
            tip: TipSlots::default(),
        }
    }

    /// Whether it is checked (the button is checked: the picked tab).
    #[must_use]
    pub const fn checked(&self) -> bool {
        self.checked
    }

    /// The frame cell: checked, else pushed (the button only), else hovered,
    /// else up.
    const fn frame_cell(&self, pushed: bool, hovered: bool) -> u32 {
        if self.checked {
            cell::CHECKED
        } else if pushed && self.face.is_none() {
            cell::PUSHED
        } else if hovered {
            cell::HOVERED
        } else {
            cell::UP
        }
    }
}

/// `r` grown by `d` each side.
fn grown(r: Rect, d: Unit) -> Rect {
    Rect::new(r.x - d, r.y - d, r.w + 2.0 * d, r.h + 2.0 * d)
}

impl Control for ObserveButton {
    fn kind(&self) -> &'static str {
        "observe_button"
    }

    /// Layer by layer: 0 the face (a tab's composite, upright as the tabard
    /// frame shows a cape) or the icon (the button) in the client rect; 1 the
    /// frame cell in the frame rect; 8 the highlight under the pointer (op
    /// `0xe`). Checked, both rects grow by `CHECKED_GROWTH`.
    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let pushed = view.pressed;
        let mut frame = view.rect;
        let mut client = match self.face {
            Some(_) => {
                let shift = if pushed || self.checked {
                    TAB_PRESS_SHIFT
                } else {
                    0.0
                };
                Rect::new(
                    frame.x + TAB_BORDER,
                    frame.y + TAB_BORDER + shift,
                    frame.w - 2.0 * TAB_BORDER,
                    frame.h - 2.0 * TAB_BORDER,
                )
            }
            None => frame,
        };
        if self.checked {
            frame = grown(frame, CHECKED_GROWTH);
            client = grown(client, CHECKED_GROWTH);
        }
        if let Some(face) = self.face {
            if let Some(key) = self.staged.filter(|&k| Some(k) == face.key()) {
                skin::image(
                    out,
                    res,
                    key,
                    None,
                    client,
                    view.scale,
                    [0xff; 4],
                    Blend::Alpha,
                );
            }
        } else {
            let icon = if pushed {
                cell::ICON_PUSHED
            } else {
                cell::ICON
            };
            BUTTON_IMAGES.draw(icon, client, view, out, res);
        }
        BUTTON_IMAGES.draw(self.frame_cell(pushed, view.hovered), frame, view, out, res);
        if view.hovered {
            skin::image(
                out,
                res,
                HIGHLIGHT,
                None,
                client,
                view.scale,
                [0xff; 4],
                Blend::Mod2x,
            );
            if let Some(key) = self.tip_key {
                // Above, centred.
                let placement = TipPlacement {
                    anchor: tip_side::TOP,
                    pivot: tip_side::BOTTOM,
                    offset: [0.0; 2],
                };
                draw_line_tip_kept(
                    out,
                    res,
                    view.scale,
                    view.rect,
                    &placement,
                    &[(key, None)],
                    &self.tip,
                );
            }
        }
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        if !self.state.on(ev, view.enabled) {
            return None;
        }
        Some(Notify::Activated(view.id))
    }
}

/// One team's first party, as the switch shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SwitchTab {
    /// The party id.
    pub party: u32,
    /// Its header (the team's name), if known.
    pub label: Option<StringKey>,
    /// Its face.
    pub face: TabFace,
}

impl SwitchTab {
    /// The party colour at [`TINT_ALPHA`], RGBA; no colour (0, or no record) →
    /// no fill.
    #[must_use]
    pub fn tint(&self) -> [u8; 4] {
        let TabFace::Tabard { colour, .. } = self.face else {
            return [0; 4];
        };
        eden_client::observer::team_colour(colour).map_or([0; 4], |argb| {
            let [_, r, g, b] = argb.to_be_bytes();
            [r, g, b, TINT_ALPHA]
        })
    }
}

/// What a notify did to the window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ObserveNotify {
    /// Another party was picked; its roster follows at the next
    /// [`ObserveWindow::sync_bars`].
    Selected(u32),
    /// The window's own (a press on the selected tab).
    Consumed,
    /// The new-window button was pressed: its rect in the root frame and the
    /// picked party (0: none), for the party spawn window.
    NewWindow {
        /// The button's rect, absolute.
        rect: Rect,
        /// The picked party.
        party: u32,
    },
    /// Not the window's.
    Pass(Notify),
}

/// The open window.
#[derive(Debug)]
pub struct ObserveWindow {
    /// The dialog (named `Party`).
    pub window: FrameId,
    /// Each tab and its frame, in the switch's order.
    tabs: Vec<(SwitchTab, FrameId)>,
    /// The "New Party Window" button.
    new_window: FrameId,
    /// The roster view: it clips and scrolls the bars as the party window's
    /// roster view does.
    view: FrameId,
    /// The roster's bars, in the view.
    bars: Vec<FrameId>,
    /// Lists 3 and 4 (pets, allies), each its group header and
    /// bars ([`super::allies::shown_sections`]).
    sections: [(FrameId, Vec<FrameId>); 2],
    /// The sections collapsed by their header's press.
    closed: [bool; 2],
    /// The picked party, 0 for none.
    selected: u32,
    /// Face images already staged with the resources.
    staged: BTreeSet<u32>,
}

impl ObserveWindow {
    /// Opens the window where the party window opens (the forms file's
    /// `GmView-Party` when there is one).
    pub fn open(tree: &mut Tree, forms: Option<&eden_client::ui_forms::UiForms>) -> Self {
        let root = tree.root();
        let screen = tree.rect(root).unwrap_or_default();
        let [fx, fy, fw, _] = FORM_RECT;
        let rect = Rect::new(
            (screen.w + fx - FORM_DEF_SIZE[0]).max(0.0),
            fy,
            fw,
            FORM_MIN[1],
        );
        let mut spec = FrameSpec::new(
            rect,
            Box::new(Window::new(
                LabelText::client(NO_PARTY_TITLE),
                TextSource::Authored(NO_PARTY_TITLE),
                OBSERVE_STYLE,
                [0; 4],
            )),
        );
        spec.nonclient = Some(Nonclient::new(
            Rect::new(0.0, 0.0, 0.0, client_border(OBSERVE_STYLE)[1]),
            super::super::window_styles::WindowKind::Style(OBSERVE_STYLE),
            [0.0, 0.0],
        ));
        let window = super::add_window(tree, spec, forms);
        tree.set_identity(window, None, Some("Party"));
        let button = ObserveButton::new(None, Some(StringKey::Id(NEW_WINDOW_TIP)));
        let new_window = tree.add(window, FrameSpec::new(Rect::default(), Box::new(button)));
        tree.set_identity(new_window, Some(NEW_WINDOW_CODE), None);
        let view = tree.add(
            window,
            FrameSpec::new(Rect::default(), Box::new(ScrollView::new(0.0))),
        );
        // The roster's group headers, opened, hidden until their list has a
        // row; a press shows or hides the list ([`Self::toggle_section`]).
        let sections = super::allies::Section::ALL.map(|s| {
            let id = tree.add(
                view,
                FrameSpec::new(
                    Rect::default(),
                    Box::new(GroupHeader {
                        name: LabelText::client(s.header()),
                        open: true,
                        fixed: false,
                    }),
                ),
            );
            tree.set_visible(id, false);
            (id, Vec::new())
        });
        Self {
            window,
            tabs: Vec::new(),
            new_window,
            view,
            bars: Vec::new(),
            sections,
            closed: [false; 2],
            selected: 0,
            staged: BTreeSet::new(),
        }
    }

    /// The switch's tabs follow `tabs` (rebuilt when the parties change, the
    /// labels re-set); the first is selected when the selected party is
    /// gone. `true` when the selection changed.
    pub fn sync_tabs(&mut self, tree: &mut Tree, tabs: &[SwitchTab]) -> bool {
        let same = self.tabs.len() == tabs.len()
            && self
                .tabs
                .iter()
                .zip(tabs)
                .all(|((s, _), t)| s.party == t.party);
        if !same {
            for (_, id) in self.tabs.drain(..) {
                tree.remove(id);
            }
            for t in tabs {
                let tab = ObserveButton::new(Some(t.face), t.label);
                let id = tree.add(self.window, FrameSpec::new(Rect::default(), Box::new(tab)));
                tree.set_identity(id, t.party.checked_add(TAB_CODE_BASE), None);
                self.tabs.push((*t, id));
            }
        }
        for ((shown, id), t) in self.tabs.iter_mut().zip(tabs) {
            *shown = *t;
            if let Some(tab) = tree.control_mut::<ObserveButton>(*id) {
                tab.tip_key = t.label;
                tab.face = Some(t.face);
            }
        }
        let before = self.selected;
        if !self.tabs.iter().any(|(s, _)| s.party == self.selected) {
            self.selected = 0;
            if let Some(first) = self.tabs.first().map(|(s, _)| s.party) {
                self.select(tree, first);
            }
        }
        self.check_tabs(tree);
        self.update_chrome(tree);
        self.layout(tree);
        self.selected != before
    }

    /// The title and tint for the selected party: its header (the switch tab's
    /// label) or [`NO_PARTY_TITLE`], and its tint ([`SwitchTab::tint`]).
    fn update_chrome(&self, tree: &mut Tree) {
        let tab = self
            .tabs
            .iter()
            .find(|(s, _)| s.party == self.selected)
            .map(|(s, _)| *s);
        let title = tab
            .and_then(|s| s.label)
            .unwrap_or(StringKey::Id(NO_PARTY_TITLE));
        let fill = tab.map_or([0; 4], |s| s.tint());
        if let Some(w) = tree.control_mut::<Window>(self.window) {
            w.set_title_key(title);
            w.set_fill(fill);
        }
    }

    /// The title hotkey: [`TITLE_HOTKEY_ACTION`]'s key name, `None` off an
    /// explorable instance.
    pub fn set_hotkey(&self, tree: &mut Tree, key: Option<LabelText>) {
        if let Some(w) = tree.control_mut::<Window>(self.window) {
            w.set_title_hotkey(key);
        }
    }

    /// Picks `party`: nothing when it is selected; else the old tab unchecked,
    /// the new one checked.
    fn select(&mut self, tree: &mut Tree, party: u32) {
        if party == self.selected {
            return;
        }
        self.selected = party;
        self.check_tabs(tree);
    }

    fn check_tabs(&self, tree: &mut Tree) {
        for (s, id) in &self.tabs {
            if let Some(tab) = tree.control_mut::<ObserveButton>(*id) {
                tab.checked = s.party == self.selected;
            }
        }
    }

    /// Renders and stages the tabs' faces not staged yet
    /// (the composite, flattened, then turned upright), the emblem from the UI's
    /// art.
    pub fn stage(&mut self, tree: &mut Tree, res: &mut Resources) {
        for &(_, id) in &self.tabs {
            let Some(tab) = tree.control_mut::<ObserveButton>(id) else {
                continue;
            };
            let Some(face) = tab.face else {
                continue;
            };
            let (TabFace::Tabard { colour, tabard }, Some(key)) = (face, face.key()) else {
                continue;
            };
            if self.staged.insert(key) {
                let image = ObserveTabFace::new(colour, tabard.as_ref(), |file_id| {
                    res.pixels(file_id).map(|i| tabard::EmblemImage {
                        width: i.width,
                        height: i.height,
                        pixels: i.rgba.to_vec(),
                    })
                })
                .flatten();
                let image = tabard::portrait(&image);
                res.insert_image(UiImage {
                    file_id: key,
                    width: image.width,
                    height: image.height,
                    rgba: Arc::from(image.pixels),
                });
            }
            tab.staged = Some(key);
        }
    }

    /// The selected party, `None` before any tab.
    #[must_use]
    pub const fn selected(&self) -> Option<u32> {
        if self.selected == 0 {
            None
        } else {
            Some(self.selected)
        }
    }

    /// The parties with a tab, in order.
    #[must_use]
    pub fn parties(&self) -> Vec<u32> {
        self.tabs.iter().map(|(s, _)| s.party).collect()
    }

    /// The manual target: each roster bar showing `agent` draws selected.
    pub fn set_selected(&self, tree: &mut Tree, agent: Option<u32>) {
        let sections = self.sections.iter().flat_map(|(_, bars)| bars);
        for &id in self.bars.iter().chain(sections) {
            if let Some(bar) = tree.control_mut::<MemberBar>(id) {
                bar.set_selected(agent);
            }
        }
    }

    /// The selected party's roster: its bars (players with their
    /// heroes, then henchmen).
    pub fn sync_bars(&mut self, tree: &mut Tree, bars: &[BarView]) {
        self.sync_roster(tree, bars, &[Vec::new(), Vec::new()]);
    }

    /// [`Self::sync_bars`] with the team
    /// agents apart: the pets and the allies (a Guild Lord, bodyguards) under
    /// their group headers after the players, as the party window's roster
    /// lists 3 and 4 and the observed parties' HUD panels.
    pub fn sync_roster(&mut self, tree: &mut Tree, bars: &[BarView], sections: &[Vec<BarView>; 2]) {
        Self::fill(tree, self.view, &mut self.bars, bars);
        for (((header, ids), views), closed) in
            self.sections.iter_mut().zip(sections).zip(self.closed)
        {
            Self::fill(tree, self.view, ids, views);
            tree.set_visible(*header, !views.is_empty());
            for &id in ids.iter() {
                tree.set_visible(id, !closed);
            }
        }
        self.layout(tree);
    }

    /// The roster's notify: a header's press shows or hides its list by its
    /// open state, then the roster re-sizes.
    fn toggle_section(&mut self, tree: &mut Tree, s: super::allies::Section) {
        let closed = s.of_mut(&mut self.closed);
        *closed = !*closed;
        let open = !*closed;
        let (header, bars) = s.of(&self.sections);
        if let Some(h) = tree.control_mut::<GroupHeader>(*header) {
            h.open = open;
        }
        for &id in bars {
            tree.set_visible(id, open);
        }
        self.layout(tree);
    }

    /// One list's bars follow `bars` (reused in place, extra ones go).
    fn fill(tree: &mut Tree, view: FrameId, ids: &mut Vec<FrameId>, bars: &[BarView]) {
        while ids.len() > bars.len() {
            if let Some(id) = ids.pop() {
                tree.remove(id);
            }
        }
        for (i, b) in bars.iter().enumerate() {
            if let Some(&id) = ids.get(i) {
                if let Some(bar) = tree.control_mut::<MemberBar>(id) {
                    bar.show(b);
                }
                tree.set_mouse_enabled(id, b.agent.is_some());
            } else {
                let bar = MemberBar::of(b);
                let id = tree.add(view, FrameSpec::new(Rect::default(), Box::new(bar)));
                // A bar with an agent takes its press (the roster's).
                tree.set_mouse_enabled(id, b.agent.is_some());
                ids.push(id);
            }
        }
    }

    /// A notify: a tab's press picks its party, a section header's collapses or
    /// opens its list.
    pub fn notify(&mut self, tree: &mut Tree, n: Notify) -> ObserveNotify {
        let id = match n {
            Notify::CheckedOn(id) | Notify::Activated(id) => id,
            other => return ObserveNotify::Pass(other),
        };
        if let Some(s) = super::allies::Section::ALL
            .into_iter()
            .find(|s| s.of(&self.sections).0 == id)
        {
            self.toggle_section(tree, s);
            return ObserveNotify::Consumed;
        }
        let Some(party) = self
            .tabs
            .iter()
            .find(|&&(_, t)| t == id)
            .map(|(s, _)| s.party)
        else {
            return ObserveNotify::Pass(n);
        };
        if party == self.selected {
            self.check_tabs(tree);
            return ObserveNotify::Consumed;
        }
        self.select(tree, party);
        self.update_chrome(tree);
        ObserveNotify::Selected(party)
    }

    /// A press on the "New Party Window" button: its rect and the
    /// picked party, `None` for any other notify.
    pub fn new_window_press(&self, tree: &Tree, n: Notify) -> Option<ObserveNotify> {
        let Notify::Activated(id) = n else {
            return None;
        };
        (id == self.new_window).then(|| ObserveNotify::NewWindow {
            rect: tree.abs_rect(id).unwrap_or_default(),
            party: self.selected,
        })
    }

    /// The party spawn window from this window (the spawner) after the button's
    /// press: a new window at [`spawn_rect`] with the spawner's min size
    /// (both are [`Self::open`]'s), `party` picked (kept by the next [`Self::sync_tabs`]
    /// while it has a tab). Not the forms file's window (no saved place). The caller
    /// checks [`may_spawn`].
    #[must_use]
    pub fn spawn(&self, tree: &mut Tree, button: Rect, party: u32) -> Self {
        let from = tree.abs_rect(self.window).unwrap_or_default();
        let mut opened = Self::open(tree, None);
        tree.set_identity(opened.window, Some(SPAWN_CODE), None);
        tree.set_rect(opened.window, spawn_rect(button, from));
        opened.selected = party;
        opened
    }

    /// Lays out the client area: the switch at the top-left (the tabs, then
    /// the new-window button, [`BUTTON_SIZE`] squares wrapping in rows),
    /// `SWITCH_ROSTER_GAP`, then the roster. The tabs come in creation order,
    /// the button last (assumed).
    pub fn layout(&self, tree: &mut Tree) {
        let Some(rect) = tree.rect(self.window) else {
            return;
        };
        let [left, top, right, bottom] = client_border(OBSERVE_STYLE);
        let w = (rect.w - left - right).max(0.0);
        let order: Vec<FrameId> = self
            .tabs
            .iter()
            .map(|&(_, id)| id)
            .chain([self.new_window])
            .collect();
        let (mut x, mut y) = (0.0, 0.0);
        let mut buttons = order.iter().peekable();
        while let Some(&id) = buttons.next() {
            set_rect(
                tree,
                id,
                Rect::new(left + x, top + y, BUTTON_SIZE, BUTTON_SIZE),
            );
            x += BUTTON_SIZE;
            if let Some(&&next) = buttons.peek() {
                x += if next == self.new_window {
                    NEW_WINDOW_GAP
                } else {
                    BUTTON_GAP
                };
                if x > w - BUTTON_SIZE {
                    x = 0.0;
                    y += ROW_STEP;
                }
            }
        }
        // The roster view fills the rest of the client; the bars
        // lie in it, clipped and scrolled, the party window's roster rule
        // ([`roster_row_width`]) giving their width.
        let view_top = top + y + BUTTON_SIZE + SWITCH_ROSTER_GAP;
        let view = Rect::new(left, view_top, w, (rect.h - bottom - view_top).max(0.0));
        set_rect(tree, self.view, view);
        let rows = |n: usize| f32::from(u16::try_from(n).unwrap_or(u16::MAX));
        let group_h = header_h(tree);
        let lists = [self.sections[0].1.clone(), self.sections[1].1.clone()];
        // A collapsed list keeps its header alone.
        let shown: Vec<_> = super::allies::shown_sections(&lists)
            .map(|(s, ids)| {
                let closed = *s.of(&self.closed);
                (s, if closed { Vec::new() } else { ids.to_vec() })
            })
            .collect();
        let content = BAR_HEIGHT * rows(self.bars.len())
            + shown
                .iter()
                .map(|(_, ids)| group_h + BAR_HEIGHT * rows(ids.len()))
                .sum::<f32>();
        let row_w = roster_row_width(view, content);
        let mut y = 0.0;
        for &id in &self.bars {
            set_rect(tree, id, Rect::new(0.0, y, row_w, BAR_HEIGHT));
            y += BAR_HEIGHT;
        }
        // Lists 3 and 4 after the players, each header first.
        for (section, ids) in &shown {
            let header = section.of(&self.sections).0;
            set_rect(tree, header, Rect::new(0.0, y, row_w, group_h));
            y += group_h;
            for &id in ids {
                set_rect(tree, id, Rect::new(0.0, y, row_w, BAR_HEIGHT));
                y += BAR_HEIGHT;
            }
        }
        if let Some(v) = tree.control_mut::<ScrollView>(self.view) {
            v.set_content_height(content);
        }
    }

    /// Whether `n` is this window's close box.
    #[must_use]
    pub fn closes(&self, n: Notify) -> bool {
        n == Notify::CloseClicked(self.window)
    }

    /// The roster view and its bars (tests).
    #[must_use]
    pub fn roster(&self) -> (FrameId, &[FrameId]) {
        (self.view, &self.bars)
    }

    /// Removes the window.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.window);
    }
}

/// The party spawn window's placement: the spawner's size, centred on the
/// button, its top at the button's top. Rects absolute.
#[must_use]
pub fn spawn_rect(button: Rect, spawner: Rect) -> Rect {
    Rect::new(
        button.x + (button.w - spawner.w) / 2.0,
        button.y,
        spawner.w,
        spawner.h,
    )
}

/// The party spawn window's cap: the spawned windows plus the first one (while
/// shown) stay under the team count.
#[must_use]
pub fn may_spawn(spawned: usize, first_shown: bool, teams: usize) -> bool {
    spawned.saturating_add(usize::from(first_shown)) < teams
}

/// Sets `id`'s rect when it changed.
fn set_rect(tree: &mut Tree, id: FrameId, r: Rect) {
    if tree.rect(id) != Some(r) {
        tree.set_rect(id, r);
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::GameInput;
    use super::super::BarFill;
    use super::*;

    fn tree() -> Tree {
        crate::game::test_support::stepped_tree([1024, 768])
    }

    fn tab(party: u32) -> SwitchTab {
        SwitchTab {
            party,
            label: None,
            face: TabFace::Plain,
        }
    }

    fn bars(n: u32) -> Vec<BarView> {
        (0..n)
            .map(|i| BarView {
                fill: BarFill::Placeholder,
                tag: None,
                name: StringKey::Id(0),
                agent: Some(i),
                absent: false,
            })
            .collect()
    }

    /// A press on the "Allies" header hides its bars and their room, a roster
    /// update keeps it so, and a second press opens it; a spawned window starts
    /// with both lists open. Catches a header that takes no mouse and a
    /// collapse undone by the next update.
    #[test]
    fn a_header_press_collapses_its_list() {
        let mut tree = tree();
        let mut w = ObserveWindow::open(&mut tree, None);
        let lists = [Vec::new(), bars(2)];
        w.sync_roster(&mut tree, &bars(3), &lists);
        let (header, allies) = w.sections[1].clone();
        let content = |w: &ObserveWindow, tree: &mut Tree| {
            let v = tree.control_mut::<ScrollView>(w.view).expect("the view");
            v.content_height()
        };
        let full = content(&w, &mut tree);
        let at = tree.abs_rect(header).expect("placed");
        let k = tree.scale().px_per_unit;
        let pos = [(at.x + 4.0) * k, (at.y + at.h * 0.5) * k];
        let mut answers = Vec::new();
        for pressed in [true, false] {
            for n in tree.input(GameInput::PointerButton {
                pos,
                primary: true,
                pressed,
            }) {
                answers.push(w.notify(&mut tree, n));
            }
        }
        assert!(
            matches!(answers[..], [ObserveNotify::Consumed]),
            "{answers:?}"
        );
        w.sync_roster(&mut tree, &bars(3), &lists);
        assert!(tree.visible(header) && !allies.iter().any(|&b| tree.visible(b)));
        let shut = content(&w, &mut tree);
        assert!((full - shut - 2.0 * BAR_HEIGHT).abs() < 0.01);
        let spawned = w.spawn(&mut tree, Rect::default(), 1);
        assert_eq!(spawned.closed, [false; 2]);
        w.notify(&mut tree, Notify::Activated(header));
        assert!(allies.iter().all(|&b| tree.visible(b)), "open again");
        assert!((content(&w, &mut tree) - full).abs() < 0.01);
    }

    /// The roster is a view over the bars. Its
    /// bars lie in the view, which ends at the client's bottom: twenty bars in
    /// a short window are clipped and scrolled, not drawn past the frame, and
    /// they leave room for the view's bar as the party window's rows do.
    /// **Fails if** the bars are stacked in the window (they overflow its
    /// bottom).
    #[test]
    fn a_long_roster_stays_inside_the_window_in_its_view() {
        let mut t = tree();
        let mut w = ObserveWindow::open(&mut t, None);
        w.sync_tabs(&mut t, &[tab(5)]);
        w.sync_bars(&mut t, &bars(20));
        let (view, ids) = w.roster();
        let window = t.abs_rect(w.window).unwrap();
        let v = t.abs_rect(view).unwrap();
        let [_, _, _, bottom] = client_border(OBSERVE_STYLE);
        assert!(
            v.y + v.h <= window.y + window.h - bottom + 0.01,
            "{v:?} in {window:?}"
        );
        assert_eq!(ids.len(), 20);
        for &id in ids {
            assert_eq!(t.parent(id), Some(view), "the bars are the view's");
        }
        let row = t.rect(ids[0]).unwrap();
        assert!(row.w < v.w, "the scroll bar's room: {} of {}", row.w, v.w);
    }

    /// The window carries the close box while observing.
    #[test]
    fn the_observer_window_has_a_close_box() {
        assert_ne!(OBSERVE_STYLE & style::BUTTON_AREA, 0);
        let mut t = tree();
        let w = ObserveWindow::open(&mut t, None);
        assert!(w.closes(Notify::CloseClicked(w.window)));
        assert!(!w.closes(Notify::Activated(w.window)));
    }

    /// A tabard face stages once, as one image (no emblem file here: the 1 x 1
    /// background), under a key apart from the game card's; a plain face stages nothing.
    #[test]
    fn a_tabard_face_stages_once() {
        let mut t = tree();
        let mut w = ObserveWindow::open(&mut t, None);
        let face = TabFace::Tabard {
            colour: 3,
            tabard: None,
        };
        w.sync_tabs(&mut t, &[SwitchTab { face, ..tab(5) }, tab(9)]);
        let mut res = crate::game::test_support::resources();
        w.stage(&mut t, &mut res);
        w.stage(&mut t, &mut res);
        assert_eq!(w.staged.len(), 1);
        let key = face.key().unwrap();
        let card = TeamTabard {
            colour: 3,
            tabard: None,
        }
        .ui_key(0);
        assert_ne!(key, card);
        let image = res.pixels(key).expect("staged");
        assert_eq!((image.width, image.height), (1, 1));
        let first = t.control_mut::<ObserveButton>(w.tabs[0].1).unwrap();
        assert_eq!(first.staged, Some(key));
        let second = t.control_mut::<ObserveButton>(w.tabs[1].1).unwrap();
        assert_eq!(second.staged, None);
    }

    /// 24-unit squares 1 apart, 8 before the new-window button, wrapping once
    /// `x > width − 24` into a row 25 lower; the roster 8 under the switch. The
    /// frame cell
    /// is checked, else (the button only) pushed, else hovered, else up.
    #[test]
    fn the_switch_lays_out_squares_and_the_new_window_button() {
        let mut t = tree();
        let mut w = ObserveWindow::open(&mut t, None);
        w.sync_tabs(&mut t, &[tab(5), tab(9)]);
        w.sync_bars(&mut t, &bars(1));
        let [left, top, right, _] = client_border(OBSERVE_STYLE);
        let r = |t: &Tree, id| t.rect(id).unwrap();
        assert_eq!(r(&t, w.tabs[0].1), Rect::new(left, top, 24.0, 24.0));
        assert_eq!(r(&t, w.tabs[1].1), Rect::new(left + 25.0, top, 24.0, 24.0));
        assert_eq!(r(&t, w.new_window), Rect::new(left + 57.0, top, 24.0, 24.0));
        assert!((r(&t, w.view).y - (top + 32.0)).abs() < 0.01);
        assert_eq!(r(&t, w.bars[0]).y, 0.0, "the first bar tops the view");

        // Narrow enough that the button wraps: 25 + 24 + 8 > w − 24.
        let win = r(&t, w.window);
        t.set_rect(
            w.window,
            Rect::new(win.x, win.y, left + right + 70.0, win.h),
        );
        w.layout(&mut t);
        assert_eq!(r(&t, w.new_window), Rect::new(left, top + 25.0, 24.0, 24.0));
        assert!((r(&t, w.view).y - (top + 57.0)).abs() < 0.01);

        let tab = t.control_mut::<ObserveButton>(w.tabs[0].1).unwrap();
        assert!(tab.checked());
        assert_eq!(tab.frame_cell(true, true), cell::CHECKED);
        let tab = t.control_mut::<ObserveButton>(w.tabs[1].1).unwrap();
        assert_eq!(
            tab.frame_cell(true, false),
            cell::UP,
            "tabs: no pushed cell"
        );
        assert_eq!(tab.frame_cell(false, true), cell::HOVERED);
        let button = t.control_mut::<ObserveButton>(w.new_window).unwrap();
        assert_eq!(button.frame_cell(true, true), cell::PUSHED);

        // The button's press: its absolute rect and the picked party.
        let button = t.abs_rect(w.new_window).unwrap();
        assert_eq!(
            w.new_window_press(&t, Notify::Activated(w.new_window)),
            Some(ObserveNotify::NewWindow {
                rect: button,
                party: 5
            })
        );
        assert_eq!(w.new_window_press(&t, Notify::Activated(w.tabs[0].1)), None);
    }

    /// The party spawn window: capped under the team count (the first window
    /// counted while shown); the spawner's size, centred on the button, top
    /// at its top; the spawn picks the party, which the tabs keep.
    #[test]
    fn a_spawned_window_sits_on_the_button_with_the_party_picked() {
        assert!(may_spawn(0, true, 2));
        assert!(!may_spawn(1, true, 2));
        assert!(may_spawn(1, false, 2));
        assert!(!may_spawn(0, true, 1));

        let r = spawn_rect(
            Rect::new(100.0, 50.0, 24.0, 24.0),
            Rect::new(0.0, 0.0, 200.0, 300.0),
        );
        assert_eq!(r, Rect::new(12.0, 50.0, 200.0, 300.0));

        let mut t = tree();
        let mut w = ObserveWindow::open(&mut t, None);
        w.sync_tabs(&mut t, &[tab(5), tab(9)]);
        let button = t.abs_rect(w.new_window).unwrap();
        let mut s = w.spawn(&mut t, button, 9);
        assert_eq!(t.code(s.window), Some(SPAWN_CODE));
        assert_eq!(t.find_child_by_name(t.root(), "Party"), Some(w.window));
        let spawner = t.rect(w.window).unwrap();
        assert_eq!(t.rect(s.window), Some(spawn_rect(button, spawner)));
        s.sync_tabs(&mut t, &[tab(5), tab(9)]);
        assert_eq!(s.selected(), Some(9));
        assert_eq!(w.selected(), Some(5), "the spawner keeps its own");
    }

    /// The picked party's header and its color at alpha `0xbe`; a party without a
    /// header or colour falls back to "Party Members" and no fill.
    #[test]
    fn the_title_and_tint_follow_the_picked_party() {
        let mut t = tree();
        let mut w = ObserveWindow::open(&mut t, None);
        let chrome = |t: &mut Tree, w: &ObserveWindow| {
            let win = t.control_mut::<Window>(w.window).unwrap();
            (win.title_key(), win.fill())
        };
        assert_eq!(
            chrome(&mut t, &w),
            (Some(StringKey::Id(NO_PARTY_TITLE)), [0; 4])
        );
        let red = SwitchTab {
            party: 5,
            label: Some(StringKey::Id(0xa60)),
            face: TabFace::Tabard {
                colour: 2,
                tabard: None,
            },
        };
        w.sync_tabs(&mut t, &[red, tab(9)]);
        assert_eq!(
            chrome(&mut t, &w),
            (Some(StringKey::Id(0xa60)), [0xff, 0, 0, TINT_ALPHA])
        );
        let second = w.tabs[1].1;
        w.notify(&mut t, Notify::CheckedOn(second));
        assert_eq!(
            chrome(&mut t, &w),
            (Some(StringKey::Id(NO_PARTY_TITLE)), [0; 4])
        );
    }

    /// A tab per party (frame code `party + 1`), the first selected; a press on
    /// another tab selects it and reports it; the selected tab's press is the
    /// window's. The roster follows the bars given.
    #[test]
    fn the_switch_selects_a_party_and_the_roster_follows() {
        let mut t = tree();
        let mut w = ObserveWindow::open(&mut t, None);
        assert_eq!(w.selected(), None);
        assert!(w.sync_tabs(&mut t, &[tab(5), tab(9)]));
        assert_eq!(w.parties(), [5, 9]);
        assert_eq!(w.selected(), Some(5), "the first party");
        let second = w.tabs[1].1;
        assert_eq!(t.code(second), Some(10));
        assert!(!t.control_mut::<ObserveButton>(second).unwrap().checked());

        assert_eq!(
            w.notify(&mut t, Notify::CheckedOn(second)),
            ObserveNotify::Selected(9)
        );
        assert_eq!(w.selected(), Some(9));
        assert!(
            !t.control_mut::<ObserveButton>(w.tabs[0].1)
                .unwrap()
                .checked()
        );
        assert_eq!(
            w.notify(&mut t, Notify::Activated(second)),
            ObserveNotify::Consumed
        );
        assert!(matches!(
            w.notify(&mut t, Notify::Activated(w.window)),
            ObserveNotify::Pass(_)
        ));

        w.sync_bars(&mut t, &bars(3));
        assert_eq!(w.bars.len(), 3);
        let view = t.rect(w.view).unwrap();
        let tab_rect = t.rect(second).unwrap();
        assert!((view.y - (tab_rect.y + BUTTON_SIZE + SWITCH_ROSTER_GAP)).abs() < 0.01);
        assert_eq!(t.rect(w.bars[0]).map(|r| r.y), Some(0.0));
        w.sync_bars(&mut t, &bars(1));
        assert_eq!(w.bars.len(), 1);

        // The selected party leaves: the first is selected again.
        assert!(w.sync_tabs(&mut t, &[tab(5)]));
        assert_eq!(w.selected(), Some(5));
        assert!(!w.sync_tabs(&mut t, &[tab(5)]), "unchanged");
        w.close(&mut t);
    }
}
