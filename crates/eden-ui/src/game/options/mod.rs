//! The Options window.
//!
//! - **The dialog**: a window of style [`WINDOW_STYLE`] titled [`TITLE`],
//!   placed by `[UiOptions] Options` (no anchor: centred, 580 tall, minimum 530
//!   × 400), holding a page control.
//! - **The tabs** ([`pages::PAGES`]): the client's six, then Eden's one.
//!   Control and Interface are disabled in the pregame dialog. The page
//!   shown first is the last one shown ([`OptionsWindow::open`]'s `tab`), as
//!   the client keeps it.
//! - **The Eden tab** (**OURS**): pressing it shows a
//!   second tab row, Eden's categories (`registry::shown_categories`),
//!   laid by the same page control rule (`tab_cells`) under the first; each
//!   category's page is generated from [`registry::SETTINGS`]. The category
//!   shown last is remembered as the tab is ([`OptionsContext::category`]).
//!   Every Eden option is registered once in [`registry`] (its category,
//!   group, label, control, GWToolbox origin); a change adding an `EdenPref`
//!   adds its entry there, and the coverage test names any it forgot.
//! - **The settings search** (**OURS**, after GWToolbox's `SettingsWindow`):
//!   a field above the tab rows ([`SEARCH_H`]); while it holds text the page
//!   area lists what matches ([`search`]: the text each row shows, in the
//!   current language, an Eden row's English label and keywords, and the
//!   host's windows, [`SearchWindow`]); Up / Down / Enter / Escape and a
//!   press, then the row's tab, category, scroll and a 2 s gold flash
//!   ([`search::Flash`]), or [`OptionsEvent::OpenWindow`]. Eden's action
//!   [`ACTION_SEARCH`] (unbound; System's button binds it) opens the dialog
//!   with the field focused.
//! - **A page** is a scrolling view of rows: a heading, a label and a drop list
//!   or a slider, a check box, a note or a button. Each control edits one
//!   [`PrefId`] of an [`OptionsPrefs`] the caller owns; the window reports what
//!   changed ([`OptionsEvent::Changed`]) and the caller saves and applies it.
//!
//! **Eden's divergences, recorded:** the rows are stacked by Eden's
//! `layout_page` in the client's order (Eden uses the stale `[Options-General]`
//! form's 160-unit column, not the client's widest label plus 10); a slider
//! reports on release, not while dragged; the title's hotkey text is not drawn.
//! The version line is one line under the page, as the client's
//! ([`OptionsWindow::set_version_line`]): the host's client build and Eden's
//! version; OURS: the profile and the game-data folder are its hover tip. OURS
//! beyond the client: the one Eden tab and its second row, the search field's
//! band, the results list and the flash, each slider's value right of it
//! ([`values`]); the second row and the field shift the page down, and the two
//! rows fit at the minimum width in all twelve languages (`eden-cli`
//! `ui_demo::overflow::the_options_tab_rows_fit_in_every_language`).
//!
//! Source: GWCA names, as labels only.

// The Eden rows' hover hints.
pub mod hints;
pub mod keys;
// The Eden tab's sections and features.
pub mod nest;
pub mod pad;
pub mod pages;
pub mod registry;
pub mod search;
// The `/tb_setting` help row.
pub mod setting_help;
pub mod values;

mod finder;
// The version line and its folder tip.
mod version_line;

pub use finder::{SEARCH_H, SearchWindow};
mod build;
mod element_rows;
mod host;
mod hover;
mod labels;
mod layout;
mod notify;
mod sliders;
mod text_measure;

pub use element_rows::{
    SNAP_CHOICES, breakout_rows, snap_rows, toolbox_window_rows, widget_layout_rows,
};
pub use labels::{pref_label, pref_value_text};
pub use layout::module_columns;
pub(in crate::game) use sliders::{slider_at, slider_value};

use super::forms::{SafeZone, add_form_window};
use super::list_edit::ListEditor;
use super::text::LabelText;
use super::widgets::check_box::CheckBox;
use super::widgets::drop_list::DropList;
use super::widgets::edit_box::EditBox;
use super::widgets::list_box::ListBox;
use super::widgets::scroll_bar;
use super::widgets::scroll_view::ScrollView;
use super::widgets::slider::Slider;
use super::widgets::tab::Tab;
use super::widgets::window_frame::{Window, client_border, style};
use super::{
    Control, DrawList, FrameId, FrameSpec, FrameView, Nonclient, Notify, Rect, Resources,
    TextSource, Tree, Unit,
};
use build::build_page;
use eden_client::options::{OptionsPrefs, PrefId, value};
use eden_client::qol::lists::ListId;
use eden_client::ui_forms::UiForms;
use element_rows::slider_enabled;
use keys::{KeysData, KeysPane};
use layout::{page_width, set_rect};
use pages::{Action, EDEN_TAB, PAGES, Row};
use sliders::{QUALITY_STEPS, gamma_at, gamma_value};

/// The dialog's style: close box, both resize axes, caption.
pub const WINDOW_STYLE: u32 = style::BUTTON_AREA | style::BODY_08 | style::BODY_10 | style::CAPTION;
/// "Options".
pub const TITLE: u32 = 0x541;
/// The forms section and key that place it.
pub const FORM: &str = "UiOptions";
/// See [`FORM`].
pub const FORM_CONTROL: &str = "Options";
/// The frame's name.
pub const FRAME_NAME: &str = "Options";
/// The bound action that opens and closes it (GWCA `OpenOptions`, F11).
pub const ACTION_OPEN: u16 = 0x8d;
/// The bound action that opens it on the Interface tab.
pub const ACTION_OPEN_INTERFACE: u16 = 0xc1;
/// Eden's "Search options" action (**OURS**): past
/// the client's `0x80..0x12a`, so never in its default table — unbound until
/// the System page binds it (Eden's local binds file). It opens the dialog
/// with the search field focused and empty.
pub const ACTION_SEARCH: u16 = 0xe001;
/// The client's action ids end below this (`eden_client::keybinds::KeyAction`,
/// `0x80..0x12a`): no client default table can bind [`ACTION_SEARCH`].
const CLIENT_ACTION_END: u16 = 0x12a;
const _: () = assert!(ACTION_SEARCH >= CLIENT_ACTION_END);
/// The dialog's size: `[UiOptions]`'s height (`Options = 512,94,0,580,,530,400`),
/// and a width (the form gives none) of 720, wide enough for the tabs' labels
/// at Normal size (the client's six fit its 530-unit minimum).
pub const DEFAULT_SIZE: [Unit; 2] = [720.0, 580.0];
/// `[UiOptions]`'s minimum.
pub const MIN_SIZE: [Unit; 2] = [530.0, 400.0];
/// The second row's tabs' frame name (**OURS**).
pub const CATEGORY_TAB: &str = "EdenCategory";
/// A section's feature list (a [`ListBox`]), at the left of the Eden tab's
/// page.
pub const FEATURE_LIST: &str = "EdenFeatures";
/// The feature list's width (**OURS**).
pub const FEATURE_LIST_W: Unit = 150.0;
/// The gap between the feature list and the page (**OURS**).
pub const FEATURE_GAP: Unit = 6.0;
/// The frame name of each version line (**OURS**).
pub const VERSION_LINE: &str = "EdenVersionLine";
/// The frame name of a toolbox window's layout
/// box ([`Row::ToolboxWindow`]).
pub const TOOLBOX_WINDOW_BOX: &str = "EdenToolboxWindowCheck";
/// The frame name of a toolbox window's size
/// slider ([`Row::ToolboxWindow`]).
pub const TOOLBOX_WINDOW_SLIDER: &str = "EdenToolboxWindowSlider";
/// The frame name of a breakout lock box.
pub const BREAKOUT_BOX: &str = "EdenBreakoutLockCheck";
/// The frame name of a breakout position
/// slider.
pub const BREAKOUT_SLIDER: &str = "EdenBreakoutSlider";

/// The frame name of a "Snap to Frame" list.
pub const SNAP_DROP: &str = "EdenSnapToFrameDrop";
/// The frame name of a "Snap Offset" slider.
pub const SNAP_SLIDER: &str = "EdenSnapOffsetSlider";
/// The frame name of a widget's "Position" / "Size" slider.
pub const WIDGET_LAYOUT_SLIDER: &str = "EdenWidgetLayoutSlider";
/// The frame name of a widget's "Lock Position" / "Lock Size" box.
pub const WIDGET_LAYOUT_BOX: &str = "EdenWidgetLayoutCheck";

/// The frame name of a per-bond box ([`Row::Bonds`]).
pub const BOND_BOX: &str = "EdenBondEnabled";
/// The frame name of a "Show/Hide Titles" box ([`Row::Titles`]).
pub const TITLE_BOX: &str = "EdenTitleShown";
/// The frame name of an optional feature's box ([`Row::Modules`]).
pub const MODULE_BOX: &str = "EdenModuleEnabled";
/// The features' column width (GWToolbox's `170.0f * FontScale()`).
pub const MODULE_COLUMN: Unit = 170.0;
/// The frame name of a list editor's frame ([`Row::List`]).
pub const LIST_CONTROL: &str = "EdenList";
/// The page control's tab strip (as the chat's and the guild window's): the
/// first tab this far in, each this tall.
pub const TAB_STRIP_X: Unit = 8.0;
/// See [`TAB_STRIP_X`].
pub const TAB_HEIGHT: Unit = 26.0;
/// The page rows below are Eden's flat stand-in for the client's pages (rows 3
/// apart). The client's label column is its widest label plus 10. Here: the
/// label column (the `[Options-General]` form's control x, less 10).
pub const LABEL_WIDTH: Unit = 160.0;
/// Between the label column and its control.
pub const LABEL_GAP: Unit = 10.0;
/// The layout's gap `(3)` between rows.
pub const ROW_GAP: Unit = 3.0;
/// A heading's or a note's height.
pub const TEXT_ROW: Unit = 20.0;
/// A check box row: the 21-unit glyph.
pub const CHECK_ROW: Unit = 22.0;
/// A drop list or slider row.
pub const CONTROL_ROW: Unit = 30.0;
/// A colour row: a text line's height. Colour rows stand one under the other
/// with no gap, since a page holds up to 18 of them.
pub const COLOUR_ROW: Unit = 20.0;
/// A button row.
pub const BUTTON_ROW: Unit = 32.0;
/// A button's width.
pub const BUTTON_WIDTH: Unit = 150.0;
/// The widest a drop list or slider grows.
pub const CONTROL_MAX_WIDTH: Unit = 300.0;
/// A number box's width (ten digits).
pub const NUMBER_WIDTH: Unit = 120.0;
/// A number box's most characters: `u32::MAX`'s digits.
const NUMBER_CHARS: u32 = 10;
/// The edit box's digits-only style.
const EDIT_DIGITS: u32 = 0x80_0000;
/// The page's inset inside the page control.
pub const PAGE_INSET: Unit = 6.0;
/// Text style 8, the headings'.
pub const HEADER_STYLE: u32 = 8;

/// What a notify did to the window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OptionsEvent {
    /// Not the window's: pass it on.
    Pass(Notify),
    /// The window's, nothing to save.
    Handled,
    /// These prefs changed in the model: save and apply them.
    Changed(Vec<PrefId>),
    /// The close box or Escape closed it; call [`OptionsWindow::close`].
    Closed,
    /// The search activated a window the host listed
    /// ([`OptionsWindow::set_windows`]): open it.
    OpenWindow(u32),
}

/// How the dialog was opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OptionsContext {
    /// The pregame dialog: Control and Interface disabled.
    pub pregame: bool,
    /// The tab to show.
    pub tab: usize,
    /// The Eden tab's category to show (an index into
    /// `registry::shown_categories`).
    pub category: usize,
}

/// What a measure hangs on: the window's size, the scale and the strings'
/// epoch (a language switch).
type MeasureKey = (Option<[Unit; 2]>, super::UiScale, u32);

/// One built row: its frames and what it edits.
#[derive(Debug)]
struct Built {
    row: Row,
    page: usize,
    label: Option<FrameId>,
    control: Option<FrameId>,
    /// A slider's value label ([`values`]).
    value: Option<FrameId>,
    /// The words over a slider's two ends ([`pages::slider_ends`]).
    ends: Option<[FrameId; 2]>,
}

/// The open window.
#[derive(Debug)]
#[allow(clippy::struct_excessive_bools, reason = "independent window states")]
pub struct OptionsWindow {
    /// The dialog.
    pub window: FrameId,
    tabs: Vec<FrameId>,
    /// The pages' views: the client's six, then one per shown category
    /// ([`EDEN_TAB`] + its index).
    views: Vec<FrameId>,
    rows: Vec<Built>,
    active: usize,
    tab_widths: Option<Vec<Unit>>,
    /// The Eden tab's sections and their tabs (the second row, wrapped to
    /// a third when they do not fit).
    categories: Vec<nest::Section>,
    category_tabs: Vec<FrameId>,
    category: usize,
    category_widths: Option<Vec<Unit>>,
    /// Each section's list entries, its list control, the
    /// entry picked in it, and each Eden view's `(section, entry)`
    /// ([`EDEN_TAB`] + its index is the view).
    entries: Vec<Vec<nest::Entry>>,
    feature_lists: Vec<FrameId>,
    /// The width the feature lists' widest entry needs (all sections, so
    /// the page does not shift between them); `None` until measured.
    feature_need: Option<Unit>,
    feature: Vec<usize>,
    nest_views: Vec<(usize, usize)>,
    /// The settings search ([`finder`]).
    find: finder::Finder,
    locked: Vec<PrefId>,
    /// The Control page's pane and its tab.
    keys: Option<(usize, KeysPane)>,
    /// The binds changed since [`OptionsWindow::take_binds`].
    binds_changed: bool,
    /// The System page's search-key button was pressed: the next key binds
    /// [`ACTION_SEARCH`].
    search_key_armed: bool,
    /// The Drops page's "Spawn all blocked items" was pressed
    /// ([`OptionsWindow::blocked_drops`]).
    spawn_blocked: bool,
    /// The host's buttons pressed since [`OptionsWindow::take_pressed`].
    pressed: Vec<Action>,
    /// Interface's "Undo Changes" was pressed ([`OptionsWindow::take_undo`]).
    undo: bool,
    /// The favor sound's "Reset" confirm while open (`ConfirmButton`).
    confirm: Option<super::item_drop::DropConfirm>,
    /// The window size the last [`OptionsWindow::relayout`] laid out for.
    laid: std::cell::Cell<Option<[Unit; 2]>>,
    /// Each row's measured text height at the last width (`rows`' order; 0
    /// until its page was shown and its text landed): a wrapped label grows
    /// its row. **OURS**: the
    /// client's option rows
    /// sit in fixed form cells; Eden's own rows are not the client's, and
    /// translated labels can need two lines.
    heights: Vec<Unit>,
    /// Each row's widest value text at the last measure (`rows`'
    /// order; 0 without a slider).
    value_widths: Vec<Unit>,
    /// What the tabs' and the feature lists' labels were last measured
    /// under, every one landed.
    tabs_measured: Option<MeasureKey>,
    /// The same for each page's rows (`views`' order): only the page shown
    /// is measured, once; while its key holds, a frame measures nothing.
    /// Measuring every page made thousands of layouts at each open.
    measured: Vec<Option<MeasureKey>>,
    /// The row a search pick put in the middle of its page and the page's
    /// position then, until the page is measured (its rows' heights move it).
    centre: Option<(usize, i32)>,
    /// The hovered Eden row's hint overlay ([`hints::HintTip`]).
    hint: Option<FrameId>,
    /// The shot pin ([`OptionsWindow::pin_hint`]).
    hint_pin: bool,
    /// The list rows' editors ([`OptionsWindow::set_lists`]).
    lists: Vec<ListEditor>,
    /// The lists edited since [`OptionsWindow::take_lists`].
    lists_changed: Vec<ListId>,
    /// The list a shot keeps in view ([`OptionsWindow::reveal_list`]).
    reveal: Option<ListId>,
    /// The list whose "Add current target" was pressed
    /// since [`OptionsWindow::take_add_target`].
    add_target: Option<ListId>,
    /// The version line under the page, none before
    /// [`OptionsWindow::set_version_line`].
    version: Vec<FrameId>,
}

/// The page control's frame: draws nothing (the tabs and pages do).
#[derive(Debug, Default)]
struct PageArea;

impl Control for PageArea {
    fn kind(&self) -> &'static str {
        "options_pages"
    }

    fn draw(&self, _view: &FrameView<'_>, _out: &mut DrawList, _res: &mut Resources) {}
}

impl OptionsWindow {
    /// Opens the dialog over `prefs` on `tree`'s root, placed by `[UiOptions]`
    /// when `forms` has it. `locked`: prefs an environment variable fixes for
    /// this run (their controls are disabled).
    #[allow(
        clippy::too_many_lines,
        reason = "the dialog, its two tab rows and pages"
    )]
    pub fn open(
        tree: &mut Tree,
        forms: Option<&UiForms>,
        prefs: &OptionsPrefs,
        context: OptionsContext,
        locked: Vec<PrefId>,
        keys: Option<KeysData>,
    ) -> Self {
        let root = tree.root();
        let screen = tree.content_size(root);
        // Opened fitted to the screen (`keep_in_view`: a dialog's rect is
        // cut at the screen and moved onto it).
        let rect = super::tree::spec::keep_in_view(
            Rect::new(
                ((screen[0] - DEFAULT_SIZE[0]) / 2.0).max(0.0),
                94.0,
                DEFAULT_SIZE[0].min(screen[0]),
                DEFAULT_SIZE[1].min(screen[1]),
            ),
            screen,
        );
        let mut spec = FrameSpec::new(
            rect,
            Box::new(Window::new(
                LabelText::client(TITLE),
                TextSource::Authored(TITLE),
                WINDOW_STYLE,
                [0; 4],
            )),
        );
        let [_, top, _, _] = client_border(WINDOW_STYLE);
        spec.nonclient = Some(Nonclient::new(
            Rect::new(0.0, 0.0, 0.0, top),
            super::window_styles::WindowKind::Style(WINDOW_STYLE),
            MIN_SIZE,
        ));
        let window = match forms.and_then(|f| f.form(FORM)) {
            Some(form) => {
                match add_form_window(tree, root, spec, form, FORM_CONTROL, SafeZone::NONE) {
                    Ok(id) => id,
                    Err(spec) => tree.add(root, spec),
                }
            }
            None => tree.add(root, spec),
        };
        tree.set_identity(window, None, Some(FRAME_NAME));
        let area = tree.add(window, FrameSpec::new(Rect::default(), Box::new(PageArea)));
        tree.set_identity(area, Some(1), Some("Pages"));
        let tab_index = context.tab.min(PAGES.len().saturating_sub(1));
        let active = if context.pregame && PAGES.get(tab_index).is_some_and(|p| p.in_world_only) {
            0
        } else {
            tab_index
        };
        let find = finder::Finder::build(tree, window, area);
        let categories = nest::sections();
        let mut tabs = Vec::with_capacity(PAGES.len());
        let mut views = Vec::with_capacity(EDEN_TAB.saturating_add(categories.len()));
        let mut rows = Vec::new();
        let mut keys = keys;
        let mut pane = None;
        let mut add_view = |tree: &mut Tree, page_rows: &[Row], rows: &mut Vec<Built>| {
            let mut list = ScrollView::new(0.0);
            list.set_increment(scroll_bar::DEFAULT_INCREMENT);
            let view = tree.add(area, FrameSpec::new(Rect::default(), Box::new(list)));
            // OURS: the page takes the wheel its
            // rows' controls leave unused. The client drops it on a check
            // box.
            tree.set_wheel_catch(view, true);
            tree.set_visible(view, false);
            build_page(tree, view, views.len(), page_rows, prefs, rows);
            views.push(view);
            view
        };
        for (i, page) in PAGES.iter().enumerate() {
            let tab = tree.add(
                area,
                FrameSpec::new(
                    Rect::default(),
                    Box::new(Tab::new(page.tab.label(), page.tab.source(), i == active)),
                ),
            );
            let code = u32::try_from(i).unwrap_or(u32::MAX);
            tree.set_identity(tab, Some(code), None);
            let disabled = context.pregame && page.in_world_only;
            tree.set_enabled(tab, !disabled);
            tabs.push(tab);
            if i == EDEN_TAB {
                continue;
            }
            let view = add_view(tree, page.rows, &mut rows);
            if page.rows.contains(&Row::Keys)
                && let Some(data) = keys.take()
            {
                pane = Some((i, KeysPane::build(tree, view, data)));
            }
        }
        // The Eden tab: one page per section's list entry, after the
        // client's.
        let mut entries = Vec::with_capacity(categories.len());
        let mut nest_views = Vec::new();
        for (c, &section) in categories.iter().enumerate() {
            let list = nest::entries(section);
            for (e, entry) in list.iter().enumerate() {
                let view = add_view(tree, &nest::rows(entry), &mut rows);
                // Eden's own pages draw with the
                // toolbox look (labels centred by their ink); the client's
                // tabs keep the client's.
                tree.set_toolbox_look(view);
                nest_views.push((c, e));
            }
            entries.push(list);
        }
        let feature_lists = entries
            .iter()
            .map(|list: &Vec<nest::Entry>| {
                let items = list.iter().map(|e| e.label.label()).collect();
                let id = tree.add(
                    area,
                    FrameSpec::new(Rect::default(), Box::new(ListBox::new(items))),
                );
                tree.set_identity(id, None, Some(FEATURE_LIST));
                // Eden's own list, the toolbox look.
                tree.set_toolbox_look(id);
                tree.set_visible(id, false);
                id
            })
            .collect();
        let category = context.category.min(categories.len().saturating_sub(1));
        let category_tabs = categories
            .iter()
            .enumerate()
            .map(|(i, c)| {
                let tab = tree.add(
                    area,
                    FrameSpec::new(
                        Rect::default(),
                        Box::new(Tab::new(c.label().label(), TextSource::None, i == category)),
                    ),
                );
                tree.set_identity(tab, None, Some(CATEGORY_TAB));
                tab
            })
            .collect();
        let this = Self {
            window,
            tabs,
            heights: vec![0.0; rows.len()],
            value_widths: vec![0.0; rows.len()],
            tabs_measured: None,
            measured: vec![None; views.len()],
            centre: None,
            views,
            rows,
            active,
            tab_widths: None,
            categories,
            category_tabs,
            category,
            category_widths: None,
            feature: vec![0; entries.len()],
            entries,
            feature_lists,
            feature_need: None,
            nest_views,
            find,
            laid: std::cell::Cell::new(None),
            // And the GWToolbox rows Eden has not built.
            locked: locked
                .into_iter()
                .chain(registry::NOT_BUILT.iter().map(|&p| PrefId::Eden(p)))
                .collect(),
            keys: pane,
            binds_changed: false,
            search_key_armed: false,
            spawn_blocked: false,
            pressed: Vec::new(),
            undo: false,
            confirm: None,
            hint: None,
            hint_pin: false,
            lists: Vec::new(),
            lists_changed: Vec::new(),
            reveal: None,
            add_target: None,
            version: Vec::new(),
        };
        // The search key binds into the Control page's binds: none without
        // them (the pregame dialog).
        for id in this.buttons_of(Action::BindSearchKey) {
            tree.set_enabled(id, this.keys.is_some());
        }
        this.sync(tree, prefs);
        this.show(tree);
        tree.raise_top_level(window);
        this
    }

    /// The version line: `line` (the host's: the client's build and
    /// Eden's version) as one line under the page, the page shortened by
    /// it, and `tip` (the profile, the game-data folder) one per line in
    /// its hover tip. Set once per open; a later call changes nothing.
    pub fn set_version_line(&mut self, tree: &mut Tree, line: &str, tip: &[String]) {
        if !self.version.is_empty() {
            return;
        }
        let Some(&area) = tree.children(self.window).first() else {
            return;
        };
        let control = version_line::VersionLine::new(line, tip);
        let id = tree.add(area, FrameSpec::new(Rect::default(), Box::new(control)));
        tree.set_identity(id, None, Some(VERSION_LINE));
        self.version.push(id);
        self.relayout(tree);
    }

    /// The tab shown.
    pub fn active(&self) -> usize {
        self.active
    }

    /// The Eden tab's category shown (an index into [`Self::categories`]),
    /// kept while another tab is shown.
    pub fn category(&self) -> usize {
        self.category
    }

    /// The Eden tab's sections, in tab order.
    pub fn categories(&self) -> &[nest::Section] {
        &self.categories
    }

    /// The shown section's list entries.
    pub fn entries(&self) -> &[nest::Entry] {
        self.entries.get(self.category).map_or(&[], Vec::as_slice)
    }

    /// The entry picked in the shown section's list.
    pub fn feature(&self) -> usize {
        self.feature.get(self.category).copied().unwrap_or(0)
    }

    /// Picks entry `f` of the shown section's list (ignored past the end).
    pub fn select_feature(&mut self, tree: &mut Tree, f: usize) {
        if f >= self.entries().len() {
            return;
        }
        if let Some(slot) = self.feature.get_mut(self.category) {
            *slot = f;
        }
        self.show(tree);
    }

    /// The view of section `c`'s entry `e`.
    fn nest_view(&self, c: usize, e: usize) -> usize {
        let at = self.nest_views.iter().position(|&v| v == (c, e));
        EDEN_TAB.saturating_add(at.unwrap_or(0))
    }

    /// Makes `page` (a view index) the one shown: its tab, and under the
    /// Eden tab its section and list entry.
    fn goto_page(&mut self, page: usize) {
        if page < EDEN_TAB {
            self.active = page;
            return;
        }
        self.active = EDEN_TAB;
        if let Some(&(c, e)) = self.nest_views.get(page.saturating_sub(EDEN_TAB)) {
            self.category = c;
            if let Some(slot) = self.feature.get_mut(c) {
                *slot = e;
            }
        }
    }

    /// Shows tab `i` (ignored past the end or when disabled).
    pub fn select(&mut self, tree: &mut Tree, i: usize) {
        let Some(&tab) = self.tabs.get(i) else {
            return;
        };
        if !tree.is_enabled(tab) {
            return;
        }
        self.active = i;
        self.show(tree);
    }

    /// Shows the Eden tab's category `c` (ignored past the end); the Eden
    /// tab stays where it is.
    pub fn select_category(&mut self, tree: &mut Tree, c: usize) {
        if c >= self.categories.len() {
            return;
        }
        self.category = c;
        self.show(tree);
    }

    /// The view shown: the tab's, or under the Eden tab its section's
    /// picked entry's.
    fn shown_view(&self) -> usize {
        if self.active == EDEN_TAB {
            self.nest_view(self.category, self.feature())
        } else {
            self.active
        }
    }

    /// The tabs' checks, the second row and the shown page follow `active`
    /// and `category`; the page moves under the second row.
    fn show(&self, tree: &mut Tree) {
        for (j, &tab) in self.tabs.iter().enumerate() {
            if let Some(t) = tree.control_mut::<Tab>(tab) {
                t.set_checked(j == self.active);
            }
        }
        let eden = self.active == EDEN_TAB;
        for (j, &tab) in self.category_tabs.iter().enumerate() {
            if let Some(t) = tree.control_mut::<Tab>(tab) {
                t.set_checked(j == self.category);
            }
            tree.set_visible(tab, eden);
        }
        // While the search holds text its results replace the page.
        let searching = self.find.searching();
        for (j, &list) in self.feature_lists.iter().enumerate() {
            if let Some(l) = tree.control_mut::<ListBox>(list) {
                l.set_selected(self.feature.get(j).copied().unwrap_or(0));
            }
            tree.set_visible(list, eden && j == self.category && !searching);
        }
        let shown = self.shown_view();
        for (j, &view) in self.views.iter().enumerate() {
            tree.set_visible(view, j == shown && !searching);
        }
        tree.set_visible(self.find.results, searching);
        self.relayout(tree);
    }

    /// Every control shows `prefs` again (after a preset, a reset or a load),
    /// and the dependent rows follow their switches.
    #[allow(clippy::too_many_lines, reason = "one arm per row kind")]
    pub fn sync(&self, tree: &mut Tree, prefs: &OptionsPrefs) {
        for built in &self.rows {
            if let (Some(v), Some(n)) = (built.value, values::stored(built.row, prefs))
                && let Some(text) = tree.control_mut::<values::ValueText>(v)
            {
                text.set(n);
            }
            let Some(id) = built.control else {
                continue;
            };
            match built.row {
                Row::Check {
                    pref,
                    inverted,
                    enabled_by,
                    ..
                } => {
                    if let Some(c) = tree.control_mut::<CheckBox>(id) {
                        c.set_checked(prefs.on(pref) != inverted);
                    }
                    let on = enabled_by.is_none_or(|p| prefs.on(p));
                    tree.set_enabled(id, on && !self.locked.contains(&pref));
                }
                Row::Drop { pref, items, .. } => {
                    let v = prefs.get(pref);
                    let at = drop_row(items, v);
                    if let Some(d) = tree.control_mut::<DropList>(id) {
                        d.set_selected(at);
                    }
                    tree.set_enabled(
                        id,
                        slider_enabled(pref, prefs) && !self.locked.contains(&pref),
                    );
                }
                Row::Slider { pref, min, max, .. } => {
                    if let Some(s) = tree.control_mut::<Slider>(id) {
                        s.set_value(slider_at(prefs.get(pref), min, max));
                    }
                    tree.set_enabled(id, slider_enabled(pref, prefs));
                }
                // The box being typed in keeps its text.
                Row::Number {
                    pref,
                    enabled_by,
                    decimal,
                    ..
                } => {
                    let typing = tree.key_focus() == Some(id);
                    if let Some(e) = tree.control_mut::<EditBox>(id)
                        && !typing
                    {
                        let v = prefs.get(pref);
                        if !decimal && e.number() != Some(v) {
                            e.set_number(v);
                        } else if decimal {
                            // As shown (three decimals), so a finer value
                            // is not rewritten every frame.
                            let shown = |f: f32| format!("{f:.3}");
                            if e.decimal().map(shown) != Some(shown(f32::from_bits(v))) {
                                e.set_decimal(f32::from_bits(v));
                            }
                        }
                    }
                    tree.set_enabled(id, enabled_by.is_none_or(|p| prefs.on(p)));
                }
                // The favor sound's buttons: Play with a file, Reset off the
                // default (`FavorTracker.cpp` 282-286).
                Row::Button {
                    action: action @ (Action::FavorSoundPlay | Action::FavorSoundReset),
                    ..
                } => {
                    let file =
                        prefs.get(PrefId::Eden(eden_client::options::EdenPref::FavorSoundFile));
                    let on = if action == Action::FavorSoundPlay {
                        file != 0
                    } else {
                        file != eden_client::favor::DEFAULT_SOUND_FILE
                    };
                    tree.set_enabled(id, on);
                }
                // The swatch and its hex edit.
                Row::Colour { pref, .. } => {
                    super::widgets::colour_pick::set_field(tree, id, prefs.get(pref));
                }
                Row::Quality => {
                    if let Some(s) = tree.control_mut::<Slider>(id) {
                        s.set_value(slider_at(prefs.quality(), 0, 3));
                    }
                }
                Row::Gamma => {
                    if let Some(s) = tree.control_mut::<Slider>(id) {
                        s.set_value(gamma_at(prefs.get(PrefId::Value(value::FULLSCREEN_GAMMA))));
                    }
                }
                Row::Header(_)
                | Row::Note(_)
                | Row::Status(_)
                | Row::Remainder { .. }
                | Row::Button { .. }
                | Row::List { .. }
                | Row::Keys
                | Row::Windows
                | Row::Titles
                | Row::Bonds
                | Row::Modules
                | Row::SettingCommands { .. }
                | Row::ToolboxWindow { .. } => {}
            }
        }
    }

    /// Closes the dialog.
    pub fn close(self, tree: &mut Tree) {
        if let Some(hint) = self.hint {
            tree.remove(hint);
        }
        if let Some(c) = self.confirm {
            c.close(tree);
        }
        tree.remove(self.window);
    }
}

/// The drop list row showing `value`: its own row, or else the row with the
/// nearest value (a client level the list does not offer, such as terrain
/// quality 0 or 4, shows as Low or High).
fn drop_row<T>(items: &[(T, u32)], value: u32) -> usize {
    items
        .iter()
        .position(|&(_, x)| x == value)
        .or_else(|| {
            let nearest = items
                .iter()
                .enumerate()
                .min_by_key(|&(_, &(_, x))| x.abs_diff(value));
            nearest.map(|(at, _)| at)
        })
        .unwrap_or(0)
}

#[cfg(test)]
mod tests;
