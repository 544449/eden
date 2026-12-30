//! The template dialogs: the four the storage menu opens, for skill templates
//! (the Skills window's button) and equipment templates (the Inventory's
//! `SaveLoad` button).
//!
//! - [`Dialog::from_menu_value`]: the storage menu's pick, 0 Code, 1 Load
//!   (refused while the instance type is 1), 2 Manage, 3 Save.
//! - [`Dialog::title`]: Code / Load `0xc55e` (skills) `0xc55d` (equipment),
//!   Save `0xc563` / `0xc562`, Manage `0xd3bb`.
//! - Load: [`text::CANCEL`], [`text::LOAD`], [`text::OPEN`],
//!   [`text::FOLDER_ACTION`], the list, the summary.
//! - Save: Cancel, [`text::SAVE`], Open, the folder action, the name (at most
//!   `0x104` units), the list, the summary, [`text::NAME_HINT`] (colour
//!   `0xffffeab8`).
//! - Code: Cancel, Load, Save, [`text::SEND`], [`text::CODE_LABEL`], the name
//!   hint, the code, the name, the summary.
//! - The Code form: the summary on top, the name row, the code row, then
//!   cancel, save, load, send from the right.
//! - The summary's lines: the header or the template's name (style 7, the hint's
//!   colour), professions, attributes, the eight icons, the error. An equipment template's preview: [`equip`].
//! - Manage: [`text::CLOSE`], [`text::DELETE`] (disabled), Open (hidden), the
//!   folder action, [`text::RENAME`] (enabled while a template is chosen;
//!   [`rename`]), the list. It has two pages, Skills and Equipment
//!   ([`text::TABS`]), and opens on the type it was called for; the parts above
//!   sit inside the page's panel, under the tabs. A page keeps its folder and
//!   its chosen row while the other is shown (the host's). The title and the
//!   size are the same for both. The other dialogs have no tabs.
//! - The Load layout: cancel then load (or open when load is hidden) at the
//!   bottom right (at least [`BUTTON_MIN_W`]), the folder action bottom-left,
//!   the bottom trimmed by the row + 1, the summary along the bottom, 3, the
//!   list fills the rest.
//!
//! Eden's divergences, recorded: the Save and Manage layouts follow the
//! Load one (assumed); Save's label is `LABEL_W` wide (assumed: the client
//! measures it, as Code's); Manage's two pages share one set of parts, filled
//! again on a tab's click, and it has a summary; the list has no double-click (which would Load) and no
//! directory icons; the window is not resizable; [`text::FOLDER_ACTION`] is the
//! client's label with Eden's stand-in behaviour (refresh).

pub mod equip;
pub mod rename;

use eden_client::skillbar::view::{NO_COMBO, NO_WEAPON, Stipulations};
use eden_client::ui_art::{RichText, RunContent};
use eden_client::ui_strings::{StringKey, UiText};

use super::screens::char_select::text_height;
use super::skills_window::parts::{BOX_BORDER, BorderBox};
use super::skin;
use super::strings::{Shown, TextSlot, shown, slot_values};
use super::text::{LabelText, LayoutFlags, SlotValue, TextRequest, frame_text};
use super::widgets::button::{self, Button, ButtonSkin};
use super::widgets::drop_list::SELECTION;
use super::widgets::edit_box::{self, EditBox};
use super::widgets::label::Label;
use super::widgets::page_item::{
    PAGE_ITEM_BORDER, PageClient, PageItem, page_item_client, page_tab_layer,
};
use super::widgets::scroll_view::ScrollView;
use super::widgets::tab::{Tab, tab_cells};
use super::widgets::window_frame::{Window, client_border, style};
use super::{
    Blend, Control, DrawList, FrameEvent, FrameId, FrameSpec, FrameView, Notify, Rect, Resources,
    TextSource, Tree, Unit,
};

/// The dialogs' strings (coded text ids).
pub mod text {
    /// Cancel, in Load, Save and Code.
    pub const CANCEL: u32 = 0x18;
    /// Load's and Code's load.
    pub const LOAD: u32 = 0xc53b;
    /// Save's and Code's save.
    pub const SAVE: u32 = 0xc53c;
    /// Shown instead of the action when a directory is chosen (Load, Save,
    /// Manage).
    pub const OPEN: u32 = 0xe97f;
    /// The folder action of Load, Save and Manage.
    pub const FOLDER_ACTION: u32 = 0xe6a6;
    /// Code's send of the template to chat.
    pub const SEND: u32 = 0xea32;
    /// Code's label of the code.
    pub const CODE_LABEL: u32 = 0xea34;
    /// Beside the name (Save, Code).
    pub const NAME_HINT: u32 = 0xc671;
    /// Manage's close.
    pub const CLOSE: u32 = 0x28;
    /// Manage's delete of the selected template.
    pub const DELETE: u32 = 0xd3ba;
    /// Manage's rename.
    pub const RENAME: u32 = 0xf722;
    /// Code / Load titles: skills, equipment.
    pub const TITLE_CODE_LOAD: [u32; 2] = [0xc55e, 0xc55d];
    /// Save titles: skills, equipment.
    pub const TITLE_SAVE: [u32; 2] = [0xc563, 0xc562];
    /// Manage's title (row 51).
    pub const TITLE_MANAGE: u32 = 0xd3bb;
    /// Manage's tabs: skills, equipment.
    pub const TABS: [u32; 2] = [0xd3be, 0xd3bd];
    /// The Inventory `SaveLoad` button's tip.
    pub const STORAGE_TIP: u32 = 0xd3e5;
}

/// Template type 0.
pub const TYPE_SKILL: u32 = 0;
/// Template type 1.
pub const TYPE_EQUIPMENT: u32 = 1;
/// The types of Manage's pages, in [`text::TABS`]' order.
const PAGE_TYPES: [u32; 2] = [TYPE_SKILL, TYPE_EQUIPMENT];
/// The tab strip: where it starts and its height.
const TAB_STRIP_X: Unit = 8.0;
const TAB_HEIGHT: Unit = 26.0;
/// The page's panel reaches this far up into the tab strip.
const PAGE_OVERLAP: Unit = 2.0;
/// The name hint's colour (`0xffffeab8`).
const HINT: [u8; 4] = [0xff, 0xea, 0xb8, 0xff];
/// A bottom-row button's least width.
pub const BUTTON_MIN_W: Unit = 100.0;
/// The gap under the summary.
const SUMMARY_GAP: Unit = 3.0;
/// The gap over the bottom row (the row's height + 1).
const ROW_GAP: Unit = 1.0;
/// The list dialogs' frame size: forms file 96337 `[GmView-Dialog]`
/// `TempltLoadSkill = 150, 100, 400, 400, lt, 250, 150` (and `…LoadEquip`,
/// `…SaveSkill`, `…SaveEquip`, `TempltManage`, all `400 × 400`).
const FORM_SIZE: [Unit; 2] = [400.0, 400.0];
/// The Code dialog's first-frame client size until `layout_code` sizes it to
/// its content (`TempltCodeSkill = 150, 100, 0, 0, lt`: the native size).
/// First frames only.
const CLIENT_CODE: [Unit; 2] = [400.0, 170.0];
/// The rows' default top-left at 1024 × 768 (`TempltCode*`, `TempltLoad*`,
/// `TempltSave*`: lock `lt`), skill then equipment.
const FORM_CODE_AT: [[Unit; 2]; 2] = [[150.0, 100.0], [100.0, 100.0]];
/// See [`FORM_CODE_AT`].
const FORM_LOAD_AT: [[Unit; 2]; 2] = [[150.0, 100.0], [100.0, 100.0]];
/// See [`FORM_CODE_AT`].
const FORM_SAVE_AT: [[Unit; 2]; 2] = [[150.0, 150.0], [100.0, 150.0]];
/// `TempltManage = 300, 200, 400, 400, , 250, 150`: no lock, so its centre
/// keeps its offset from the screen's centre.
const FORM_MANAGE_AT: [Unit; 2] = [300.0, 200.0];
/// Where the Code dialog's place is kept, one for both template types.
/// **OURS**: the client keeps none and opens it at its form's place each time.
const CODE_WINDOW: super::layout::WindowKey = super::layout::WindowKey(0xE006);
/// The forms' design screen (`[UiGame] DefSize = 1024, 768`).
const DESIGN: [Unit; 2] = [1024.0, 768.0];
/// The summary's height: three lines (assumed).
const SUMMARY_H: Unit = 54.0;
/// A labelled edit row's height and its label's width (assumed).
const EDIT_ROW_H: Unit = 26.0;
const LABEL_W: Unit = 110.0;
/// Code's edits: at least 300 wide, from their label to the right edge.
const CODE_EDIT_W: Unit = 300.0;
/// A list row (the quest log's, assumed here).
const ROW_H: Unit = 18.0;
const ROW_TEXT_X: Unit = 6.0;
const SCROLL_ROOM: Unit = 20.0;
/// Row colours: plain, chosen, a directory.
const ROW: [u8; 4] = [0xf0, 0xf0, 0xf0, 0xff];
const CHOSEN: [u8; 4] = [0xff, 0xea, 0xb8, 0xff];
/// The text style of the summary's header and name: larger than its other lines.
const TITLE_STYLE: u32 = 7;
const DIRECTORY: [u8; 4] = [0xb0, 0xc8, 0xff, 0xff];

/// The four dialogs (each for skill and for equipment templates).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dialog {
    /// The code, the name, Load / Save / Send to chat.
    Code,
    /// Load a template.
    Load,
    /// Manage the templates.
    Manage,
    /// Save a template.
    Save,
}

impl Dialog {
    /// The storage menu's pick (its value, `skills_window::menu`).
    #[must_use]
    pub const fn from_menu_value(value: u32) -> Option<Self> {
        Some(match value {
            0 => Self::Code,
            1 => Self::Load,
            2 => Self::Manage,
            3 => Self::Save,
            _ => return None,
        })
    }

    /// Its row's title for `template_type`.
    #[must_use]
    pub fn title(self, template_type: u32) -> u32 {
        let i = usize::from(template_type == TYPE_EQUIPMENT);
        match self {
            Self::Code | Self::Load => text::TITLE_CODE_LOAD.get(i).copied().unwrap_or(0),
            Self::Save => text::TITLE_SAVE.get(i).copied().unwrap_or(0),
            Self::Manage => text::TITLE_MANAGE,
        }
    }
}

/// One list entry: a template file's name or a directory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// The name, UTF-16, no extension.
    pub name: Vec<u16>,
    /// A directory (or the parent, `..`).
    pub directory: bool,
}

/// What a notify did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TemplatesNotify {
    /// Not the dialog's.
    Pass(Notify),
    /// Taken, nothing for the host.
    Consumed,
    /// Cancel / Close / the close box / Esc: the host closes it.
    Closed,
    /// Load (Load, Code).
    Load,
    /// Save (Save; Code's opens the Save dialog).
    Save,
    /// Open the chosen directory.
    Open,
    /// The folder action ([`text::FOLDER_ACTION`]).
    FolderAction,
    /// Send to chat (Code).
    Send,
    /// Delete (Manage).
    Delete,
    /// Rename (Manage): the host opens [`rename::RenameDialog`].
    Rename,
    /// The other tab was pressed (Manage): [`TemplatesDialog::template_type`]
    /// is already its type, the rows are still the old page's.
    Page,
    /// A row was chosen.
    Chosen(usize),
    /// The code or the name was edited.
    Edited,
}

/// The roles a button can have.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Role {
    Cancel,
    Load,
    Save,
    Open,
    FolderAction,
    Send,
    Delete,
    Rename,
}

impl Role {
    const fn label(self) -> u32 {
        match self {
            Self::Cancel => text::CANCEL,
            Self::Load => text::LOAD,
            Self::Save => text::SAVE,
            Self::Open => text::OPEN,
            Self::FolderAction => text::FOLDER_ACTION,
            Self::Send => text::SEND,
            Self::Delete => text::DELETE,
            Self::Rename => text::RENAME,
        }
    }
}

/// Manage's tabs over the one panel its pages share.
#[derive(Debug)]
struct Pages {
    /// The strip and the panel.
    frame: FrameId,
    /// One per [`PAGE_TYPES`] entry.
    tabs: Vec<FrameId>,
    /// The tabs' own widths; empty until their labels land.
    widths: Vec<Unit>,
    item: FrameId,
    /// Inside the panel's border: the dialog's parts.
    body: FrameId,
}

impl Pages {
    /// The tabs and the panel in `window`, `template_type`'s tab chosen.
    fn add(tree: &mut Tree, window: FrameId, template_type: u32) -> Self {
        let zero = Rect::default();
        let frame = tree.add(window, FrameSpec::new(zero, Box::new(PageClient)));
        tree.set_mouse_enabled(frame, false);
        let tabs = text::TABS
            .iter()
            .map(|&id| {
                let tab = Tab::new(LabelText::client(id), TextSource::Authored(id), false);
                tree.add(frame, FrameSpec::new(zero, Box::new(tab)))
            })
            .collect();
        let item = tree.add(frame, FrameSpec::new(zero, Box::new(PageItem)));
        tree.set_mouse_enabled(item, false);
        let body = tree.add(item, FrameSpec::new(zero, Box::new(PageClient)));
        tree.set_mouse_enabled(body, false);
        let out = Self {
            frame,
            tabs,
            widths: Vec::new(),
            item,
            body,
        };
        out.choose(tree, template_type);
        out
    }

    /// The type of the tab `f`.
    fn type_of(&self, f: FrameId) -> Option<u32> {
        let i = self.tabs.iter().position(|&t| t == f)?;
        PAGE_TYPES.get(i).copied()
    }

    /// Checks `template_type`'s tab alone.
    fn choose(&self, tree: &mut Tree, template_type: u32) {
        for (&t, page) in self.tabs.iter().zip(PAGE_TYPES) {
            let active = page == template_type;
            if let Some(tab) = tree.control_mut::<Tab>(t) {
                tab.set_checked(active);
            }
            tree.set_layer(t, page_tab_layer(active));
        }
    }

    /// Places the strip and the panel in `area`; the size inside the panel.
    fn layout(&self, tree: &mut Tree, area: Rect) -> [Unit; 2] {
        tree.set_rect(self.frame, area);
        let strip = Rect::new(
            TAB_STRIP_X,
            0.0,
            (area.w - TAB_STRIP_X).max(0.0),
            TAB_HEIGHT.min(area.h),
        );
        let cells = tab_cells(strip, self.tabs.len(), Some(&self.widths));
        for (&t, cell) in self.tabs.iter().zip(cells) {
            tree.set_rect(t, cell);
        }
        let y = TAB_HEIGHT - PAGE_OVERLAP;
        let item = Rect::new(0.0, y, area.w, (area.h - y).max(0.0));
        tree.set_rect(self.item, item);
        let body = page_item_client(item.w, item.h);
        tree.set_rect(self.body, body);
        [body.w, body.h]
    }

    /// Measures the tabs once all their labels are there; whether a width
    /// changed.
    fn measure(&mut self, tree: &mut Tree, res: &mut Resources) -> bool {
        let scale = *tree.scale();
        let widths: Option<Vec<Unit>> = self
            .tabs
            .iter()
            .map(|&t| {
                let tab = tree.control_mut::<Tab>(t)?;
                tab.native_width(res, &scale, t)
            })
            .collect();
        let Some(widths) = widths.filter(|w| *w != self.widths) else {
            return false;
        };
        self.widths = widths;
        true
    }

    /// The least width holding the tabs, and a bottom row `row` wide in the
    /// panel.
    fn least_width(&self, row: Unit) -> Unit {
        let [left, _, right, _] = PAGE_ITEM_BORDER;
        let strip = TAB_STRIP_X + self.widths.iter().sum::<Unit>();
        strip.max(row + left + right)
    }
}

/// An open template dialog.
#[derive(Debug)]
pub struct TemplatesDialog {
    /// Which one.
    pub dialog: Dialog,
    /// The template type: in Manage the shown tab's.
    pub template_type: u32,
    /// Manage's tabs.
    pages: Option<Pages>,
    /// The agent it is for (0: Code / Save over given data).
    pub agent: u32,
    window: FrameId,
    /// `(role, frame)`; the right-hand ones in placement order, rightmost
    /// first.
    buttons: Vec<(Role, FrameId)>,
    /// The bottom-left button.
    left: Option<FrameId>,
    /// Each button's width, [`Self::buttons`]' order then the bottom-left
    /// one: at least [`BUTTON_MIN_W`], grown to its label
    /// ([`Self::fit_buttons`]).
    widths: Vec<Unit>,
    list_box: Option<FrameId>,
    list: Option<FrameId>,
    rows: Vec<FrameId>,
    entries: Vec<Entry>,
    chosen: Option<usize>,
    summary: FrameId,
    code_edit: Option<FrameId>,
    name_edit: Option<FrameId>,
    /// `(label, the edit it labels)`.
    labels: Vec<(FrameId, FrameId)>,
    /// Each label's own width, [`Self::labels`]' order (Code; none until
    /// measured).
    label_ws: Vec<Unit>,
    /// The summary's widest line (Code's form takes it; 0 until measured).
    summary_w: Unit,
    /// The window's style ([`style_row`]).
    window_style: u32,
    /// The size the children were laid out at.
    laid: super::window_styles::LaidSize,
}

impl TemplatesDialog {
    /// Opens `dialog` for `template_type` and `agent` at its form's place
    /// (`form_origin`).
    #[allow(clippy::too_many_lines, reason = "one block per dialog's children")]
    pub fn open(tree: &mut Tree, dialog: Dialog, template_type: u32, agent: u32) -> Self {
        // Load / Save / Manage resize both ways, Code is fixed.
        let row = style_row(dialog, template_type);
        let window_style = row.style;
        let [left, top, right, bottom] = client_border(window_style);
        let client = client_size(dialog, template_type);
        let size = [client[0] + left + right, client[1] + top + bottom];
        let screen = tree.rect(tree.root()).unwrap_or_default();
        let [x, y] = form_origin(dialog, template_type, [screen.w, screen.h], size);
        let title = dialog.title(template_type);
        let mut spec = FrameSpec::new(
            Rect::new(x, y, size[0], size[1]),
            Box::new(Window::new(
                LabelText::client(title),
                TextSource::Authored(title),
                window_style,
                [0; 4],
            )),
        );
        // At least its design size (**OURS**: the client lets it shrink to
        // 250×150, its controls with it; Eden's three 100-wide buttons need
        // the design width). Code's size is its content's: a least size above
        // that would lift the window off its remembered place.
        let least = if dialog == Dialog::Code {
            [0.0; 2]
        } else {
            size
        };
        spec.nonclient = Some(row.nonclient_min(top, least));
        let root = tree.root();
        let window = tree.add(root, spec);
        tree.set_identity(window, None, Some("Templates"));
        // The dialog's own row, placed from it and saved on a
        // drop ([`pref_window`]).
        let (key, flags) = pref_window(dialog, template_type);
        tree.anchor_window(window, key, flags);
        let zero = Rect::default();
        let pages = (dialog == Dialog::Manage).then(|| Pages::add(tree, window, template_type));
        let parent = pages.as_ref().map_or(window, |p| p.body);
        let add_button = |tree: &mut Tree, role: Role| {
            let id = role.label();
            let b = Button::new(
                LabelText::client(id),
                TextSource::Authored(id),
                ButtonSkin::Standard,
            )
            .with_min_width(BUTTON_MIN_W);
            tree.add(parent, FrameSpec::new(zero, Box::new(b)))
        };
        // Code's row is placed Cancel, Save, Load, then Send to chat.
        let (right_roles, left_role, list, edits): (&[Role], Option<Role>, bool, (bool, bool)) =
            match dialog {
                Dialog::Load => (
                    &[Role::Cancel, Role::Load, Role::Open],
                    Some(Role::FolderAction),
                    true,
                    (false, false),
                ),
                Dialog::Save => (
                    &[Role::Cancel, Role::Save, Role::Open],
                    Some(Role::FolderAction),
                    true,
                    (false, true),
                ),
                Dialog::Code => (
                    &[Role::Cancel, Role::Save, Role::Load, Role::Send],
                    None,
                    false,
                    (true, true),
                ),
                Dialog::Manage => (
                    &[Role::Cancel, Role::Delete, Role::Rename, Role::Open],
                    Some(Role::FolderAction),
                    true,
                    (false, false),
                ),
            };
        let buttons: Vec<(Role, FrameId)> = right_roles
            .iter()
            .map(|&r| (r, add_button(tree, r)))
            .collect();
        // Manage's first button is Close.
        if dialog == Dialog::Manage
            && let Some(&(_, close)) = buttons.first()
            && let Some(b) = tree.control_mut::<Button>(close)
        {
            b.set_label_id(text::CLOSE);
        }
        let left_button = left_role.map(|r| add_button(tree, r));
        let (list_box, list) = if list {
            let b = tree.add(parent, FrameSpec::new(zero, Box::new(BorderBox)));
            tree.set_mouse_enabled(b, false);
            let l = tree.add(parent, FrameSpec::new(zero, Box::new(ScrollView::new(0.0))));
            (Some(b), Some(l))
        } else {
            (None, None)
        };
        let summary = tree.add(
            parent,
            FrameSpec::new(
                zero,
                Box::new(Summary {
                    skill: template_type == TYPE_SKILL,
                    ..Summary::default()
                }),
            ),
        );
        // The preview's pieces have tips.
        let mut labels = Vec::new();
        let mut add_edit = |tree: &mut Tree, label: u32, max: Option<u32>| {
            let l = Label::new(
                LabelText::client(label),
                TextSource::Authored(label),
                u32::MAX,
                0,
                LayoutFlags(LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP),
            );
            // Save's alone has a colour of its own.
            let l = if dialog == Dialog::Save {
                l.with_colour(HINT)
            } else {
                l
            };
            let l = tree.add(window, FrameSpec::new(zero, Box::new(l)));
            tree.set_mouse_enabled(l, false);
            let mut e = EditBox::new();
            if let Some(m) = max {
                e.set_max_char_count(m);
            }
            let id = tree.add(window, FrameSpec::new(zero, Box::new(e)));
            labels.push((l, id));
            id
        };
        let code_edit = edits.0.then(|| add_edit(tree, text::CODE_LABEL, None));
        let name_edit = edits
            .1
            .then(|| add_edit(tree, text::NAME_HINT, Some(NAME_MAX_CHARS)));
        // **OURS**: Escape on Cancel (the client's buttons here take no key).
        let cancel = buttons.first().map(|b| b.1);
        tree.set_cancel_button(window, cancel);
        let widths = vec![
            BUTTON_MIN_W;
            buttons
                .len()
                .saturating_add(usize::from(left_button.is_some()))
        ];
        let out = Self {
            dialog,
            template_type,
            pages,
            agent,
            window,
            buttons,
            left: left_button,
            widths,
            list_box,
            list,
            rows: Vec::new(),
            entries: Vec::new(),
            chosen: None,
            summary,
            code_edit,
            name_edit,
            labels,
            label_ws: Vec::new(),
            summary_w: 0.0,
            window_style,
            laid: super::window_styles::LaidSize::default(),
        };
        out.layout(tree);
        out.refresh_buttons(tree);
        tree.raise_top_level(window);
        out
    }

    /// The dialog's window.
    #[must_use]
    pub const fn window(&self) -> FrameId {
        self.window
    }

    /// After a grip drag, the children laid out again at the
    /// new size (each frame).
    pub fn follow_resize(&self, tree: &mut Tree) {
        if self.laid.changed(tree, self.window) {
            self.layout(tree);
        }
    }

    /// Places the children: Code's form ([`Self::layout_code`]), else the Load
    /// layout: the bottom row, then the summary, then the edits, then the list;
    /// Manage's inside the panel under its tabs.
    fn layout(&self, tree: &mut Tree) {
        self.laid.note(tree, self.window);
        if self.dialog == Dialog::Code {
            self.layout_code(tree);
            return;
        }
        let [left, top, right, bottom] = client_border(self.window_style);
        // The window's current client area (the list takes
        // what a resize adds, and gives way when the screen cuts the window
        // under its design size).
        let design = client_size(self.dialog, self.template_type);
        let [w, h] = tree.rect(self.window).map_or(design, |r| {
            [(r.w - left - right).max(0.0), (r.h - top - bottom).max(0.0)]
        });
        let ([left, top], [w, h]) = match &self.pages {
            Some(p) => ([0.0; 2], p.layout(tree, Rect::new(left, top, w, h))),
            None => ([left, top], [w, h]),
        };
        let button_h = button::native_height(tree.scale());
        let mut right = w;
        let row_y = h - button_h;
        for (&(_, id), &bw) in self.buttons.iter().zip(&self.widths) {
            if !tree.visible(id) {
                continue;
            }
            right -= bw;
            tree.set_rect(id, Rect::new(left + right, top + row_y, bw, button_h));
        }
        if let Some(id) = self.left {
            let bw = self.left_width();
            tree.set_rect(id, Rect::new(left, top + row_y, bw, button_h));
        }
        let mut bottom = row_y - ROW_GAP;
        let summary_h = self.summary_h(tree, w);
        bottom -= summary_h;
        tree.set_rect(self.summary, Rect::new(left, top + bottom, w, summary_h));
        bottom -= SUMMARY_GAP;
        for &(label, edit) in self.labels.iter().rev() {
            bottom -= EDIT_ROW_H;
            tree.set_rect(label, Rect::new(left, top + bottom, LABEL_W, EDIT_ROW_H));
            tree.set_rect(
                edit,
                Rect::new(left + LABEL_W, top + bottom, w - LABEL_W, EDIT_ROW_H),
            );
            bottom -= SUMMARY_GAP;
        }
        let list_rect = Rect::new(left, top, w, bottom.max(0.0));
        if let Some(b) = self.list_box {
            tree.set_rect(b, list_rect);
        }
        if let Some(l) = self.list {
            let [bl, bt, br, bb] = BOX_BORDER;
            let inner = Rect::new(
                list_rect.x + bl,
                list_rect.y + bt,
                (list_rect.w - bl - br).max(0.0),
                (list_rect.h - bt - bb).max(0.0),
            );
            tree.set_rect(l, inner);
            let row_w = (inner.w - SCROLL_ROOM).max(0.0);
            let mut y = 0.0;
            for &id in &self.rows {
                tree.set_rect(id, Rect::new(0.0, y, row_w, ROW_H));
                y += ROW_H;
            }
            if let Some(v) = tree.control_mut::<ScrollView>(l) {
                v.set_content_height(y);
            }
        }
    }

    /// Measures the summary's texts wrapped at its width; whether a height
    /// changed. A string still loading keeps one line.
    fn measure_summary(&self, tree: &mut Tree, res: &mut Resources) -> bool {
        use super::measure::{Measure, label_size, text_size};
        let scale = *tree.scale();
        let Some(w) = tree.rect(self.summary).map(|r| r.w).filter(|&w| w > 0.0) else {
            return false;
        };
        let Some(s) = tree.control_mut::<Summary>(self.summary) else {
            return false;
        };
        let title = Measure::wrapped(TITLE_STYLE, w);
        let mut slot = |slot: Option<&TextSlot>, m: Measure| {
            let label = LabelText::Client(TextSlot::new(slot?.key()));
            label_size(res, &scale, &label, &[], m).map(|size| size[1])
        };
        let header = slot(s.header.as_ref(), title).unwrap_or(0.0);
        let [key, attributes, profession, error] = [&s.key, &s.attributes, &s.profession, &s.error]
            .map(|text| slot(text.as_ref(), Measure::wrapped(u32::MAX, w)).unwrap_or(0.0));
        let name = s
            .literal
            .as_ref()
            .map_or(0.0, |t| text_size(res, &scale, t, &[], title)[1]);
        let heights = TextHeights {
            header,
            name,
            key,
            attributes,
            profession,
            error,
        };
        let changed = s.heights != heights;
        s.heights = heights;
        changed
    }

    /// The summary's height in a dialog `w` wide, by what it shows.
    fn summary_h(&self, tree: &mut Tree, w: Unit) -> Unit {
        let scale = *tree.scale();
        tree.control_mut::<Summary>(self.summary)
            .map_or(0.0, |s| s.height(&scale, w))
    }

    /// Code's form (every gap `default_text_height · 0.5`): the summary on top,
    /// then the name row (the label at its own width and the edit's height, the
    /// edit at least 300 wide to the right edge), then the code row, then the buttons from the right at least
    /// [`BUTTON_MIN_W`] wide (cancel, save, load; then send to chat). The
    /// window takes the form's size.
    fn layout_code(&self, tree: &mut Tree) {
        let [left, top, right, bottom] = client_border(self.window_style);
        let scale = *tree.scale();
        let gap = text_height(u32::MAX, &scale) * 0.5;
        let edit_h = edit_box::native_height(&scale);
        let button_h = button::native_height(&scale);
        let shown: Vec<Unit> = self
            .buttons
            .iter()
            .zip(&self.widths)
            .filter(|&(&(_, id), _)| tree.visible(id))
            .map(|(_, &bw)| bw)
            .collect();
        let row_w = shown.iter().sum::<Unit>()
            + gap * Unit::from(u16::try_from(shown.len().saturating_sub(1)).unwrap_or(0));
        let label_w = |i: usize| self.label_ws.get(i).copied().unwrap_or(LABEL_W);
        let w = (0..self.labels.len())
            .map(|i| label_w(i) + gap + CODE_EDIT_W)
            .fold(row_w.max(self.summary_w), Unit::max);
        let summary_h = self.summary_h(tree, w);
        tree.set_rect(self.summary, Rect::new(left, top, w, summary_h));
        let mut y = summary_h + gap;
        for edit in [self.name_edit, self.code_edit].into_iter().flatten() {
            let mut x = 0.0;
            if let Some(i) = self.labels.iter().position(|l| l.1 == edit)
                && let Some(&(label, _)) = self.labels.get(i)
            {
                tree.set_rect(label, Rect::new(left, top + y, label_w(i), edit_h));
                x = label_w(i) + gap;
            }
            tree.set_rect(edit, Rect::new(left + x, top + y, w - x, edit_h));
            y += edit_h + gap;
        }
        let mut x = w;
        for (&(_, id), &bw) in self.buttons.iter().zip(&self.widths) {
            if !tree.visible(id) {
                continue;
            }
            x -= bw;
            tree.set_rect(id, Rect::new(left + x, top + y, bw, button_h));
            x -= gap;
        }
        // One more half line under the buttons.
        let h = y + button_h + gap;
        if let Some(r) = tree.rect(self.window) {
            let size = [w + left + right, h + top + bottom];
            tree.set_rect(self.window, Rect::new(r.x, r.y, size[0], size[1]));
        }
    }

    /// The list's entries (directories first, as the host orders them).
    pub fn set_entries(&mut self, tree: &mut Tree, entries: Vec<Entry>) {
        let Some(list) = self.list else {
            return;
        };
        for id in self.rows.drain(..) {
            tree.remove(id);
        }
        for e in &entries {
            let row = EntryRow {
                text: RichText::from_text(&String::from_utf16_lossy(&e.name)),
                directory: e.directory,
                chosen: false,
            };
            let id = tree.add(list, FrameSpec::new(Rect::default(), Box::new(row)));
            self.rows.push(id);
        }
        self.entries = entries;
        self.chosen = None;
        self.layout(tree);
        self.refresh_buttons(tree);
    }

    /// Chooses the first template entry (not a directory), as a press would
    /// (the shot pages).
    pub fn choose_first_template(&mut self, tree: &mut Tree) {
        self.chosen = self.entries.iter().position(|e| !e.directory);
        self.refresh_buttons(tree);
    }

    /// Chooses `entry`, as a press on its row would; nothing when it is not
    /// listed.
    pub fn choose(&mut self, tree: &mut Tree, entry: &Entry) {
        self.chosen = self.entries.iter().position(|e| e == entry);
        self.refresh_buttons(tree);
    }

    /// How far the list is scrolled.
    pub fn list_pos(&self, tree: &mut Tree) -> i32 {
        self.list
            .and_then(|l| tree.control_mut::<ScrollView>(l))
            .map_or(0, |v| v.pos())
    }

    /// Scrolls the list to `pos`, as far as its rows go.
    pub fn set_list_pos(&self, tree: &mut Tree, pos: i32) {
        if let Some(l) = self.list
            && let Some(rect) = tree.rect(l)
            && let Some(v) = tree.control_mut::<ScrollView>(l)
        {
            v.fit(rect);
            v.set_pos(pos);
        }
    }

    /// Manage's tab for `template_type`.
    #[cfg(any(test, feature = "test-support"))]
    pub fn tab(&self, template_type: u32) -> Option<FrameId> {
        let tabs = &self.pages.as_ref()?.tabs;
        tabs.iter()
            .zip(PAGE_TYPES)
            .find(|&(_, t)| t == template_type)
            .map(|(&f, _)| f)
    }

    /// The chosen entry.
    #[must_use]
    pub fn chosen(&self) -> Option<&Entry> {
        self.entries.get(self.chosen?)
    }

    /// The summary: the client's composed message, or a literal line (the
    /// template's name), or nothing.
    pub fn set_summary(&self, tree: &mut Tree, key: Option<StringKey>, literal: Option<&[u16]>) {
        if let Some(s) = tree.control_mut::<Summary>(self.summary) {
            s.key = key.map(|k| TextSlot::renew(s.key.take(), k));
            s.literal = literal.map(|u| RichText::from_text(&String::from_utf16_lossy(u)));
        }
        self.layout(tree);
    }

    /// The template's name over the summary, if it shows one.
    #[cfg(any(test, feature = "test-support"))]
    pub fn heading(&self, tree: &mut Tree) -> Option<String> {
        let summary = tree.control_mut::<Summary>(self.summary)?;
        let runs = &summary.literal.as_ref()?.runs;
        let chars = runs.iter().filter_map(|r| match &r.content {
            RunContent::Text(chars) => Some(chars.iter()),
            RunContent::Slot(_) => None,
        });
        Some(chars.flatten().collect())
    }

    /// The summary's header: string `0xe618` (skills) / `0xe617` (equipment)
    /// with the agent's name, only with an agent.
    pub fn set_header(&self, tree: &mut Tree, key: Option<StringKey>) {
        if let Some(s) = tree.control_mut::<Summary>(self.summary) {
            s.header = key.map(TextSlot::new);
        }
        self.layout(tree);
    }

    /// The skill summary's attribute line (hidden without one;
    /// `eden_client::template::apply::attribute_line`).
    pub fn set_attributes(&self, tree: &mut Tree, key: Option<StringKey>) {
        if let Some(s) = tree.control_mut::<Summary>(self.summary) {
            s.attributes = key.map(TextSlot::new);
        }
        self.layout(tree);
    }

    /// The summary's error line: why the chosen template does not decode.
    pub fn set_error(&self, tree: &mut Tree, key: Option<StringKey>) {
        if let Some(s) = tree.control_mut::<Summary>(self.summary) {
            s.error = key.map(TextSlot::new);
        }
        self.layout(tree);
    }

    /// The summary's bar: the shown template's eight skills, or none.
    pub fn set_summary_bar(&self, tree: &mut Tree, bar: Option<[SummarySkill; SUMMARY_SLOTS]>) {
        if let Some(s) = tree.control_mut::<Summary>(self.summary) {
            s.bar = bar;
        }
        self.layout(tree);
    }

    /// An equipment template's preview: its profession's name (`None`: the
    /// armour names none) over its pieces; `None`: no template.
    pub fn set_equipment(
        &self,
        tree: &mut Tree,
        profession: Option<StringKey>,
        equip: Option<equip::EquipSummary>,
    ) {
        if let Some(s) = tree.control_mut::<Summary>(self.summary) {
            s.profession = profession.map(|k| TextSlot::renew(s.profession.take(), k));
            s.equip = equip;
        }
        self.layout(tree);
    }

    /// The preview's cell under the pointer: the piece, the row (0 the
    /// piece itself, then its upgrades) and its rect on the screen.
    pub fn hovered_piece(&self, tree: &mut Tree) -> Option<(usize, usize, Rect)> {
        self.summary_at_pointer(tree, Summary::piece_at)
    }

    /// The bar's icon under the pointer (a slot, also an empty one) and its
    /// rect on the screen.
    pub fn hovered_slot(&self, tree: &mut Tree) -> Option<(usize, Rect)> {
        self.summary_at_pointer(tree, Summary::slot_at)
    }

    /// `at(summary, its rect, the scale, the pointer)` while the pointer is on
    /// the summary.
    fn summary_at_pointer<T>(
        &self,
        tree: &mut Tree,
        at: impl FnOnce(&Summary, Rect, &super::UiScale, [Unit; 2]) -> Option<T>,
    ) -> Option<T> {
        if tree.hovered() != Some(self.summary) {
            return None;
        }
        let p = tree.pointer()?;
        let r = tree.abs_rect(self.summary)?;
        let scale = *tree.scale();
        at(tree.control_mut::<Summary>(self.summary)?, r, &scale, p)
    }

    /// Enables the actions on the template itself: Save, Send to chat and
    /// Delete.
    pub fn set_action_enabled(&self, tree: &mut Tree, enabled: bool) {
        for &(role, id) in &self.buttons {
            if matches!(role, Role::Save | Role::Send | Role::Delete) {
                tree.set_enabled(id, enabled);
            }
        }
    }

    /// Enables Load: the host's verdict.
    pub fn set_load_enabled(&self, tree: &mut Tree, enabled: bool) {
        for &(role, id) in &self.buttons {
            if role == Role::Load {
                tree.set_enabled(id, enabled);
            }
        }
    }

    /// The Load button's tip: why the template cannot be loaded; `None` takes
    /// it away.
    pub fn set_load_tip(&self, tree: &mut Tree, tip: Option<StringKey>) {
        for &(role, id) in &self.buttons {
            if role == Role::Load
                && let Some(b) = tree.control_mut::<Button>(id)
            {
                b.set_tip(tip);
            }
        }
    }

    /// The code edit's text (Code).
    #[must_use]
    pub fn code(&self, tree: &mut Tree) -> Vec<u16> {
        Self::edit_units(tree, self.code_edit)
    }

    /// The name edit's text (Save, Code).
    #[must_use]
    pub fn name(&self, tree: &mut Tree) -> Vec<u16> {
        Self::edit_units(tree, self.name_edit)
    }

    fn edit_units(tree: &mut Tree, edit: Option<FrameId>) -> Vec<u16> {
        edit.and_then(|id| tree.control_mut::<EditBox>(id))
            .map_or_default(|e| e.typed_units().to_vec())
    }

    /// Puts `units` in the code edit.
    pub fn set_code(&self, tree: &mut Tree, units: &[u16]) {
        if let Some(e) = self
            .code_edit
            .and_then(|id| tree.control_mut::<EditBox>(id))
        {
            let _ = e.set_text(units);
        }
    }

    /// Puts `units` in the name edit.
    pub fn set_name(&self, tree: &mut Tree, units: &[u16]) {
        if let Some(e) = self
            .name_edit
            .and_then(|id| tree.control_mut::<EditBox>(id))
        {
            let _ = e.set_text(units);
        }
    }

    /// The name edit's text from a resolved string, its literal values (a coded
    /// name's) filled in: for a template made from an agent (strings `0xac80` /
    /// `0xea33` with the agent's name).
    pub fn set_name_resolved(&self, tree: &mut Tree, text: &UiText) {
        let values = slot_values(text);
        let mut s = String::new();
        for run in &text.rich().runs {
            match &run.content {
                RunContent::Text(chars) => s.extend(chars.iter()),
                RunContent::Slot(i) => match values.get(usize::from(*i)) {
                    Some(SlotValue::Glyphs(g)) => s.push_str(g),
                    Some(SlotValue::Authored(a)) => s.push_str(a),
                    None => {}
                },
            }
        }
        let units: Vec<u16> = s.encode_utf16().collect();
        self.set_name(tree, &units);
    }

    /// The bottom-left button's width.
    fn left_width(&self) -> Unit {
        self.widths
            .get(self.buttons.len())
            .copied()
            .unwrap_or(BUTTON_MIN_W)
    }

    /// Each frame: every button as wide as its label needs (at least
    /// [`BUTTON_MIN_W`]; a label still loading keeps it), and the window's
    /// least width holding the bottom row (**OURS**: the forms' 400-unit
    /// frame cuts the row in longer languages). Lays out again on a change.
    pub fn fit_buttons(&mut self, tree: &mut Tree, res: &mut Resources) {
        let scale = *tree.scale();
        let mut ids: Vec<u32> = self.buttons.iter().map(|&(r, _)| r.label()).collect();
        if self.dialog == Dialog::Manage
            && let Some(first) = ids.first_mut()
        {
            *first = text::CLOSE;
        }
        if self.left.is_some() {
            ids.push(Role::FolderAction.label());
        }
        let widths: Vec<Unit> = ids
            .iter()
            .zip(&self.widths)
            .map(|(&id, &was)| button_width(res, &scale, id).unwrap_or(was))
            .collect();
        let mut changed = widths != self.widths;
        self.widths = widths;
        if self.dialog == Dialog::Code {
            // No wider than the screen: a longer line wraps there.
            let [left, _, right, _] = client_border(self.window_style);
            let screen = tree.rect(tree.root()).map_or(Unit::MAX, |r| r.w);
            let summary_w = self
                .summary_width(tree, res)
                .min((screen - left - right).max(0.0));
            changed |= (summary_w - self.summary_w).abs() > 0.01;
            self.summary_w = summary_w;
            let label_ws: Vec<Unit> = self
                .labels
                .iter()
                .map(|&(_, edit)| self.label_width(res, &scale, edit))
                .collect();
            changed |= label_ws != self.label_ws;
            self.label_ws = label_ws;
        } else {
            let [left, _, right, _] = client_border(self.window_style);
            let row = self.row_width();
            let inner = self.pages.as_mut().map_or(row, |p| {
                changed |= p.measure(tree, res);
                p.least_width(row)
            });
            let least = inner + left + right;
            // A window narrower than its row grows to it, its left edge kept.
            if let Some(r) = tree.rect(self.window)
                && r.w < least
            {
                tree.set_min_size(self.window, [least, 0.0]);
                tree.set_rect(self.window, Rect::new(r.x, r.y, least, r.h));
                changed = true;
            }
        }
        if changed {
            self.layout(tree);
        }
        if self.measure_summary(tree, res) {
            self.layout(tree);
        }
    }

    /// The width of the text beside `edit` ([`LABEL_W`] while it loads).
    fn label_width(&self, res: &mut Resources, scale: &super::UiScale, edit: FrameId) -> Unit {
        use super::measure::{Measure, label_size};
        let id = if Some(edit) == self.code_edit {
            text::CODE_LABEL
        } else {
            text::NAME_HINT
        };
        let m = Measure::line(u32::MAX);
        label_size(res, scale, &LabelText::client(id), &[], m).map_or(LABEL_W, |s| s[0])
    }

    /// The summary's widest text, unwrapped (one still loading
    /// counts 0), or the preview's row.
    fn summary_width(&self, tree: &mut Tree, res: &mut Resources) -> Unit {
        use super::measure::{Measure, label_size, text_size};
        let scale = *tree.scale();
        let Some(s) = tree.control_mut::<Summary>(self.summary) else {
            return 0.0;
        };
        let title = Measure::line(TITLE_STYLE);
        let m = Measure::line(u32::MAX);
        let keys: Vec<(StringKey, Measure)> = [
            (&s.header, title),
            (&s.key, m),
            (&s.profession, m),
            (&s.attributes, m),
            (&s.error, m),
        ]
        .into_iter()
        .filter_map(|(slot, m)| Some((slot.as_ref()?.key(), m)))
        .collect();
        let literal = s.literal.clone();
        let row = s.equip.as_ref().map_or(0.0, equip::EquipSummary::width);
        let mut widest = literal.map_or(0.0, |t| text_size(res, &scale, &t, &[], title)[0]);
        widest = widest.max(row);
        for (key, m) in keys {
            let label = LabelText::Client(TextSlot::new(key));
            let w = label_size(res, &scale, &label, &[], m).map_or(0.0, |s| s[0]);
            widest = widest.max(w);
        }
        widest
    }

    /// The bottom row's least width: every button side by side, the
    /// action and Open counted once (only one of them shows).
    fn row_width(&self) -> Unit {
        let width = |role: Role| {
            self.buttons
                .iter()
                .zip(&self.widths)
                .find(|&(&(r, _), _)| r == role)
                .map_or(0.0, |(_, &w)| w)
        };
        let all: Unit = self
            .buttons
            .iter()
            .zip(&self.widths)
            .filter(|&(&(r, _), _)| r != Role::Open)
            .map(|(_, &w)| w)
            .sum();
        let partner = match self.dialog {
            Dialog::Load => width(Role::Load),
            Dialog::Save => width(Role::Save),
            Dialog::Manage => width(Role::Delete),
            Dialog::Code => 0.0,
        };
        let left = self.left.map_or(0.0, |_| self.left_width());
        all + (width(Role::Open) - partner).max(0.0) + left
    }

    /// The open button replaces the action while a directory is chosen.
    fn refresh_buttons(&self, tree: &mut Tree) {
        let directory = self.chosen().is_some_and(|e| e.directory);
        let chosen = self.chosen.is_some();
        for &(role, id) in &self.buttons {
            match role {
                Role::Open => tree.set_visible(id, directory),
                Role::Load if self.dialog == Dialog::Load => tree.set_visible(id, !directory),
                Role::Save if self.dialog == Dialog::Save => tree.set_visible(id, !directory),
                // Delete and Open share a place: Open replaces Delete while a
                // folder is chosen.
                Role::Delete => {
                    tree.set_visible(id, !directory);
                    tree.set_enabled(id, chosen && !directory);
                }
                Role::Rename => tree.set_enabled(id, chosen && !directory),
                _ => {}
            }
        }
        for (i, &id) in self.rows.iter().enumerate() {
            if let Some(r) = tree.control_mut::<EntryRow>(id) {
                r.chosen = self.chosen == Some(i);
            }
        }
        self.layout(tree);
    }

    /// Manage's page `template_type`: its tab checked and an empty summary of
    /// its type. The host lists its directory.
    fn show_page(&mut self, tree: &mut Tree, template_type: u32) {
        self.template_type = template_type;
        if let Some(p) = &self.pages {
            p.choose(tree, template_type);
        }
        if let Some(s) = tree.control_mut::<Summary>(self.summary) {
            *s = Summary {
                skill: template_type == TYPE_SKILL,
                ..Summary::default()
            };
        }
        self.layout(tree);
    }

    /// A notify for the dialog.
    pub fn notify(&mut self, tree: &mut Tree, notify: Notify) -> TemplatesNotify {
        if let Notify::CheckedOn(f) | Notify::Activated(f) = notify
            && let Some(page) = self.pages.as_ref().and_then(|p| p.type_of(f))
        {
            if page == self.template_type {
                return TemplatesNotify::Consumed;
            }
            self.show_page(tree, page);
            return TemplatesNotify::Page;
        }
        match notify {
            Notify::CloseClicked(f) | Notify::EscapeClosed(f) if f == self.window => {
                return TemplatesNotify::Closed;
            }
            Notify::EditChanged(f) if Some(f) == self.code_edit || Some(f) == self.name_edit => {
                return TemplatesNotify::Edited;
            }
            Notify::Activated(f) => {
                if let Some(i) = self.rows.iter().position(|&r| r == f) {
                    self.chosen = Some(i);
                    self.refresh_buttons(tree);
                    return TemplatesNotify::Chosen(i);
                }
                if Some(f) == self.left {
                    return TemplatesNotify::FolderAction;
                }
                if let Some(&(role, _)) = self.buttons.iter().find(|b| b.1 == f) {
                    return match role {
                        Role::Cancel => TemplatesNotify::Closed,
                        Role::Load => TemplatesNotify::Load,
                        Role::Save => TemplatesNotify::Save,
                        Role::Open => TemplatesNotify::Open,
                        Role::FolderAction => TemplatesNotify::FolderAction,
                        Role::Send => TemplatesNotify::Send,
                        Role::Delete => TemplatesNotify::Delete,
                        Role::Rename => TemplatesNotify::Rename,
                    };
                }
            }
            _ => {}
        }
        TemplatesNotify::Pass(notify)
    }

    /// Closes it.
    pub fn close(self, tree: &mut Tree) {
        tree.set_cancel_button(self.window, None);
        tree.remove(self.window);
    }
}

/// The client area of `dialog`: the form's [`FORM_SIZE`] frame less the
/// window's client border; Code's first-frame stand-in, a skill template's
/// grown by its summary bar ([`summary_h`]).
fn client_size(dialog: Dialog, template_type: u32) -> [Unit; 2] {
    if dialog == Dialog::Code {
        let [w, h] = CLIENT_CODE;
        return [w, h + summary_h(template_type, w) - SUMMARY_H];
    }
    let [left, top, right, bottom] = client_border(style::CAPTION | style::BUTTON_AREA);
    [FORM_SIZE[0] - left - right, FORM_SIZE[1] - top - bottom]
}

/// The dialog's row in the window style table, codes `0x42`–`0x48` by dialog
/// and template type. Without the table its style is 0: no caption, no resize.
fn style_row(dialog: Dialog, template_type: u32) -> super::window_styles::StyleRow {
    let equipment = template_type == TYPE_EQUIPMENT;
    let code = match dialog {
        Dialog::Code if equipment => 0x42,
        Dialog::Code => 0x43,
        Dialog::Load if equipment => 0x44,
        Dialog::Load => 0x45,
        Dialog::Manage => 0x46,
        Dialog::Save if equipment => 0x47,
        Dialog::Save => 0x48,
    };
    super::window_styles::dialog(code)
}

/// Where `dialog`'s place is kept, and the edges its default keeps to.
fn pref_window(dialog: Dialog, template_type: u32) -> (super::layout::WindowKey, u32) {
    use super::layout::WindowKey;
    use super::layout::frame_flags::{LEFT, TOP};
    let equipment = template_type == TYPE_EQUIPMENT;
    match dialog {
        Dialog::Code => (CODE_WINDOW, LEFT | TOP),
        Dialog::Load => (WindowKey(0x59), LEFT | TOP),
        Dialog::Manage => (WindowKey(0x5b), 0),
        Dialog::Save if equipment => (WindowKey(0x5c), LEFT | TOP),
        Dialog::Save => (WindowKey(0x5d), LEFT | TOP),
    }
}

/// `dialog`'s default top-left on a `screen`-sized root for a frame `size`: the
/// `lt` rows as they stand, `TempltManage` kept at its centre's offset from the
/// screen's centre.
fn form_origin(
    dialog: Dialog,
    template_type: u32,
    screen: [Unit; 2],
    size: [Unit; 2],
) -> [Unit; 2] {
    let pick = |[skill, equipment]: [[Unit; 2]; 2]| {
        if template_type == TYPE_EQUIPMENT {
            equipment
        } else {
            skill
        }
    };
    match dialog {
        Dialog::Code => pick(FORM_CODE_AT),
        Dialog::Load => pick(FORM_LOAD_AT),
        Dialog::Save => pick(FORM_SAVE_AT),
        Dialog::Manage => {
            let [x, y] = FORM_MANAGE_AT;
            [
                (screen[0] * 0.5 - DESIGN[0] * 0.5 + x + FORM_SIZE[0] * 0.5 - size[0] * 0.5)
                    .trunc(),
                (screen[1] * 0.5 - DESIGN[1] * 0.5 + y + FORM_SIZE[1] * 0.5 - size[1] * 0.5)
                    .trunc(),
            ]
        }
    }
}

/// The summary's height in a dialog `w` wide: [`SUMMARY_H`]'s text, and for
/// a skill template the bar under it.
fn summary_h(template_type: u32, w: Unit) -> Unit {
    if template_type == TYPE_SKILL {
        SUMMARY_H + SUMMARY_BAR_GAP + summary_bar_side(w)
    } else {
        SUMMARY_H
    }
}

/// A push button's width for client string `id` on one line: the label and
/// the button's client border, at least [`BUTTON_MIN_W`]; `None` while the
/// string loads.
fn button_width(res: &mut Resources, scale: &super::UiScale, id: u32) -> Option<Unit> {
    use super::measure::{Measure, string_size};
    let [w, _] = string_size(res, scale, id, Measure::line(u32::MAX)).filter(|&[w, _]| w > 0.0)?;
    Some((w + button::BORDER_SUM[0]).max(BUTTON_MIN_W))
}

/// The name edit's most characters (the count holds the terminator).
pub const NAME_MAX_CHARS: u32 = 0x104;

/// One list row: the name, the selection art while chosen; a press chooses it.
#[derive(Debug)]
struct EntryRow {
    text: RichText,
    directory: bool,
    chosen: bool,
}

impl Control for EntryRow {
    fn kind(&self) -> &'static str {
        "template_entry"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let r = view.rect;
        if self.chosen
            && let Some(&art) = SELECTION.get(1)
        {
            skin::nine_slice(out, res, art, r, view.scale, [0xff; 4], Blend::Alpha);
        }
        let colour = if self.chosen {
            CHOSEN
        } else if self.directory {
            DIRECTORY
        } else {
            ROW
        };
        let req = TextRequest {
            text: &self.text,
            rect: Rect::new(r.x + ROW_TEXT_X, r.y, (r.w - ROW_TEXT_X).max(0.0), r.h),
            style: u32::MAX,
            extra_effects: 0,
            colour: Some(colour),
            flags: LayoutFlags(LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP),
            hovered_anchor: None,
            slots: &[],
            frame: view.id,
            generation: 0,
        };
        let _ = frame_text(out, res, &req, view);
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        matches!(ev, FrameEvent::Press(_)).then_some(Notify::Activated(view.id))
    }
}

/// One icon of a skill template's bar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SummarySkill {
    /// The icon file; `None` draws the empty slot.
    pub icon: Option<u32>,
    /// The elite border.
    pub elite: bool,
    /// The combo badge the skill provides (`provided_combo`); `None` for
    /// none. The icon has no agent, so it shows this badge alone: no required
    /// link, no weapon, nothing failed.
    pub combo: Option<u32>,
}

/// The summary: a literal line over a client message, and for a skill template
/// its bar: the text on top, 2, then the eight icons side by side, each a
/// square of an eighth of the width. Top down: the header or the literal name
/// (both in [`TITLE_STYLE`]),
/// the profession line, the attribute line (when shown; each followed by 2),
/// the bar, then `default_text_height · 0.5` and the error line. An equipment
/// template has its profession's name and its pieces there ([`equip`]). Every
/// text wraps at the summary's width and takes its measured height.
#[derive(Debug, Default)]
struct Summary {
    /// A skill template's: the bar's row is always there.
    skill: bool,
    header: Option<TextSlot>,
    literal: Option<RichText>,
    key: Option<TextSlot>,
    attributes: Option<TextSlot>,
    bar: Option<[SummarySkill; SUMMARY_SLOTS]>,
    /// An equipment template's profession line and pieces.
    profession: Option<TextSlot>,
    equip: Option<equip::EquipSummary>,
    error: Option<TextSlot>,
    heights: TextHeights,
}

/// The summary's texts' heights, wrapped ([`TemplatesDialog::measure_summary`]);
/// 0 until measured.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct TextHeights {
    header: Unit,
    name: Unit,
    key: Unit,
    attributes: Unit,
    profession: Unit,
    error: Unit,
}

impl Summary {
    /// The texts above the bar, top down (header, name, message, attributes,
    /// profession): each shown one's top and height, at least a line of its
    /// style, and where the bar starts. Layout, draw and hit test all place by it.
    fn rows(&self, scale: &super::UiScale) -> ([Option<[Unit; 2]>; 5], Unit) {
        let h = &self.heights;
        let [title, line] = [TITLE_STYLE, u32::MAX].map(|s| text_height(s, scale));
        let mut y = 0.0;
        let rows = [
            (self.header.is_some(), h.header, title),
            (self.literal.is_some(), h.name, title),
            (self.key.is_some(), h.key, line),
            (self.attributes.is_some(), h.attributes, line),
            (self.profession.is_some(), h.profession, line),
        ]
        .map(|(shown, h, line)| {
            shown.then(|| {
                let row = [y, h.max(line)];
                y += h.max(line) + SUMMARY_BAR_GAP;
                row
            })
        });
        (rows, y)
    }

    /// The gap the preview keeps over its row for a profession line that is
    /// not there (its text has no height then, the trim under it stays).
    fn preview_gap(&self) -> Unit {
        if self.profession.is_some() {
            0.0
        } else {
            SUMMARY_BAR_GAP
        }
    }

    /// The preview's cell under `p`, in a summary at `r`.
    fn piece_at(
        &self,
        r: Rect,
        scale: &super::UiScale,
        p: [Unit; 2],
    ) -> Option<(usize, usize, Rect)> {
        let above = self.rows(scale).1;
        self.equip
            .as_ref()?
            .cell_at([r.x, r.y + above + self.preview_gap()], p)
    }

    /// The bar's icon under `p`, as [`Self::piece_at`]; none without a bar.
    fn slot_at(&self, r: Rect, scale: &super::UiScale, p: [Unit; 2]) -> Option<(usize, Rect)> {
        self.bar.as_ref()?;
        let y = r.y + self.rows(scale).1;
        let side = summary_bar_side(r.w);
        (0..SUMMARY_SLOTS)
            .zip(0u8..)
            .map(|(i, n)| (i, Rect::new(r.x + side * Unit::from(n), y, side, side)))
            .find(|(_, icon)| icon.hit(p))
    }

    /// Its height in a summary `w` wide; a skill summary always holds its bar.
    fn height(&self, scale: &super::UiScale, w: Unit) -> Unit {
        let line = text_height(u32::MAX, scale);
        let mut h = self.rows(scale).1;
        if self.skill || self.bar.is_some() {
            h += summary_bar_side(w);
        } else if let Some(e) = &self.equip {
            h += self.preview_gap() + e.height();
        } else {
            h = (h - SUMMARY_BAR_GAP).max(0.0);
        }
        if self.error.is_some() {
            h += line * 0.5 + self.heights.error.max(line);
        }
        h
    }
}

/// One summary text from `slot` in `rect`, in `style` and `colour`, its literal
/// values filled in. A pending string draws nothing but keeps its line.
fn summary_line(
    out: &mut DrawList,
    res: &mut Resources,
    view: &FrameView<'_>,
    rect: Rect,
    slot: Option<&TextSlot>,
    (style, colour): (u32, Option<[u8; 4]>),
) {
    let Some(slot) = slot else {
        return;
    };
    if let Some((t, generation)) = shown(slot, res.strings()) {
        let slots = match &t {
            Shown::Text(resolved) => slot_values(resolved),
            Shown::Digits(_) => Vec::new(),
        };
        let req = TextRequest {
            text: t.rich(),
            rect,
            style,
            extra_effects: 0,
            colour,
            flags: LayoutFlags(0),
            hovered_anchor: None,
            slots: &slots,
            frame: view.id,
            generation,
        };
        let _ = frame_text(out, res, &req, view);
    }
}

/// The summary bar's icons.
const SUMMARY_SLOTS: usize = 8;
/// The gap between the text and the icons.
const SUMMARY_BAR_GAP: Unit = 2.0;

/// The summary bar's icon side for a summary `w` wide (`w · 0.125`).
fn summary_bar_side(w: Unit) -> Unit {
    w * 0.125
}

impl Control for Summary {
    fn kind(&self) -> &'static str {
        "template_summary"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let r = view.rect;
        let line = text_height(u32::MAX, view.scale);
        let ([header, name, key, attributes, profession], above) = self.rows(view.scale);
        let at = |row: Option<[Unit; 2]>| {
            let [y, h] = row.unwrap_or_default();
            Rect::new(r.x, r.y + y, r.w, h)
        };
        if let Some(t) = &self.literal {
            let req = TextRequest {
                text: t,
                rect: at(name),
                style: TITLE_STYLE,
                extra_effects: 0,
                colour: Some(CHOSEN),
                flags: LayoutFlags(0),
                hovered_anchor: None,
                slots: &[],
                frame: view.id,
                generation: 0,
            };
            let _ = frame_text(out, res, &req, view);
        }
        let refused = self.equip.as_ref().and_then(|e| e.refused);
        for (row, slot, look) in [
            (header, &self.header, (TITLE_STYLE, Some(CHOSEN))),
            (key, &self.key, (u32::MAX, None)),
            (attributes, &self.attributes, (u32::MAX, None)),
            (profession, &self.profession, (u32::MAX, refused)),
        ] {
            summary_line(out, res, view, at(row), slot.as_ref(), look);
        }
        let mut y = r.y + above;
        if self.skill || self.bar.is_some() {
            let side = summary_bar_side(r.w);
            for (i, s) in self.bar.iter().flatten().enumerate() {
                let x = r.x + side * Unit::from(u8::try_from(i).unwrap_or(0));
                let icon = Rect::new(x, y, side, side);
                super::skillbar::slot::draw_skill_icon(
                    s.icon,
                    u32::from(s.elite),
                    icon,
                    [0xff; 4],
                    out,
                    res,
                    view.scale,
                );
                if let Some(kind) = s.combo {
                    let badge = Stipulations {
                        kind,
                        link: NO_COMBO,
                        weapon: NO_WEAPON,
                        failed: false,
                    };
                    super::skillbar::slot::draw_stipulations(&badge, icon, out, res, view.scale);
                }
            }
            y += side;
        } else if let Some(e) = &self.equip {
            y += self.preview_gap();
            e.draw([r.x, y], out, res, view.scale);
            y += e.height();
        } else {
            y -= SUMMARY_BAR_GAP;
        }
        summary_line(
            out,
            res,
            view,
            Rect::new(r.x, y + line * 0.5, r.w, self.heights.error.max(line)),
            self.error.as_ref(),
            (u32::MAX, None),
        );
    }
}

#[cfg(test)]
mod summary_width_tests {
    use super::*;
    use crate::game::test_support;

    /// **The Code dialog is as wide as its summary's widest line** (a Polish
    /// attribute line ran 92 px past the dialog at Level3): the form takes
    /// the summary's measured width when that is wider than the rows. A
    /// short line leaves the form's width. Fails when the summary is not
    /// measured (the rows' width only).
    #[test]
    fn the_code_dialog_holds_its_widest_summary_line() {
        let mut tree = test_support::tree([1600, 900]);
        let mut res = test_support::resources();
        test_support::insert_ascii_faces(&mut res);
        let mut d = TemplatesDialog::open(&mut tree, Dialog::Code, TYPE_SKILL, 0);
        let units = |s: &str| s.encode_utf16().collect::<Vec<u16>>();
        d.set_summary(&mut tree, None, Some(&units("Short")));
        d.fit_buttons(&mut tree, &mut res);
        let narrow = tree.rect(d.window).expect("the window").w;
        let long = "Healing_Prayers_5,_Hammer_Mastery_6,_Axe_Mastery_9,_Swordsmanship_12,_Tactics_3,\
                    _Strength_11,_Protection_Prayers_8,_Divine_Favor_10";
        d.set_summary(&mut tree, None, Some(&units(long)));
        d.fit_buttons(&mut tree, &mut res);
        let text = crate::game::measure::text_size(
            &mut res,
            tree.scale(),
            &RichText::from_text(long),
            &[],
            crate::game::measure::Measure::line(u32::MAX),
        )[0];
        assert!(
            text > narrow,
            "the line is wider than the form: {text} vs {narrow}"
        );
        let summary = tree.rect(d.summary).expect("the summary");
        assert!(summary.w >= text, "{} < {text}", summary.w);
        assert!(tree.rect(d.window).expect("the window").w > narrow);
    }

    /// A Code dialog dragged away opens there again, for the other template
    /// type too. **Fails if** it opens at its form's place each time.
    #[test]
    fn the_code_dialog_opens_where_it_was_left() {
        let mut tree = test_support::tree([1600, 900]);
        let open = |tree: &mut Tree, t: u32| TemplatesDialog::open(tree, Dialog::Code, t, 0);
        let d = open(&mut tree, TYPE_SKILL);
        let at = tree.abs_rect(d.window).expect("the window");
        let point = |x: Unit, y: Unit| {
            let p = tree.scale().to_device(Rect::new(x, y, 0.0, 0.0));
            [p.x, p.y]
        };
        let (from, to) = (
            point(at.x + 40.0, at.y + 8.0),
            point(at.x + 240.0, at.y + 108.0),
        );
        test_support::drag(&mut tree, from, to);
        let left = tree.abs_rect(d.window).expect("the window");
        assert!(left.x > at.x + 150.0 && left.y > at.y + 50.0, "{left:?}");
        d.close(&mut tree);
        for t in [TYPE_SKILL, TYPE_EQUIPMENT] {
            let d = open(&mut tree, t);
            let again = tree.abs_rect(d.window).expect("the window");
            assert_eq!((again.x, again.y), (left.x, left.y), "type {t}");
            d.close(&mut tree);
        }
    }

    /// Code's labels are as wide as their text and each edit starts right
    /// after its own, all ending at one right edge. **Fails if** the labels
    /// share one width.
    #[test]
    fn the_code_dialogs_edits_start_at_their_labels() {
        use eden_client::ui_strings::Landed;
        let mut tree = test_support::tree([1600, 900]);
        let mut res = test_support::resources();
        test_support::insert_ascii_faces(&mut res);
        let mut d = TemplatesDialog::open(&mut tree, Dialog::Code, TYPE_SKILL, 0);
        d.fit_buttons(&mut tree, &mut res);
        for (id, label) in [
            (text::NAME_HINT, "Name:"),
            (text::CODE_LABEL, "A_longer_label:"),
        ] {
            let epoch = res.strings().epoch();
            res.strings().land(Landed {
                key: StringKey::Id(id),
                epoch,
                result: Ok(std::sync::Arc::new(UiText::from_rich(RichText::from_text(
                    label,
                )))),
            });
        }
        d.fit_buttons(&mut tree, &mut res);
        let rects = [d.name_edit, d.code_edit].map(|edit| {
            let edit = edit.expect("an edit");
            let label = d.labels.iter().find(|l| l.1 == edit).expect("its label").0;
            [label, edit].map(|id| tree.rect(id).expect("placed"))
        });
        let gap = text_height(u32::MAX, tree.scale()) * 0.5;
        for [label, edit] in rects {
            assert!(
                (edit.x - label.right() - gap).abs() < 0.01,
                "{label:?} {edit:?}"
            );
            assert!(edit.w >= CODE_EDIT_W, "{edit:?}");
        }
        let [[name, by_name], [code, by_code]] = rects;
        assert!(name.w > 0.0 && name.w < code.w, "{name:?} {code:?}");
        assert!((by_name.right() - by_code.right()).abs() < 0.01);
    }

    /// **The Load dialog's texts wrap inside it** (a long error ran past the
    /// window's edge at a large interface size): a text wider than the
    /// summary takes more lines, the summary grows by them upwards, and the
    /// bar is drawn and hit under them; the buttons keep their place. Fails
    /// when one line's height is counted for a longer text.
    #[test]
    fn the_load_dialogs_long_texts_wrap_and_push_the_list() {
        use crate::game::GameInput;
        use crate::game::measure::{Measure, text_size};
        let mut tree = test_support::tree([1600, 900]);
        let mut res = test_support::resources();
        test_support::insert_ascii_faces(&mut res);
        let mut d = TemplatesDialog::open(&mut tree, Dialog::Load, TYPE_SKILL, 0);
        d.set_summary_bar(&mut tree, Some([SummarySkill::default(); 8]));
        let name = |tree: &mut Tree, res: &mut Resources, d: &mut TemplatesDialog, s: &str| {
            let units: Vec<u16> = s.encode_utf16().collect();
            d.set_summary(tree, None, Some(&units));
            d.fit_buttons(tree, res);
            (
                tree.rect(d.summary).expect("the summary"),
                tree.rect(d.list_box.expect("a list")).expect("the list"),
                tree.rect(d.buttons[0].1).expect("Cancel"),
            )
        };
        let (short, list, cancel) = name(&mut tree, &mut res, &mut d, "Short");
        let long = "a long line of many words ".repeat(12);
        let (tall, less, same) = name(&mut tree, &mut res, &mut d, &long);
        let m = Measure::wrapped(TITLE_STYLE, tall.w);
        let text = text_size(&mut res, tree.scale(), &RichText::from_text(&long), &[], m);
        let line = text_height(TITLE_STYLE, tree.scale());
        assert!(text[0] <= tall.w && text[1] > line * 1.5, "{text:?}");
        let grown = tall.h - short.h;
        assert!((grown - (text[1] - line)).abs() < 1.0, "{grown} {text:?}");
        assert!((short.y - tall.y - grown).abs() < 0.01, "it grows upwards");
        assert!((list.h - less.h - grown).abs() < 0.01, "the list gives way");
        assert_eq!(cancel, same);
        assert!(tall.y + tall.h <= same.y, "above the buttons");
        let at = tree.abs_rect(d.summary).expect("the summary");
        let side = at.w / 8.0;
        let p = tree
            .scale()
            .to_device(Rect::new(at.x + 3.0, at.y + at.h - side + 3.0, 0.0, 0.0));
        let _ = tree.input(GameInput::PointerMoved([p.x, p.y]));
        let (slot, icon) = d.hovered_slot(&mut tree).expect("the first icon");
        assert_eq!(slot, 0);
        assert!((icon.y - (at.y + at.h - side)).abs() < 0.01, "{icon:?}");
    }

    /// An equipment template's pieces stand under the name, 2 and 2 below
    /// it without a profession line, the dialog grown by their columns; the
    /// pointer finds the upgrade under it.
    #[test]
    fn the_code_dialog_grows_by_its_pieces_and_finds_the_hovered_one() {
        use super::equip::{EquipSummary, SummaryPiece};
        use crate::game::GameInput;
        let mut tree = test_support::tree([1600, 900]);
        let d = TemplatesDialog::open(&mut tree, Dialog::Code, TYPE_EQUIPMENT, 0);
        let name: Vec<u16> = "Kit".encode_utf16().collect();
        d.set_summary(&mut tree, None, Some(&name));
        let before = tree.rect(d.window).expect("the window").h;
        let pieces = vec![
            SummaryPiece::default(),
            SummaryPiece {
                item: None,
                upgrades: vec![None; 2],
            },
        ];
        let equip = EquipSummary {
            refused: None,
            pieces,
        };
        d.set_equipment(&mut tree, None, Some(equip));
        let after = tree.rect(d.window).expect("the window").h;
        assert!((after - before - (4.0 + 3.0 * 36.0)).abs() < 0.01);
        let line = text_height(TITLE_STYLE, tree.scale());
        let at = tree.abs_rect(d.summary).expect("the summary");
        let cell = Rect::new(
            at.x + 29.25,
            at.y + line + 4.0 + 36.0,
            equip::CELL[0],
            equip::CELL[1],
        );
        let p = tree
            .scale()
            .to_device(Rect::new(cell.x + 5.0, cell.y + 5.0, 0.0, 0.0));
        let _ = tree.input(GameInput::PointerMoved([p.x, p.y]));
        assert_eq!(d.hovered_piece(&mut tree), Some((1, 1, cell)));
    }

    /// Manage alone has the two tabs, on the type it was opened for; its parts
    /// stay in the panel under them, and a click on the other tab changes the
    /// type, not the window. **Fails if** the tabs are missing, a part keeps
    /// its place under the strip, or a click leaves the old type.
    #[test]
    fn manage_has_a_tab_for_each_type() {
        let mut tree = test_support::tree([1600, 900]);
        let mut res = test_support::resources();
        for t in PAGE_TYPES {
            for dialog in [Dialog::Code, Dialog::Load, Dialog::Save] {
                let d = TemplatesDialog::open(&mut tree, dialog, t, 0);
                assert_eq!(d.tab(t), None, "{dialog:?}");
                d.close(&mut tree);
            }
            let mut d = TemplatesDialog::open(&mut tree, Dialog::Manage, t, 0);
            d.fit_buttons(&mut tree, &mut res);
            let other = if t == TYPE_SKILL {
                TYPE_EQUIPMENT
            } else {
                TYPE_SKILL
            };
            let [on, off] = [t, other].map(|t| d.tab(t).expect("a tab"));
            let checked = |tree: &mut Tree, f| tree.control_mut::<Tab>(f).map(|t| t.checked());
            assert_eq!(checked(&mut tree, on), Some(true));
            assert_eq!(checked(&mut tree, off), Some(false));
            let strip = tree.abs_rect(on).expect("the tab").bottom();
            let window = tree.abs_rect(d.window).expect("the window");
            let parts = d.buttons.iter().map(|b| b.1);
            for f in parts.chain(d.left).chain(d.list_box).chain([d.summary]) {
                if !tree.visible(f) {
                    continue;
                }
                let r = tree.abs_rect(f).expect("a part");
                assert!(r.y >= strip, "{r:?} under {strip}");
                assert!(r.x >= window.x, "{r:?} in {window:?}");
                assert!(r.right() <= window.right() + 0.01, "{r:?} in {window:?}");
                assert!(r.bottom() <= window.bottom() + 0.01, "{r:?} in {window:?}");
            }
            let r = tree.abs_rect(off).expect("the other tab");
            let mid = Rect::new(r.x + r.w * 0.5, r.y + r.h * 0.5, 0.0, 0.0);
            let p = tree.scale().to_device(mid);
            let said: Vec<TemplatesNotify> = test_support::click(&mut tree, [p.x, p.y])
                .into_iter()
                .map(|n| d.notify(&mut tree, n))
                .collect();
            assert!(said.contains(&TemplatesNotify::Page), "{said:?}");
            assert_eq!(d.template_type, other);
            assert_eq!(checked(&mut tree, on), Some(false));
            assert_eq!(checked(&mut tree, off), Some(true));
            assert_eq!(tree.abs_rect(d.window), Some(window));
            let again = d.notify(&mut tree, Notify::Activated(off));
            assert_eq!(again, TemplatesNotify::Consumed, "the shown tab");
            d.close(&mut tree);
        }
    }

    /// The pointer finds each of the bar's eight icons where it is drawn, and
    /// none over the text or before a template is shown. **Fails if** the
    /// summary takes no mouse, or a line above the bar is not counted.
    #[test]
    fn the_pointer_finds_the_bars_icons() {
        use crate::game::GameInput;
        let mut tree = test_support::tree([1600, 900]);
        let d = TemplatesDialog::open(&mut tree, Dialog::Load, TYPE_SKILL, 0);
        let name: Vec<u16> = "Build".encode_utf16().collect();
        d.set_summary(&mut tree, Some(StringKey::Id(1)), Some(&name));
        let at = tree.abs_rect(d.summary).expect("the summary");
        let side = at.w / 8.0;
        let icon = |i: u8| {
            let y = at.y + at.h - side;
            Rect::new(at.x + side * Unit::from(i), y, side, side)
        };
        let hover = |tree: &mut Tree, r: Rect| {
            let p = tree
                .scale()
                .to_device(Rect::new(r.x + r.w / 2.0, r.y + 3.0, 0.0, 0.0));
            let _ = tree.input(GameInput::PointerMoved([p.x, p.y]));
            d.hovered_slot(tree)
        };
        assert_eq!(hover(&mut tree, icon(0)), None, "no template");
        d.set_summary_bar(&mut tree, Some([SummarySkill::default(); 8]));
        for i in 0..8 {
            let (slot, rect) = hover(&mut tree, icon(i)).expect("an icon");
            assert_eq!(slot, usize::from(i));
            let want = icon(i);
            assert!((rect.x - want.x).abs() < 0.01 && (rect.y - want.y).abs() < 0.01);
        }
        assert_eq!(hover(&mut tree, at), None, "the text");
    }
}
