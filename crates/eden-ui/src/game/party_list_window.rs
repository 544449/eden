//! The client's own Party Search window (not GWToolbox's,
//! [`super::party_search_window`]), as a [`PartyListView`] the host builds,
//! its user actions out as [`PartyListNotify`].
//!
//! As the client lays it out:
//! - the floating dialog `PartySearch`, the toggle's key after its title;
//! - the help line at the top, wrapped, one text height under it;
//! - for the party's leader the "Seek Party" box at the left and, at the
//!   right, the purposes' list and the description, [`DESCRIBE_W`] wide;
//! - the party window's invite row, at most [`DESCRIBE_W`] wide: "+" and a
//!   name;
//! - in Europe "Show districts for other languages";
//! - one text height under those;
//! - the buttons at the bottom, each at least [`BUTTON_MIN_W`] wide:
//!   "Whisper" and "Report" on the left; "Accept", "Reject", "Uninvite", "Join" and
//!   "Close" at the right, the hidden ones without a place;
//! - the pages Players, Heroes and Henchmen over the rest;
//! - a page's list in a sunken box;
//! - the Players page: the column labels over a rule, then a scroll view with
//!   one group per purpose, hidden while it has no row;
//! - the Heroes and Henchmen pages: a scroll view of rows, the name from the
//!   left and "(Added)" at the right of those in the party; their buttons are
//!   "Add Hero" or "Add Henchman", and "Kick";
//! - a listing's row, [`ROW_H`] high: the selection bar, the invitation's icon, the
//!   leader, and the size, district and description columns, each text cut at
//!   its column's edge; a press selects it, a double click acts on it.
//!
//! Assumed: the size and district columns and their labels are centred.
//!
//! Not built: a listing's tooltip.

use std::collections::BTreeMap;

use eden_client::party_listings::{ButtonState, Buttons, MemberPress, PlayerPress};
use eden_client::ui_strings::StringKey;

use super::measure::{Measure, label_size};
use super::party::{self, InviteButton, RowHeights};
use super::screens::char_select::text_height;
use super::skills_window::parts::{
    BOX_BORDER, BorderBox, GAP_LINE, GAP_MARGINS, Gap, GroupHeader, ImageList, header_h,
};
use super::strings::TextSlot;
use super::text::{self, LabelText, LayoutFlags, TextRequest};
use super::widgets::button::{self, Button, ButtonSkin};
use super::widgets::check_box::{self, CheckBox};
use super::widgets::drop_list::{self, DropList, DropListPopup, selection_art};
use super::widgets::edit_box::{self, EditBox};
use super::widgets::label::Label;
use super::widgets::page_item::{PageClient, PageItem, page_item_client, page_tab_layer};
use super::widgets::scroll_view::ScrollView;
use super::widgets::tab::{TAB_SIDE, Tab};
use super::widgets::window_frame::{Window, client_border, style};
use super::{
    Blend, ButtonEvent, Control, DrawList, FrameEvent, FrameId, FrameSpec, FrameView, MouseButton,
    Nonclient, Notify, Rect, Resources, TextSource, Tree, Unit, skin,
};

/// The title, "Party Search".
pub const TITLE: u32 = 0xba74;
/// The bound action that toggles it (in an outpost; elsewhere it is the
/// party window's).
pub const TOGGLE_ACTION: u16 = 0xbf;
/// The dialog's frame code.
pub const CHILD_CODE: u32 = 0x31;
/// The form key.
pub const FRAME_NAME: &str = "PartySearch";
/// Caption, close box, resizable.
pub const WINDOW_STYLE: u32 = style::CAPTION | style::BUTTON_AREA | style::resizable([true, true]);
/// Its default place, no lock, at 1024 × 768.
pub const DEFAULT_RECT: Rect = Rect::new(162.0, 184.0, 700.0, 400.0);
/// Its least size.
pub const MIN_SIZE: [Unit; 2] = [600.0, 300.0];
/// Its preference-window id.
pub const PREF_WINDOW: super::layout::WindowKey = super::layout::WindowKey(0x4d);

/// The pages' tabs: "Players", "Heroes", "Henchmen".
const PAGES: [u32; 3] = [0xcbac, 0xcbab, 0xcbaa];
/// The Players page.
pub const PAGE_PLAYERS: usize = 0;
/// The Heroes page.
pub const PAGE_HEROES: usize = 1;
/// The Henchmen page.
pub const PAGE_HENCHMEN: usize = 2;
/// The tab strip's inset from the page's left.
const TAB_STRIP_X: Unit = 8.0;
/// A tab's height.
const TAB_HEIGHT: Unit = 26.0;
/// How far a page reaches up into its tabs.
const PAGE_OVERLAP: Unit = 2.0;
/// A tab's width until its label lands.
const TAB_FALLBACK_W: Unit = 90.0;

/// "Seek Party".
const SEEK_TEXT: u32 = 0xd185;
/// The description's prompt, "(Enter description)".
const DESCRIBE_PROMPT: u32 = 0xdfe4;
/// The purposes in the window's order: the search mode and its text
/// ("Mission", "Quest", "Hunting", "Guild", "Trade"). The first is the
/// default.
pub const PURPOSES: [(u8, u32); 5] = [
    (1, 0xe1b8),
    (2, 0xe1b9),
    (0, 0xe1b6),
    (4, 0xe1e9),
    (3, 0xe1ba),
];
/// The description's limit, its terminator counted.
const DESCRIBE_UNITS: u32 = 32;
/// "Show districts for other languages".
const LANGUAGES_TEXT: u32 = 0xe1e5;
/// The purposes' list and the description, together; the invite row at most.
const DESCRIBE_W: Unit = 400.0;

/// "Whisper".
const WHISPER_TEXT: u32 = 0x9bf6;
/// "Report".
const REPORT_TEXT: u32 = super::report_window::REPORT_TEXT;
/// "Close".
const CLOSE_TEXT: u32 = 0x28;
/// The buttons that send, from "Close" to the left: what each asks, its text
/// ("Kick", "Add Henchman", "Add Hero", "Join", "Uninvite", "Reject",
/// "Accept") and its frame code.
const PRESSES: [(PartyListNotify, u32, u32); 7] = [
    (PartyListNotify::PressMember(MemberPress::Kick), 0x4b9, 6),
    (PartyListNotify::PressMember(MemberPress::Add), 0xe1a5, 2),
    (PartyListNotify::PressMember(MemberPress::Add), 0xe1a8, 1),
    (PartyListNotify::Press(PlayerPress::Join), 0x4ba, 5),
    (PartyListNotify::Press(PlayerPress::Uninvite), 0x4bb, 7),
    (PartyListNotify::Press(PlayerPress::Reject), 0x4c4, 3),
    (PartyListNotify::Press(PlayerPress::Accept), 0x4c3, 0),
];

/// The states of `b` in [`PRESSES`]' order.
const fn press_states(b: &Buttons) -> [ButtonState; 7] {
    [
        b.kick,
        b.add_henchman,
        b.add_hero,
        b.join,
        b.uninvite,
        b.reject,
        b.accept,
    ]
}

/// "(Added)", at the right of a hero or henchman in the party.
const ADDED_TEXT: u32 = 0xe1a0;
/// Between a name and "(Added)".
const ADDED_GAP: Unit = 4.0;
/// A bottom button's least width.
const BUTTON_MIN_W: Unit = 100.0;

/// The column labels: "Party Leader", "Size", "District", "Description".
const COLUMN_TEXTS: [u32; 4] = [0xba96, 0xba97, 0xba98, 0xba99];
/// The column labels' text style.
const COLUMN_STYLE: u32 = 3;
/// The columns' widths; the last takes the rest.
const COLUMN_W: [Unit; 3] = [200.0, 50.0, 60.0];
/// Between two columns.
const COLUMN_GAP: Unit = 2.0;
/// The first column's left: the row's insets, the icon and a gap.
const COLUMN_X: Unit = ROW_SIDE + ICON_SIZE[0] + COLUMN_GAP;
/// The columns whose texts are centred, the others at their left.
const CENTRED: [bool; 4] = [false, true, true, false];

/// A row's height.
pub const ROW_H: Unit = 24.0;
/// The selection bar's inset from the row's top and bottom.
const ROW_INSET: Unit = 2.0;
/// The texts' inset from the row's sides.
const ROW_SIDE: Unit = 4.0;
/// The selection bar's art reaches this far past its rect.
const SELECTION_GROW: Unit = 2.0;
/// An invitation icon's size.
const ICON_SIZE: [Unit; 2] = [32.0, 16.0];
/// The invitation icons: received, sent, both.
const ICONS: ImageList = ImageList {
    file: 265_576,
    cell: [32, 16],
    sheet: [128, 16],
};
/// A row's colours: the player's own listing or a member of the party, then
/// the others.
const COLOURS: [[u8; 4]; 2] = [[0xa0, 0xa0, 0xa0, 0xff], [0xf0, 0xf0, 0xf0, 0xff]];
/// The same while the row is selected.
const COLOURS_SELECTED: [[u8; 4]; 2] = [[0xb4, 0xb4, 0xb4, 0xff], [0xff, 0xea, 0xb8, 0xff]];
/// Room for the view's scroll bar.
const SCROLL_ROOM: Unit =
    super::widgets::scroll_bar::BAR_WIDTH + super::widgets::scroll_bar::CONTENT_GAP;

/// One listing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListingView {
    /// The listing's id, given back by its notify.
    pub id: u16,
    /// It is the player's own.
    pub own: bool,
    /// The invitation icon's cell: 0 received, 1 sent, 2 both.
    pub icon: Option<u32>,
    /// The leader, size, district and description texts.
    pub columns: [Option<StringKey>; 4],
}

/// One purpose's group, in the window's order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GroupView {
    /// The purpose, given back by its notify.
    pub mode: u8,
    /// Its header's text.
    pub header: StringKey,
    /// Its rows are shown.
    pub open: bool,
    /// Its rows; with none the group is hidden.
    pub rows: Vec<ListingView>,
}

/// One hero or henchman.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemberView {
    /// The hero, or the henchman's agent; given back by its notify.
    pub id: u32,
    /// Its tag and name.
    pub name: Option<StringKey>,
    /// It is in the party.
    pub added: bool,
}

/// What the window shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PartyListView {
    /// The shown page ([`PAGE_PLAYERS`] …).
    pub page: usize,
    /// The pages that can be picked.
    pub enabled: [bool; 3],
    /// The help line.
    pub help: Option<StringKey>,
    /// The Players page's groups.
    pub groups: Vec<GroupView>,
    /// The selected listing.
    pub selected: Option<u16>,
    /// The shown page's heroes or henchmen; none on the Players page.
    pub members: Vec<MemberView>,
    /// The selected one of them.
    pub member: Option<u32>,
    /// The bottom row's buttons.
    pub buttons: Buttons,
    /// The "Seek Party" box, the purposes and the description are shown.
    pub seek: bool,
    /// The invite row can be used: the name typed, and "+" pressed.
    pub invite: bool,
    /// The box for the other languages' listings and whether it is ticked;
    /// `None`: not shown.
    pub languages: Option<bool>,
}

/// What a notify asks of the host.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PartyListNotify {
    /// The close box or "Close".
    Closed,
    /// A page's tab.
    Page(usize),
    /// A group's header.
    Toggle(u8),
    /// A listing was pressed.
    Select(u16),
    /// A listing was pressed twice.
    Act(u16),
    /// "Whisper".
    Whisper,
    /// "Report".
    Report,
    /// A button of the Players page that sends.
    Press(PlayerPress),
    /// A hero or henchman was pressed.
    SelectMember(u32),
    /// A hero or henchman was pressed twice.
    ActMember(u32),
    /// A button of their pages.
    PressMember(MemberPress),
    /// Enter in the description.
    Describe,
    /// "Seek Party" was ticked or unticked.
    Seek(bool),
    /// Another purpose was picked.
    Purpose,
    /// "+" or Enter in the invite row.
    Invite,
    /// The other languages' listings were ticked or unticked.
    Languages(bool),
    /// The window's own: its list of purposes opened or closed.
    Taken,
}

/// What the seek row holds: the purpose (a search mode) and the description,
/// wire units.
#[derive(Clone, PartialEq, Eq)]
pub struct SeekText {
    /// The purpose.
    pub mode: u8,
    /// The description.
    pub text: Vec<u16>,
}

/// The text is the player's: its length only.
impl std::fmt::Debug for SeekText {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "SeekText({}, [{} units])", self.mode, self.text.len())
    }
}

/// Column `i`'s rect in a row `width` wide, `h` high.
fn column(i: usize, width: Unit, h: Unit) -> Rect {
    let x = COLUMN_W
        .iter()
        .take(i)
        .fold(COLUMN_X, |x, w| x + w + COLUMN_GAP);
    let rest = (width - ROW_SIDE - x).max(0.0);
    let w = COLUMN_W.get(i).map_or(rest, |w| w.min(rest));
    Rect::new(x, 0.0, w, h)
}

/// Column `i`'s layout flags.
fn column_flags(i: usize) -> LayoutFlags {
    let centred = CENTRED.get(i).copied().unwrap_or(false);
    let across = if centred { LayoutFlags::H_CENTRE } else { 0 };
    LayoutFlags(across | LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP)
}

/// The selection bar of a row at `view`, or its highlight.
fn draw_bar(
    selected: bool,
    lit: bool,
    view: &FrameView<'_>,
    out: &mut DrawList,
    res: &mut Resources,
) {
    let Some(art) = selection_art(selected, lit) else {
        return;
    };
    let (r, g) = (view.rect, SELECTION_GROW);
    let bar = Rect::new(
        r.x - g,
        r.y + ROW_INSET - g,
        r.w + 2.0 * g,
        r.h - 2.0 * ROW_INSET + 2.0 * g,
    );
    skin::nine_slice(out, res, art, bar, view.scale, [0xff; 4], Blend::Alpha);
}

/// A row's press, and the second press of a double click after it.
const fn row_press(view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
    if matches!(ev, FrameEvent::Press(_)) {
        Some(Notify::Activated(view.id))
    } else {
        None
    }
}

/// As [`row_press`].
fn row_double(view: &FrameView<'_>, ev: ButtonEvent) -> Option<Notify> {
    let twice = ev.button == MouseButton::Primary && ev.pressed && ev.double;
    twice.then_some(Notify::Selected {
        id: view.id,
        index: 0,
    })
}

/// A hero's or henchman's row.
#[derive(Debug)]
struct MemberRow {
    name: Option<LabelText>,
    added: Option<LabelText>,
    selected: bool,
}

impl MemberRow {
    /// Shows `member`; a changed name holds until its new one lands.
    fn set(&mut self, member: &MemberView, selected: bool) {
        match (self.name.as_mut(), member.name) {
            (Some(text), Some(key)) => text.set_client(key),
            (_, key) => self.name = key.map(|k| LabelText::Client(TextSlot::new(k))),
        }
        if member.added != self.added.is_some() {
            self.added = member.added.then(|| LabelText::client(ADDED_TEXT));
        }
        self.selected = selected;
    }
}

impl Control for MemberRow {
    fn kind(&self) -> &'static str {
        "party_list_member"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        draw_bar(self.selected, view.hovered, view, out, res);
        let r = view.rect;
        let [inside, other] = if self.selected {
            COLOURS_SELECTED
        } else {
            COLOURS
        };
        let mut cell = Rect::new(r.x + ROW_SIDE, r.y, (r.w - 2.0 * ROW_SIDE).max(0.0), r.h);
        let mut text = |label: &LabelText, colour, rect, across: u32, res: &mut Resources| {
            let Some((now, generation)) = label.resolve(res) else {
                return;
            };
            let slots = now.slots();
            let req = TextRequest {
                text: now.rich(),
                rect,
                style: u32::MAX,
                extra_effects: 0,
                colour: Some(colour),
                flags: LayoutFlags(across | LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP),
                hovered_anchor: None,
                slots: &slots,
                frame: view.id,
                generation,
            };
            let _ = text::client_text(out, res, &req, view, rect);
        };
        if let Some(added) = &self.added {
            text(added, inside, cell, LayoutFlags::RIGHT, res);
            let one_line = Measure::line(u32::MAX);
            let width = label_size(res, view.scale, added, &[], one_line).map_or(0.0, |s| s[0]);
            cell.w = (cell.w - width - ADDED_GAP).max(0.0);
        }
        if let Some(name) = &self.name {
            let colour = if self.added.is_some() { inside } else { other };
            text(name, colour, cell, 0, res);
        }
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        row_press(view, ev)
    }

    fn button(&mut self, view: &FrameView<'_>, ev: ButtonEvent) -> Option<Notify> {
        row_double(view, ev)
    }
}

/// One line of texts over the columns: a listing's row, or the labels.
#[derive(Debug)]
struct Columns {
    texts: [Option<LabelText>; 4],
    style: u32,
    colour: Option<[u8; 4]>,
    icon: Option<u32>,
    /// The selection bar.
    selected: bool,
    /// A press activates it.
    clickable: bool,
}

impl Columns {
    /// The column labels.
    fn labels() -> Self {
        Self {
            texts: COLUMN_TEXTS.map(|id| Some(LabelText::client(id))),
            style: COLUMN_STYLE,
            colour: None,
            icon: None,
            selected: false,
            clickable: false,
        }
    }

    /// An empty listing row.
    fn row() -> Self {
        Self {
            texts: [None, None, None, None],
            style: u32::MAX,
            colour: None,
            icon: None,
            selected: false,
            clickable: true,
        }
    }

    /// Shows `listing`; a changed text holds until its new one lands.
    fn set(&mut self, listing: &ListingView, selected: bool) {
        for (text, key) in self.texts.iter_mut().zip(listing.columns) {
            match (text.as_mut(), key) {
                (Some(text), Some(key)) => text.set_client(key),
                (_, key) => *text = key.map(|k| LabelText::Client(TextSlot::new(k))),
            }
        }
        let [own, other] = if selected { COLOURS_SELECTED } else { COLOURS };
        self.colour = Some(if listing.own { own } else { other });
        self.icon = listing.icon;
        self.selected = selected;
    }
}

impl Control for Columns {
    fn kind(&self) -> &'static str {
        "party_list_row"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let r = view.rect;
        let lit = self.clickable && view.hovered;
        draw_bar(self.selected, lit, view, out, res);
        if let Some(cell) = self.icon {
            let [w, h] = ICON_SIZE;
            let at = Rect::new(r.x + ROW_SIDE, r.y + (r.h - h) * 0.5, w, h);
            ICONS.draw(cell, at, view, out, res);
        }
        for (i, label) in self.texts.iter().enumerate() {
            let Some((now, generation)) = label.as_ref().and_then(|l| l.resolve(res)) else {
                continue;
            };
            let cell = column(i, r.w, r.h).translate([r.x, r.y]);
            let slots = now.slots();
            let req = TextRequest {
                text: now.rich(),
                rect: cell,
                style: self.style,
                extra_effects: 0,
                colour: self.colour,
                flags: column_flags(i),
                hovered_anchor: None,
                slots: &slots,
                frame: view.id,
                generation,
            };
            let _ = text::client_text(out, res, &req, view, cell);
        }
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        row_press(view, ev).filter(|_| self.clickable)
    }

    /// The second press of a double click, after its [`FrameEvent::Press`].
    fn button(&mut self, view: &FrameView<'_>, ev: ButtonEvent) -> Option<Notify> {
        row_double(view, ev).filter(|_| self.clickable)
    }
}

/// The open window.
#[derive(Debug)]
pub struct PartyListWindow {
    /// The window.
    pub window: FrameId,
    help: FrameId,
    /// "Seek Party".
    seek: FrameId,
    /// The purposes' list and the description, and the frame around them.
    purpose: FrameId,
    describe: FrameId,
    describe_row: FrameId,
    /// The invite row: "+" and the name.
    invite: FrameId,
    invite_name: FrameId,
    /// "Show districts for other languages".
    languages: FrameId,
    whisper: FrameId,
    report: FrameId,
    /// The buttons that send, in [`PRESSES`]' order.
    presses: [FrameId; 7],
    /// "Close" (none on the mobile menu).
    pub close: FrameId,
    pages: FrameId,
    tabs: [FrameId; 3],
    /// Each page's panel, and the frame inside its border.
    items: [FrameId; 3],
    bodies: [FrameId; 3],
    labels: FrameId,
    rule: FrameId,
    /// The box around each page's list.
    boxes: [FrameId; 3],
    list: FrameId,
    /// The groups' headers, in the view's order.
    headers: Vec<FrameId>,
    /// The rows, by listing.
    rows: BTreeMap<u16, FrameId>,
    /// The Heroes and the Henchmen page's lists.
    member_lists: [FrameId; 2],
    /// The shown page's heroes or henchmen, by page and id.
    members: BTreeMap<(usize, u32), FrameId>,
    view: PartyListView,
}

/// A frame of `control` under `parent`, at the origin until laid out.
fn child(tree: &mut Tree, parent: FrameId, control: Box<dyn Control>) -> FrameId {
    tree.add(parent, FrameSpec::new(Rect::default(), control))
}

/// A bottom button.
fn push_button(tree: &mut Tree, parent: FrameId, text: u32) -> FrameId {
    let button = Button::new(
        LabelText::client(text),
        TextSource::Authored(text),
        ButtonSkin::Standard,
    );
    child(tree, parent, Box::new(button))
}

impl PartyListWindow {
    /// Opens it, empty until [`Self::set`].
    #[allow(
        clippy::too_many_lines,
        reason = "one block per child, in the create's order"
    )]
    pub fn open(tree: &mut Tree) -> Self {
        let root = tree.root();
        let screen = tree.scale().screen;
        let mut rect = super::layout::dialog_default(
            DEFAULT_RECT,
            0,
            super::layout::DIALOG_DESIGN,
            screen,
            [DEFAULT_RECT.w, DEFAULT_RECT.h.min(screen[1])],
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
            super::window_styles::WindowKind::Dialog(CHILD_CODE),
            MIN_SIZE,
        ));
        let window = tree.add(root, spec);
        tree.set_identity(window, Some(CHILD_CODE), Some(FRAME_NAME));
        tree.anchor_window(window, PREF_WINDOW, 0);
        let help = Label::new(
            LabelText::Client(TextSlot::new(StringKey::Id(0))),
            TextSource::Runtime,
            u32::MAX,
            0,
            LayoutFlags(0),
        );
        let help = child(tree, window, Box::new(help));
        tree.set_mouse_enabled(help, false);
        tree.set_visible(help, false);
        let seek = CheckBox::new(
            LabelText::client(SEEK_TEXT),
            TextSource::Authored(SEEK_TEXT),
            false,
        );
        let seek = child(tree, window, Box::new(seek));
        let describe_row = child(tree, window, Box::new(PageClient));
        tree.set_mouse_enabled(describe_row, false);
        let purposes = PURPOSES.map(|(_, text)| LabelText::client(text)).to_vec();
        let purpose = DropList::new(purposes, TextSource::Authored(PURPOSES[0].1), 0);
        let purpose = child(tree, describe_row, Box::new(purpose));
        let mut text = EditBox::new();
        text.set_max_char_count(DESCRIBE_UNITS);
        text.set_submit_on_enter(true);
        text.set_prompt(Some(StringKey::Id(DESCRIBE_PROMPT)));
        let describe = child(tree, describe_row, Box::new(text));
        let invite = child(tree, window, Box::new(InviteButton::default()));
        let invite_name = child(tree, window, Box::new(party::invite_edit()));
        let languages = CheckBox::new(
            LabelText::client(LANGUAGES_TEXT),
            TextSource::Authored(LANGUAGES_TEXT),
            false,
        );
        let languages = child(tree, window, Box::new(languages));
        let whisper = push_button(tree, window, WHISPER_TEXT);
        let report = push_button(tree, window, REPORT_TEXT);
        let presses = PRESSES.map(|(_, text, code)| {
            let button = push_button(tree, window, text);
            tree.set_identity(button, Some(code), None);
            button
        });
        let close = push_button(tree, window, CLOSE_TEXT);
        let pages = child(tree, window, Box::new(PageClient));
        tree.set_mouse_enabled(pages, false);
        let tabs = PAGES.map(|id| {
            let tab = Tab::new(LabelText::client(id), TextSource::Authored(id), false);
            child(tree, pages, Box::new(tab))
        });
        let items = PAGES.map(|_| {
            let item = child(tree, pages, Box::new(PageItem));
            tree.set_mouse_enabled(item, false);
            item
        });
        let bodies = items.map(|item| {
            let body = child(tree, item, Box::new(PageClient));
            tree.set_mouse_enabled(body, false);
            body
        });
        let players = bodies[PAGE_PLAYERS];
        let labels = child(tree, players, Box::new(Columns::labels()));
        tree.set_mouse_enabled(labels, false);
        let rule = child(tree, players, Box::new(Gap));
        tree.set_mouse_enabled(rule, false);
        let boxes = bodies.map(|body| {
            let frame = child(tree, body, Box::new(BorderBox));
            tree.set_mouse_enabled(frame, false);
            frame
        });
        let [list, heroes, henchmen] =
            boxes.map(|frame| child(tree, frame, Box::new(ScrollView::new(0.0))));
        for (frame, code) in [
            (whisper, 8),
            (report, 9),
            (close, 4),
            (languages, 10),
            (seek, 11),
            (describe_row, 12),
            (pages, 14),
            (help, 15),
        ] {
            tree.set_identity(frame, Some(code), None);
        }
        tree.raise_top_level(window);
        Self {
            window,
            help,
            seek,
            purpose,
            describe,
            describe_row,
            invite,
            invite_name,
            languages,
            whisper,
            report,
            presses,
            close,
            pages,
            tabs,
            items,
            bodies,
            labels,
            rule,
            boxes,
            list,
            headers: Vec::new(),
            rows: BTreeMap::new(),
            member_lists: [heroes, henchmen],
            members: BTreeMap::new(),
            view: PartyListView::default(),
        }
    }

    /// The toggle's key name after the caption.
    pub fn set_hotkey(&self, tree: &mut Tree, key: Option<LabelText>) {
        if let Some(w) = tree.control_mut::<Window>(self.window) {
            w.set_title_hotkey(key);
        }
    }

    /// What the seek row holds.
    pub fn seek_text(&self, tree: &mut Tree) -> SeekText {
        let picked = tree
            .control_mut::<DropList>(self.purpose)
            .map_or(0, |list| list.selected());
        SeekText {
            mode: PURPOSES.get(picked).map_or(PURPOSES[0].0, |p| p.0),
            text: tree
                .control_mut::<EditBox>(self.describe)
                .map_or_default(|e| e.typed_units().to_vec()),
        }
    }

    /// Puts `text` in the seek row; tells no one.
    pub fn set_seek_text(&self, tree: &mut Tree, text: &SeekText) {
        if let Some(list) = tree.control_mut::<DropList>(self.purpose)
            && let Some(i) = PURPOSES.iter().position(|p| p.0 == text.mode)
        {
            list.set_selected(i);
        }
        if let Some(e) = tree.control_mut::<EditBox>(self.describe) {
            e.set_text(&text.text);
        }
    }

    /// The name in the invite row. It is a player's: it goes nowhere but the
    /// caller. It stays, as in the party window.
    pub fn invite_name(&self, tree: &mut Tree) -> Vec<u16> {
        tree.control_mut::<EditBox>(self.invite_name)
            .map_or_default(|e| e.typed_units().to_vec())
    }

    /// Puts `name` in the invite row (tests).
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_invite_name(&self, tree: &mut Tree, name: &[u16]) {
        if let Some(e) = tree.control_mut::<EditBox>(self.invite_name) {
            e.set_text(name);
        }
    }

    /// Ticks or unticks "Seek Party"; tells no one.
    pub fn set_seeking(&self, tree: &mut Tree, on: bool) {
        if let Some(check) = tree.control_mut::<CheckBox>(self.seek) {
            check.set_checked(on);
        }
    }

    /// Shows `view`; [`Self::layout`] places it.
    pub fn set(&mut self, tree: &mut Tree, view: PartyListView) {
        if let Some(key) = view.help
            && let Some(label) = tree.control_mut::<Label>(self.help)
        {
            label.set_key(key);
        }
        tree.set_visible(self.help, view.help.is_some());
        for (i, &tab) in self.tabs.iter().enumerate() {
            let active = i == view.page;
            if let Some(t) = tree.control_mut::<Tab>(tab) {
                t.set_checked(active);
            }
            tree.set_enabled(tab, view.enabled.get(i).copied().unwrap_or(false));
            tree.set_layer(tab, page_tab_layer(active));
            if let Some(&item) = self.items.get(i) {
                tree.set_visible(item, active);
            }
        }
        for frame in [self.seek, self.describe_row] {
            tree.set_visible(frame, view.seek);
        }
        tree.set_enabled(self.invite_name, view.invite);
        tree.set_visible(self.languages, view.languages.is_some());
        if let Some(check) = tree.control_mut::<CheckBox>(self.languages) {
            check.set_checked(view.languages == Some(true));
        }
        let sends = self.presses.into_iter().zip(press_states(&view.buttons));
        let left = [
            (self.whisper, view.buttons.whisper),
            (self.report, view.buttons.report),
        ];
        for (button, state) in sends.chain(left) {
            tree.set_visible(button, state != ButtonState::Hidden);
            tree.set_enabled(button, state == ButtonState::Enabled);
        }
        // A listing keeps its row, also when it changes its group.
        let mut old = std::mem::take(&mut self.rows);
        for listing in view.groups.iter().flat_map(|g| &g.rows) {
            let row = old
                .remove(&listing.id)
                .unwrap_or_else(|| child(tree, self.list, Box::new(Columns::row())));
            if let Some(c) = tree.control_mut::<Columns>(row) {
                c.set(listing, view.selected == Some(listing.id));
            }
            self.rows.insert(listing.id, row);
        }
        for row in old.into_values() {
            tree.remove(row);
        }
        while self.headers.len() > view.groups.len() {
            if let Some(header) = self.headers.pop() {
                tree.remove(header);
            }
        }
        for (i, group) in view.groups.iter().enumerate() {
            if let Some(h) = self
                .headers
                .get(i)
                .and_then(|&id| tree.control_mut::<GroupHeader>(id))
            {
                h.name.set_client(group.header);
                h.open = group.open;
            } else {
                let header = GroupHeader {
                    name: LabelText::Client(TextSlot::new(group.header)),
                    open: group.open,
                    fixed: false,
                };
                self.headers.push(child(tree, self.list, Box::new(header)));
            }
        }
        self.set_members(tree, &view);
        self.view = view;
    }

    /// `view`'s heroes or henchmen as rows of its page; a member keeps its
    /// row.
    fn set_members(&mut self, tree: &mut Tree, view: &PartyListView) {
        let mut old = std::mem::take(&mut self.members);
        if let Some(list) = self.member_list(view.page) {
            for member in &view.members {
                let key = (view.page, member.id);
                let row = old.remove(&key).unwrap_or_else(|| {
                    let empty = MemberRow {
                        name: None,
                        added: None,
                        selected: false,
                    };
                    child(tree, list, Box::new(empty))
                });
                if let Some(r) = tree.control_mut::<MemberRow>(row) {
                    r.set(member, view.member == Some(member.id));
                }
                self.members.insert(key, row);
            }
        }
        for row in old.into_values() {
            tree.remove(row);
        }
    }

    /// The list on `page`, `None` for the Players page.
    fn member_list(&self, page: usize) -> Option<FrameId> {
        let at = page.checked_sub(PAGE_HEROES)?;
        self.member_lists.get(at).copied()
    }

    /// Opens the list of purposes, as a press on it does.
    pub fn open_purposes(&self, tree: &mut Tree) {
        if tree.popup_of(self.purpose).is_none() {
            drop_list::route(tree, Notify::Activated(self.purpose));
        }
    }

    /// Places every frame for the window's current size; each frame, as the
    /// texts it measures land late.
    pub fn layout(&self, tree: &mut Tree, res: &mut Resources) {
        let Some(frame) = tree.rect(self.window) else {
            return;
        };
        let scale = *tree.scale();
        // The window's own border, or the mobile menu's frame it wears there.
        let [left, top, right, bottom] = tree.content_inset(self.window);
        let w = (frame.w - left - right).max(0.0);
        let h = (frame.h - top - bottom).max(0.0);

        let line = text_height(u32::MAX, &scale);
        let help_h = tree
            .control_mut::<Label>(self.help)
            .and_then(|l| {
                let wrapped = Measure::wrapped(u32::MAX, w);
                label_size(res, &scale, Label::text(l), &[], wrapped)
            })
            .map_or(line, |size| size[1]);
        tree.set_rect(self.help, Rect::new(left, top, w, help_h));
        let mut above = help_h + line;
        if self.view.seek {
            above += self.layout_seek(tree, res, Rect::new(left, top + above, w, 0.0));
        }
        let rows = RowHeights::at(&scale);
        let invite = Rect::new(left, top + above, w.min(DESCRIBE_W), rows.invite());
        let [button, name] = party::invite_rects(invite, invite.y, rows);
        tree.set_rect(self.invite, button);
        tree.set_rect(self.invite_name, name);
        // "+" needs a name: this window has no target of its own.
        let typed = !self.invite_name(tree).is_empty();
        tree.set_enabled(self.invite, self.view.invite && typed);
        above += invite.h;
        if self.view.languages.is_some() {
            let check_h = check_box::CHECK_SIZE.max(line);
            let check_w = check_width(tree, res, self.languages).min(w);
            let check = Rect::new(left, top + above, check_w, check_h);
            tree.set_rect(self.languages, check);
            above += check_h;
        }
        let above = (above + line).min(h);

        let button_h = button::native_height(&scale);
        let button_y = top + h - button_h;
        let mut x = left;
        for button in [self.whisper, self.report] {
            if tree.visible(button) {
                let button_w = button_width(tree, res, button);
                tree.set_rect(button, Rect::new(x, button_y, button_w, button_h));
                x += button_w;
            }
        }
        // The mobile menu's window has no "Close": its close box closes it.
        let mobile = tree.is_mobile();
        tree.set_visible(self.close, !mobile);
        let close_w = if mobile {
            0.0
        } else {
            button_width(tree, res, self.close)
        };
        let mut x = left + w - close_w;
        tree.set_rect(self.close, Rect::new(x, button_y, close_w, button_h));
        for &button in &self.presses {
            if tree.visible(button) {
                let button_w = button_width(tree, res, button);
                x -= button_w;
                tree.set_rect(button, Rect::new(x, button_y, button_w, button_h));
            }
        }

        let pages = Rect::new(left, top + above, w, (h - above - button_h).max(0.0));
        tree.set_rect(self.pages, pages);
        let mut x = TAB_STRIP_X;
        for &tab in &self.tabs {
            let native = tree
                .control_mut::<Tab>(tab)
                .and_then(|t| t.native_width(res, &scale, tab));
            let tab_w = native.unwrap_or(TAB_FALLBACK_W).max(2.0 * TAB_SIDE);
            tree.set_rect(tab, Rect::new(x, 0.0, tab_w, TAB_HEIGHT.min(pages.h)));
            x += tab_w;
        }
        let item_y = TAB_HEIGHT - PAGE_OVERLAP;
        let item = Rect::new(0.0, item_y, w, (pages.h - item_y).max(0.0));
        let body = page_item_client(item.w, item.h);
        for (&panel, &inside) in self.items.iter().zip(&self.bodies) {
            tree.set_rect(panel, item);
            tree.set_rect(inside, body);
        }
        for &frame in &self.boxes {
            tree.set_rect(frame, Rect::new(0.0, 0.0, body.w, body.h));
        }
        self.layout_players(tree, [body.w, body.h]);
        self.layout_members(tree, [body.w, body.h]);
    }

    /// Places the shown page's heroes or henchmen in its body of `size`; the
    /// rows are narrower only beside a scroll bar.
    fn layout_members(&self, tree: &mut Tree, [w, h]: [Unit; 2]) {
        let Some(list) = self.member_list(self.view.page) else {
            return;
        };
        let [left, top, right, bottom] = BOX_BORDER;
        let list_w = (w - left - right).max(0.0);
        let list_h = (h - top - bottom).max(0.0);
        tree.set_rect(list, Rect::new(left, top, list_w, list_h));
        let rows = || {
            let members = self.view.members.iter();
            members.filter_map(|m| self.members.get(&(self.view.page, m.id)))
        };
        let height = rows().fold(0.0, |y, _| y + ROW_H);
        let bar = if height > list_h { SCROLL_ROOM } else { 0.0 };
        let width = (list_w - bar).max(0.0);
        let mut y = 0.0;
        for &row in rows() {
            tree.set_rect(row, Rect::new(0.0, y, width, ROW_H));
            y += ROW_H;
        }
        if let Some(v) = tree.control_mut::<ScrollView>(list) {
            v.set_content_height(height);
        }
    }

    /// Places the seek row at the top of `at`; its height.
    fn layout_seek(&self, tree: &mut Tree, res: &mut Resources, at: Rect) -> Unit {
        let scale = *tree.scale();
        let one_line = Measure::line(u32::MAX);
        let widest = PURPOSES
            .iter()
            .filter_map(|p| label_size(res, &scale, &LabelText::client(p.1), &[], one_line))
            .fold(0.0, |w: Unit, size| w.max(size[0]));
        let line = text_height(u32::MAX, &scale);
        let [list_w, list_h] = drop_list::drop_list_native(widest, line);
        let edit_h = edit_box::native_height(&scale);
        let row_h = list_h.max(edit_h);
        let h = row_h.max(check_box::CHECK_SIZE).max(line);
        let row_w = DESCRIBE_W.min(at.w);
        let row = Rect::new(at.right() - row_w, at.y + (h - row_h) * 0.5, row_w, row_h);
        tree.set_rect(self.describe_row, row);
        let list = Rect::new(0.0, (row_h - list_h) * 0.5, list_w.min(row_w), list_h);
        tree.set_rect(self.purpose, list);
        let rest = (row_w - list.w).max(0.0);
        let edit = Rect::new(list.w, (row_h - edit_h) * 0.5, rest, edit_h);
        tree.set_rect(self.describe, edit);
        let check_w = check_width(tree, res, self.seek);
        let room = (at.w - row_w).max(0.0);
        tree.set_rect(self.seek, Rect::new(at.x, at.y, check_w.min(room), h));
        h
    }

    /// Places the Players page in its body of `size`.
    fn layout_players(&self, tree: &mut Tree, [w, h]: [Unit; 2]) {
        let [left, top, right, bottom] = BOX_BORDER;
        let list_w = (w - left - right).max(0.0);
        let width = (list_w - SCROLL_ROOM).max(0.0);
        let labels_h = text_height(COLUMN_STYLE, tree.scale());
        let rule_h = GAP_MARGINS[0] + GAP_LINE + GAP_MARGINS[1];
        tree.set_rect(self.labels, Rect::new(left, 0.0, width, labels_h));
        tree.set_rect(self.rule, Rect::new(0.0, labels_h, w, rule_h));
        let box_y = labels_h + rule_h;
        let box_h = (h - box_y).max(0.0);
        tree.set_rect(self.boxes[PAGE_PLAYERS], Rect::new(0.0, box_y, w, box_h));
        let list_h = (box_h - top - bottom).max(0.0);
        tree.set_rect(self.list, Rect::new(left, top, list_w, list_h));
        let mut y = 0.0;
        for (&header, group) in self.headers.iter().zip(&self.view.groups) {
            let shown = !group.rows.is_empty();
            tree.set_visible(header, shown);
            if shown {
                tree.set_rect(header, Rect::new(0.0, y, width, header_h(tree)));
                y += header_h(tree);
            }
            for listing in &group.rows {
                let Some(&row) = self.rows.get(&listing.id) else {
                    continue;
                };
                tree.set_visible(row, group.open);
                if group.open {
                    tree.set_rect(row, Rect::new(0.0, y, width, ROW_H));
                    y += ROW_H;
                }
            }
        }
        if let Some(v) = tree.control_mut::<ScrollView>(self.list) {
            v.set_content_height(y);
        }
    }

    /// What `n` asks; `None` when it is not this window's.
    pub fn notify(&self, tree: &mut Tree, n: Notify) -> Option<PartyListNotify> {
        if let Notify::Activated(id) | Notify::Selected { id, .. } = n
            && (id == self.purpose
                || tree
                    .control_mut::<DropListPopup>(id)
                    .is_some_and(|list| list.owner() == self.purpose))
        {
            return Some(match drop_list::route(tree, n) {
                Some(_) => PartyListNotify::Purpose,
                None => PartyListNotify::Taken,
            });
        }
        match n {
            Notify::CheckedOn(id) if id == self.seek => Some(PartyListNotify::Seek(true)),
            Notify::CheckedOff(id) if id == self.seek => Some(PartyListNotify::Seek(false)),
            Notify::CheckedOn(id) if id == self.languages => Some(PartyListNotify::Languages(true)),
            Notify::CheckedOff(id) if id == self.languages => {
                Some(PartyListNotify::Languages(false))
            }
            Notify::Activated(id) if id == self.invite => Some(PartyListNotify::Invite),
            Notify::Activated(id) if id == self.invite_name => {
                // Enter presses "+" and leaves the edit.
                tree.set_key_focus(None);
                Some(PartyListNotify::Invite)
            }
            Notify::Activated(id) if id == self.describe => Some(PartyListNotify::Describe),
            Notify::Selected { id, .. } => self
                .listing_of(id)
                .map(PartyListNotify::Act)
                .or_else(|| self.member_of(id).map(PartyListNotify::ActMember)),
            Notify::CloseClicked(id) if id == self.window => Some(PartyListNotify::Closed),
            Notify::CheckedOn(id) => {
                let page = self.tabs.iter().position(|&t| t == id)?;
                Some(PartyListNotify::Page(page))
            }
            Notify::Activated(id) if id == self.close => Some(PartyListNotify::Closed),
            Notify::Activated(id) if id == self.whisper => Some(PartyListNotify::Whisper),
            Notify::Activated(id) if id == self.report => Some(PartyListNotify::Report),
            Notify::Activated(id) => {
                let mut headers = self.headers.iter().zip(&self.view.groups);
                headers
                    .find(|&(&header, _)| header == id)
                    .map(|(_, group)| PartyListNotify::Toggle(group.mode))
                    .or_else(|| self.listing_of(id).map(PartyListNotify::Select))
                    .or_else(|| self.member_of(id).map(PartyListNotify::SelectMember))
                    .or_else(|| {
                        let i = self.presses.iter().position(|&button| button == id)?;
                        PRESSES.get(i).map(|p| p.0)
                    })
            }
            _ => None,
        }
    }

    /// The listing whose row is `id`.
    fn listing_of(&self, id: FrameId) -> Option<u16> {
        let (&listing, _) = self.rows.iter().find(|&(_, &row)| row == id)?;
        Some(listing)
    }

    /// The hero or henchman whose row is `id`.
    fn member_of(&self, id: FrameId) -> Option<u32> {
        let (&(_, member), _) = self.members.iter().find(|&(_, &row)| row == id)?;
        Some(member)
    }

    /// Closes it.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.window);
    }
}

/// A check box's width with its label.
fn check_width(tree: &mut Tree, res: &mut Resources, id: FrameId) -> Unit {
    let scale = *tree.scale();
    let label = tree
        .control_mut::<CheckBox>(id)
        .and_then(|c| label_size(res, &scale, c.label(), &[], Measure::line(u32::MAX)))
        .map_or(0.0, |size| size[0]);
    check_box::CHECK_SIZE + check_box::CHECK_GAP + label
}

/// A bottom button's width.
fn button_width(tree: &mut Tree, res: &mut Resources, id: FrameId) -> Unit {
    let scale = *tree.scale();
    tree.control_mut::<Button>(id)
        .and_then(|b| label_size(res, &scale, b.label(), &[], Measure::line(u32::MAX)))
        .map_or(0.0, |label| button::native_size(label, 0, 0.0)[0])
        .max(BUTTON_MIN_W)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::GameInput;
    use crate::game::skills_window::parts::HEADER_H;
    use crate::game::test_support::{resources, tree};

    fn group(mode: u8, open: bool, ids: &[u16]) -> GroupView {
        GroupView {
            mode,
            header: StringKey::Id(900 + u32::from(mode)),
            open,
            rows: ids
                .iter()
                .map(|&id| ListingView {
                    id,
                    own: false,
                    icon: None,
                    columns: [Some(StringKey::Id(u32::from(id))), None, None, None],
                })
                .collect(),
        }
    }

    fn view(groups: Vec<GroupView>) -> PartyListView {
        PartyListView {
            enabled: [true; 3],
            groups,
            buttons: Buttons {
                whisper: ButtonState::Enabled,
                ..Buttons::default()
            },
            ..PartyListView::default()
        }
    }

    /// A shut group keeps its header and hides its rows, an empty one hides
    /// both and takes no room, and a listing that moves to another group
    /// keeps its row. **Fails if** an empty group leaves its header, a shut
    /// one its gap, or the moved row is rebuilt.
    #[test]
    fn groups_shut_hide_and_hand_rows_over() {
        let mut tree = tree([1280, 960]);
        let mut res = resources();
        let mut w = PartyListWindow::open(&mut tree);
        w.set(
            &mut tree,
            view(vec![
                group(1, true, &[5, 6]),
                group(2, true, &[]),
                group(0, true, &[7]),
            ]),
        );
        w.layout(&mut tree, &mut res);
        let y = |tree: &Tree, id| tree.rect(id).expect("placed").y;
        assert_eq!(y(&tree, w.headers[0]), 0.0);
        assert!(!tree.visible(w.headers[1]));
        assert_eq!(y(&tree, w.rows[&6]), HEADER_H + ROW_H);
        assert_eq!(y(&tree, w.headers[2]), HEADER_H + 2.0 * ROW_H);
        let moved = w.rows[&6];
        w.set(
            &mut tree,
            view(vec![
                group(1, false, &[5]),
                group(2, true, &[]),
                group(0, true, &[6]),
            ]),
        );
        w.layout(&mut tree, &mut res);
        assert!(tree.visible(w.headers[0]) && !tree.visible(w.rows[&5]));
        assert_eq!(y(&tree, w.headers[2]), HEADER_H);
        assert_eq!(w.rows[&6], moved);
        assert!(!w.rows.contains_key(&7));
    }

    /// Every control says what it asks, also the rows and headers. **Fails
    /// if** a press is given to the wrong listing or group, or "Close" does
    /// nothing.
    #[test]
    fn the_controls_notify() {
        let mut tree = tree([1280, 960]);
        let mut w = PartyListWindow::open(&mut tree);
        w.set(
            &mut tree,
            view(vec![group(1, true, &[5]), group(4, true, &[9])]),
        );
        let mut at = |id| w.notify(&mut tree, Notify::Activated(id));
        assert_eq!(at(w.rows[&9]), Some(PartyListNotify::Select(9)));
        assert_eq!(at(w.headers[1]), Some(PartyListNotify::Toggle(4)));
        assert_eq!(at(w.whisper), Some(PartyListNotify::Whisper));
        assert_eq!(at(w.report), Some(PartyListNotify::Report));
        assert_eq!(at(w.close), Some(PartyListNotify::Closed));
        assert_eq!(at(w.describe), Some(PartyListNotify::Describe));
        for (button, (press, ..)) in w.presses.into_iter().zip(PRESSES) {
            assert_eq!(at(button), Some(press));
        }
        assert_eq!(at(w.help), None);
        let twice = Notify::Selected {
            id: w.rows[&9],
            index: 0,
        };
        let twice = w.notify(&mut tree, twice);
        assert_eq!(twice, Some(PartyListNotify::Act(9)));
        let on = w.notify(&mut tree, Notify::CheckedOn(w.seek));
        assert_eq!(on, Some(PartyListNotify::Seek(true)));
        for on in [true, false] {
            let n = if on {
                Notify::CheckedOn(w.languages)
            } else {
                Notify::CheckedOff(w.languages)
            };
            let told = w.notify(&mut tree, n);
            assert_eq!(told, Some(PartyListNotify::Languages(on)));
        }
        for id in [w.invite, w.invite_name] {
            let told = w.notify(&mut tree, Notify::Activated(id));
            assert_eq!(told, Some(PartyListNotify::Invite));
        }
        let off = w.notify(&mut tree, Notify::CheckedOff(w.seek));
        assert_eq!(off, Some(PartyListNotify::Seek(false)));
        let tab = w.notify(&mut tree, Notify::CheckedOn(w.tabs[2]));
        assert_eq!(tab, Some(PartyListNotify::Page(PAGE_HENCHMEN)));
        let shut = w.notify(&mut tree, Notify::CloseClicked(w.window));
        assert_eq!(shut, Some(PartyListNotify::Closed));
    }

    /// A click in the middle of `at`: what the window asks.
    fn click(tree: &mut Tree, w: &PartyListWindow, at: Rect) -> Vec<PartyListNotify> {
        let pos = [at.x + at.w * 0.5, at.y + at.h * 0.5];
        let mut told = tree.input(GameInput::PointerMoved(pos));
        for pressed in [true, false] {
            told.extend(tree.input(GameInput::PointerButton {
                pos,
                primary: true,
                pressed,
            }));
        }
        told.into_iter().filter_map(|n| w.notify(tree, n)).collect()
    }

    /// A double click on a row selects, then acts; one press only selects.
    /// **Fails if** the second press acts without selecting, or the first
    /// acts.
    #[test]
    fn a_double_click_acts_on_the_row() {
        use PartyListNotify::{Act, Select};
        let mut tree = tree([1280, 960]);
        let mut w = PartyListWindow::open(&mut tree);
        w.set(&mut tree, view(vec![group(1, true, &[5, 6])]));
        w.layout(&mut tree, &mut resources());
        let row = tree.abs_rect(w.rows[&6]).expect("placed");
        assert_eq!(click(&mut tree, &w, row), [Select(6)]);
        assert_eq!(click(&mut tree, &w, row), [Select(6), Act(6)]);
    }

    /// Picking another purpose tells of it once; opening the list, or
    /// picking the shown one, does not. The row holds what was set. **Fails
    /// if** the list's opening counts as a pick, or a mode takes another's
    /// place.
    #[test]
    fn the_seek_row_holds_a_purpose_and_a_text() {
        let mut tree = tree([1280, 960]);
        let w = PartyListWindow::open(&mut tree);
        assert_eq!(w.seek_text(&mut tree).mode, 1, "Mission first");
        let long: Vec<u16> = (0..40).map(|i| 65 + i % 26).collect();
        for (mode, _) in PURPOSES {
            let text = long[..31].to_vec();
            w.set_seek_text(&mut tree, &SeekText { mode, text });
            let held = w.seek_text(&mut tree);
            assert!(held.mode == mode && held.text == long[..31]);
        }
        let mut w = w;
        let mut shown = view(Vec::new());
        shown.seek = true;
        w.set(&mut tree, shown);
        w.layout(&mut tree, &mut resources());
        let mut pick = |row| {
            let bar = tree.abs_rect(w.purpose).expect("placed");
            assert_eq!(click(&mut tree, &w, bar), [PartyListNotify::Taken]);
            let open = tree.popup_of(w.purpose).expect("open");
            let list = tree.abs_rect(open).expect("placed");
            click(&mut tree, &w, drop_list::row_rect(list, row))
        };
        assert_eq!(pick(4), [PartyListNotify::Taken], "the shown one");
        assert_eq!(pick(2), [PartyListNotify::Purpose]);
        assert_eq!(w.seek_text(&mut tree).mode, 0);
    }

    /// The buttons shown stand side by side up to "Close", the hidden ones
    /// take no room; the seek row moves the pages down and ends at the
    /// right. **Fails if** a hidden button leaves a gap or the pages stay.
    #[test]
    fn the_buttons_and_the_seek_row_take_their_places() {
        use ButtonState::{Disabled, Enabled};
        let mut tree = tree([1280, 960]);
        let mut res = resources();
        let mut w = PartyListWindow::open(&mut tree);
        w.set(&mut tree, view(Vec::new()));
        w.layout(&mut tree, &mut res);
        let at = |tree: &Tree, id| tree.rect(id).expect("placed");
        let pages = at(&tree, w.pages);
        assert!(!tree.visible(w.seek) && !tree.visible(w.describe_row));
        let mut shown = view(Vec::new());
        shown.seek = true;
        shown.buttons.accept = Disabled;
        shown.buttons.reject = Enabled;
        shown.buttons.report = Disabled;
        w.set(&mut tree, shown);
        w.layout(&mut tree, &mut res);
        let [kick, add_henchman, add_hero, join, uninvite, reject, accept] = w.presses;
        assert!(
            [kick, add_henchman, add_hero]
                .iter()
                .all(|&b| !tree.visible(b))
        );
        assert!(!tree.visible(join) && !tree.visible(uninvite));
        assert!(!tree.is_enabled(accept) && tree.is_enabled(reject));
        assert!(!tree.is_enabled(w.report));
        assert_eq!(at(&tree, w.report).x, at(&tree, w.whisper).right());
        assert_eq!(at(&tree, reject).right(), at(&tree, w.close).x);
        assert_eq!(at(&tree, accept).right(), at(&tree, reject).x);
        let row = at(&tree, w.describe_row);
        assert_eq!([row.right(), row.w], [pages.right(), DESCRIBE_W]);
        assert_eq!(at(&tree, w.describe).right(), DESCRIBE_W);
        let invite = at(&tree, w.invite);
        assert_eq!(invite.y, row.bottom());
        assert!(at(&tree, w.pages).y > invite.bottom());
        assert_eq!(at(&tree, w.pages).bottom(), pages.bottom());
    }

    /// The invite row stands right under the seek row, 400 wide, and under it
    /// the languages' box when it is shown; the pages follow a text height
    /// lower. "+" can be pressed only with a name and when the host allows
    /// it. **Fails if** a hidden box takes room, or "+" ignores either.
    #[test]
    fn the_invite_row_and_the_languages_take_their_places() {
        let mut tree = tree([1280, 960]);
        let mut res = resources();
        let mut w = PartyListWindow::open(&mut tree);
        let line = text_height(u32::MAX, tree.scale());
        let name: Vec<u16> = "Name".encode_utf16().collect();
        for (seek, languages) in [(false, None), (true, None), (true, Some(true))] {
            let shown = PartyListView {
                seek,
                languages,
                invite: true,
                ..view(Vec::new())
            };
            w.set(&mut tree, shown);
            w.layout(&mut tree, &mut res);
            let at = |id| tree.rect(id).expect("placed");
            let (plus, edit) = (at(w.invite), at(w.invite_name));
            assert_eq!([edit.x, edit.right()], [plus.right(), plus.x + DESCRIBE_W]);
            if seek {
                let seek = at(w.seek);
                assert_eq!(plus.y.min(edit.y), seek.y + at(w.describe_row).h);
            }
            let row = plus.bottom().max(edit.bottom());
            let above = if languages.is_some() {
                assert_eq!(at(w.languages).y, row);
                at(w.languages).bottom()
            } else {
                assert!(!tree.visible(w.languages));
                row
            };
            assert_eq!(at(w.pages).y, above + line);
        }
        for (typed, invite, usable) in [
            (&name[..], true, true),
            (&name[..], false, false),
            (&[], true, false),
        ] {
            w.set_invite_name(&mut tree, typed);
            let shown = PartyListView {
                invite,
                ..view(Vec::new())
            };
            w.set(&mut tree, shown);
            w.layout(&mut tree, &mut res);
            assert_eq!(tree.is_enabled(w.invite), usable);
            assert_eq!(tree.is_enabled(w.invite_name), invite);
            assert_eq!(w.invite_name(&mut tree), typed, "it stays");
        }
    }

    /// Each page's list is in a box over its page; the Players list is
    /// inside the box's border, the labels over its rows. **Fails if** a
    /// page has no box, or the list or the labels miss the border.
    #[test]
    fn the_lists_are_in_their_boxes() {
        let mut tree = tree([1280, 960]);
        let mut w = PartyListWindow::open(&mut tree);
        w.set(&mut tree, view(vec![group(1, true, &[5])]));
        w.layout(&mut tree, &mut resources());
        let at = |id| tree.rect(id).expect("placed");
        let [left, top, right, bottom] = BOX_BORDER;
        for (frame, body) in w.boxes.into_iter().zip(w.bodies) {
            let (frame, body) = (at(frame), at(body));
            assert_eq!([frame.x, frame.w, frame.bottom()], [0.0, body.w, body.h]);
        }
        let (frame, list) = (at(w.boxes[PAGE_PLAYERS]), at(w.list));
        assert_eq!([list.x, list.y], [left, top]);
        assert_eq!(
            [list.right(), list.bottom()],
            [frame.w - right, frame.h - bottom]
        );
        assert_eq!(at(w.labels).x, left);
        assert_eq!(at(w.labels).w, at(w.rows[&5]).w);
    }

    /// The columns of a row start at 38, 2 apart, the last up to the row's
    /// inset; at the window's least size none is empty. **Fails if** a width
    /// or a gap changes, or the description runs past the row.
    #[test]
    fn the_columns_fill_the_row() {
        let at = |i| column(i, 500.0, ROW_H);
        assert_eq!([at(0).x, at(0).w], [38.0, 200.0]);
        assert_eq!([at(1).x, at(1).w], [240.0, 50.0]);
        assert_eq!([at(2).x, at(2).w], [292.0, 60.0]);
        assert_eq!([at(3).x, at(3).right()], [354.0, 496.0]);
        assert!(column(3, MIN_SIZE[0] - 60.0, ROW_H).w > 100.0);
    }

    /// The Heroes page with heroes 1 to `count`, 2 in the party, 1 selected.
    fn heroes(count: u32) -> PartyListView {
        let mut shown = view(Vec::new());
        shown.page = PAGE_HEROES;
        shown.members = (1..=count)
            .map(|id| MemberView {
                id,
                name: Some(StringKey::Id(id)),
                added: id == 2,
            })
            .collect();
        shown.member = Some(1);
        shown.buttons = eden_client::party_listings::hero_buttons(Some(false));
        shown
    }

    /// The heroes stand in their order, as wide as the list unless a scroll
    /// bar is beside them, and keep their rows; another page has none of
    /// them. **Fails if** a short list leaves room for a bar, or the rows of
    /// the page before stay.
    #[test]
    fn the_members_fill_their_page() {
        let mut tree = tree([1280, 960]);
        let mut res = resources();
        let mut w = PartyListWindow::open(&mut tree);
        let show = |tree: &mut Tree, w: &mut PartyListWindow, v, res: &mut Resources| {
            w.set(tree, v);
            w.layout(tree, res);
        };
        show(&mut tree, &mut w, heroes(3), &mut res);
        let at = |tree: &Tree, id| tree.rect(id).expect("placed");
        let list = w.member_lists[0];
        let row = w.members[&(PAGE_HEROES, 3)];
        assert_eq!(at(&tree, row).y, 2.0 * ROW_H);
        assert_eq!(at(&tree, row).w, at(&tree, list).w);
        show(&mut tree, &mut w, heroes(100), &mut res);
        assert_eq!(w.members[&(PAGE_HEROES, 3)], row, "keeps its row");
        assert_eq!(at(&tree, row).w, at(&tree, list).w - SCROLL_ROOM);
        let mut other = heroes(2);
        other.page = PAGE_HENCHMEN;
        show(&mut tree, &mut w, other, &mut res);
        assert!(tree.rect(row).is_none() && w.members.len() == 2);
    }

    /// A hero's press selects it, a second one acts; the pages' buttons stand
    /// "Add Hero", "Kick", "Close", and say what they ask. **Fails if** a row
    /// is taken for a listing, or a button of another page shows.
    #[test]
    fn the_members_and_their_buttons_notify() {
        use PartyListNotify::{ActMember, PressMember, SelectMember};
        let mut tree = tree([1280, 960]);
        let mut w = PartyListWindow::open(&mut tree);
        w.set(&mut tree, heroes(3));
        w.layout(&mut tree, &mut resources());
        let row = tree.abs_rect(w.members[&(PAGE_HEROES, 2)]).expect("placed");
        assert_eq!(click(&mut tree, &w, row), [SelectMember(2)]);
        assert_eq!(click(&mut tree, &w, row), [SelectMember(2), ActMember(2)]);
        let [kick, add_henchman, add_hero, players @ ..] = w.presses;
        let hidden = players.into_iter().chain([add_henchman, w.whisper]);
        assert!(hidden.into_iter().all(|b| !tree.visible(b)));
        assert!(tree.is_enabled(add_hero) && !tree.is_enabled(kick));
        let at = |id| tree.rect(id).expect("placed");
        assert_eq!(at(add_hero).right(), at(kick).x);
        assert_eq!(at(kick).right(), at(w.close).x);
        for (button, press) in [
            (kick, MemberPress::Kick),
            (add_hero, MemberPress::Add),
            (add_henchman, MemberPress::Add),
        ] {
            let told = w.notify(&mut tree, Notify::Activated(button));
            assert_eq!(told, Some(PressMember(press)));
        }
    }
}
