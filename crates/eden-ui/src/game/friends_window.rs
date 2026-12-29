//! The friends window (`N`): a projection
//! of the friend table (`eden_client::friends`) as a [`FriendsView`] the host
//! builds, its user actions out as [`FriendsNotify`].
//!
//! [`FriendsWindow`]: resizable, `[GmView-Dialog] Friends = 600,60 300x500 tr`,
//! least `240x150`. Its list scrolls and holds:
//!
//! - the status: `CharName` (the player's coded name, `0xffffeab8`, text style
//!   8), `StatusLabel` (`0x1ea`), `StatusList` (a drop list of the status
//!   texts); form `[FriendsListStatus]`;
//! - five groups, each a header (the group's text), where the group takes new
//!   names an add box (prompt `0x1f1 / 0x1f2`), and the rows in friend order;
//! - a row: the action button at its native width on the left, the status tag at
//!   its native width on the right, the name between; height the button's;
//!   client border `{0, 1, 0, 1}`;
//! - the action menu: one entry per action, the action text with the name, in
//!   `0xfff0f0f0` ([`MenuKind::FriendAction`]).
//!
//! The shown parts stack from the top at full width and native height: the
//! status, then each shown group (header, add box, rows). A group shows while it
//! has rows or an enabled add box; its add box and rows show while it is open
//! and they are enabled — a box disabled after a submit hides until it is reset.
//!
//! The action button is an image button ([`ActionButton`]: the
//! person-in-a-button sheet 151338, 32 × 16).
//!
//! Eden's divergences, recorded: the row's border adds to the button's
//! height (assumed); the status frame is its form's `DefSize` tall (assumed);
//! the rows leave room for the view's scroll bar always (the guild window's
//! rule); the menu is the drop menu's popup (`MenuPopup`), its entry layout
//! assumed; a mobile layout (`FriendsListMobile`) is not built. The rename
//! dialog is [`rename`]. A row's double click (where the group allows a whisper)
//! is the menu's whisper ([`FriendsNotify::MenuPick`] with action 0).

pub mod rename;

use eden_client::ui_forms::UiForms;
use eden_client::ui_strings::StringKey;

use super::forms::plain::PlainForms;
use super::guild_window::parts::{Composite, form_rect};
use super::skills_window::menu::{MenuItem, MenuKind, MenuPopup};
use super::skills_window::parts::{GroupHeader, ImageList, header_h};
use super::strings::{Shown, TextSlot, shown, slot_values};
use super::text::{self, LabelText, LayoutFlags, TextRequest, effect};
use super::widgets::drop_list::{self, DropList};
use super::widgets::edit_box::{self, EditBox};
use super::widgets::label::Label;
use super::widgets::scroll_view::ScrollView;
use super::widgets::window_frame::{Window, client_border, style};
use super::{
    ButtonEvent, Control, DrawList, FrameEvent, FrameId, FrameSpec, FrameView, MouseButton,
    Nonclient, Notify, Rect, Resources, TextSource, Tree, Unit,
};

/// The window's title.
pub const TITLE: u32 = eden_client::friends::TITLE;
/// The window's child code.
pub const CHILD_CODE: u32 = 0x20;
/// The form key.
pub const FRAME_NAME: &str = "Friends";
/// Caption, close box, resizable; no pin here: the host adds it when the pin
/// option is on (`super::widgets::window_frame::show_pin`).
pub const WINDOW_STYLE: u32 = style::CAPTION | style::BUTTON_AREA | style::resizable([true, true]);
/// `[GmView-Dialog] Friends`: `600,60 300x500`, lock `tr`, at 1024 × 768.
pub const DEFAULT_RECT: Rect = Rect::new(600.0, 60.0, 300.0, 500.0);
/// Its least size.
pub const MIN_SIZE: [Unit; 2] = [240.0, 150.0];
/// Lock `tr` as frame anchors.
const ANCHOR: u32 = super::layout::frame_flags::RIGHT | super::layout::frame_flags::TOP;
/// The key its place is saved under.
const PREF_WINDOW: super::layout::WindowKey = super::layout::WindowKey(0x3e);

/// `[FriendsListStatus]` `DefSize 300,50`: the status frame's height.
const STATUS_H: Unit = 50.0;
/// `CharName`'s text style.
const CHAR_NAME_STYLE: u32 = 8;
/// Cream (`0xffffeab8`): `CharName`.
const CREAM: [u8; 4] = [0xff, 0xea, 0xb8, 0xff];
/// The action button's art: fileId 151338, the person-in-a-button sheet (normal
/// grey, lit gold, disabled), the guild roster's
/// `guild_window::parts::MENU_ARROW_ART`.
pub const ACTION_ART: ImageList = ImageList {
    file: 151_338,
    cell: [32, 16],
    sheet: [64, 32],
};
/// The button's native size.
pub const ACTION_SIZE: [Unit; 2] = [32.0, 16.0];
/// The row's client border, top and bottom.
const ROW_BORDER: Unit = 1.0;
/// Room for the view's scroll bar (16 wide, 4 off).
const SCROLL_ROOM: Unit =
    super::widgets::scroll_bar::BAR_WIDTH + super::widgets::scroll_bar::CONTENT_GAP;
/// The add box's length in units, terminator included.
const ADD_MAX_CHARS: u32 = 0x14;

/// The status strip's form.
const STATUS_FORM: &str = "FriendsListStatus";
/// Eden's own layout, for a run without the archive.
pub(in crate::game) static PLAIN: PlainForms = PlainForms::new(
    "\
[FriendsListStatus] 300 50
18 CharName
26 StatusLabel:90 StatusList~",
);

/// A row's height: the action button's native height inside the row's client
/// border (`{0, 1, 0, 1}`; assumed: the border adds to the native height).
#[must_use]
pub fn row_height() -> Unit {
    ACTION_SIZE[1] + 2.0 * ROW_BORDER
}

/// The row's action button. It draws the image alone: cell 2 while disabled, else cell 1
/// under the mouse focus, checked or pushed, else cell 0. A press opens the menu (on
/// mouse-down).
#[derive(Debug, Default)]
pub struct ActionButton {
    /// The button is checked (never set by Eden).
    pub checked: bool,
}

impl ActionButton {
    /// The image cell for a frame's state.
    #[must_use]
    #[allow(
        clippy::fn_params_excessive_bools,
        reason = "the client's four button states"
    )]
    pub const fn cell(enabled: bool, focus: bool, checked: bool, pushed: bool) -> u32 {
        if !enabled {
            2
        } else if focus || checked || pushed {
            1
        } else {
            0
        }
    }
}

impl Control for ActionButton {
    fn kind(&self) -> &'static str {
        "friend_action"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let cell = Self::cell(view.enabled, view.hovered, self.checked, view.pressed);
        ACTION_ART.draw(cell, view.rect, view, out, res);
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        matches!(ev, FrameEvent::Press(_)).then_some(Notify::Activated(view.id))
    }
}

/// One row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FriendRowView {
    /// The `friendId`.
    pub key: u32,
    /// The name.
    pub name: StringKey,
    /// The status tag.
    pub tag: Option<StringKey>,
    /// The name's colour.
    pub colour: [u8; 4],
}

/// One group's add box.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AddBoxView {
    /// The prompt text.
    pub prompt: u32,
    /// The list has room.
    pub enabled: bool,
}

/// One group.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GroupView {
    /// The header text.
    pub header: u32,
    /// Open.
    pub open: bool,
    /// The add box, when the group has one.
    pub add: Option<AddBoxView>,
    /// The rows, in order.
    pub rows: Vec<FriendRowView>,
}

/// What the window shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FriendsView {
    /// `CharName`: the player's name.
    pub char_name: Option<StringKey>,
    /// The status selector's row.
    pub status_row: usize,
    /// The five groups.
    pub groups: Vec<GroupView>,
    /// GWToolbox's `FriendListWindow` settings on the
    /// client's window.
    pub look: FriendsLook,
}

/// (**OURS**: GWToolbox's `FriendListWindow` settings on the
/// client's friends window, `FriendListWindow.cpp` 1216-1243).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FriendsLook {
    /// `show_my_status` off: the status row (the status) hidden, the groups
    /// from the top (GWToolbox's "You are: Online" line).
    pub hide_status: bool,
    /// "Show as … Widget" in this instance type: the window bare.
    pub widget: Option<WidgetLook>,
}

/// GWToolbox's widget mode (`IsWidget`): no title bar or
/// background; the locks; the rows' hover backing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WidgetLook {
    /// `lock_move_as_widget`: it cannot be dragged.
    pub lock_move: bool,
    /// `lock_size_as_widget`: it cannot be resized.
    pub lock_size: bool,
    /// `hover_background_color` (RGBA): behind the row under the pointer.
    pub hover: [u8; 4],
}

/// A typed name leaving the window. `Debug` prints a length only.
#[derive(Clone, PartialEq, Eq)]
pub struct Typed(pub Vec<u16>);

impl std::fmt::Debug for Typed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Typed([{} units])", self.0.len())
    }
}

/// What a notify did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FriendsNotify {
    /// Not this window's.
    Pass(Notify),
    /// Taken, nothing for the host.
    Consumed,
    /// The close box.
    Closed,
    /// The status selector's new row.
    Status(usize),
    /// A group's header (its index).
    Toggle(usize),
    /// A row's action button: the host answers with
    /// [`FriendsWindow::open_menu`].
    MenuOpen {
        /// The `friendId`.
        row: u32,
    },
    /// A menu pick.
    MenuPick {
        /// The `friendId`.
        row: u32,
        /// The action (`eden_client::friends::action`).
        action: u32,
    },
    /// An add box's Enter.
    Add {
        /// The group.
        group: usize,
        /// The name typed.
        name: Typed,
    },
}

/// A row: the name between the action button and the status tag, the tag at its
/// measured width on the right.
#[derive(Debug)]
pub struct FriendRow {
    name: TextSlot,
    tag: Option<TextSlot>,
    colour: [u8; 4],
    /// A double click whispers.
    whisper: bool,
    /// The widget mode's hover backing.
    hover: Option<[u8; 4]>,
}

impl FriendRow {
    fn new(v: &FriendRowView, group: usize, hover: Option<[u8; 4]>) -> Self {
        Self {
            name: TextSlot::new(v.name),
            tag: v.tag.map(TextSlot::new),
            colour: v.colour,
            whisper: eden_client::friends::GROUP_FLAGS
                .get(group)
                .is_some_and(|f| f & 1 != 0),
            hover,
        }
    }
}

/// A shown text's wire runs, slot by slot (none for digits).
fn wire_slots(shown: &Shown) -> Vec<super::text::SlotValue<'_>> {
    match shown {
        Shown::Text(resolved) => slot_values(resolved),
        Shown::Digits(_) => Vec::new(),
    }
}

/// `0xfffff5df`: the name under the pointer.
const HOVER: [u8; 4] = [0xff, 0xf5, 0xdf, 0xff];

/// A row's name colour: `0xfffff5df` while hovered, else its group colour,
/// **only when the name is enabled**. An offline friend and an ignored player
/// (the groups that allow no whisper) are disabled (assumed). The hover changes
/// nothing else: no background, no tip.
const fn name_colour(hovered: bool, enabled: bool, group: [u8; 4]) -> [u8; 4] {
    if hovered && enabled { HOVER } else { group }
}
/// `0xfff0f0f0`: the status tag.
const TAG: [u8; 4] = [0xf0, 0xf0, 0xf0, 0xff];

impl Control for FriendRow {
    fn kind(&self) -> &'static str {
        "friend_row"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let rect = view.rect;
        // GWToolbox's `ImGuiCol_ButtonHovered` backing.
        if let Some(fill) = self.hover.filter(|_| view.hovered) {
            super::skin::solid(out, rect, view.scale, fill);
        }
        let side = ACTION_SIZE[0];
        let top = rect.y + ROW_BORDER;
        let line_h = (rect.h - 2.0 * ROW_BORDER).max(0.0);
        let flags = LayoutFlags(LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP);
        let mut right = rect.right();
        if let Some((tag, generation)) = self.tag.as_ref().and_then(|s| shown(s, res.strings())) {
            let slots = wire_slots(&tag);
            let mut req = TextRequest {
                text: tag.rich(),
                rect: Rect::new(0.0, 0.0, rect.w, line_h),
                style: u32::MAX,
                extra_effects: effect::SHADOW,
                colour: Some(TAG),
                flags,
                hovered_anchor: None,
                slots: &slots,
                frame: view.id,
                generation,
            };
            let tag_w = text::measure(res, &req, view.scale)[0].min(rect.w);
            right = rect.right() - tag_w;
            req.rect = Rect::new(right, top, tag_w, line_h);
            text::frame_text(out, res, &req, view);
        }
        let Some((name, generation)) = shown(&self.name, res.strings()) else {
            return;
        };
        let left = rect.x + side;
        // The row's names (the friend's, the character's) are wire runs.
        let slots = wire_slots(&name);
        let req = TextRequest {
            text: name.rich(),
            rect: Rect::new(left, top, (right - left).max(0.0), line_h),
            style: u32::MAX,
            extra_effects: effect::SHADOW,
            colour: Some(name_colour(view.hovered, self.whisper, self.colour)),
            flags,
            hovered_anchor: None,
            slots: &slots,
            frame: view.id,
            generation,
        };
        text::frame_text(out, res, &req, view);
    }

    /// A double left press, in a group that allows it, is the whisper.
    fn button(&mut self, view: &FrameView<'_>, ev: ButtonEvent) -> Option<Notify> {
        (self.whisper && ev.button == MouseButton::Primary && ev.pressed && ev.double)
            .then_some(Notify::Activated(view.id))
    }
}

/// One group's frames.
#[derive(Debug)]
struct GroupFrames {
    header: FrameId,
    add: Option<FrameId>,
    /// `(row, action button, friendId)`.
    rows: Vec<(FrameId, FrameId, u32)>,
}

/// The open window.
#[derive(Debug)]
pub struct FriendsWindow {
    /// The window.
    pub window: FrameId,
    body: FrameId,
    view_frame: FrameId,
    status: FrameId,
    /// `CharName`, `StatusLabel`, `StatusList`.
    status_parts: [FrameId; 3],
    groups: Vec<GroupFrames>,
    view: FriendsView,
}

/// A frame of `control` under `parent`, at the origin until laid out.
fn child(tree: &mut Tree, parent: FrameId, control: Box<dyn Control>) -> FrameId {
    tree.add(parent, FrameSpec::new(Rect::default(), control))
}

/// The row shape that decides the frames: each group's row keys.
fn shape(groups: &[GroupView]) -> Vec<Vec<u32>> {
    groups
        .iter()
        .map(|g| g.rows.iter().map(|r| r.key).collect())
        .collect()
}

impl FriendsWindow {
    /// Opens it showing `view`.
    #[allow(clippy::too_many_lines, reason = "one window build, part by part")]
    pub fn open(tree: &mut Tree, view: &FriendsView) -> Self {
        let screen = tree.scale().screen;
        let h = DEFAULT_RECT.h.min(screen[1]);
        let mut rect = super::layout::dialog_default(
            DEFAULT_RECT,
            ANCHOR,
            super::layout::DIALOG_DESIGN,
            screen,
            [DEFAULT_RECT.w, h],
        );
        rect.x = rect.x.max(0.0);
        let window = super::widgets::window_frame::add_window(
            tree,
            rect,
            Box::new(Window::new(
                LabelText::client(TITLE),
                TextSource::Authored(TITLE),
                WINDOW_STYLE,
                [0; 4],
            )),
            Nonclient::new(
                Rect::new(0.0, 0.0, 0.0, client_border(WINDOW_STYLE)[1]),
                super::window_styles::WindowKind::Dialog(0x20),
                MIN_SIZE,
            ),
            Some(CHILD_CODE),
            FRAME_NAME,
        );
        tree.anchor_window(window, PREF_WINDOW, ANCHOR);
        let body = child(tree, window, Box::new(Composite::default()));
        tree.set_identity(body, Some(0), None);
        let view_frame = child(tree, body, Box::new(ScrollView::new(0.0)));
        let status = child(tree, view_frame, Box::new(Composite::default()));
        tree.set_identity(status, Some(1), None);
        let char_name = child(
            tree,
            status,
            Box::new(
                Label::new(
                    LabelText::client(TITLE),
                    TextSource::Runtime,
                    CHAR_NAME_STYLE,
                    effect::SHADOW,
                    LayoutFlags(LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP),
                )
                .with_colour(CREAM),
            ),
        );
        tree.set_identity(char_name, Some(0), Some("CharName"));
        let status_label = child(
            tree,
            status,
            Box::new(Label::new(
                LabelText::client(eden_client::friends::STATUS_LABEL),
                TextSource::Authored(eden_client::friends::STATUS_LABEL),
                u32::MAX,
                0,
                LayoutFlags(LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP),
            )),
        );
        tree.set_identity(status_label, Some(1), Some("StatusLabel"));
        let list = child(
            tree,
            status,
            Box::new(DropList::new(
                eden_client::friends::STATUS_TEXT
                    .iter()
                    .map(|&id| LabelText::client(id))
                    .collect(),
                TextSource::Authored(eden_client::friends::STATUS_TEXT[0]),
                view.status_row,
            )),
        );
        tree.set_identity(list, Some(2), Some("StatusList"));
        for f in [char_name, status_label] {
            tree.set_mouse_enabled(f, false);
        }
        let mut groups = Vec::new();
        for (i, g) in eden_client::friends::GROUP_HEADER.iter().enumerate() {
            let header = child(
                tree,
                view_frame,
                Box::new(GroupHeader {
                    name: LabelText::client(*g),
                    open: true,
                    fixed: false,
                }),
            );
            let add = eden_client::friends::add_prompt(i).map(|prompt| {
                let mut e = EditBox::new();
                e.set_prompt(Some(StringKey::Id(prompt)));
                e.set_submit_on_enter(true);
                e.set_max_char_count(ADD_MAX_CHARS);
                child(tree, view_frame, Box::new(e))
            });
            groups.push(GroupFrames {
                header,
                add,
                rows: Vec::new(),
            });
        }
        let mut out = Self {
            window,
            body,
            view_frame,
            status,
            status_parts: [char_name, status_label, list],
            groups,
            view: FriendsView::default(),
        };
        out.update(tree, view);
        out.layout(tree, None);
        tree.raise_top_level(window);
        out
    }

    /// Shows the toggle's key name after the caption.
    pub fn set_hotkey(&self, tree: &mut Tree, key: Option<LabelText>) {
        if let Some(w) = tree.control_mut::<Window>(self.window) {
            w.set_title_hotkey(key);
        }
    }

    /// Re-projects `view`.
    pub fn update(&mut self, tree: &mut Tree, view: &FriendsView) {
        if *view == self.view {
            return;
        }
        let old = std::mem::replace(&mut self.view, view.clone());
        if old.look != view.look {
            self.apply_look(tree, view.look);
        }
        let hover = view.look.widget.map(|w| w.hover);
        let [char_name, _, list] = self.status_parts;
        if let Some(key) = view.char_name
            && let Some(l) = tree.control_mut::<Label>(char_name)
        {
            l.set_key(key);
        }
        tree.set_visible(char_name, view.char_name.is_some());
        if let Some(d) = tree.control_mut::<DropList>(list)
            && d.selected() != view.status_row
        {
            d.set_selected(view.status_row);
        }
        for (frames, g) in self.groups.iter().zip(&view.groups) {
            if let Some(h) = tree.control_mut::<GroupHeader>(frames.header) {
                h.open = g.open;
            }
            if let (Some(e), Some(a)) = (frames.add, g.add) {
                tree.set_enabled(e, a.enabled);
            }
        }
        if shape(&old.groups) == shape(&view.groups) {
            // Only texts changed: rows keep their frames (an open menu
            // stays on its row).
            for (group, (frames, g)) in self.groups.iter().zip(&view.groups).enumerate() {
                for (&(row, _, _), v) in frames.rows.iter().zip(&g.rows) {
                    if let Some(c) = tree.control_mut::<FriendRow>(row) {
                        *c = FriendRow::new(v, group, hover);
                    }
                }
            }
        } else {
            for (group, (frames, g)) in self.groups.iter_mut().zip(&view.groups).enumerate() {
                for (row, _, _) in frames.rows.drain(..) {
                    tree.remove(row);
                }
                for v in &g.rows {
                    let row = child(
                        tree,
                        self.view_frame,
                        Box::new(FriendRow::new(v, group, hover)),
                    );
                    let action = child(tree, row, Box::new(ActionButton::default()));
                    frames.rows.push((row, action, v.key));
                }
            }
        }
        self.layout(tree, None);
    }

    /// The look's window state: bare or not, the locks
    /// (widget mode: the invisible title strip moves it unless locked, the
    /// grips size it unless locked), the status row.
    fn apply_look(&self, tree: &mut Tree, look: FriendsLook) {
        use super::window_styles::WindowKind;
        if let Some(w) = tree.control_mut::<Window>(self.window) {
            w.set_bare(look.widget.is_some());
        }
        // The client's Friends dialog; as GWToolbox's widget it resizes as an
        // `ImGui` window, with `NoResize` while its size is locked.
        let (caption_h, kind) = match look.widget {
            None => (client_border(WINDOW_STYLE)[1], WindowKind::Dialog(0x20)),
            Some(w) => (
                if w.lock_move {
                    0.0
                } else {
                    client_border(WINDOW_STYLE)[1]
                },
                if w.lock_size {
                    WindowKind::ToolboxFixed
                } else {
                    WindowKind::Toolbox
                },
            ),
        };
        tree.set_nonclient(
            self.window,
            Some(Nonclient::new(
                Rect::new(0.0, 0.0, 0.0, caption_h),
                kind,
                MIN_SIZE,
            )),
        );
        tree.set_visible(self.status, !look.hide_status);
    }

    /// Whether it draws bare (tests).
    #[must_use]
    pub fn is_bare(&self, tree: &mut Tree) -> bool {
        tree.control_mut::<Window>(self.window)
            .is_some_and(|w| w.bare())
    }

    /// Whether the status row shows (tests).
    #[must_use]
    pub fn shows_status(&self, tree: &Tree) -> bool {
        tree.visible(self.status)
    }

    /// Places every frame for the window's current size.
    pub fn layout(&self, tree: &mut Tree, given: Option<&UiForms>) {
        let Some(frame) = tree.rect(self.window) else {
            return;
        };
        let scale = *tree.scale();
        let root = [scale.screen[0], scale.screen[1]];
        let line = super::screens::char_select::text_height(u32::MAX, &scale);
        let [left, top, right, bottom] = tree.content_inset(self.window);
        let w = (frame.w - left - right).max(0.0);
        let h = (frame.h - top - bottom).max(0.0);
        tree.set_rect(self.body, Rect::new(left, top, w, h));
        // The list fills the window.
        tree.set_rect(self.view_frame, Rect::new(0.0, 0.0, w, h));
        let width = (w - SCROLL_ROOM).max(0.0);
        // The status (`[FriendsListStatus]`).
        tree.set_rect(self.status, Rect::new(0.0, 0.0, width, STATUS_H));
        let size = [width, STATUS_H];
        let forms = PLAIN.or(given, STATUS_FORM);
        let [char_name, status_label, list] = self.status_parts;
        let char_line = super::screens::char_select::text_height(CHAR_NAME_STYLE, &scale);
        let native_list = drop_list::drop_list_native(0.0, line);
        for (id, ctl, native) in [
            (char_name, "CharName", [width, char_line]),
            (status_label, "StatusLabel", [0.0, line]),
            (list, "StatusList", [0.0, native_list[1]]),
        ] {
            if let Some(r) = form_rect(forms, STATUS_FORM, ctl, size, native, root) {
                tree.set_rect(id, r);
            }
        }
        // With `show_my_status` off the groups start at the top.
        let mut y = if self.view.look.hide_status {
            0.0
        } else {
            STATUS_H
        };
        let row_h = row_height();
        let edit_h = edit_box::native_height(&scale);
        for (frames, g) in self.groups.iter().zip(&self.view.groups) {
            // The box's own state: a submit disables it until the reset.
            let add_enabled = frames.add.is_some_and(|e| tree.is_enabled(e));
            // Shown with rows, or an enabled add box.
            let shown = !g.rows.is_empty() || add_enabled;
            tree.set_visible(frames.header, shown);
            if shown {
                tree.set_rect(frames.header, Rect::new(0.0, y, width, header_h(tree)));
                y += header_h(tree);
            }
            // Open and enabled.
            if let Some(e) = frames.add {
                let on = shown && g.open && add_enabled;
                tree.set_visible(e, on);
                if on {
                    tree.set_rect(e, Rect::new(0.0, y, width, edit_h));
                    y += edit_h;
                }
            }
            let rows_on = shown && g.open;
            for &(row, action, _) in &frames.rows {
                tree.set_visible(row, rows_on);
                if rows_on {
                    tree.set_rect(row, Rect::new(0.0, y, width, row_h));
                    let [w, h] = ACTION_SIZE;
                    tree.set_rect(action, Rect::new(0.0, ROW_BORDER, w, h));
                    y += row_h;
                }
            }
        }
        if let Some(v) = tree.control_mut::<ScrollView>(self.view_frame) {
            v.set_content_height(y);
        }
    }

    /// Opens a row's action menu under its button, or closes it.
    pub fn open_menu(&mut self, tree: &mut Tree, row: u32, entries: &[(u32, StringKey)]) {
        let Some(owner) = self.button_of(row) else {
            return;
        };
        if let Some(open) = tree.popup_of(owner) {
            tree.close_popup(open);
            return;
        }
        let items: Vec<MenuItem> = entries
            .iter()
            .map(|&(value, text)| MenuItem {
                value,
                icon: 0,
                text,
                enabled: true,
            })
            .collect();
        if items.is_empty() {
            return;
        }
        let icons = ImageList {
            file: 0,
            cell: [0, 0],
            sheet: [0, 0],
        };
        let popup =
            MenuPopup::new(MenuKind::FriendAction, owner, items, icons, None).with_button(0.0);
        let size = popup.size();
        let _ = tree.open_popup(owner, size, Box::new(popup));
    }

    fn button_of(&self, row: u32) -> Option<FrameId> {
        self.groups
            .iter()
            .find_map(|g| g.rows.iter().find(|(_, _, k)| *k == row).map(|r| r.1))
    }

    /// Every add box enabled again, its text cleared when `clear`.
    pub fn reset_edits(&self, tree: &mut Tree, clear: bool) {
        for g in &self.groups {
            let Some(e) = g.add else {
                continue;
            };
            tree.set_enabled(e, true);
            if clear && let Some(edit) = tree.control_mut::<EditBox>(e) {
                edit.clear();
            }
        }
        self.layout(tree, None);
    }

    /// A notify from the tree.
    pub fn notify(&mut self, tree: &mut Tree, n: Notify) -> FriendsNotify {
        if let Notify::CloseClicked(id) = n
            && id == self.window
        {
            return FriendsNotify::Closed;
        }
        let id = match n {
            Notify::Activated(id) => id,
            // The status selector's keyboard pick.
            Notify::Selected { id, .. } if id == self.status_parts[2] => id,
            _ => return FriendsNotify::Pass(n),
        };
        // A menu pick.
        if let Some(popup) = tree.control_mut::<MenuPopup>(id)
            && popup.kind() == MenuKind::FriendAction
        {
            let (owner, picked) = (popup.owner(), popup.take_picked());
            tree.close_popup(id);
            let row = self
                .groups
                .iter()
                .find_map(|g| g.rows.iter().find(|(_, a, _)| *a == owner).map(|r| r.2));
            return match (row, picked) {
                (Some(row), Some(action)) => FriendsNotify::MenuPick { row, action },
                _ => FriendsNotify::Consumed,
            };
        }
        // The status selector (its list opens and picks through
        // `drop_list::route`).
        let list = self.status_parts[2];
        let owns_list = id == list
            || tree
                .control_mut::<drop_list::DropListPopup>(id)
                .is_some_and(|p| p.owner() == list);
        if owns_list {
            return match drop_list::route(tree, n) {
                Some(Notify::Activated(owner)) if owner == list => tree
                    .control_mut::<DropList>(list)
                    .map_or(FriendsNotify::Consumed, |d| {
                        FriendsNotify::Status(d.selected())
                    }),
                _ => FriendsNotify::Consumed,
            };
        }
        if let Some(group) = self.groups.iter().position(|g| g.header == id) {
            return FriendsNotify::Toggle(group);
        }
        if let Some(row) = self
            .groups
            .iter()
            .find_map(|g| g.rows.iter().find(|(_, a, _)| *a == id).map(|r| r.2))
        {
            return FriendsNotify::MenuOpen { row };
        }
        // A row's double click: the whisper.
        if let Some(row) = self
            .groups
            .iter()
            .find_map(|g| g.rows.iter().find(|(r, _, _)| *r == id).map(|r| r.2))
        {
            return FriendsNotify::MenuPick {
                row,
                action: eden_client::friends::action::WHISPER,
            };
        }
        if let Some(group) = self.groups.iter().position(|g| g.add == Some(id)) {
            let name = tree
                .control_mut::<EditBox>(id)
                .map_or_default(|e| e.typed_units().to_vec());
            if name.is_empty() {
                return FriendsNotify::Consumed;
            }
            // The box disables itself and drops the focus until
            // [`Self::reset_edits`].
            tree.set_enabled(id, false);
            if tree.key_focus() == Some(id) {
                tree.set_key_focus(None);
            }
            self.layout(tree, None);
            return FriendsNotify::Add {
                group,
                name: Typed(name),
            };
        }
        FriendsNotify::Pass(n)
    }

    /// Closes it.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.window);
    }

    /// A shot page's pointer over row `index` (every group's
    /// rows in order; OURS, for the hover's shot). `false` when there is no
    /// such row.
    pub fn hover_row(&self, tree: &mut Tree, index: usize) -> bool {
        let Some(&(row, _, _)) = self.groups.iter().flat_map(|g| g.rows.iter()).nth(index) else {
            return false;
        };
        let Some(r) = tree.abs_rect(row) else {
            return false;
        };
        let k = tree.scale().px_per_unit;
        let centre = [(r.x + r.w * 0.5) * k, (r.y + r.h * 0.5) * k];
        let _ = tree.input(super::GameInput::PointerMoved(centre));
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree() -> Tree {
        crate::game::test_support::stepped_tree([1280, 800])
    }

    /// A row's action button is a person in a button: a 32 × 16 image button, not
    /// a skinned button, its row as tall as it plus the border, and a press on it
    /// opens the row's menu. Catches the skinned button back, the client's size
    /// lost, or the press not reaching the menu.
    #[test]
    fn a_rows_action_button_is_the_person_image_button() {
        let mut tree = tree();
        let view = FriendsView {
            char_name: None,
            look: FriendsLook::default(),
            status_row: 0,
            groups: vec![GroupView {
                header: 0x1e8,
                open: true,
                add: None,
                rows: vec![FriendRowView {
                    key: 4,
                    name: StringKey::Id(1),
                    tag: None,
                    colour: [0xff; 4],
                }],
            }],
        };
        let mut window = FriendsWindow::open(&mut tree, &view);
        let action = window.button_of(4).expect("the row's button");
        assert!(tree.control_mut::<ActionButton>(action).is_some());
        let rect = tree.rect(action).expect("placed");
        assert_eq!(
            [rect.x, rect.y, rect.w, rect.h],
            [0.0, ROW_BORDER, 32.0, 16.0]
        );
        assert_eq!(row_height(), 18.0);
        assert_eq!(
            window.notify(&mut tree, Notify::Activated(action)),
            FriendsNotify::MenuOpen { row: 4 }
        );
    }

    /// A key moving the status selector's value sets the status, as a
    /// press on its row does. Fails if only `Activated` is taken: the
    /// selector shows the new status and the host never hears of it.
    #[test]
    fn a_keyboard_pick_sets_the_status() {
        let mut tree = tree();
        let view = FriendsView {
            char_name: None,
            look: FriendsLook::default(),
            status_row: 0,
            groups: Vec::new(),
        };
        let mut window = FriendsWindow::open(&mut tree, &view);
        let list = window.status_parts[2];
        if let Some(d) = tree.control_mut::<DropList>(list) {
            d.set_selected(2);
        }
        assert_eq!(
            window.notify(&mut tree, Notify::Selected { id: list, index: 2 }),
            FriendsNotify::Status(2)
        );
    }

    /// Disabled 2; focus, checked or pushed 1; else 0. Catches the lit cell
    /// missing or the disabled one lost.
    #[test]
    fn the_cell_follows_the_buttons_state() {
        assert_eq!(ActionButton::cell(true, false, false, false), 0);
        for lit in [
            (true, true, false, false),
            (true, false, true, false),
            (true, false, false, true),
        ] {
            assert_eq!(ActionButton::cell(lit.0, lit.1, lit.2, lit.3), 1, "{lit:?}");
        }
        assert_eq!(ActionButton::cell(false, true, true, true), 2);
        assert_eq!(ACTION_ART.file, 151_338);
    }

    /// **Only an enabled name lights under the pointer** (`0xfffff5df`). An
    /// online friend's row lights; an offline friend's (the disabled name)
    /// keeps its grey; nothing changes off the pointer. Fails if every hovered
    /// row is lit, or the hover colour kept off the pointer.
    #[test]
    fn only_an_enabled_name_lights_on_hover() {
        const OFFLINE: [u8; 4] = [0xa0, 0xa0, 0xa0, 0xff];
        const ONLINE: [u8; 4] = [0xff, 0xea, 0xb8, 0xff];
        assert_eq!(name_colour(true, true, ONLINE), HOVER);
        assert_eq!(name_colour(true, false, OFFLINE), OFFLINE);
        assert_eq!(name_colour(false, true, ONLINE), ONLINE);
    }

    /// GWToolbox's settings on the client's window:
    /// `show_my_status` off hides the status row and the groups start at the
    /// top; widget mode draws the window bare with the locks on its
    /// nonclient, and back to Window restores the chrome. Fails if `update`
    /// does not apply the look, or the layout ignores `hide_status`.
    #[test]
    fn the_gwtoolbox_look_reaches_the_window() {
        let mut tree = tree();
        let mut view = FriendsView {
            char_name: None,
            look: FriendsLook::default(),
            status_row: 0,
            groups: vec![GroupView {
                header: 0x1e8,
                open: true,
                add: None,
                rows: vec![FriendRowView {
                    key: 1,
                    name: StringKey::Id(1),
                    tag: None,
                    colour: [0xff; 4],
                }],
            }],
        };
        let mut w = FriendsWindow::open(&mut tree, &view);
        assert!(w.shows_status(&tree) && !w.is_bare(&mut tree));
        let header = w.groups[0].header;
        let y0 = tree.rect(header).unwrap().y;
        view.look = FriendsLook {
            hide_status: true,
            widget: Some(WidgetLook {
                lock_move: true,
                lock_size: true,
                hover: [1, 2, 3, 4],
            }),
        };
        w.update(&mut tree, &view);
        assert!(!w.shows_status(&tree) && w.is_bare(&mut tree));
        assert!(tree.rect(header).unwrap().y < y0, "the groups move up");
        view.look = FriendsLook::default();
        w.update(&mut tree, &view);
        assert!(w.shows_status(&tree) && !w.is_bare(&mut tree));
        assert!((tree.rect(header).unwrap().y - y0).abs() < 1e-3);
    }
}
