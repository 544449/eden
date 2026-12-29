//! GWToolbox's Trade window (`Windows/TradeWindow.cpp` `Draw` 560–660,
//! `upstream/dev` `e49e6ad6f`) in the client's conventions: a captioned,
//! closable window with the search box and its button on top, then one row per
//! feed message (the sender, then the message) in the client's view control
//! ([`ScrollView`]), newest first.
//!
//! The host (`eden-cli` `world_ui::hud::trade_window`) owns the feed. A
//! click on the button, or Enter in the box, is [`TradeWindowAction::Search`]
//! with the box's text; a click on a sender is [`TradeWindowAction::Author`]
//! (GWToolbox's name button: `kOpenWhisper`; with Ctrl the feed's site's
//! `user:` search, the host's to tell apart).
//!
//! Resizable by its grips as GWToolbox's `ImGui`
//! window is, the box, button and list following; the box as tall as the
//! button, so the two line up; each post's age under its sender
//! ([`TradeWindow::set_ages`]; GWToolbox draws it in a column left of the
//! name, `RelativeTime`).
//!
//! Seek Party (`Draw` 494–528 at `727a07bbb`): in Kamadan or pre-Searing
//! Ascalon a row over the search box: the advert's text box ("Seek Party"
//! prompt; Enter seeks with it, or stops when empty), the type drop list
//! (Hunting / Mission / Quest / Trade / Guild) and the "Seek Party" check
//! box ([`TradeWindow::add_seek_row`]; the host sends).
//!
//! The sender column is as wide as the widest shown name or age, at most
//! [`SENDER_W`]; it only grows while posts of the same list stay, so an age
//! counting on wraps nothing again.
//!
//! A message wraps in its column, its row as tall as it needs
//! ([`TradeWindow::measure`]); a thin line parts two rows, the row under the
//! pointer is lit and its sender underlined while the pointer is on the name
//! (GWToolbox: one line, no lines between, a button's look). The posts being
//! read keep their place when others arrive, go or change height; at the top
//! the newest shows.
//!
//! Between the search row and the list the strip of the
//! Kamadan website ([`StripView`]): the favor's countdown and three material
//! prices, which drop the whole price list ([`TradeWindow::drop_prices`]).
//!
//! "Powered by `<site>`" along the bottom is the feed's website
//! ([`TradeWindowAction::Site`]).
//!
//! **OURS**: the first size ([`WIDTH`] × [`ROWS`] rows), the place and the
//! columns. GWToolbox's alerts button is not built here.
//!
//! Source: layout from GWToolbox++ (MIT).

use eden_client::qol::material_prices::Tab;
use eden_client::ui_art::RichText;
use eden_client::ui_strings::StringKey;

use super::layout::{FramePosition, frame_flags};
use super::material_prices::ROW_HOVER;
use super::materials::{SEPARATOR, add_separator};
use super::measure::{Measure, label_size};
use super::strings::{StringState, TextSlot};
use super::text::{LabelText, LayoutFlags, effect};
use super::widgets::button::{self, Button, ButtonSkin};
use super::widgets::check_box::CheckBox;
use super::widgets::drop_list::{self, DropList, DropListPopup};
use super::widgets::edit_box::EditBox;
use super::widgets::label::Label;
use super::widgets::scroll_bar;
use super::widgets::scroll_view::ScrollView;
use super::widgets::window_frame::{self, Window, client_border, style};
use super::{
    Control, DrawList, FrameEvent, FrameId, FrameSpec, FrameView, Notify, Rect, Resources,
    TextSource, Tree, UiScale, Unit,
};

mod strip;
use strip::Strip;
pub use strip::{PricesPopup, StripFavor, StripView};

/// The window's content width (**OURS**).
pub const WIDTH: Unit = 640.0;
/// The rows the view shows at once (**OURS**); more scroll.
pub const ROWS: usize = 10;
/// The sender column at its widest (**OURS**).
pub const SENDER_W: Unit = 160.0;
/// The search button's width.
pub const SEARCH_W: Unit = 100.0;
/// The gap between the box and the button, and between the columns.
const GAP: Unit = 4.0;
/// The space between the widest name or age and the messages (**OURS**).
const COLUMN_GAP: Unit = 12.0;
/// The space above and below the line between two rows (**OURS**).
const LINE_PAD: Unit = 2.0;
/// The gap between rows: the line and its space.
const ROW_GAP: Unit = LINE_PAD + SEPARATOR + LINE_PAD;
/// The space under the caption (**OURS**).
const TOP_PAD: Unit = 8.0;
/// The message column beside the widest sender column, to the view's bar.
pub const MESSAGE_W: Unit =
    WIDTH - SENDER_W - GAP - scroll_bar::BAR_WIDTH - scroll_bar::CONTENT_GAP;
/// Seek Party's type list width (`btn_width * 1.5f`, 507).
pub const SEEK_TYPE_W: Unit = 120.0;
/// Seek Party's check box width (**OURS**).
pub const SEEK_CHECK_W: Unit = 100.0;
/// The longest advert typed (`player_party_search_text[64]`).
pub const SEEK_MAX_UNITS: u32 = 63;
/// The longest search typed, in units (`search_buffer[256]`, 133).
pub const MAX_QUERY_UNITS: u32 = 255;
/// A captioned, closable window, resizable both ways.
pub const WINDOW_STYLE: u32 = style::CAPTION | style::BUTTON_AREA | style::resizable(RESIZE_BOTH);
/// Its grips (`Nonclient::resizable`, the style's body art).
const RESIZE_BOTH: [bool; 2] = [true, true];
/// The least content size (**OURS**): the box and button, three rows.
const MIN_CONTENT: [Unit; 2] = [320.0, 160.0];
/// A post's age (`ImVec4(.7f, .7f, .7f, 1.0f)`, `TradeWindow.cpp` 617).
pub const AGE_COLOUR: [u8; 4] = [0xb3, 0xb3, 0xb3, 0xff];
/// The window's top-left (**OURS**).
const ORIGIN: [Unit; 2] = [320.0, 160.0];
/// The sender's colour (**OURS**: the trade channel's name gold).
pub const SENDER_COLOUR: [u8; 4] = [0xff, 0xd7, 0x00, 0xff];

/// Seek Party's first type: Trade (`PartySearchType_Trade`).
pub const TRADE_TYPE: usize = 3;
/// The children keep the client area's top-left.
const ANCHOR: u32 = frame_flags::LEFT | frame_flags::TOP;
/// Widened with the window (the box, a message).
const WIDE: u32 = ANCHOR | frame_flags::RIGHT;
/// Kept at the right edge (the button).
const RIGHT_TOP: u32 = frame_flags::RIGHT | frame_flags::TOP;
/// The list takes the rest of the window.
const FILL: u32 = WIDE | frame_flags::BOTTOM;
/// One line, vertically centred.
const ONE_LINE: LayoutFlags = LayoutFlags(LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP);
/// A message: wrapped, vertically centred.
const WRAPPED: LayoutFlags = LayoutFlags(LayoutFlags::V_CENTRE);

/// What a notify on the window asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TradeWindowAction {
    /// Search for the box's text (empty: the latest messages).
    Search(Vec<u16>),
    /// Shown row `i`'s sender was clicked.
    Author(usize),
    /// Enter in the Seek Party box, with its text.
    SeekText(Vec<u16>),
    /// Seek Party's type `i` picked (party-search type).
    SeekType(usize),
    /// Seek Party's check box clicked: now checked or not.
    Seek(bool),
    /// The website footer.
    Site,
    /// The strip's prices: their list opened or closed.
    Prices,
}

/// The Seek Party row's texts.
#[derive(Clone, Copy, Debug)]
pub struct SeekTexts<'a> {
    /// The box's prompt ("Seek Party").
    pub prompt: StringKey,
    /// "Hunting", "Mission", "Quest", "Trade", "Guild".
    pub types: [&'a str; 5],
    /// The check box's "Seek Party".
    pub seek: &'a str,
}

/// The Seek Party row's frames.
#[derive(Clone, Copy, Debug)]
pub struct SeekRow {
    /// The advert's box.
    pub edit: FrameId,
    /// The type list.
    pub kind: FrameId,
    /// The check box.
    pub check: FrameId,
}

/// A sender's name, a label that is clicked (GWToolbox's name
/// button, `TradeWindow.cpp` 630-635, without the button's art), underlined
/// while the pointer is on it. Its frame is its text's width.
#[derive(Debug)]
struct SenderLabel {
    inner: Label,
    pressed: bool,
    /// Its row's size: lit from here while the pointer is on the name (the
    /// row's own frame is not under the pointer then).
    row: [Unit; 2],
}

impl Control for SenderLabel {
    fn kind(&self) -> &'static str {
        "trade_sender"
    }

    fn text_source(&self) -> TextSource {
        self.inner.text_source()
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let effects = if view.hovered {
            let [w, h] = self.row;
            let row = Rect::new(view.rect.x, view.rect.y, w, h);
            super::skin::solid(out, row, view.scale, ROW_HOVER);
            effect::UNDERLINE
        } else {
            0
        };
        self.inner.draw_with(view, out, res, effects);
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        match ev {
            FrameEvent::Press(_) => self.pressed = true,
            FrameEvent::Release { inside } => {
                let click = inside && std::mem::take(&mut self.pressed);
                return click.then_some(Notify::Activated(view.id));
            }
            FrameEvent::Enter | FrameEvent::Leave | FrameEvent::Drag(_) => {}
        }
        None
    }
}

/// A row's ground, under its texts: lit while the pointer is on it, no
/// click.
#[derive(Debug)]
struct RowBack;

impl Control for RowBack {
    fn kind(&self) -> &'static str {
        "trade_row"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, _res: &mut Resources) {
        if view.hovered {
            super::skin::solid(out, view.rect, view.scale, ROW_HOVER);
        }
    }
}

/// One row's frames and layout. They stay with their post while it is
/// shown, wherever in the list it moves.
#[derive(Debug)]
struct Row {
    /// The post it shows; `None` for a spare row.
    view: Option<TradeRowView>,
    /// Its ground.
    back: FrameId,
    sender: FrameId,
    message: FrameId,
    age: FrameId,
    /// The line above it (not for the first row).
    line: FrameId,
    /// Its sender's text width; `None` until measured (the whole column
    /// until then).
    name_w: Option<Unit>,
    /// Its age's key, once set, and text width, 0 until measured.
    age_key: Option<StringKey>,
    age_w: Unit,
    /// Its message's wrapped height, 0 until measured.
    text_h: Unit,
    /// Its sender, its message and its age are to be measured (again).
    stale: [bool; 3],
    /// Its top in the view and its height, whole units.
    y: Unit,
    h: Unit,
}

impl Row {
    const fn frames(&self) -> [FrameId; 5] {
        [self.back, self.sender, self.message, self.age, self.line]
    }
}

/// What a measured text depends on besides itself.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Metrics {
    /// The message column.
    message_w: Unit,
    /// `px_per_unit` and `font_unit`.
    scale: [f32; 2],
    /// The loaded faces.
    faces: u64,
}

/// The posts a scrolled view shows, each with its top on screen, the
/// topmost first (then the ones above it, the nearest first): the first
/// still shown keeps its place. Empty at the top.
type Reading = Vec<(TradeRowView, Unit)>;

/// One row's content. The same keys are the same post.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TradeRowView {
    /// The sender.
    pub sender: StringKey,
    /// The message.
    pub message: StringKey,
}

/// The open window.
#[derive(Debug)]
pub struct TradeWindow {
    /// The window frame.
    pub window: FrameId,
    /// The search box.
    pub edit: FrameId,
    /// The search button.
    pub search: FrameId,
    /// The website footer.
    pub footer: FrameId,
    /// The rows' view; the rows are its children.
    list: FrameId,
    /// A row's least height: the sender's line and the age's under it.
    row_h: Unit,
    /// One text line in a row.
    line_h: Unit,
    /// The shown rows, newest first, then the spare ones.
    rows: Vec<Row>,
    /// What the rows were last measured at.
    metrics: Option<Metrics>,
    /// The messages' left edge in the view: the sender column and its gap.
    message_x: Unit,
    /// `message_x` was fitted to this list; until then it keeps its width.
    fitted: bool,
    /// How many rows show.
    shown: usize,
    /// A button's height (the seek row's).
    bar_h: Unit,
    /// The Seek Party row, once added.
    pub seek: Option<SeekRow>,
    /// The Seek Party row shows (the rest moved down under it).
    seek_shown: bool,
    /// The strip over the list, once added.
    strip: Option<Strip>,
}

/// Moves `id` by `dy` and grows it by `dh`, keeping its anchoring `flags`.
fn shift(tree: &mut Tree, id: FrameId, dy: Unit, dh: Unit, flags: u32) {
    let Some(r) = tree.rect(id) else {
        return;
    };
    let parent = tree.parent(id).unwrap_or_else(|| tree.root());
    let size = tree.content_size(parent);
    let [l, t, _, _] = tree.content_inset(parent);
    let local = Rect::new(r.x - l, r.y + dy - t, r.w, (r.h + dh).max(0.0));
    tree.set_position(
        id,
        super::layout::FramePosition::from_rect(local, size, flags),
    );
}

fn empty_label(flags: LayoutFlags) -> Label {
    let empty = LabelText::Client(TextSlot::new(StringKey::Id(0)));
    Label::new(empty, TextSource::Runtime, u32::MAX, 0, flags)
}

/// A label in the view, placed by [`TradeWindow::place`]; no clicks.
fn label(tree: &mut Tree, parent: FrameId, flags: LayoutFlags) -> FrameId {
    let spec = FrameSpec::new(Rect::default(), Box::new(empty_label(flags)));
    let id = tree.add_anchored(parent, spec, ANCHOR);
    tree.set_mouse_enabled(id, false);
    id
}

/// `text`'s size once its own text is there: a label draws the text it had
/// until the new one lands, and that one's size is not to be kept.
fn landed_size(
    res: &mut Resources,
    scale: &UiScale,
    text: &LabelText,
    m: Measure,
) -> Option<[Unit; 2]> {
    if let LabelText::Client(slot) = text
        && matches!(res.strings().get(slot.key()), StringState::Pending)
    {
        return None;
    }
    label_size(res, scale, text, &[], m)
}

/// The total height of `n` rows of the least height.
fn rows_height(n: usize, row_h: Unit) -> Unit {
    #[allow(clippy::cast_precision_loss, reason = "a few hundred rows at most")]
    let n = n as Unit;
    (n * (row_h + ROW_GAP) - ROW_GAP).max(0.0)
}

/// A text line's height and the least row's, whole units (the view scrolls
/// by whole units, so a row's top is one).
fn line_and_row(tree: &Tree) -> [Unit; 2] {
    let line = super::screens::char_select::text_height(u32::MAX, tree.scale()) + 2.0;
    let row = button::native_height(tree.scale()).max(2.0 * line);
    [line, row.ceil()]
}

impl TradeWindow {
    /// Opens it: `title`, and the search button's and the `footer`'s labels.
    pub fn open(tree: &mut Tree, title: &str, search: &str, footer: &str) -> Self {
        let bh = button::native_height(tree.scale());
        let [line_h, row_h] = line_and_row(tree);
        let rows_top = TOP_PAD + bh + GAP;
        let foot = super::toolbox::footer_room(tree);
        let content = [WIDTH, rows_top + rows_height(ROWS, row_h) + foot];
        let [left, top_border, right, bottom] = client_border(WINDOW_STYLE);
        let rect = Rect::new(
            ORIGIN[0],
            ORIGIN[1],
            content[0] + left + right,
            content[1] + top_border + bottom,
        );
        let chrome = Window::new(
            RichText::from_text(title),
            TextSource::Runtime,
            WINDOW_STYLE,
            [0; 4],
        )
        .named("trade_window");
        let window = window_frame::add_toolbox_window(
            tree,
            rect,
            Box::new(chrome),
            [
                MIN_CONTENT[0] + left + right,
                MIN_CONTENT[1] + foot + top_border + bottom,
            ],
            "QolTrade",
        );
        let mut edit_box = EditBox::new();
        edit_box.set_max_char_count(MAX_QUERY_UNITS);
        // Enter in the box searches, as the button does.
        edit_box.set_submit_on_enter(true);
        let edit_w = WIDTH - SEARCH_W - GAP;
        // The box's drawn frame spans the button's drawn body.
        let edit_rect = super::toolbox::edit_beside_button(
            Rect::new(0.0, TOP_PAD, edit_w, bh),
            Rect::new(edit_w + GAP, TOP_PAD, SEARCH_W, bh),
        );
        let edit = tree.add_anchored(window, FrameSpec::new(edit_rect, Box::new(edit_box)), WIDE);
        let button = Button::new(
            LabelText::Authored(RichText::from_text(search)),
            TextSource::Runtime,
            ButtonSkin::Standard,
        );
        let search = tree.add_anchored(
            window,
            FrameSpec::new(
                Rect::new(edit_w + GAP, TOP_PAD, SEARCH_W, bh),
                Box::new(button),
            ),
            RIGHT_TOP,
        );
        let list = tree.add_anchored(
            window,
            FrameSpec::new(
                Rect::new(0.0, rows_top, WIDTH, rows_height(ROWS, row_h)),
                Box::new(ScrollView::new(0.0)),
            ),
            FILL,
        );
        tree.set_wheel_catch(list, true);
        let footer = super::toolbox::footer(tree, window, footer);
        let mut out = Self {
            window,
            edit,
            search,
            footer,
            list,
            row_h,
            line_h,
            rows: Vec::new(),
            metrics: None,
            message_x: SENDER_W + GAP,
            fitted: false,
            shown: 0,
            bar_h: bh,
            seek: None,
            seek_shown: false,
            strip: None,
        };
        for _ in 0..ROWS {
            out.add_row(tree);
        }
        // Its saved place and size, after the children (they
        // anchor against the first size), kept on screen.
        super::toolbox::place(tree, window, super::toolbox::key::TRADE);
        out
    }

    /// Adds the Seek Party row, hidden ([`Self::set_seek`] shows it): the
    /// box, the type list on Trade and the check box.
    pub fn add_seek_row(&mut self, tree: &mut Tree, texts: &SeekTexts<'_>) {
        if self.seek.is_some() {
            return;
        }
        let bh = self.bar_h;
        let width = tree.rect(self.list).map_or(WIDTH, |r| r.w);
        let edit_w = (width - SEEK_TYPE_W - SEEK_CHECK_W - 2.0 * GAP).max(0.0);
        let type_x = edit_w + GAP;
        let check_x = type_x + SEEK_TYPE_W + GAP;
        let mut edit_box = EditBox::new();
        edit_box.set_max_char_count(SEEK_MAX_UNITS);
        edit_box.set_submit_on_enter(true);
        edit_box.set_prompt(Some(texts.prompt));
        let edit_rect = super::toolbox::edit_beside_button(
            Rect::new(0.0, TOP_PAD, edit_w, bh),
            Rect::new(type_x, TOP_PAD, SEEK_TYPE_W, bh),
        );
        let edit = tree.add_anchored(
            self.window,
            FrameSpec::new(edit_rect, Box::new(edit_box)),
            WIDE,
        );
        let types = texts
            .types
            .iter()
            .map(|t| LabelText::Authored(RichText::from_text(t)))
            .collect();
        let kind = tree.add_anchored(
            self.window,
            FrameSpec::new(
                Rect::new(type_x, TOP_PAD, SEEK_TYPE_W, bh),
                Box::new(DropList::new(types, TextSource::Runtime, TRADE_TYPE)),
            ),
            RIGHT_TOP,
        );
        let check = tree.add_anchored(
            self.window,
            FrameSpec::new(
                Rect::new(check_x, TOP_PAD, SEEK_CHECK_W, bh),
                Box::new(CheckBox::new(
                    LabelText::Authored(RichText::from_text(texts.seek)),
                    TextSource::Runtime,
                    false,
                )),
            ),
            RIGHT_TOP,
        );
        for id in [edit, kind, check] {
            tree.set_visible(id, false);
        }
        self.seek = Some(SeekRow { edit, kind, check });
    }

    /// Shows the Seek Party row or not (the box, button and rows moved
    /// under it or back), its type `kind` and the box checked or not.
    pub fn set_seek(&mut self, tree: &mut Tree, shown: bool, kind: usize, seeking: bool) {
        let Some(row) = self.seek else {
            return;
        };
        if shown != self.seek_shown {
            self.seek_shown = shown;
            let dy = if shown {
                self.bar_h + GAP
            } else {
                -(self.bar_h + GAP)
            };
            shift(tree, self.edit, dy, 0.0, WIDE);
            shift(tree, self.search, dy, 0.0, RIGHT_TOP);
            shift(tree, self.list, dy, -dy, FILL);
            if let Some(strip) = &self.strip {
                shift(tree, strip.row, dy, 0.0, WIDE);
            }
            for id in [row.edit, row.kind, row.check] {
                tree.set_visible(id, shown);
            }
        }
        if let Some(d) = tree.control_mut::<DropList>(row.kind) {
            d.set_selected(kind);
        }
        if let Some(c) = tree.control_mut::<CheckBox>(row.check) {
            c.set_checked(seeking);
        }
    }

    /// Adds the strip, hidden ([`Self::set_strip`] shows it): `favor_tip` is
    /// the tip over the favor, `prices_tip` the one over the prices.
    pub fn add_strip(&mut self, tree: &mut Tree, favor_tip: &str, prices_tip: StringKey) {
        if self.strip.is_some() {
            return;
        }
        let Some(list) = tree.rect(self.list) else {
            return;
        };
        let [left, top, _, _] = tree.content_inset(self.window);
        let rect = Rect::new(list.x - left, list.y - top, list.w, self.bar_h);
        self.strip = Some(Strip::new(tree, self.window, rect, favor_tip, prices_tip));
    }

    /// Shows `view` in the strip, or no strip (the list moved under it or
    /// back).
    pub fn set_strip(&mut self, tree: &mut Tree, view: Option<StripView>) {
        let Some(strip) = self.strip.as_mut() else {
            return;
        };
        let shown = view.is_some();
        if shown != tree.visible(strip.row) {
            let dy = if shown {
                self.bar_h + GAP
            } else {
                -(self.bar_h + GAP)
            };
            tree.set_visible(strip.row, shown);
            shift(tree, self.list, dy, -dy, FILL);
        }
        if let Some(view) = view {
            strip.set(tree, view);
        }
    }

    /// The strip's parts placed (each frame with the resources, after
    /// [`Self::set_strip`]).
    pub fn measure_strip(&mut self, tree: &mut Tree, res: &mut Resources) {
        if let Some(strip) = self.strip.as_mut() {
            strip.measure(tree, res);
        }
    }

    /// Drops the price list from the strip's prices, on `tab`'s table.
    pub fn drop_prices(&self, tree: &mut Tree, tab: Tab) -> Option<PricesPopup> {
        let strip = self.strip.as_ref()?;
        PricesPopup::open(tree, strip.button, tab)
    }

    /// What the strip shows; `None` without one.
    #[must_use]
    pub fn strip(&self, tree: &Tree) -> Option<&StripView> {
        self.strip
            .as_ref()
            .filter(|s| tree.visible(s.row))
            .map(Strip::view)
    }

    /// The strip's prices, the button.
    #[must_use]
    pub fn prices_button(&self) -> Option<FrameId> {
        self.strip.as_ref().map(|s| s.button)
    }

    /// Puts `units` in the Seek Party box.
    pub fn set_seek_text(&self, tree: &mut Tree, units: &[u16]) {
        if let Some(e) = self
            .seek
            .and_then(|row| tree.control_mut::<EditBox>(row.edit))
        {
            e.set_text(units);
        }
    }

    /// The Seek Party box's text.
    pub fn seek_query(&self, tree: &mut Tree) -> Vec<u16> {
        self.seek
            .and_then(|row| tree.control_mut::<EditBox>(row.edit))
            .map_or_default(|e| e.typed_units().to_vec())
    }

    /// One more row's frames in the view, spare and hidden.
    fn add_row(&mut self, tree: &mut Tree) {
        let list = self.list;
        let spec = FrameSpec::new(Rect::default(), Box::new(RowBack));
        // Under the row's texts.
        let back = tree.add_anchored(list, spec, ANCHOR);
        let sender = SenderLabel {
            inner: empty_label(ONE_LINE),
            pressed: false,
            row: [0.0; 2],
        };
        let spec = FrameSpec::new(Rect::default(), Box::new(sender));
        let row = Row {
            view: None,
            back,
            sender: tree.add_anchored(list, spec, ANCHOR),
            message: label(tree, list, WRAPPED),
            age: label(tree, list, ONE_LINE),
            line: add_separator(tree, list, Rect::default(), ANCHOR),
            name_w: None,
            age_key: None,
            age_w: 0.0,
            text_h: 0.0,
            stale: [true, true, false],
            y: 0.0,
            h: self.row_h,
        };
        for id in row.frames() {
            tree.set_visible(id, false);
        }
        self.rows.push(row);
    }

    /// The message column in the list's current width; the bar's room is
    /// always kept, so the bar coming or going wraps nothing again.
    fn message_width(&self, tree: &Tree) -> Unit {
        tree.rect(self.list).map_or(MESSAGE_W, |r| {
            (r.w - self.message_x - scroll_bar::BAR_WIDTH - scroll_bar::CONTENT_GAP).max(0.0)
        })
    }

    /// What is being read now ([`Reading`]).
    fn reading(&self, tree: &mut Tree) -> Reading {
        let pos = tree
            .control_mut::<ScrollView>(self.list)
            .map_or(0, |v| v.pos());
        if pos <= 0 {
            return Reading::new();
        }
        #[allow(clippy::cast_precision_loss, reason = "a hundred rows' height")]
        let pos = pos as Unit;
        let rows = self.rows.get(..self.shown).unwrap_or_default();
        let (above, from) = rows.split_at(rows.partition_point(|r| r.y + r.h <= pos));
        from.iter()
            .chain(above.iter().rev())
            .filter_map(|r| Some((r.view?, r.y - pos)))
            .collect()
    }

    /// Lays the shown rows out under each other, each as tall as its texts,
    /// and scrolls the view so that what was read (`reading`) stays.
    fn place(&mut self, tree: &mut Tree, reading: &Reading) {
        let message_w = self.message_width(tree);
        let message_x = self.message_x;
        let row_w = message_x + message_w;
        let size = tree.content_size(self.list);
        let put = |tree: &mut Tree, id: FrameId, r: Rect, flags: u32| {
            tree.set_position(id, FramePosition::from_rect(r, size, flags));
        };
        let mut y = 0.0;
        for row in self.rows.iter_mut().take(self.shown) {
            row.y = y;
            row.h = self.row_h.max(row.text_h.ceil());
            let line_h = self.line_h;
            let name_w = row.name_w.map_or(message_x, Unit::ceil);
            put(tree, row.back, Rect::new(0.0, y, row_w, row.h), WIDE);
            put(tree, row.sender, Rect::new(0.0, y, name_w, line_h), ANCHOR);
            let message = Rect::new(message_x, y, message_w, row.h);
            put(tree, row.message, message, WIDE);
            let age = Rect::new(0.0, y + line_h, message_x, line_h);
            put(tree, row.age, age, ANCHOR);
            let line = Rect::new(0.0, y - LINE_PAD - SEPARATOR, row_w, SEPARATOR);
            put(tree, row.line, line, WIDE);
            if let Some(l) = tree.control_mut::<SenderLabel>(row.sender) {
                l.row = [row_w, row.h];
            }
            y += row.h + ROW_GAP;
        }
        let shown = self.rows.get(..self.shown).unwrap_or_default();
        let top = reading
            .iter()
            .find_map(|&(view, at)| Some(shown.iter().find(|r| r.view == Some(view))?.y - at))
            .unwrap_or(0.0);
        let rect = tree.rect(self.list);
        if let Some(v) = tree.control_mut::<ScrollView>(self.list) {
            v.set_content_height((y - ROW_GAP).max(0.0));
            if let Some(r) = rect {
                v.fit(r);
            }
            #[allow(clippy::cast_possible_truncation, reason = "a hundred rows' height")]
            v.set_pos(top.round() as i32);
        }
    }

    /// Fits each name's click area and the sender column to the names and
    /// ages that are new or landed: whether anything moved.
    fn fit_senders(&mut self, tree: &mut Tree, res: &mut Resources) -> bool {
        let scale = *tree.scale();
        let mut changed = false;
        let mut widest: Unit = 0.0;
        let mut all = self.shown > 0;
        for row in self.rows.iter_mut().take(self.shown) {
            if row.stale[0]
                && let Some(l) = tree.control_mut::<SenderLabel>(row.sender)
                && let Some([w, _]) =
                    landed_size(res, &scale, l.inner.text(), Measure::line(u32::MAX))
            {
                row.stale[0] = false;
                changed |= row.name_w.replace(w) != Some(w);
            }
            if row.stale[2]
                && let Some(l) = tree.control_mut::<Label>(row.age)
                && let Some([w, _]) =
                    landed_size(res, &scale, Label::text(l), Measure::line(u32::MAX))
            {
                row.stale[2] = false;
                row.age_w = w;
            }
            all &= !row.stale[0] && !row.stale[2];
            widest = widest.max(row.name_w.unwrap_or(0.0)).max(row.age_w);
        }
        let need = (widest.ceil() + COLUMN_GAP).min(SENDER_W + GAP);
        let x = if all && !self.fitted {
            self.fitted = true;
            need
        } else {
            need.max(self.message_x)
        };
        changed |= x.to_bits() != self.message_x.to_bits();
        self.message_x = x;
        changed
    }

    /// Fits the sender column and wraps the messages in theirs, for the
    /// texts that are new or landed and, after another width or interface
    /// size, for all (each frame, after [`Self::set_rows`]).
    pub fn measure(&mut self, tree: &mut Tree, res: &mut Resources) {
        let scale = *tree.scale();
        let font = ([scale.px_per_unit, scale.font_unit], res.faces_version);
        if self.metrics.is_none_or(|m| (m.scale, m.faces) != font) {
            for row in &mut self.rows {
                row.stale = [true, true, row.age_key.is_some()];
            }
            self.fitted = false;
        }
        let mut changed = self.fit_senders(tree, res);
        let now = Metrics {
            message_w: self.message_width(tree),
            scale: font.0,
            faces: font.1,
        };
        if self.metrics != Some(now) {
            for row in &mut self.rows {
                row.stale[1] = true;
            }
            self.metrics = Some(now);
            [self.line_h, self.row_h] = line_and_row(tree);
            changed = true;
        }
        for row in self.rows.iter_mut().take(self.shown) {
            if row.stale[1]
                && let Some(l) = tree.control_mut::<Label>(row.message)
                && let Some([_, h]) = landed_size(
                    res,
                    &scale,
                    Label::text(l),
                    Measure::wrapped(u32::MAX, now.message_w).ink(),
                )
            {
                row.stale[1] = false;
                changed |= std::mem::replace(&mut row.text_h, h).to_bits() != h.to_bits();
            }
        }
        if changed {
            let reading = self.reading(tree);
            self.place(tree, &reading);
        }
    }

    /// The window was closed (close box or Escape) since the last call.
    pub fn take_closed(&self, tree: &mut Tree) -> bool {
        tree.take_closed(self.window)
    }

    /// Shows `rows`, every one: past [`ROWS`] the view scrolls; the rest
    /// hide. A post shown before keeps its frames and its measured texts,
    /// and what is being read keeps its place.
    pub fn set_rows(&mut self, tree: &mut Tree, rows: &[TradeRowView]) {
        let reading = self.reading(tree);
        while self.rows.len() < rows.len() {
            self.add_row(tree);
        }
        let mut old: Vec<Option<Row>> = std::mem::take(&mut self.rows)
            .into_iter()
            .map(Some)
            .collect();
        let kept: Vec<Option<Row>> = rows
            .iter()
            .map(|view| {
                old.iter_mut()
                    .find(|o| o.as_ref().is_some_and(|r| r.view == Some(*view)))
                    .and_then(Option::take)
            })
            .collect();
        // Another list: its own column, once it is measured.
        self.fitted &= kept.iter().any(Option::is_some);
        let mut spare = old.into_iter().flatten();
        for (view, kept) in rows.iter().zip(kept) {
            let row = kept.or_else(|| {
                let mut row = spare.next()?;
                row.view = Some(*view);
                row.name_w = None;
                row.text_h = 0.0;
                row.stale = [true, true, row.age_key.is_some()];
                if let Some(l) = tree.control_mut::<SenderLabel>(row.sender) {
                    l.inner.set_key(view.sender);
                    l.inner.set_colour(Some(SENDER_COLOUR));
                    // A press on the post it showed is no click on this one.
                    l.pressed = false;
                }
                if let Some(l) = tree.control_mut::<Label>(row.message) {
                    l.set_key(view.message);
                }
                Some(row)
            });
            self.rows.extend(row);
        }
        self.shown = self.rows.len();
        self.rows.extend(spare.map(|row| Row { view: None, ..row }));
        for (i, row) in self.rows.iter().enumerate() {
            let shown = i < self.shown;
            for id in row.frames() {
                // The first row has no line above it.
                let on = shown && (id != row.line || i > 0);
                if tree.visible(id) != on {
                    tree.set_visible(id, on);
                }
            }
        }
        self.place(tree, &reading);
    }

    /// Each shown post's age under its sender, `ages[i]` for row
    /// `i` (the host refreshes them every frame; an unchanged key keeps its
    /// text).
    pub fn set_ages(&mut self, tree: &mut Tree, ages: &[StringKey]) {
        for (row, &key) in self.rows.iter_mut().zip(ages) {
            if row.age_key.replace(key) != Some(key) {
                row.stale[2] = true;
            }
            if let Some(l) = tree.control_mut::<Label>(row.age) {
                l.set_key(key);
                l.set_colour(Some(AGE_COLOUR));
            }
        }
    }

    /// Puts `units` in the box (a `user:` search the host starts).
    pub fn set_query(&self, tree: &mut Tree, units: &[u16]) {
        if let Some(e) = tree.control_mut::<EditBox>(self.edit) {
            e.set_text(units);
        }
    }

    /// How many rows show.
    #[must_use]
    pub const fn shown(&self) -> usize {
        self.shown
    }

    /// Row `i`'s sender and message.
    #[must_use]
    pub fn row(&self, i: usize) -> Option<[FrameId; 2]> {
        self.rows.get(i).map(|r| [r.sender, r.message])
    }

    /// Row `i`'s age label.
    #[must_use]
    pub fn age(&self, i: usize) -> Option<FrameId> {
        self.rows.get(i).map(|r| r.age)
    }

    /// A shot page's window as narrow as it goes.
    pub fn narrow(&self, tree: &mut Tree) {
        let min = tree.resize_min(self.window)[0];
        if let Some(r) = tree.rect(self.window)
            && r.w > min
        {
            tree.set_rect(self.window, Rect { w: min, ..r });
        }
    }

    /// A shot page's pointer over row `i`: on its sender (`on_name`) or its
    /// message.
    pub fn hover_row(&self, tree: &mut Tree, i: usize, on_name: bool) {
        let Some(r) = self
            .rows
            .get(i)
            .and_then(|r| tree.abs_rect(if on_name { r.sender } else { r.message }))
        else {
            return;
        };
        let k = tree.scale().px_per_unit;
        let centre = [(r.x + r.w * 0.5) * k, (r.y + r.h * 0.5) * k];
        let _ = tree.input(super::GameInput::PointerMoved(centre));
    }

    /// The box's text.
    pub fn query(&self, tree: &mut Tree) -> Vec<u16> {
        tree.control_mut::<EditBox>(self.edit)
            .map_or_default(|e| e.typed_units().to_vec())
    }

    /// A tree notify: the search button clicked. `None` when the notify is
    /// not the window's.
    pub fn on_notify(&self, tree: &mut Tree, notify: Notify) -> Option<TradeWindowAction> {
        if let Some(row) = self.seek {
            match notify {
                Notify::Activated(id) if id == row.edit => {
                    return Some(TradeWindowAction::SeekText(self.seek_query(tree)));
                }
                Notify::CheckedOn(id) if id == row.check => {
                    return Some(TradeWindowAction::Seek(true));
                }
                Notify::CheckedOff(id) if id == row.check => {
                    return Some(TradeWindowAction::Seek(false));
                }
                Notify::Activated(id) | Notify::Selected { id, .. }
                    if id == row.kind
                        || tree
                            .control_mut::<DropListPopup>(id)
                            .is_some_and(|p| p.owner() == row.kind) =>
                {
                    let Some(Notify::Activated(owner)) = drop_list::route(tree, notify) else {
                        return None;
                    };
                    let i = tree.control_mut::<DropList>(owner).map(|d| d.selected())?;
                    return Some(TradeWindowAction::SeekType(i));
                }
                _ => {}
            }
        }
        match notify {
            Notify::Activated(id) if id == self.search || id == self.edit => {
                Some(TradeWindowAction::Search(self.query(tree)))
            }
            Notify::Activated(id) if id == self.footer => Some(TradeWindowAction::Site),
            Notify::Activated(id) if self.prices_button() == Some(id) => {
                Some(TradeWindowAction::Prices)
            }
            Notify::Activated(id) => self
                .rows
                .iter()
                .take(self.shown)
                .position(|r| r.sender == id)
                .map(TradeWindowAction::Author),
            _ => None,
        }
    }

    /// Removes the window.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.window);
    }
}

#[cfg(test)]
mod tests;
