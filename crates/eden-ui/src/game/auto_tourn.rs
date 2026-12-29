//! The client's Tournament Information window, opened as floating dialog `9`.
//! The rules and the field readers are `eden_client::auto_tourn`'s.
//!
//! The window places its parts by margins, run here on [`FrameMargins`]
//! (`layout_engine`). `T` below is the frame's default text height.
//!
//! - The window's title: "`(the NPC)`" by the agent's name, else `0xf690`. It shows the
//!   tournament list or the standings.
//! - [`TournView::List`]: the help `0xe97d` (multi-line text), the list, "View" `0xe97e` and
//!   "Close" `0x28`. The help is docked top (`0x130`), with `T` trimmed below it; Close
//!   (`0x89`) then View (`0x109`) sit at the bottom, both at least 120 wide, with `T`
//!   above them; the list fills (`0x60`) what is left.
//! - The list: the detail is measured (`0x21`) and hidden when taller than half the list's
//!   room, else docked bottom (`0x121`, exact height) with `T` above it; the rows, sorted by
//!   id, fill the rest.
//! - [`TournRow`]: 32 tall ([`ROW_H`]); the selection and the name; the name is `0xfff0f0f0`,
//!   `0xffffeab8` while selected; 2 off the top and bottom for the selection, then 2 more and
//!   4 a side for the name.
//! - The detail, docked top in turn: the name (style 8), the rules (the coded description,
//!   when the tournament has them) then `T`, the status, the size, the qualifier points, the
//!   cost (`eden_client::auto_tourn::TournEntry::details`' order).
//! - [`TournView::Standings`]: the detail, the heading (style 8), the group list, the sort,
//!   the party list, "< Back" `0x1b` and "Close". The detail is docked top with `T` trimmed;
//!   the sort, the group list and the heading are measured right to left (`0x98`, `0x98`,
//!   `0x14`), the row as tall as the tallest, placed v-centred (`0x8a`, `0x8a`, `6`); `T / 2`
//!   is trimmed; Close (`0x89`) and Back (`9`), at least 120 wide, sit at the bottom with the
//!   button's height + `T` trimmed; the party list fills.
//! - The heading: "Current Standings - Swiss round 5/5".
//! - A pair ([`PairPanel`]): two opponents are listed together, the pairs' rows numbered 0/1
//!   and 2/3 in turn and an unpaired row 4. A row numbered 0 gets a flat `0x40ffffff` panel
//!   and one numbered 2 a `0x20ffffff` one, none the rest (from the brace's x to 4 short of
//!   the right, 3 off the pair's top and bottom, so pairs stand 6 apart) reaching one row
//!   below it, and over the same span the bracket art (file 294240, the 48 × 64 cell at 16, 0
//!   of 64 × 64) 48 wide down its left.
//! - The sort ([`SortButton`]): a drop menu button, shown when
//!   `eden_client::auto_tourn::TournEntry::sortable` allows; its menu [`SORT_MENU`]; by rank
//!   lists the parties unpaired; its tip `0xfa34` (by pairing) / `0xfa36` (by rank).
//! - The party rows: 32 tall ([`ROW_H`]); the column heads are Rank `0xe9cb`, Pts. `0xe9cd`,
//!   W / L / D `0xe9cc`, Status `0xf13a`; each row is trimmed 4 a side, Rank 40 from the
//!   left, then from the right Status 100, W / L / D 80, Pts. 80, each with a gap of 2; the
//!   name takes the rest (`columns`).
//!
//! **OURS**: the window's default and least size ([`DEFAULT_RECT`], [`MIN_SIZE`]); the list's and
//! the party list's border and scroll (boxed as `choose_account`'s view over the frame list); the
//! party list's heads over its box; the group list's native width (`DROP_W`) and texts ("Group n");
//! the heading's native width (it takes what is left of its row); the tip's placement (the tip's
//! default). The line a tournament row has while the player's party is entered (`0xffad`) has no
//! Eden data.

use eden_client::auto_tourn::{Bracket, StandingRow, text};
use eden_client::ui_strings::StringKey;

use super::layout_engine::flags::{
    BOTTOM, CENTER, FILL_H, FILL_V, LEFT, RIGHT, STACK_H, STACK_V, TOP,
};
use super::layout_engine::{FrameMargins, MarginParams};
use super::measure::{Measure, label_size};
use super::skills_window::parts::{BOX_BORDER, BorderBox};
use super::strings::TextSlot;
use super::text::{LabelText, LayoutFlags, effect};
use super::widgets::button::{Button, ButtonSkin};
use super::widgets::drop_list::{DropList, DropListPopup, selection_art};
use super::widgets::label::Label;
use super::widgets::scroll_bar::{BAR_WIDTH, CONTENT_GAP};
use super::widgets::scroll_view::ScrollView;
use super::widgets::tooltip::{TipPlacement, draw_label_tip_in};
use super::widgets::window_frame::{Window, client_border};
use super::{FrameId, FrameSpec, Notify, Rect, TextSource, Tree, Unit};
use eden_client::ui_art::RichText;

/// The window's style (the vendor dialogs' captioned, resizable window).
pub const WINDOW_STYLE: u32 = 0x159;
/// Its default place at 1024 x 768 (OURS).
pub const DEFAULT_RECT: Rect = Rect::new(250.0, 60.0, 530.0, 640.0);
/// Its least size (OURS).
pub const MIN_SIZE: [Unit; 2] = [400.0, 360.0];
/// A tournament row's and a party row's height.
pub const ROW_H: Unit = 32.0;
/// The buttons' margins: at least 120 wide.
const BUTTONS: MarginParams = MarginParams::new(4, [120.0, 0.0]);
/// Exact width and height.
const EXACT: u32 = 9;
/// Exact height.
const EXACT_H: u32 = 8;
/// Docked top, full width (`0x130`).
const DOCK_TOP: u32 = TOP | FILL_H | STACK_V;
/// Fills (`0x60`).
const FILL: u32 = FILL_H | FILL_V;
/// The first button, at the bottom right (`0x89`).
const BUTTON_RIGHT: u32 = BOTTOM | RIGHT | STACK_H;
/// "View" left of it, stacking the copy up (`0x109`).
const BUTTON_NEXT: u32 = BOTTOM | RIGHT | STACK_V;
/// "< Back" left of Close (`9`).
const BUTTON_BACK: u32 = BOTTOM | RIGHT;
/// The heading row's right-hand parts, measured (`0x98`) then placed
/// v-centred (`0x8a`).
const ROW_MEASURE: u32 = TOP | RIGHT | STACK_H;
const ROW_PLACE: u32 = CENTER | RIGHT | STACK_H;
/// The heading, measured (`0x14`) then placed (`6`).
const HEADING_MEASURE: u32 = TOP | LEFT;
const HEADING_PLACE: u32 = CENTER | LEFT;
/// The detail, measured (`0x21`) then docked bottom (`0x121`).
const DETAIL_MEASURE: u32 = BOTTOM | FILL_H;
const DETAIL_DOCK: u32 = BOTTOM | FILL_H | STACK_V;
/// The group list's width (OURS: its native size is not known).
const DROP_W: Unit = 140.0;
/// The bracket art.
pub const BRACKET_ART: u32 = 294_240;
/// The pair panels' fills, in turn (`0x40ffffff`, then `0x20ffffff`).
const PANEL: [u8; 4] = [0xff, 0xff, 0xff, 0x40];
const PANEL_DIM: [u8; 4] = [0xff, 0xff, 0xff, 0x20];
/// Where the panel starts in the bracket's box: at the brace's first lit
/// column.
const BRACE_LEAD: Unit = 10.0;
/// What a pair's panel and bracket leave of the pair at each end (the first row's top less 3,
/// height doubled).
const PAIR_INSET: Unit = 3.0;
/// A heading line's text style.
const HEADING_STYLE: u32 = 8;
/// A party row's margins: the row's trim, the gap after a part, Rank's width, then Status, W / L /
/// D and Pts. from the right.
const ROW_TRIM: Unit = 4.0;
const PART_GAP: Unit = 2.0;
const RANK_W: Unit = 40.0;
const STATUS_W: Unit = 100.0;
const RECORD_W: Unit = 80.0;
const POINTS_W: Unit = 80.0;
/// A tournament row's insets: 2 off the top and bottom, the selection; 2 more, then 4 off the left
/// and right, the name.
const TOURN_ROW_INSETS: [Unit; 2] = [2.0, 4.0];
/// The name's colour, unselected and selected.
const TOURN_ROW: [u8; 4] = [0xf0, 0xf0, 0xf0, 0xff];
const TOURN_CHOSEN: [u8; 4] = [0xff, 0xea, 0xb8, 0xff];
/// The selection's rect grows by 2 on each side.
const SELECTION_GROW: Unit = 2.0;
/// The room a list's bar takes when it shows.
const SCROLL_ROOM: Unit = BAR_WIDTH + CONTENT_GAP;
/// The sort button's tips: by pairing (sort 0), by rank (sort 1).
const SORT_TIPS: [u32; 2] = [0xfa34, 0xfa36];

/// The five columns' `(x, w)` in a row `w` wide: Rank, Guild, Pts.,
/// W / L / D, Status.
fn columns(w: Unit) -> [(Unit, Unit); 5] {
    let left = ROW_TRIM;
    let right = (w - ROW_TRIM).max(left);
    let rank = (left, RANK_W);
    let status = (right - STATUS_W, STATUS_W);
    let record = (status.0 - PART_GAP - RECORD_W, RECORD_W);
    let points = (record.0 - PART_GAP - POINTS_W, POINTS_W);
    let name_x = left + RANK_W + PART_GAP;
    let name = (name_x, (points.0 - PART_GAP - name_x).max(0.0));
    [rank, name, points, record, status]
}

/// A pair's panel and bracket: drawn under the pair's two rows, every other pair dim (the pairs'
/// first rows are numbered 0 and 2 in turn).
#[derive(Debug, Default)]
pub struct PairPanel {
    /// The `0x20ffffff` fill (a pair numbered 2), else `0x40ffffff`.
    pub dim: bool,
}

impl super::Control for PairPanel {
    fn kind(&self) -> &'static str {
        "pair_panel"
    }

    fn draw(
        &self,
        view: &super::FrameView<'_>,
        out: &mut super::DrawList,
        res: &mut super::Resources,
    ) {
        let r = view.rect;
        // Both span the first row less its top 3, doubled: 3 off each end of
        // the pair, so adjacent pairs stand 6 apart.
        let (y, h) = (r.y + PAIR_INSET, (r.h - 2.0 * PAIR_INSET).max(0.0));
        let x = r.x + BRACE_LEAD;
        let panel = Rect::new(x, y, (r.w - BRACE_LEAD - ROW_TRIM).max(0.0), h);
        let fill = if self.dim { PANEL_DIM } else { PANEL };
        super::skin::solid(out, panel, view.scale, fill);
        // The 48 × 64 cell at 16, 0: the sheet's right three quarters.
        let Some((tex, size)) = res.image(BRACKET_ART) else {
            return;
        };
        let uv = super::skin::image_uv([16, 0], [48, 64], [size[0].max(64), size[1].max(64)]);
        let bracket = Rect::new(r.x, y, 48.0, h);
        out.push_quad(
            view.scale.to_device(bracket),
            uv,
            tex,
            [255; 4],
            super::Blend::Alpha,
        );
    }
}

/// The sort menu: "Sort by rank" (`0xfa35`, sort 1), "Sort by pairing" (`0xfa33`, sort 0).
pub const SORT_MENU: [u32; 2] = [0xfa35, 0xfa33];
/// The sort menu's width (**OURS**, as the ready menu's).
const SORT_MENU_W: Unit = 140.0;
/// The sort button's side.
const SORT_SIZE: Unit = 24.0;
/// The sort button's art: backgrounds 293022 (24² in 64², 3: disabled, up, pushed), icons 293024
/// (24² in 128 × 32, 4: rank bright, rank dim, pairing bright, pairing dim), highlight 152636
/// (32²).
const SORT_BACKGROUNDS: u32 = 293_022;
/// See [`SORT_BACKGROUNDS`].
const SORT_ICONS: u32 = 293_024;
/// See [`SORT_BACKGROUNDS`].
const SORT_HIGHLIGHT: u32 = 152_636;

/// The sort button: its icon shows the sort (cell `sort · 2 + dim`, rank's arrows or pairing's
/// brace); a press opens [`SORT_MENU`]. Hovered, it shows its tip (`SORT_TIPS`); it is the window's
/// last child, so the tip draws over the rest.
#[derive(Debug)]
pub struct SortButton {
    /// Sorted by rank, else by pairing.
    pub by_rank: bool,
    state: super::widgets::button::ButtonState,
    tips: [LabelText; 2],
}

impl Default for SortButton {
    fn default() -> Self {
        Self {
            by_rank: false,
            state: super::widgets::button::ButtonState::default(),
            tips: SORT_TIPS.map(LabelText::client),
        }
    }
}

impl super::Control for SortButton {
    fn kind(&self) -> &'static str {
        "tourn_sort"
    }

    fn draw(
        &self,
        view: &super::FrameView<'_>,
        out: &mut super::DrawList,
        res: &mut super::Resources,
    ) {
        use super::skin::{ImageCell, image};
        let down = self.state.press == super::widgets::button::Press::Down;
        let bg = super::party::ready::background(view.enabled, down);
        // Assumed: layer 4 (the dim cell) drawn when disabled.
        let icon = u32::from(!self.by_rank)
            .saturating_mul(2)
            .saturating_add(u32::from(!view.enabled));
        let cells = [
            (
                SORT_BACKGROUNDS,
                ImageCell {
                    index: bg,
                    cell: [24, 24],
                    sheet: [64, 64],
                },
            ),
            (
                SORT_ICONS,
                ImageCell {
                    index: icon,
                    cell: [24, 24],
                    sheet: [128, 32],
                },
            ),
        ];
        for (art, c) in cells {
            image(
                out,
                res,
                art,
                Some(c),
                view.rect,
                view.scale,
                [0xff; 4],
                super::Blend::Alpha,
            );
        }
        if view.enabled && self.state.hovered {
            image(
                out,
                res,
                SORT_HIGHLIGHT,
                None,
                view.rect,
                view.scale,
                [0xff; 4],
                super::Blend::Mod2x,
            );
        }
        if self.state.hovered {
            let [w, h] = view.scale.screen;
            if let Some(tip) = self.tips.get(usize::from(self.by_rank)) {
                draw_label_tip_in(
                    out,
                    res,
                    view.scale,
                    view.rect,
                    &TipPlacement::default(),
                    Rect::new(0.0, 0.0, w, h),
                    std::slice::from_ref(tip),
                );
            }
        }
    }

    fn event(&mut self, view: &super::FrameView<'_>, ev: super::FrameEvent) -> Option<Notify> {
        self.state
            .on(ev, view.enabled)
            .then_some(Notify::Activated(view.id))
    }
}

/// One tournament's detail.
#[derive(Clone, Debug, PartialEq)]
pub struct TournDetail {
    /// Its coded name.
    pub name: StringKey,
    /// The rules paragraph, when it has one.
    pub rules: Option<StringKey>,
    /// The status, size, qualifier points and cost lines that encode, as they stack.
    pub lines: Vec<StringKey>,
}

/// What the window shows.
#[derive(Clone, Debug, PartialEq)]
pub enum TournView {
    /// Mode 1: the tournaments, by their coded names, `selected` picked.
    List {
        /// Each tournament's coded name.
        names: Vec<StringKey>,
        /// The picked row.
        selected: usize,
        /// The picked tournament's detail.
        detail: Option<TournDetail>,
    },
    /// Mode 0: one tournament's standings.
    Standings {
        /// Its detail.
        detail: TournDetail,
        /// The heading over the standings.
        heading: StringKey,
        /// The Guild (or Player) column's head.
        guild_head: u32,
        /// The groups that arrived, and the shown one's index.
        groups: Vec<u16>,
        /// See [`Self::Standings::groups`].
        group: usize,
        /// The rows.
        rows: Vec<StandingRow>,
        /// The sort button, when offered: by rank, else by pairing.
        sort: Option<bool>,
    },
}

impl TournView {
    fn detail(&self) -> Option<&TournDetail> {
        match self {
            Self::List { detail, .. } => detail.as_ref(),
            Self::Standings { detail, .. } => Some(detail),
        }
    }
}

/// What a notify meant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TournNotify {
    /// Not the window's.
    Pass(Notify),
    /// Handled.
    Consumed,
    /// A tournament row picked.
    Pick(usize),
    /// "View": the picked tournament's standings.
    View,
    /// "< Back": the list again.
    Back,
    /// Group `index` of the shown list.
    Group(usize),
    /// The sort menu picked: by rank, else by pairing.
    Sort(bool),
    /// "Close" or the close box.
    Close,
}

/// A one-line label aligned by `align` ([`LayoutFlags`]' `H_CENTRE` /
/// `RIGHT`).
fn aligned(tree: &mut Tree, parent: FrameId, text: LabelText, style: u32, align: u32) -> FrameId {
    text_frame(
        tree,
        parent,
        text,
        style,
        LayoutFlags::NO_WRAP | LayoutFlags::V_CENTRE | align,
    )
}

/// A label that wraps (multi-line text control).
fn wrapped(tree: &mut Tree, parent: FrameId, key: StringKey) -> FrameId {
    text_frame(
        tree,
        parent,
        LabelText::Client(TextSlot::new(key)),
        u32::MAX,
        0,
    )
}

fn text_frame(
    tree: &mut Tree,
    parent: FrameId,
    text: LabelText,
    style: u32,
    flags: u32,
) -> FrameId {
    let id = tree.add(
        parent,
        FrameSpec::new(
            Rect::default(),
            Box::new(Label::new(
                text,
                TextSource::Runtime,
                style,
                0,
                LayoutFlags(flags),
            )),
        ),
    );
    tree.set_mouse_enabled(id, false);
    id
}

/// The columns' alignment (assumed): Rank, W / L / D and Status centred, Pts.
/// right, the name left.
const ALIGN: [u32; 5] = [
    LayoutFlags::H_CENTRE,
    0,
    LayoutFlags::RIGHT,
    LayoutFlags::H_CENTRE,
    LayoutFlags::H_CENTRE,
];

fn button(tree: &mut Tree, parent: FrameId, key: StringKey, id: u32) -> FrameId {
    tree.add(
        parent,
        FrameSpec::new(
            Rect::default(),
            Box::new(Button::new(
                LabelText::Client(TextSlot::new(key)),
                TextSource::Authored(id),
                ButtonSkin::Standard,
            )),
        ),
    )
}

/// The tournament frame: one tournament's row, its selection under its name
/// (a child [`Label`]). A press picks it.
#[derive(Debug, Default)]
pub struct TournRow {
    /// Selected.
    pub selected: bool,
}

impl super::Control for TournRow {
    fn kind(&self) -> &'static str {
        "tourn_row"
    }

    fn draw(
        &self,
        view: &super::FrameView<'_>,
        out: &mut super::DrawList,
        res: &mut super::Resources,
    ) {
        let Some(art) = selection_art(self.selected, false) else {
            return;
        };
        let r = view.rect;
        let [v, _] = TOURN_ROW_INSETS;
        let g = SELECTION_GROW;
        let sel = Rect::new(
            r.x - g,
            r.y + v - g,
            r.w + 2.0 * g,
            (r.h - 2.0 * v).max(0.0) + 2.0 * g,
        );
        super::skin::nine_slice(
            out,
            res,
            art,
            sel,
            view.scale,
            [0xff; 4],
            super::Blend::Alpha,
        );
    }

    fn event(&mut self, view: &super::FrameView<'_>, ev: super::FrameEvent) -> Option<Notify> {
        matches!(ev, super::FrameEvent::Press(_)).then_some(Notify::Activated(view.id))
    }
}

/// The detail's frames: the name, the rules, and one per line (children of
/// the window; texts set in place, so a pick keeps them).
#[derive(Debug)]
struct DetailFrames {
    name: FrameId,
    rules: FrameId,
    lines: Vec<FrameId>,
}

/// The wrapped texts' measured heights (`None` while pending): the list's
/// help, the standings' heading, the rules, each detail line.
#[derive(Clone, Debug, Default, PartialEq)]
struct Heights {
    help: Option<Unit>,
    heading: Option<Unit>,
    rules: Option<Unit>,
    lines: Vec<Option<Unit>>,
}

/// The open window.
#[derive(Debug)]
pub struct TournWindow {
    /// The window.
    pub window: FrameId,
    /// Its parts for the current view (removed on a view change).
    parts: Vec<FrameId>,
    close: Option<FrameId>,
    /// List: the help, the rows' box and view, a row per tournament, View.
    help: Option<FrameId>,
    list_box: Option<FrameId>,
    list: Option<FrameId>,
    tourn_rows: Vec<(FrameId, FrameId)>,
    view_btn: Option<FrameId>,
    /// Both: the detail.
    detail: Option<DetailFrames>,
    /// Standings: the heading, the group list, the sort, the heads, the
    /// party rows' box and view, Back.
    heading: Option<FrameId>,
    groups: Option<FrameId>,
    sort: Option<FrameId>,
    heads: Vec<FrameId>,
    rows: Option<FrameId>,
    back: Option<FrameId>,
    heights: std::cell::RefCell<Heights>,
    /// Scroll the picked tournament into view at the next layout.
    reveal: std::cell::Cell<bool>,
    row_cells: Vec<[FrameId; 5]>,
    /// Each bracket's box and its first row.
    brackets: Vec<(FrameId, usize)>,
    shown: Option<TournView>,
    /// The size the parts were laid out at (a grip drag lays them again).
    laid: super::window_styles::LaidSize,
}

impl TournWindow {
    /// Opens the window titled `title`, showing `view`.
    #[must_use]
    pub fn open(tree: &mut Tree, title: StringKey, view: &TournView) -> Self {
        let screen = tree.scale().screen;
        let size = [
            DEFAULT_RECT
                .w
                .min(screen[0])
                .max(MIN_SIZE[0].min(screen[0])),
            DEFAULT_RECT
                .h
                .min(screen[1])
                .max(MIN_SIZE[1].min(screen[1])),
        ];
        let rect = super::layout::dialog_default(
            DEFAULT_RECT,
            0,
            super::layout::DIALOG_DESIGN,
            screen,
            size,
        );
        let [_, top, _, _] = client_border(WINDOW_STYLE);
        let mut spec = FrameSpec::new(
            rect,
            Box::new(Window::new(
                LabelText::Client(TextSlot::new(title)),
                TextSource::Runtime,
                WINDOW_STYLE,
                [0; 4],
            )),
        );
        spec.nonclient = Some(super::window_styles::vendor().nonclient_min(top, MIN_SIZE));
        let root = tree.root();
        let window = tree.add(root, spec);
        tree.set_identity(window, None, Some("AutoTournament"));
        let mut out = Self {
            window,
            parts: Vec::new(),
            close: None,
            help: None,
            list_box: None,
            list: None,
            tourn_rows: Vec::new(),
            view_btn: None,
            detail: None,
            heading: None,
            groups: None,
            sort: None,
            heads: Vec::new(),
            rows: None,
            back: None,
            heights: std::cell::RefCell::new(Heights::default()),
            reveal: std::cell::Cell::new(false),
            row_cells: Vec::new(),
            brackets: Vec::new(),
            shown: None,
            laid: super::window_styles::LaidSize::default(),
        };
        out.update(tree, view);
        tree.raise_top_level(window);
        out
    }

    /// Closes it.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.window);
    }

    /// Sets the window's title (the NPC's coded name once it is known).
    pub fn set_title(&self, tree: &mut Tree, title: StringKey) {
        if let Some(w) = tree.control_mut::<Window>(self.window) {
            w.set_title_key(title);
        }
    }

    /// Re-projects `view`: a new mode, list or group set builds its parts
    /// again; anything else sets texts, the selection and the rows in place.
    pub fn update(&mut self, tree: &mut Tree, view: &TournView) {
        if self.shown.as_ref() == Some(view) {
            self.layout(tree);
            return;
        }
        let rebuild = match (&self.shown, view) {
            (Some(TournView::List { names: a, .. }), TournView::List { names: b, .. }) => a != b,
            (
                Some(TournView::Standings {
                    groups: ga,
                    guild_head: ha,
                    ..
                }),
                TournView::Standings {
                    groups: gb,
                    guild_head: hb,
                    ..
                },
            ) => ga != gb || ha != hb,
            _ => true,
        };
        if rebuild {
            self.build(tree, view);
        }
        self.set_detail(tree, view.detail());
        match view {
            TournView::List { selected, .. } => {
                let was = match &self.shown {
                    Some(TournView::List { selected: s, .. }) if !rebuild => Some(*s),
                    _ => None,
                };
                if was != Some(*selected) {
                    self.reveal.set(true);
                }
                for (i, &(row, name)) in self.tourn_rows.iter().enumerate() {
                    let on = i == *selected;
                    if let Some(r) = tree.control_mut::<TournRow>(row) {
                        r.selected = on;
                    }
                    if let Some(l) = tree.control_mut::<Label>(name) {
                        l.set_colour(Some(if on { TOURN_CHOSEN } else { TOURN_ROW }));
                    }
                }
            }
            TournView::Standings {
                heading,
                group,
                rows,
                sort,
                ..
            } => {
                if let Some(l) = self.heading.and_then(|id| tree.control_mut::<Label>(id)) {
                    l.set_key(*heading);
                }
                if let Some(d) = self.groups.and_then(|id| tree.control_mut::<DropList>(id)) {
                    d.set_selected(*group);
                }
                if let Some(b) = self.sort {
                    tree.set_visible(b, sort.is_some());
                    if let Some(c) = tree.control_mut::<SortButton>(b) {
                        c.by_rank = sort.unwrap_or(false);
                    }
                }
                let same_rows =
                    matches!(&self.shown, Some(TournView::Standings { rows: r, .. }) if r == rows);
                if rebuild || !same_rows {
                    self.set_rows(tree, rows);
                }
            }
        }
        self.shown = Some(view.clone());
        self.layout(tree);
    }

    /// The detail's texts set in place; frames for more lines added.
    fn set_detail(&mut self, tree: &mut Tree, detail: Option<&TournDetail>) {
        let Some(frames) = self.detail.as_mut() else {
            return;
        };
        let Some(d) = detail else {
            return;
        };
        while frames.lines.len() < d.lines.len() {
            let id = wrapped(tree, self.window, StringKey::Id(0));
            frames.lines.push(id);
            self.parts.push(id);
        }
        let keys = std::iter::once((frames.name, Some(d.name)))
            .chain(std::iter::once((frames.rules, d.rules)))
            .chain(
                frames
                    .lines
                    .iter()
                    .enumerate()
                    .map(|(i, &id)| (id, d.lines.get(i).copied())),
            );
        for (id, key) in keys {
            if let (Some(k), Some(l)) = (key, tree.control_mut::<Label>(id)) {
                l.set_key(k);
            }
        }
    }

    #[allow(clippy::too_many_lines, reason = "the window's parts in order")]
    fn build(&mut self, tree: &mut Tree, view: &TournView) {
        for id in self.parts.drain(..) {
            tree.remove(id);
        }
        self.row_cells.clear();
        self.brackets.clear();
        self.tourn_rows.clear();
        self.heads.clear();
        *self.heights.borrow_mut() = Heights::default();
        (
            self.close,
            self.help,
            self.list_box,
            self.list,
            self.view_btn,
        ) = (None, None, None, None, None);
        (self.heading, self.groups, self.sort, self.rows, self.back) =
            (None, None, None, None, None);
        let window = self.window;
        let name = text_frame(
            tree,
            window,
            LabelText::Client(TextSlot::new(StringKey::Id(0))),
            HEADING_STYLE,
            LayoutFlags::NO_WRAP | LayoutFlags::V_CENTRE,
        );
        let rules = wrapped(tree, window, StringKey::Id(0));
        self.parts.extend([name, rules]);
        self.detail = Some(DetailFrames {
            name,
            rules,
            lines: Vec::new(),
        });
        match view {
            TournView::List { names, .. } => {
                let help = tree.add(
                    window,
                    FrameSpec::new(
                        Rect::default(),
                        Box::new(Label::new(
                            LabelText::client(text::LIST_HELP),
                            TextSource::Authored(text::LIST_HELP),
                            u32::MAX,
                            0,
                            LayoutFlags(0),
                        )),
                    ),
                );
                tree.set_mouse_enabled(help, false);
                let list_box =
                    tree.add(window, FrameSpec::new(Rect::default(), Box::new(BorderBox)));
                tree.set_mouse_enabled(list_box, false);
                let list = tree.add(
                    window,
                    FrameSpec::new(Rect::default(), Box::new(ScrollView::new(0.0))),
                );
                for &key in names {
                    let row = tree.add(
                        list,
                        FrameSpec::new(Rect::default(), Box::new(TournRow::default())),
                    );
                    let label = tree.add(
                        row,
                        FrameSpec::new(
                            Rect::default(),
                            Box::new(
                                Label::new(
                                    LabelText::Client(TextSlot::new(key)),
                                    TextSource::Runtime,
                                    u32::MAX,
                                    effect::SOFT_SHADOW,
                                    LayoutFlags(LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP),
                                )
                                .with_colour(TOURN_ROW),
                            ),
                        ),
                    );
                    tree.set_mouse_enabled(label, false);
                    self.tourn_rows.push((row, label));
                }
                let view_btn = button(tree, window, StringKey::Id(text::VIEW), text::VIEW);
                tree.set_enabled(view_btn, !names.is_empty());
                self.parts.extend([help, list_box, list, view_btn]);
                (self.help, self.list_box, self.list, self.view_btn) =
                    (Some(help), Some(list_box), Some(list), Some(view_btn));
            }
            TournView::Standings {
                groups,
                group,
                guild_head,
                ..
            } => {
                // The heading wraps, as the list's help does (assumed from the help's style).
                let heading = text_frame(
                    tree,
                    window,
                    LabelText::Client(TextSlot::new(StringKey::Id(0))),
                    HEADING_STYLE,
                    0,
                );
                let items: Vec<LabelText> = groups
                    .iter()
                    .filter_map(|&g| StringKey::numbered(text::GROUP, &[u32::from(g)]))
                    .map(|key| LabelText::Client(TextSlot::new(key)))
                    .collect();
                let drop = tree.add(
                    window,
                    FrameSpec::new(
                        Rect::default(),
                        Box::new(DropList::new(items, TextSource::Runtime, *group)),
                    ),
                );
                let mut heads = vec![aligned(
                    tree,
                    window,
                    LabelText::client(text::RANK),
                    u32::MAX,
                    ALIGN[0],
                )];
                heads.push(aligned(
                    tree,
                    window,
                    LabelText::client(*guild_head),
                    u32::MAX,
                    ALIGN[1],
                ));
                for id in [text::POINTS, text::RECORD, text::STATUS_HEAD] {
                    let align = ALIGN.get(heads.len()).copied().unwrap_or(ALIGN[0]);
                    heads.push(aligned(
                        tree,
                        window,
                        LabelText::client(id),
                        u32::MAX,
                        align,
                    ));
                }
                // Each view has a box drawn under its rows.
                let list_box =
                    tree.add(window, FrameSpec::new(Rect::default(), Box::new(BorderBox)));
                tree.set_mouse_enabled(list_box, false);
                let rows = tree.add(
                    window,
                    FrameSpec::new(Rect::default(), Box::new(ScrollView::new(0.0))),
                );
                // "< Back" (`StringKey::Plain`).
                let back = button(tree, window, StringKey::Plain(text::BACK), text::BACK);
                self.parts.extend([heading, drop, list_box, rows, back]);
                self.parts.extend(heads.iter().copied());
                (
                    self.heading,
                    self.groups,
                    self.list_box,
                    self.rows,
                    self.back,
                ) = (
                    Some(heading),
                    Some(drop),
                    Some(list_box),
                    Some(rows),
                    Some(back),
                );
                self.heads = heads;
            }
        }
        let close = button(tree, window, StringKey::Id(text::CLOSE), text::CLOSE);
        self.parts.push(close);
        self.close = Some(close);
        if matches!(view, TournView::Standings { .. }) {
            // Last: its tip draws over the rest.
            let sort = tree.add(
                window,
                FrameSpec::new(Rect::default(), Box::new(SortButton::default())),
            );
            self.parts.push(sort);
            self.sort = Some(sort);
        }
    }

    fn set_rows(&mut self, tree: &mut Tree, rows: &[StandingRow]) {
        let Some(view) = self.rows else {
            return;
        };
        for cells in self.row_cells.drain(..) {
            for id in cells {
                tree.remove(id);
            }
        }
        for (id, _) in self.brackets.drain(..) {
            tree.remove(id);
        }
        // The brackets first: the rows draw over their boxes.
        for (i, r) in rows.iter().enumerate() {
            if r.bracket == Bracket::First {
                let dim = self.brackets.len() % 2 == 1;
                let b = tree.add(
                    view,
                    FrameSpec::new(Rect::default(), Box::new(PairPanel { dim })),
                );
                tree.set_mouse_enabled(b, false);
                self.brackets.push((b, i));
            }
        }
        for r in rows {
            let texts = [
                LabelText::Authored(RichText::from_text(&r.rank.to_string())),
                LabelText::Authored(RichText::from_text(&r.guild)),
                LabelText::Authored(RichText::from_text(&r.points)),
                LabelText::Authored(RichText::from_text(&r.record)),
                LabelText::client(r.status),
            ];
            let mut aligns = ALIGN.iter().copied();
            let cells = texts.map(|t| {
                let align = aligns.next().unwrap_or(ALIGN[0]);
                aligned(tree, view, t, u32::MAX, align)
            });
            self.row_cells.push(cells);
        }
    }

    fn body(&self, tree: &Tree) -> Option<Rect> {
        let frame = tree.rect(self.window)?;
        let [left, top, right, bottom] = client_border(WINDOW_STYLE);
        Some(Rect::new(
            left,
            top,
            (frame.w - left - right).max(0.0),
            (frame.h - top - bottom).max(0.0),
        ))
    }

    /// Each frame: a resized window lays its parts out again.
    pub fn measure(&self, tree: &mut Tree) {
        if self.laid.changed(tree, self.window) {
            self.layout(tree);
        }
    }

    /// Each frame with the resources: the wrapped texts' heights at the
    /// body's width (the list's help, the detail's rules and lines), laid
    /// out again when one changed (its string landed, or a resize).
    pub fn measure_text(&self, tree: &mut Tree, res: &mut super::Resources) {
        let Some(body) = self.body(tree) else {
            return;
        };
        let scale = *tree.scale();
        let mut wrapped_h = |key: StringKey, style: u32, w: Unit| {
            let label = LabelText::Client(TextSlot::new(key));
            label_size(res, &scale, &label, &[], Measure::wrapped(style, w)).map(|s| s[1])
        };
        let mut heights = Heights::default();
        match &self.shown {
            Some(TournView::List { .. }) => {
                heights.help = wrapped_h(StringKey::Id(text::LIST_HELP), u32::MAX, body.w);
            }
            Some(TournView::Standings { heading, .. }) => {
                // Its slot: what the group list and the sort leave.
                let sort_w = match self.sort {
                    Some(b) if tree.visible(b) => SORT_SIZE,
                    _ => 0.0,
                };
                let w = (body.w - DROP_W - sort_w).max(0.0);
                heights.heading = wrapped_h(*heading, HEADING_STYLE, w);
            }
            None => {}
        }
        let mut h = |key: StringKey| wrapped_h(key, u32::MAX, body.w);
        if let Some(d) = self.shown.as_ref().and_then(TournView::detail) {
            heights.rules = d.rules.and_then(&mut h);
            heights.lines = d.lines.iter().map(|&k| h(k)).collect();
        }
        if *self.heights.borrow() != heights {
            // A text landing (or a resize) moves the list: the pick stays
            // in view (**OURS**: the client measures before it shows).
            self.reveal.set(true);
            *self.heights.borrow_mut() = heights;
            self.layout(tree);
        }
    }

    /// The detail's height at the body's width (its native size): the name,
    /// the rules and `T` when it has them, each line.
    fn detail_height(&self, line: Unit, heading_h: Unit) -> Unit {
        let Some(d) = self.shown.as_ref().and_then(TournView::detail) else {
            return 0.0;
        };
        let measured = self.heights.borrow();
        let rules = d
            .rules
            .map_or(0.0, |_| measured.rules.unwrap_or(line) + line);
        let lines: Unit = (0..d.lines.len())
            .map(|i| measured.lines.get(i).copied().flatten().unwrap_or(line))
            .sum();
        heading_h + rules + lines
    }

    /// Lays the detail out in `rect` (absolute in the window), or hides it.
    fn layout_detail(&self, tree: &mut Tree, rect: Option<Rect>, line: Unit, heading_h: Unit) {
        let Some(frames) = self.detail.as_ref() else {
            return;
        };
        let detail = self.shown.as_ref().and_then(TournView::detail);
        let all = std::iter::once(frames.name)
            .chain(std::iter::once(frames.rules))
            .chain(frames.lines.iter().copied());
        let (Some(rect), Some(d)) = (rect, detail) else {
            for id in all {
                tree.set_visible(id, false);
            }
            return;
        };
        let measured = self.heights.borrow().clone();
        let mut m = FrameMargins::new([rect.w, rect.h]);
        let at = |r: Rect| r.translate([rect.x, rect.y]);
        let name = m.place(DOCK_TOP, MarginParams::NATIVE, |ask| [ask[0], heading_h]);
        tree.set_rect(frames.name, at(name));
        tree.set_visible(frames.name, true);
        tree.set_visible(frames.rules, d.rules.is_some());
        if d.rules.is_some() {
            let h = measured.rules.unwrap_or(line);
            let r = m.place(DOCK_TOP, MarginParams::NATIVE, |ask| [ask[0], h]);
            tree.set_rect(frames.rules, at(r));
            m.trim(line, TOP);
        }
        for (i, &id) in frames.lines.iter().enumerate() {
            tree.set_visible(id, i < d.lines.len());
            if i < d.lines.len() {
                let h = measured.lines.get(i).copied().flatten().unwrap_or(line);
                let r = m.place(DOCK_TOP, MarginParams::NATIVE, |ask| [ask[0], h]);
                tree.set_rect(id, at(r));
            }
        }
    }

    /// Lays the parts out in the window's body (each update; a resize too).
    #[allow(
        clippy::too_many_lines,
        clippy::similar_names,
        reason = "the margins in order; button_h / button_w"
    )]
    pub fn layout(&self, tree: &mut Tree) {
        self.laid.note(tree, self.window);
        let Some(body) = self.body(tree) else {
            return;
        };
        let scale = *tree.scale();
        let line = super::screens::char_select::text_height(u32::MAX, &scale);
        let heading_h = super::screens::char_select::text_height(HEADING_STYLE, &scale);
        let button_h = super::widgets::button::native_height(&scale);
        let at = |r: Rect| r.translate([body.x, body.y]);
        let detail_h = self.detail_height(line, heading_h);
        let mut m = FrameMargins::new([body.w, body.h]);
        if let Some(help) = self.help {
            // The list view's help.
            let help_h = self.heights.borrow().help.unwrap_or(line * 2.0);
            let r = m.place(DOCK_TOP, MarginParams::NATIVE, |ask| [ask[0], help_h]);
            tree.set_rect(help, at(r));
            m.trim(line, TOP);
            let mut c = m;
            if let Some(close) = self.close {
                tree.set_rect(
                    close,
                    at(c.place(BUTTON_RIGHT, BUTTONS, |_| [0.0, button_h])),
                );
            }
            if let Some(v) = self.view_btn {
                tree.set_rect(v, at(c.place(BUTTON_NEXT, BUTTONS, |_| [0.0, button_h])));
            }
            c.trim(line, BOTTOM);
            m.set_bottom(c.bottom());
            let list = at(m.place(FILL, MarginParams::NATIVE, |_| [0.0; 2]));
            // The list's parts.
            let mut l = FrameMargins::new([list.w, list.h]);
            let [_, dh] = l.measure(DETAIL_MEASURE, MarginParams::NATIVE, |ask| {
                [ask[0], detail_h]
            });
            let shown =
                self.shown.as_ref().and_then(TournView::detail).is_some() && list.h * 0.5 >= dh;
            let detail = shown.then(|| {
                let r = l.place(DETAIL_DOCK, MarginParams::new(EXACT_H, [0.0, dh]), |_| {
                    [0.0; 2]
                });
                l.trim(line, BOTTOM);
                r.translate([list.x, list.y])
            });
            self.layout_detail(tree, detail, line, heading_h);
            let rows = l
                .place(FILL, MarginParams::NATIVE, |_| [0.0; 2])
                .translate([list.x, list.y]);
            self.layout_rows(tree, rows);
        }
        if let Some(heading) = self.heading {
            // The standings view's detail.
            let r = m.place(DOCK_TOP, MarginParams::NATIVE, |ask| [ask[0], detail_h]);
            self.layout_detail(tree, Some(at(r)), line, heading_h);
            m.trim(line, TOP);
            let mut c = m;
            let sort_shown = self.sort.is_some_and(|b| tree.visible(b));
            let s5 = if sort_shown {
                c.measure(ROW_MEASURE, MarginParams::NATIVE, |_| [SORT_SIZE; 2])
            } else {
                [0.0; 2]
            };
            let s4 = c.measure(ROW_MEASURE, MarginParams::NATIVE, |_| [DROP_W, button_h]);
            let text_h = self.heights.borrow().heading.unwrap_or(heading_h);
            let s3 = c.measure(HEADING_MEASURE, MarginParams::NATIVE, |ask| {
                [ask[0], text_h]
            });
            c.set_right(m.right());
            let row = s4[1].max(s5[1]).max(s3[1]);
            c.set_bottom(c.bottom().max(c.top() - row));
            if let (Some(b), true) = (self.sort, sort_shown) {
                tree.set_rect(
                    b,
                    at(c.place(ROW_PLACE, MarginParams::new(EXACT, s5), |_| [0.0; 2])),
                );
            }
            if let Some(g) = self.groups {
                tree.set_rect(
                    g,
                    at(c.place(ROW_PLACE, MarginParams::new(EXACT, s4), |_| [0.0; 2])),
                );
            }
            tree.set_rect(
                heading,
                at(c.place(HEADING_PLACE, MarginParams::new(EXACT, s3), |_| [0.0; 2])),
            );
            m.set_top(c.bottom());
            m.trim(line * 0.5, TOP);
            let mut c = m;
            let mut last = 0.0;
            if let Some(close) = self.close {
                let r = c.place(BUTTON_RIGHT, BUTTONS, |_| [0.0, button_h]);
                last = r.h;
                tree.set_rect(close, at(r));
            }
            if let Some(back) = self.back {
                let r = c.place(BUTTON_BACK, BUTTONS, |_| [0.0, button_h]);
                last = r.h;
                tree.set_rect(back, at(r));
            }
            c.trim(last + line, BOTTOM);
            m.set_bottom(c.bottom());
            let list = at(m.place(FILL, MarginParams::NATIVE, |_| [0.0; 2]));
            self.layout_parties(tree, list, line);
        }
    }

    /// The tournament rows in their box (`rect`, absolute in the window).
    fn layout_rows(&self, tree: &mut Tree, rect: Rect) {
        let (Some(list_box), Some(list)) = (self.list_box, self.list) else {
            return;
        };
        tree.set_rect(list_box, rect);
        let [bl, bt, br, bb] = BOX_BORDER;
        let inner = Rect::new(
            rect.x + bl,
            rect.y + bt,
            (rect.w - bl - br).max(0.0),
            (rect.h - bt - bb).max(0.0),
        );
        tree.set_rect(list, inner);
        #[allow(clippy::cast_precision_loss, reason = "a row count")]
        let content = self.tourn_rows.len() as Unit * ROW_H;
        let bar = tree.control_mut::<ScrollView>(list).is_some_and(|v| {
            v.set_content_height(content);
            v.fit(inner);
            v.shows_bar(inner.h)
        });
        let row_w = if bar {
            (inner.w - SCROLL_ROOM).max(0.0)
        } else {
            inner.w
        };
        if self.reveal.take()
            && let Some(TournView::List { selected, .. }) = &self.shown
            && let Some(view) = tree.control_mut::<ScrollView>(list)
        {
            // Assumed: up to the pick, or down until it is the last row shown.
            #[allow(clippy::cast_precision_loss, reason = "a row index")]
            let top = *selected as Unit * ROW_H;
            #[allow(clippy::cast_precision_loss, reason = "a scroll position")]
            let pos = view.pos() as Unit;
            #[allow(
                clippy::cast_possible_truncation,
                reason = "a scroll position in units"
            )]
            if top < pos {
                view.set_pos(top.floor() as i32);
            } else if top + ROW_H > pos + inner.h {
                view.set_pos((top + ROW_H - inner.h).ceil() as i32);
            }
        }
        let [v, side] = TOURN_ROW_INSETS;
        let mut y = 0.0;
        for &(row, name) in &self.tourn_rows {
            tree.set_rect(row, Rect::new(0.0, y, row_w, ROW_H));
            let r = Rect::new(
                side,
                2.0 * v,
                (row_w - 2.0 * side).max(0.0),
                (ROW_H - 4.0 * v).max(0.0),
            );
            tree.set_rect(name, r);
            y += ROW_H;
        }
    }

    /// The party list (`rect`, absolute in the window): the heads, then the
    /// box under them with the rows.
    fn layout_parties(&self, tree: &mut Tree, rect: Rect, line: Unit) {
        let (Some(list_box), Some(rows)) = (self.list_box, self.rows) else {
            return;
        };
        let [bl, bt, br, bb] = BOX_BORDER;
        let inner = (rect.w - bl - br - BAR_WIDTH).max(0.0);
        for (&h, (x, w)) in self.heads.iter().zip(columns(inner)) {
            tree.set_rect(h, Rect::new(rect.x + bl + x, rect.y, w, line));
        }
        let top = rect.y + line;
        let boxed = Rect::new(rect.x, top, rect.w, (rect.bottom() - top).max(0.0));
        tree.set_rect(list_box, boxed);
        let view = Rect::new(
            boxed.x + bl,
            boxed.y + bt,
            (boxed.w - bl - br).max(0.0),
            (boxed.h - bt - bb).max(0.0),
        );
        tree.set_rect(rows, view);
        for &(b, first) in &self.brackets {
            #[allow(clippy::cast_precision_loss, reason = "a row index")]
            let top = first as Unit * ROW_H;
            tree.set_rect(b, Rect::new(0.0, top, inner, ROW_H * 2.0));
        }
        let mut y = 0.0;
        for cells in &self.row_cells {
            for (&c, (x, w)) in cells.iter().zip(columns(inner)) {
                tree.set_rect(c, Rect::new(x, y, w, ROW_H));
            }
            y += ROW_H;
        }
        if let Some(v) = tree.control_mut::<ScrollView>(rows) {
            v.set_content_height(y);
        }
    }

    /// A notify on its parts.
    pub fn on_notify(&self, tree: &mut Tree, n: Notify) -> TournNotify {
        if let (Notify::Activated(id), Some(sort)) = (n, self.sort) {
            if id == sort {
                Self::toggle_sort_menu(tree, sort);
                return TournNotify::Consumed;
            }
            if tree
                .control_mut::<DropListPopup>(id)
                .is_some_and(|p| p.owner() == sort)
            {
                let picked = tree
                    .control_mut::<DropListPopup>(id)
                    .and_then(DropListPopup::take_picked);
                tree.close_popup(id);
                // Row 0 "Sort by rank", row 1 "Sort by pairing".
                return picked.map_or(TournNotify::Consumed, |row| TournNotify::Sort(row == 0));
            }
        }
        let routed = if self.groups.is_some() {
            match super::widgets::drop_list::route(tree, n) {
                Some(r) => r,
                None => return TournNotify::Consumed,
            }
        } else {
            n
        };
        match routed {
            Notify::CloseClicked(id) if id == self.window => TournNotify::Close,
            Notify::Activated(id) if Some(id) == self.close => TournNotify::Close,
            Notify::Activated(id) if Some(id) == self.view_btn => TournNotify::View,
            Notify::Activated(id) if Some(id) == self.back => TournNotify::Back,
            Notify::Activated(id) if Some(id) == self.groups => {
                let g = tree.control_mut::<DropList>(id).map_or(0, |d| d.selected());
                TournNotify::Group(g)
            }
            Notify::Activated(id) => self
                .tourn_rows
                .iter()
                .position(|&(row, _)| row == id)
                .map_or(TournNotify::Pass(n), TournNotify::Pick),
            _ => TournNotify::Pass(n),
        }
    }

    /// Opens [`SORT_MENU`] under the sort button, or closes it.
    fn toggle_sort_menu(tree: &mut Tree, button: FrameId) {
        if let Some(open) = tree.popup_of(button) {
            tree.close_popup(open);
            return;
        }
        let Some(at) = tree.abs_rect(button) else {
            return;
        };
        let by_rank = tree
            .control_mut::<SortButton>(button)
            .is_some_and(|b| b.by_rank);
        let items = SORT_MENU.iter().map(|&id| LabelText::client(id)).collect();
        let menu = DropList::new(
            items,
            TextSource::Authored(SORT_MENU[0]),
            usize::from(!by_rank),
        );
        let bar = Rect::new(at.x + at.w - SORT_MENU_W, at.y, SORT_MENU_W, at.h);
        let size = super::widgets::drop_list::list_size(bar, SORT_MENU.len());
        if let Some(open) = tree.open_popup(button, size, Box::new(menu.popup(button))) {
            let above = tree.abs_rect(open).is_some_and(|r| r.y < at.y);
            tree.set_rect(open, super::widgets::drop_list::list_rect(bar, size, above));
        }
    }

    /// Scrolls the picked tournament into view at the next layout.
    pub fn reveal_selection(&self) {
        self.reveal.set(true);
    }

    /// The party rows' controls.
    #[must_use]
    pub fn row_count(&self) -> usize {
        self.row_cells.len()
    }

    /// "View", in the list.
    #[must_use]
    pub const fn view_button(&self) -> Option<FrameId> {
        self.view_btn
    }

    /// "Close".
    #[must_use]
    pub const fn close_button(&self) -> Option<FrameId> {
        self.close
    }

    /// The tournament rows, in the list's order.
    #[must_use]
    pub fn tournament_rows(&self) -> Vec<FrameId> {
        self.tourn_rows.iter().map(|&(row, _)| row).collect()
    }

    /// The detail's name frame while it shows.
    #[must_use]
    pub fn detail_name(&self, tree: &Tree) -> Option<FrameId> {
        self.detail
            .as_ref()
            .map(|d| d.name)
            .filter(|&id| tree.visible(id))
    }
}
