//! Eden's main window, in the client's styling: one row per window whose "Show
//! in main window" is on (`eden_client::qol::main_window`, GWToolbox's
//! `Windows/MainWindow.cpp` rules and order); a click on a row shows or hides
//! its window.
//!
//! **The rows are the client's Start menu's** (`super::start_menu`):
//!
//! | Here | The client's menu |
//! |---|---|
//! | a row | [`ROW_HEIGHT`] tall; the selection art over it while hovered; the icon `21 × 21` at the left; the label at `x = 28`, text style 7 with a shadow, `0xffffeab8` |
//! | a row's icon | a tile of the client's icon sheet with Eden's symbol on it ([`icons`]); its highlighted state cell while hovered |
//!
//! **The frame is a client dialog** (a header, a collapse,
//! a move and a resize, as a window has; GWToolbox's
//! `ImGui::Begin(Name())` window: title "Toolbox", collapse arrow, move,
//! resize): [`STYLE`]. The caption (title strip, the title
//! `EdenText::MainWindowTitle`) moves it, the body's grip resizes it, the
//! close box switches the main window off (as in Options; Escape presses
//! it, as the client's dialogs'), and the group header's expander
//! (`EXPAND_ART`, in the caption's pin slot; **OURS** place: the client's
//! caption has no collapse button) collapses it to the caption. Its place,
//! size and collapse are kept in the widgets' layout file (GWToolbox's
//! `imgui.ini` keeps them). The rows go top first in GWToolbox's button
//! order into as many columns as the width holds at [`MIN_CLIENT`]'s width
//! (more when the screen's height does not hold one column), and the frame's
//! least height follows (**OURS**: GWToolbox's list scrolls); when the screen
//! holds neither, the rows scroll in the client's view control. A row whose
//! window is shown draws its icon's highlighted cell and its label in
//! [`LIT_LABEL_COLOUR`]; "Show Icons" off draws no icon and starts the
//! label at the row's left; "Center-align text" centres the label in what
//! the icon leaves.
//!
//! **Buttons on the screen** (rows
//! drag out as buttons too), by the Start menu's own rules
//! (`start_menu` module docs): with the client's option "Enable dragging Start
//! menu icons" a press on a row that moves ≥ 4 units drags its icon out
//! ([`MainWindow::dragging`], [`MainWindow::take_dropped`]); the placed
//! button ([`MainIcon`], `24 × 24`, the row's tile) toggles its window on a
//! click and moves on a drag ≥ 8 units; dropped on the menu it goes away
//! (the host's rule, as in the client). The host owns which
//! buttons exist (GWToolbox's "Show breakout button") and where.
//!
//! Source: the row set and order are GWToolbox++'s `MainWindow.cpp`; the layout numbers are the
//! client's (via `start_menu`).

use eden_client::eden_text::EdenText;
use eden_client::qol::widget_layout::WidgetPlace;
use eden_client::start_menu::ITEM_DRAG_START_SQ;
use eden_client::ui_strings::StringKey;

use super::layout::frame_flags;
use super::skills_window::parts::{EXPAND_ART, ImageList};
use super::skin;
use super::start_menu::{
    ICON_ART_BELOW, ICON_SIDE, LABEL_COLOUR, LABEL_GAP, LABEL_X, MENU_MIN_WIDTH, PLACED_SIZE,
    ROW_HEIGHT, ROW_ICON, SELECTION_GROW, TEXT_STYLE, draw_line, icon_event,
};
use super::text::{LabelText, effect};
use super::tree::{input::ButtonEvent, input::MouseButton, spec::Nonclient};
use super::widget_place;
use super::widgets::button::ButtonState;
use super::widgets::drop_list::SELECTION;
use super::widgets::scroll_view::ScrollView;
use super::widgets::window_frame::{self, TITLE_BUTTONS, Window, client_border, pin_box, style};
use super::window_styles::WindowKind;
use super::{
    Blend, Control, DrawList, FrameEvent, FrameId, FrameSpec, FrameView, Notify, Rect, Resources,
    Tree, Unit,
};

pub mod icons;

use icons::Symbol;

/// The frame name (its layout key).
pub const FRAME_NAME: &str = "EdenMainWindow";
/// Where it first opens, device px (`ImGui`'s first position, GWToolbox's
/// first size). Only the corner is used: the size is the rows'.
pub const DEFAULT_PLACE: WidgetPlace = [60, 60, 240, 300];
/// The label's left without an icon.
const LABEL_X_BARE: Unit = 4.0;
/// A shown window's label: gold, as its icon's symbol (a gold icon and a
/// gold label; the highlighted symbol's mid tone).
pub const LIT_LABEL_COLOUR: [u8; 4] = [0xff, 0xd6, 0x60, 0xff];
/// A captioned dialog with the close box, resizable both ways.
pub const STYLE: u32 = style::CAPTION | style::BUTTON_AREA | style::resizable([true, true]);
/// The least client size and a column's least width
/// (**OURS**): one row as wide as the client's Start menu's.
pub const MIN_CLIENT: [Unit; 2] = [MENU_MIN_WIDTH, ROW_HEIGHT];

/// One row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MainButtonView {
    /// Its window's name.
    pub label: EdenText,
    /// Its window is shown.
    pub lit: bool,
}

/// What the window shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MainView {
    /// The rows, top first.
    pub buttons: Vec<MainButtonView>,
    /// "Show Icons".
    pub icons: bool,
    /// "Center-align text".
    pub centre: bool,
    /// The client's drag option: a row's press may drag its icon out.
    pub dragging: bool,
}

/// The symbol on a window's tile, by its row's label (GWToolbox's `Icon()`
/// of that window, `GWToolboxdll/Windows/*.h`; the damage meter's is the
/// `PartyDamage` widget's, the material price viewer's — Eden's own window —
/// the Materials window's). A label with no symbol shows the bare tile.
const fn symbol_of(label: EdenText) -> Symbol {
    match label {
        EdenText::BuildsTitle | EdenText::OptionsSkillListWindow => Symbol::List,
        EdenText::HeroBuildsTitle | EdenText::AccountInvTitle | EdenText::RerollTitle => {
            Symbol::Users
        }
        EdenText::TravelTitle => Symbol::Globe,
        EdenText::TradeWindowTitle => Symbol::Scale,
        EdenText::DailyTitle => Symbol::Calendar,
        EdenText::MainSettings | EdenText::OptionsGamePreferencesWindow => Symbol::Cogs,
        EdenText::CompletionTitle => Symbol::Book,
        EdenText::DayNightTitle => Symbol::CloudSun,
        EdenText::PconsTitle => Symbol::Cake,
        EdenText::HotkeysTitle => Symbol::Keyboard,
        EdenText::QolNotepadTitle => Symbol::Clipboard,
        // The Active Quest widget's is `ICON_FA_BAHAI`, not among Eden's: the
        // Objective Timer's here.
        EdenText::MainObjectives | EdenText::NestActiveQuest => Symbol::Bullseye,
        EdenText::DamageTitle | EdenText::OptionsBonds => Symbol::Bars,
        // `ICON_FA_COINS` (the Gold widget's too).
        EdenText::OptionsDropTrackerWindow | EdenText::NestGold => Symbol::Coins,
        // The Armory shares the Enemy window's symbol.
        EdenText::OptionsEnemyWindow | EdenText::ArmoryTitle => Symbol::Copy,
        EdenText::MarketWindowTitle => Symbol::Cart,
        EdenText::MatPricesTitle => Symbol::Feather,
        EdenText::OptionsObserverExportWindow
        | EdenText::OptionsObserverPartyWindow
        | EdenText::OptionsObserverPlayerWindow
        | EdenText::OptionsObserverTargetWindow => Symbol::Eye,
        // The dev-tool windows' `Icon`s; GW Preferences is
        // `GuildWarsPreferencesWindow` (`ICON_FA_COGS`), the Skill List
        // `SkillListingWindow` (`ICON_FA_LIST`), both in the arms above.
        EdenText::OptionsTargetInfoWindow => Symbol::Crosshairs,
        EdenText::OptionsPacketLoggerWindow => Symbol::Box,
        EdenText::OptionsInfoWindow => Symbol::InfoCircle,
        EdenText::OptionsDoorMonitorWindow => Symbol::DoorOpen,
        // `ICON_FA_TACHOMETER_ALT` (the FPS widget's too).
        EdenText::OptionsPerformanceWindow | EdenText::NestFpsWidget => Symbol::Tachometer,
        EdenText::OptionsStringDecoderWindow => Symbol::LockOpen,
        EdenText::PartySearchTitle => Symbol::People,
        EdenText::SkillStatsTitle => Symbol::Table,
        // The widgets' (`GWToolboxdll/Widgets/*.h`).
        EdenText::QolHealthHeader => Symbol::Percent,
        EdenText::QolDistanceHeader => Symbol::Ruler,
        // `ICON_FA_SKULL` too.
        EdenText::OptionsCorpseWidget | EdenText::VanquishHeader | EdenText::NestBountyKills => {
            Symbol::Skull
        }
        EdenText::NestClock => Symbol::Clock,
        EdenText::NestTimer | EdenText::NestLatency => Symbol::Stopwatch,
        EdenText::NestFavor => Symbol::Pray,
        EdenText::NestTitleTracker => Symbol::Chart,
        EdenText::AlcoholTitle => Symbol::Beer,
        EdenText::NestServerInfo => Symbol::LettersSe,
        _ => Symbol::Blank,
    }
}

/// A non-negative count of whole units in `v` (rounded down).
fn count_of(v: Unit) -> usize {
    let mut n = 0_usize;
    while units(n.saturating_add(1)) <= v && n < 64 {
        n = n.saturating_add(1);
    }
    n
}

/// `n` as frame units (a small count).
fn units(n: usize) -> Unit {
    Unit::from(u16::try_from(n).unwrap_or(u16::MAX))
}

/// The squared distance between two points.
fn dist_sq(a: [Unit; 2], b: [Unit; 2]) -> f32 {
    let (dx, dy) = (a[0] - b[0], a[1] - b[1]);
    dx * dx + dy * dy
}

/// A window's tile for `state` over the icon frame `r`: as the start menu
/// icon, `24w/21` wide and reaching 3 under it.
fn draw_tile(
    view: &FrameView<'_>,
    out: &mut DrawList,
    res: &mut Resources,
    label: EdenText,
    state: u32,
    r: Rect,
) {
    draw_symbol(view, out, res, symbol_of(label), state, r);
}

/// `symbol`'s tile for `state` over the icon frame `r`, as [`draw_tile`]
/// (the hero flag row's tiles too).
pub(super) fn draw_symbol(
    view: &FrameView<'_>,
    out: &mut DrawList,
    res: &mut Resources,
    symbol: Symbol,
    state: u32,
    r: Rect,
) {
    icons::stage(res);
    let quad = Rect::new(r.x, r.y, r.w * ICON_SIDE / ROW_ICON, r.h + ICON_ART_BELOW);
    let cell = symbol.cell(state);
    let (key, art) = (icons::SHEET_KEY, [0xff; 4]);
    skin::image(
        out,
        res,
        key,
        Some(cell),
        quad,
        view.scale,
        art,
        Blend::CutOut,
    );
}

/// The frame: the client's dialog ([`STYLE`]).
#[derive(Debug)]
struct MenuFrame {
    inner: Window,
}

impl Control for MenuFrame {
    fn kind(&self) -> &'static str {
        "main_window"
    }

    fn skin_rect(&self, frame: Rect) -> Option<Rect> {
        self.inner.skin_rect(frame)
    }

    fn client_border(&self) -> Option<[Unit; 4]> {
        self.inner.client_border()
    }

    fn window(&self) -> Option<&Window> {
        Some(&self.inner)
    }

    fn clips_self(&self) -> bool {
        self.inner.clips_self()
    }

    fn claims_point(&self, local: [Unit; 2], size: [Unit; 2]) -> bool {
        self.inner.claims_point(local, size)
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        self.inner.draw(view, out, res);
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        self.inner.event(view, ev)
    }
}

/// The collapse control, the group header's expander (cells: closed, closed
/// hovered, open, open hovered); a click toggles. The client's dialog caption
/// has no minimise or collapse art (`TITLE_BUTTONS` holds the close box and
/// the pin only), so the expander stays, drawn [`EXPAND_LIFT`] higher so its
/// box sits on the close box's rows, in the close box's colours
/// (`icons::stage_expander`). Texels the expander cell's box sits lower than a
/// `TITLE_BUTTONS` cell's: both are 14 x 14 opaque boxes in 16 x 16 cells, the
/// close box's at rows 0..=13, the expander's at 2..=15 (archive files 134733
/// and 193142).
const EXPAND_LIFT: Unit = 2.0;

#[derive(Debug, Default)]
struct Expander {
    open: bool,
    state: ButtonState,
}

impl Control for Expander {
    fn kind(&self) -> &'static str {
        "main_menu_collapse"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        // In the close box's colours, else as drawn.
        icons::stage_expander(res, EXPAND_ART, TITLE_BUTTONS);
        let file = if res.image(icons::EXPANDER_KEY).is_some() {
            icons::EXPANDER_KEY
        } else {
            EXPAND_ART
        };
        let list = ImageList {
            file,
            cell: [16, 16],
            sheet: [32, 32],
        };
        let index = u32::from(self.open)
            .saturating_mul(2)
            .saturating_add(u32::from(view.hovered));
        let raise = view.rect.h * EXPAND_LIFT / 16.0;
        let rect = Rect::new(view.rect.x, view.rect.y - raise, view.rect.w, view.rect.h);
        list.draw(index, rect, view, out, res);
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        self.state
            .on(ev, view.enabled)
            .then_some(Notify::Activated(view.id))
    }
}

/// One row, as the start menu item draws its own.
#[derive(Debug)]
struct MenuRow {
    view: MainButtonView,
    icons: bool,
    centre: bool,
    state: ButtonState,
    /// The drag option.
    dragging: bool,
    /// Where the press landed, the pointer while its icon is dragged out,
    /// and a drag's drop point (all absolute).
    press: Option<[Unit; 2]>,
    drag: Option<[Unit; 2]>,
    dropped: Option<[Unit; 2]>,
}

impl Control for MenuRow {
    fn kind(&self) -> &'static str {
        "main_menu_row"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let r = view.rect;
        if view.hovered {
            let g = SELECTION_GROW;
            let sel = Rect::new(r.x - g, r.y - g, r.w + 2.0 * g, r.h + 2.0 * g);
            let art = [0xff; 4];
            skin::nine_slice(out, res, SELECTION[0], sel, view.scale, art, Blend::Alpha);
        }
        let mut x = r.x + LABEL_X_BARE;
        if self.icons {
            let icon = Rect::new(r.x, r.y + (r.h - ROW_ICON) * 0.5, ROW_ICON, ROW_ICON);
            let down = self.state.down() && view.hovered;
            let state = u32::from(view.hovered || self.view.lit) | if down { 2 } else { 0 };
            draw_tile(view, out, res, self.view.label, state, icon);
            x = r.x + LABEL_X;
        }
        let label = LabelText::eden(self.view.label);
        let rect = Rect::new(x, r.y, (r.right() - x).max(0.0), r.h);
        let colour = Some(if self.view.lit {
            LIT_LABEL_COLOUR
        } else {
            LABEL_COLOUR
        });
        draw_line(
            view,
            out,
            res,
            &label,
            rect,
            colour,
            effect::SHADOW,
            if self.centre {
                super::text::LayoutFlags::H_CENTRE
            } else {
                0
            },
        );
    }

    /// A click presses the row; a press that slid ≥ 4 units with the drag
    /// option drags the icon out instead, and its release is a drop, not a
    /// click.
    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        let clicked = self.state.on(ev, view.enabled);
        match ev {
            FrameEvent::Press(local) => {
                self.press = Some([view.rect.x + local[0], view.rect.y + local[1]]);
                self.drag = None;
            }
            FrameEvent::Drag(p) => {
                let far = |from| dist_sq(p, from) >= ITEM_DRAG_START_SQ;
                if self.drag.is_some() || (self.dragging && self.press.is_some_and(far)) {
                    self.drag = Some(p);
                }
            }
            FrameEvent::Release { .. } => {
                self.press = None;
                if let Some(p) = self.drag.take() {
                    self.dropped = Some(p);
                    return None;
                }
            }
            FrameEvent::Enter | FrameEvent::Leave => {}
        }
        clicked.then_some(Notify::Activated(view.id))
    }
}

/// A window's button on the screen (the start menu icon's rules): its tile,
/// highlighted under the pointer or while its window is shown. A click
/// notifies [`Notify::Activated`] ([`Self::take_clicked`]); so does the drop
/// of a move drag ([`Self::take_dropped`]).
#[derive(Debug)]
pub struct MainIcon {
    label: EdenText,
    lit: bool,
    press: Option<[Unit; 2]>,
    drag: Option<[Unit; 2]>,
    dropped: Option<[Unit; 2]>,
    clicked: bool,
    /// A right-click: GWToolbox's "Remove breakout button".
    removed: bool,
}

impl MainIcon {
    /// The button of the window named `label`, lit while it is shown.
    #[must_use]
    pub const fn new(label: EdenText, lit: bool) -> Self {
        Self {
            label,
            lit,
            press: None,
            drag: None,
            dropped: None,
            clicked: false,
            removed: false,
        }
    }

    /// A right-click on it, taken once (GWToolbox's
    /// context menu has the one item "Remove breakout button",
    /// `ToolboxUIElement.cpp` 730–733; Eden removes at the click).
    pub const fn take_removed(&mut self) -> bool {
        std::mem::replace(&mut self.removed, false)
    }

    /// Its window is shown or not.
    pub const fn set_lit(&mut self, lit: bool) {
        self.lit = lit;
    }

    /// A click, taken once.
    pub const fn take_clicked(&mut self) -> bool {
        std::mem::replace(&mut self.clicked, false)
    }

    /// A move drag's drop point (absolute), taken once.
    pub const fn take_dropped(&mut self) -> Option<[Unit; 2]> {
        self.dropped.take()
    }

    /// The pointer while a move drag runs.
    #[must_use]
    pub const fn dragging(&self) -> Option<[Unit; 2]> {
        self.drag
    }
}

impl Control for MainIcon {
    fn kind(&self) -> &'static str {
        "main_menu_icon"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let state = u32::from(view.hovered || self.lit) | if view.pressed { 2 } else { 0 };
        draw_tile(view, out, res, self.label, state, view.rect);
        // **OURS** (GWToolbox's button has none): the
        // window's name as the client's line tip while hovered, not while
        // pressed or dragged.
        if view.hovered && !view.pressed && self.drag.is_none() {
            let name = StringKey::Eden {
                text: self.label,
                num: None,
            };
            super::widgets::tooltip::draw_line_tip(out, res, view.scale, view.rect, &[name]);
        }
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        icon_event(
            &mut self.press,
            &mut self.drag,
            &mut self.dropped,
            &mut self.clicked,
            view,
            ev,
        )
    }

    fn button(&mut self, view: &FrameView<'_>, ev: ButtonEvent) -> Option<Notify> {
        if ev.button != MouseButton::Secondary || ev.pressed || !ev.inside {
            return None;
        }
        self.removed = true;
        Some(Notify::Activated(view.id))
    }

    fn min_size(&self) -> [Unit; 2] {
        PLACED_SIZE
    }

    fn takes_other_buttons(&self) -> bool {
        true
    }
}

/// Puts a window's button on the screen with its top-left corner at `at`.
pub fn place_icon(tree: &mut Tree, label: EdenText, lit: bool, at: [Unit; 2]) -> FrameId {
    let root = tree.root();
    let rect = Rect::new(at[0], at[1], PLACED_SIZE[0], PLACED_SIZE[1]);
    tree.add(
        root,
        FrameSpec::new(rect, Box::new(MainIcon::new(label, lit))),
    )
}

/// Where a new button first stands: `desired`
/// when the button there covers none of `taken` (the other buttons and the
/// open toolbox windows, so no window's text is hidden), else the nearest
/// corner made of the screen's edges and the `taken` rects' edges that is
/// free (GWToolbox's `PlaceBreakoutButton`, which avoids only the other
/// buttons); `desired` when none is.
#[must_use]
pub fn free_spot(desired: [Unit; 2], screen: Rect, taken: &[Rect]) -> [Unit; 2] {
    let [w, h] = PLACED_SIZE;
    let max = [(screen.w - w).max(0.0), (screen.h - h).max(0.0)];
    let at = [desired[0].clamp(0.0, max[0]), desired[1].clamp(0.0, max[1])];
    let fits = |p: [Unit; 2]| {
        taken
            .iter()
            .all(|r| p[0] >= r.right() || r.x >= p[0] + w || p[1] >= r.bottom() || r.y >= p[1] + h)
    };
    if fits(at) {
        return at;
    }
    let mut xs = vec![0.0, max[0], at[0]];
    let mut ys = vec![0.0, max[1], at[1]];
    for r in taken {
        xs.extend([(r.x - w).clamp(0.0, max[0]), r.right().clamp(0.0, max[0])]);
        ys.extend([(r.y - h).clamp(0.0, max[1]), r.bottom().clamp(0.0, max[1])]);
    }
    let mut best: Option<([Unit; 2], f32)> = None;
    for &y in &ys {
        for &x in &xs {
            let d = dist_sq([x, y], at);
            if best.is_none_or(|(_, b)| d < b) && fits([x, y]) {
                best = Some(([x, y], d));
            }
        }
    }
    best.map_or(at, |(p, _)| p)
}

/// The shown toolbox windows' rects (the keyed
/// ones and the main window), for [`free_spot`].
#[must_use]
pub fn window_rects(tree: &Tree) -> Vec<Rect> {
    let root = tree.root();
    super::toolbox::open_windows(tree)
        .into_iter()
        .chain(tree.find_child_by_name(root, FRAME_NAME))
        .filter(|&f| tree.shown(f))
        .filter_map(|f| tree.rect(f))
        .collect()
}

/// (**OURS**): a dragged button snaps to
/// a screen edge or another button's edge within one step, and with Shift
/// to a grid of that step. The client has no window snapping
/// and GWToolbox's breakout buttons only push
/// overlaps apart (`ToolboxUIElement.cpp` `ResolveBreakoutOverlap`).
/// The step is the button's side over
/// `divisions` (`EdenPref::BreakoutSnap`: 2, 3 or 4; default 2).
#[must_use]
pub fn snap_step(divisions: u32) -> Unit {
    let n = u8::try_from(divisions.clamp(SNAP_DIVISIONS[0], SNAP_DIVISIONS[1])).unwrap_or(2);
    PLACED_SIZE[0] / f32::from(n)
}
/// [`snap_step`]'s divisions, fewest and most.
pub const SNAP_DIVISIONS: [u32; 2] = [2, 4];

/// (**OURS**): where a button dragged to `rect` lands.
/// With `grid` its corner rounds to the nearest point of a `step` grid.
/// Otherwise, on each axis, its nearest edge within `step` of a
/// `screen` edge or of an edge of one of `others` that it lies beside (their
/// spans on the other axis within `step`) meets it: touching
/// that button's far side or lined up with its near one. Kept on the
/// screen.
#[must_use]
pub fn snap_rect(rect: Rect, screen: Rect, others: &[Rect], grid: bool, step: Unit) -> Rect {
    let (w, h) = (rect.w, rect.h);
    let [x, y] = if grid {
        let round = |v: Unit, origin: Unit| ((v - origin) / step).round() * step + origin;
        [round(rect.x, screen.x), round(rect.y, screen.y)]
    } else {
        // Each axis: the corner positions that put an edge on an edge.
        let near = |a0: Unit, a1: Unit, b0: Unit, b1: Unit| a0 <= b1 + step && b0 <= a1 + step;
        let mut xs = vec![screen.x, screen.right() - w];
        let mut ys = vec![screen.y, screen.bottom() - h];
        for o in others {
            if near(rect.y, rect.bottom(), o.y, o.bottom()) {
                xs.extend([o.right(), o.x - w, o.x, o.right() - w]);
            }
            if near(rect.x, rect.right(), o.x, o.right()) {
                ys.extend([o.bottom(), o.y - h, o.y, o.bottom() - h]);
            }
        }
        let pick = |v: Unit, all: &[Unit]| {
            all.iter()
                .copied()
                .filter(|c| (c - v).abs() <= step)
                .min_by(|a, b| (a - v).abs().total_cmp(&(b - v).abs()))
                .unwrap_or(v)
        };
        [pick(rect.x, &xs), pick(rect.y, &ys)]
    };
    let x = x.min(screen.right() - w).max(screen.x);
    let y = y.min(screen.bottom() - h).max(screen.y);
    Rect::new(x, y, w, h)
}

/// What a notify meant to the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MainNotify {
    /// The button at this index was clicked.
    Press(usize),
    /// The close box was clicked (or Escape pressed it).
    Close,
    /// The expander was clicked.
    Collapse,
    /// Not the window's.
    Pass(Notify),
}

/// The open window.
#[derive(Debug)]
pub struct MainWindow {
    /// The window frame.
    pub window: FrameId,
    /// The client's scrolling view the rows sit in: it scrolls when the
    /// screen's height does not hold the rows (GWToolbox's list scrolls).
    body: FrameId,
    buttons: Vec<FrameId>,
    /// The expander, in the caption.
    expander: FrameId,
    /// Collapsed to the caption, and the frame height it had open.
    collapsed: Option<Unit>,
    /// The frame size the rows were last laid out for.
    laid: Option<[Unit; 2]>,
    /// A column's least width: [`MIN_CLIENT`]'s, or the widest row's label when
    /// wider ([`Self::measure`]).
    col_min: Unit,
    /// Frames that go with the window ([`Self::adopt`]).
    extras: Vec<FrameId>,
    view: MainView,
}

impl MainWindow {
    /// Opens it at `place` (device px; its size raised to the least),
    /// showing `view`.
    pub fn open(tree: &mut Tree, place: WidgetPlace, view: &MainView) -> Self {
        let title = LabelText::eden(EdenText::MainWindowTitle);
        let [left, top, right, bottom] = client_border(STYLE);
        let min = [MIN_CLIENT[0] + left + right, MIN_CLIENT[1] + top + bottom];
        let at = widget_place::rect_of(tree, place);
        let rect = Rect::new(at.x, at.y, at.w.max(min[0]), at.h.max(min[1]));
        let window = window_frame::add_toolbox_window(
            tree,
            rect,
            Box::new(MenuFrame {
                inner: Window::new(title, super::TextSource::None, STYLE, [0; 4]),
            }),
            min,
            FRAME_NAME,
        );
        // The expander in the caption's pin slot (frame-local; children are
        // placed from the client origin).
        let slot = pin_box(STYLE | style::PIN, rect.w).unwrap_or_default();
        let expander = tree.add_anchored(
            window,
            FrameSpec::new(
                Rect::new(slot.x - left, slot.y - top, slot.w, slot.h),
                Box::new(Expander {
                    open: true,
                    state: ButtonState::default(),
                }),
            ),
            frame_flags::RIGHT | frame_flags::TOP,
        );
        // Not anchored: [`Self::layout`] sizes it to the client.
        let body = tree.add(
            window,
            FrameSpec::new(
                Rect::new(left, top, rect.w - left - right, rect.h - top - bottom),
                Box::new(ScrollView::new(0.0)),
            ),
        );
        tree.set_wheel_catch(body, true);
        let mut out = Self {
            window,
            body,
            buttons: Vec::new(),
            expander,
            collapsed: None,
            laid: None,
            col_min: MIN_CLIENT[0],
            extras: Vec::new(),
            view: MainView::default(),
        };
        out.rebuild(tree, view);
        out.layout(tree);
        out
    }

    /// A column holds the widest row on one line, as the client's Start menu
    /// sizes to its widest label (`start_menu::StartMenu::layout`: `ICON_SIDE +
    /// label + LABEL_GAP`, at least [`MENU_MIN_WIDTH`]); a change lays the rows
    /// out again. Each frame with the resources.
    pub fn measure(&mut self, tree: &mut Tree, res: &mut Resources) {
        use super::measure::{Measure, label_size};
        let scale = *tree.scale();
        let mut least = MIN_CLIENT[0];
        for b in &self.view.buttons {
            let label = LabelText::eden(b.label);
            let m = Measure::line(TEXT_STYLE).effects(effect::SHADOW);
            if let Some([w, _]) = label_size(res, &scale, &label, &[], m) {
                least = least.max(LABEL_X + w + LABEL_GAP);
            }
        }
        if least.to_bits() != self.col_min.to_bits() {
            self.col_min = least;
            self.laid = None;
            self.layout(tree);
        }
    }

    /// The rows at the frame's size (a no-op unless it changed), as
    /// [`Self::update`] lays them each frame.
    pub fn relayout(&mut self, tree: &mut Tree) {
        self.layout(tree);
    }

    /// Shows `view`: new rows when the list changed, else each row's lit
    /// state and the two settings; the rows laid out again when the frame
    /// was resized.
    pub fn update(&mut self, tree: &mut Tree, view: &MainView) {
        self.layout(tree);
        if self.view == *view {
            return;
        }
        let same = self.view.buttons.len() == view.buttons.len()
            && self
                .view
                .buttons
                .iter()
                .zip(&view.buttons)
                .all(|(a, b)| a.label == b.label);
        if !same {
            self.rebuild(tree, view);
            self.laid = None;
            self.layout(tree);
            return;
        }
        for (&frame, b) in self.buttons.iter().zip(&view.buttons) {
            if let Some(c) = tree.control_mut::<MenuRow>(frame) {
                c.view = *b;
                c.icons = view.icons;
                c.centre = view.centre;
                c.dragging = view.dragging;
            }
        }
        self.view = view.clone();
    }

    /// The rows, made anew ([`Self::layout`] places them).
    fn rebuild(&mut self, tree: &mut Tree, view: &MainView) {
        for f in self.buttons.drain(..) {
            tree.remove(f);
        }
        for b in &view.buttons {
            // Not anchored: [`Self::layout`] places each row.
            let f = tree.add(
                self.body,
                FrameSpec::new(
                    Rect::new(0.0, 0.0, MIN_CLIENT[0], ROW_HEIGHT),
                    Box::new(MenuRow {
                        view: *b,
                        icons: view.icons,
                        centre: view.centre,
                        state: ButtonState::default(),
                        dragging: view.dragging,
                        press: None,
                        drag: None,
                        dropped: None,
                    }),
                ),
            );
            self.buttons.push(f);
        }
        self.view = view.clone();
    }

    /// The rows over the client rect, [`ROW_HEIGHT`] apart top
    /// first, as many to a column as the height holds, the columns sharing
    /// the width; none while collapsed.
    fn layout(&mut self, tree: &mut Tree) {
        let Some(frame) = tree.rect(self.window) else {
            return;
        };
        let size = [frame.w, frame.h];
        if self.laid == Some(size) {
            return;
        }
        self.laid = Some(size);
        let shown = self.collapsed.is_none();
        tree.set_visible(self.body, shown);
        for &b in &self.buttons {
            tree.set_visible(b, shown);
        }
        if !shown {
            return;
        }
        let [left, top, right, bottom] = client_border(STYLE);
        //A client wider
        // than the screen (a size kept from a smaller interface size) is
        // taken at the screen's width, so the columns it asks for fit.
        let screen = tree.scale().screen;
        // Likewise the height: the tree cuts the window at the screen, so the
        // rows a column holds are what the screen's height allows.
        let client = [
            (frame.w - left - right).min((screen[0] - left - right).max(self.col_min)),
            (frame.h - top - bottom).min((screen[1] - top - bottom).max(ROW_HEIGHT)),
        ];
        // GWToolbox's main window resizes freely both ways. The
        // height the user gives decides how many rows a column holds (at
        // least what the screen's width allows), the columns follow it and
        // the width grows to them; a wider window takes more columns. The
        // least height is one column of those rows, not every row.
        let n = self.buttons.len().max(1);
        let screen_w = (tree.scale().screen[0] - left - right).max(self.col_min);
        let most_cols = count_of(screen_w / self.col_min).clamp(1, n);
        let least_rows = n.div_ceil(most_cols);
        let rows_fit = count_of(client[1] / ROW_HEIGHT).clamp(least_rows, n);
        let by_height = n.div_ceil(rows_fit);
        let by_width = count_of(client[0] / self.col_min).max(1);
        let cols = by_width.max(by_height).min(n);
        let per_col = n.div_ceil(cols);
        let need = [
            client[0].max(units(cols) * self.col_min),
            client[1].max(units(per_col) * ROW_HEIGHT),
        ];
        // The columns the height forces are the least width (a narrower
        // window would put them past its right edge).
        let min = [
            units(by_height) * self.col_min + left + right,
            units(least_rows) * ROW_HEIGHT + top + bottom,
        ];
        tree.set_min_size(self.window, min);
        tree.set_nonclient(
            self.window,
            Some(Nonclient::new(
                Rect::new(0.0, 0.0, 0.0, top),
                WindowKind::Toolbox,
                min,
            )),
        );
        // `need` is `client` or larger, axis by axis; or the
        // frame's own client was wider than the screen allows.
        let frame_client = [frame.w - left - right, frame.h - top - bottom];
        if need
            .iter()
            .zip(&frame_client)
            .any(|(n, c)| (n - c).abs() > 0.5)
        {
            let r = Rect::new(
                frame.x,
                frame.y,
                need[0] + left + right,
                need[1] + top + bottom,
            );
            tree.set_window_rect(self.window, r);
            self.laid = tree.rect(self.window).map(|r| [r.w, r.h]);
        }
        // The tree cuts the window at the screen: the view takes the client
        // the window got and scrolls over the rows it does not hold.
        let got = tree.rect(self.window).unwrap_or(frame);
        let view_rect = Rect::new(
            left,
            top,
            (got.w - left - right).max(0.0),
            (got.h - top - bottom).max(0.0),
        );
        let content_w = match tree.control_mut::<ScrollView>(self.body) {
            Some(s) => {
                s.set_content_height(units(per_col) * ROW_HEIGHT);
                s.fit(view_rect);
                s.content_rect(view_rect).w
            }
            None => need[0],
        };
        tree.set_rect(self.body, view_rect);
        let col_w = content_w / units(cols);
        for (i, &b) in self.buttons.iter().enumerate() {
            let col = i.checked_div(per_col).unwrap_or(0);
            let row = i.checked_rem(per_col).unwrap_or(0);
            // Rows are placed in the view.
            let r = Rect::new(
                units(col) * col_w,
                units(row) * ROW_HEIGHT,
                col_w,
                ROW_HEIGHT,
            );
            tree.set_rect(b, r);
        }
    }

    /// Collapsed to the caption or open again; `open_h` is the
    /// frame height to open to (the saved one) when it is known.
    pub fn set_collapsed(&mut self, tree: &mut Tree, collapsed: bool, open_h: Option<Unit>) {
        let Some(frame) = tree.rect(self.window) else {
            return;
        };
        if collapsed == self.collapsed.is_some() {
            return;
        }
        let [left, top, right, bottom] = client_border(STYLE);
        let min_w = MIN_CLIENT[0] + left + right;
        // Collapsed it has no grip, as a collapsed `ImGui` window.
        let (h, min, kind) = if collapsed {
            self.collapsed = Some(open_h.unwrap_or(frame.h));
            (
                top + bottom,
                [min_w, top + bottom],
                WindowKind::ToolboxFixed,
            )
        } else {
            let open_min = MIN_CLIENT[1] + top + bottom;
            let h = self
                .collapsed
                .take()
                .or(open_h)
                .unwrap_or(frame.h)
                .max(open_min);
            (h, [min_w, open_min], WindowKind::Toolbox)
        };
        tree.set_min_size(self.window, min);
        tree.set_nonclient(
            self.window,
            Some(Nonclient::new(Rect::new(0.0, 0.0, 0.0, top), kind, min)),
        );
        tree.set_window_rect(self.window, Rect::new(frame.x, frame.y, frame.w, h));
        if let Some(e) = tree.control_mut::<Expander>(self.expander) {
            e.open = !collapsed;
        }
        self.laid = None;
        self.layout(tree);
    }

    /// Collapsed, and the frame height it opens to.
    #[must_use]
    pub const fn collapsed(&self) -> Option<Unit> {
        self.collapsed
    }

    /// What `n` meant: a button's index, the expander, the close box (or
    /// Escape), else passed on.
    #[must_use]
    pub fn notify(&self, n: Notify) -> MainNotify {
        match n {
            Notify::CloseClicked(id) if id == self.window => MainNotify::Close,
            Notify::Activated(id) if id == self.expander => MainNotify::Collapse,
            Notify::Activated(id) => self
                .buttons
                .iter()
                .position(|&b| b == id)
                .map_or(MainNotify::Pass(n), MainNotify::Press),
            _ => MainNotify::Pass(n),
        }
    }

    /// The row whose icon is being dragged out and the pointer (absolute),
    /// while it is.
    pub fn dragging(&self, tree: &mut Tree) -> Option<(usize, [Unit; 2])> {
        self.buttons.iter().enumerate().find_map(|(i, &row)| {
            let at = tree.control_mut::<MenuRow>(row)?.drag?;
            Some((i, at))
        })
    }

    /// A drag out's drop: the row and the point (absolute), taken once.
    pub fn take_dropped(&self, tree: &mut Tree) -> Option<(usize, [Unit; 2])> {
        self.buttons.iter().enumerate().find_map(|(i, &row)| {
            let at = tree.control_mut::<MenuRow>(row)?.dropped.take()?;
            Some((i, at))
        })
    }

    /// Each button's frame, top first (tests and shots).
    #[must_use]
    pub fn buttons(&self) -> &[FrameId] {
        &self.buttons
    }

    /// What it shows.
    #[must_use]
    pub const fn view(&self) -> &MainView {
        &self.view
    }

    /// `frame` is removed with the window (a shot page's placed buttons).
    pub fn adopt(&mut self, frame: FrameId) {
        self.extras.push(frame);
    }

    /// The frames [`Self::adopt`] took.
    #[must_use]
    pub fn adopted(&self) -> &[FrameId] {
        &self.extras
    }

    /// Removes the window.
    pub fn close(self, tree: &mut Tree) {
        for frame in self.extras {
            tree.remove(frame);
        }
        tree.remove(self.window);
    }
}

#[cfg(test)]
mod tests;
