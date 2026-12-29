//! The Control page, over Eden's key binds.
//!
//! - **Actions**: one row per action `0x80..0x12a`, named by [`KeyNames`],
//!   sorted as the client sorts: by the shown text, runs of digits compared as
//!   numbers. Eden sorts once every name has landed.
//! - **The selected action**: its description, the keys bound to it (under
//!   "Current keys for this action:"), and the key box (under "Type a new key
//!   for this action:").
//! - **Assigning**: a click on the key box arms it; the next key pressed is
//!   the new key, shown with what it is "Currently assigned to" (`0xa4`).
//!   "_Assign" binds it to the action; "_Remove" unbinds the selected key of
//!   the action; "Restore Defaults" (`0xb`) puts back the client's default
//!   table. "Undo Changes" (`0xc`) is created hidden by the client and is not
//!   built.
//! - **The pad rows** under it ([`super::pad`], OURS).
//!
//! **Eden's divergences, recorded:** the key box is armed by a click (the
//! client's key box captures while it has the key focus); a key's name is its
//! US-layout character (`eden_client::keybinds::names`).
//! - **Frames**: the action list and the key list are bordered
//!   ([`BorderBox`]); the key box wears the edit skin ([`edit_box::ART_IDLE`]).

use std::cmp::Ordering;

use eden_client::keybinds::names::{KeyLabel, KeyNames};
use eden_client::keybinds::{KeyBinds, KeySlot};
use eden_client::ui_art::{RichText, RunContent};
use eden_client::ui_strings::StringKey;

use super::super::skills_window::parts::{BOX_BORDER, BorderBox};
use super::super::skin;
use super::super::strings::TextSlot;
use super::super::text::{LabelText, LayoutFlags};
use super::super::widgets::button::{Button, ButtonSkin, ButtonState};
use super::super::widgets::drop_list::{selection_art, selection_rect};
use super::super::widgets::edit_box;
use super::super::widgets::label::Label;
use super::super::widgets::scroll_view::ScrollView;
use super::super::{
    Blend, Control, DrawList, FrameEvent, FrameId, FrameSpec, FrameView, Notify, Rect, Resources,
    TextSource, Tree, Unit,
};
use super::pad::{PadEvent, PadSection};

/// "Actions:".
pub const ACTIONS_TEXT: u32 = 0xa7;
/// "Type a new key for this action:".
pub const TYPE_TEXT: u32 = 0xa8;
/// "Current keys for this action:".
pub const CURRENT_TEXT: u32 = 0xa9;
/// "Currently assigned to:\n%str1%".
pub const ASSIGNED_TEXT: u32 = 0xa4;
/// "(unassigned)".
pub const UNASSIGNED_TEXT: u32 = 0xa5;
/// "_Assign".
pub const ASSIGN_TEXT: u32 = 0x14;
/// "_Remove".
pub const REMOVE_TEXT: u32 = 0x15;
/// "Restore Defaults".
pub const RESTORE_TEXT: u32 = 0xa3ca;
/// The actions' and the labels' colour (`0xffffeab8`).
pub const LABEL_COLOUR: [u8; 4] = [0xff, 0xea, 0xb8, 0xff];
/// One list row. Assumed, as the rest of this pane's metrics.
pub const ROW_HEIGHT: Unit = 18.0;
/// One text line.
pub const LINE: Unit = 18.0;
/// A button.
pub const BUTTON: [Unit; 2] = [120.0, 30.0];
/// Between the two columns.
pub const GUTTER: Unit = 10.0;

/// The binds the page edits, and what it names them with.
#[derive(Clone, Debug)]
pub struct KeysData {
    /// The action and key names.
    pub names: KeyNames,
    /// The binds now.
    pub binds: KeyBinds,
    /// The client's default table (Restore Defaults).
    pub defaults: KeyBinds,
}

/// A selectable list row: the selection art over its rect grown by 2
/// ([`selection_art`]); its text is a label frame over it.
#[derive(Debug, Default)]
struct ListRow {
    selected: bool,
    state: ButtonState,
}

impl Control for ListRow {
    fn kind(&self) -> &'static str {
        "options_list_row"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let Some(art) = selection_art(self.selected, view.hovered) else {
            return;
        };
        let r = view.rect;
        let at = selection_rect(Rect::new(r.x + 3.0, r.y + 1.0, r.w - 8.0, r.h - 2.0));
        skin::nine_slice(out, res, art, at, view.scale, [0xff; 4], Blend::Alpha);
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        self.state
            .on(ev, view.enabled)
            .then_some(Notify::Activated(view.id))
    }
}

/// The new-key box, with the edit skin's frame — [`edit_box::ART_IDLE`],
/// [`edit_box::ART_FOCUSED`] while armed (Eden's stand-in for the edit's key focus).
#[derive(Debug, Default)]
struct KeyBox {
    armed: bool,
    state: ButtonState,
}

impl Control for KeyBox {
    fn kind(&self) -> &'static str {
        "options_key_box"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let art = if self.armed {
            edit_box::ART_FOCUSED
        } else {
            edit_box::ART_IDLE
        };
        skin::nine_slice(
            out,
            res,
            art,
            view.rect,
            view.scale,
            [0xff; 4],
            Blend::Alpha,
        );
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        self.state
            .on(ev, view.enabled)
            .then_some(Notify::Activated(view.id))
    }
}

/// A row and its label.
#[derive(Debug)]
struct Item<T> {
    value: T,
    row: FrameId,
    label: FrameId,
}

/// What a notify did to the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeysEvent {
    /// Not the page's.
    Pass,
    /// The page's; the binds are unchanged.
    Handled,
    /// The binds changed.
    Changed,
}

/// The built page.
#[derive(Debug)]
pub struct KeysPane {
    data: KeysData,
    actions_label: FrameId,
    current_label: FrameId,
    type_label: FrameId,
    /// The borders behind the action list and the key list.
    list_border: FrameId,
    key_list_border: FrameId,
    list: FrameId,
    actions: Vec<Item<u16>>,
    action_texts: Vec<LabelText>,
    sorted: bool,
    description: FrameId,
    key_list: FrameId,
    keys: Vec<Item<KeySlot>>,
    key_box: FrameId,
    key_box_label: FrameId,
    assigned: FrameId,
    assigned_name: FrameId,
    assign: FrameId,
    remove: FrameId,
    restore: FrameId,
    selected: Option<u16>,
    selected_key: Option<KeySlot>,
    captured: Option<KeySlot>,
    armed: bool,
    /// The pad rows under the key editor (OURS).
    pad: PadSection,
}

/// A label frame under `parent`.
fn label(tree: &mut Tree, parent: FrameId, text: LabelText, colour: Option<[u8; 4]>) -> FrameId {
    label_flags(tree, parent, text, colour, LayoutFlags::V_CENTRE)
}

/// A list row's label: one line, never wrapped (a row is [`ROW_HEIGHT`]
/// tall; long action names wrapped out of
/// it). Assumed: the client's list entries are one-line text controls.
fn row_label(tree: &mut Tree, parent: FrameId, text: LabelText) -> FrameId {
    label_flags(
        tree,
        parent,
        text,
        None,
        LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP,
    )
}

fn label_flags(
    tree: &mut Tree,
    parent: FrameId,
    text: LabelText,
    colour: Option<[u8; 4]>,
    flags: u32,
) -> FrameId {
    let mut l = Label::new(text, TextSource::None, u32::MAX, 0, LayoutFlags(flags));
    if let Some(c) = colour {
        l = l.with_colour(c);
    }
    let id = tree.add(parent, FrameSpec::new(Rect::default(), Box::new(l)));
    tree.set_mouse_enabled(id, false);
    id
}

/// A client string as a label.
fn client(key: StringKey) -> LabelText {
    LabelText::Client(TextSlot::new(key))
}

/// A key's name as a label.
fn key_text(names: &KeyNames, slot: KeySlot) -> LabelText {
    match names.key_name(slot) {
        Some(KeyLabel::Char(c)) => LabelText::Authored(RichText::from_text(&c.to_string())),
        Some(KeyLabel::Text(key)) => client(key),
        None => LabelText::client(UNASSIGNED_TEXT),
    }
}

/// The plain characters of a resolved label.
fn plain(text: &LabelText, res: &mut Resources) -> Option<Vec<char>> {
    let (now, _) = text.resolve(res)?;
    Some(
        now.rich()
            .runs
            .iter()
            .filter_map(|r| match &r.content {
                RunContent::Text(c) => Some(c.iter().copied()),
                RunContent::Slot(_) => None,
            })
            .flatten()
            .collect(),
    )
}

/// The client's compare: character order, except that two runs of digits compare
/// as numbers.
#[allow(
    clippy::many_single_char_names,
    reason = "the two strings' cursors and runs"
)]
fn natural(a: &[char], b: &[char]) -> Ordering {
    let (mut i, mut j) = (0, 0);
    loop {
        match (a.get(i), b.get(j)) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let run = |s: &[char], k: &mut usize| {
                    let mut n: u64 = 0;
                    while let Some(d) = s.get(*k).and_then(|c| c.to_digit(10)) {
                        n = n.saturating_mul(10).saturating_add(u64::from(d));
                        *k = k.saturating_add(1);
                    }
                    n
                };
                let (m, n) = (run(a, &mut i), run(b, &mut j));
                if m != n {
                    return m.cmp(&n);
                }
            }
            (Some(x), Some(y)) => {
                if x != y {
                    return x.cmp(y);
                }
                i = i.saturating_add(1);
                j = j.saturating_add(1);
            }
        }
    }
}

impl KeysPane {
    /// Builds the page into `view` (the page's scrolling view).
    pub fn build(tree: &mut Tree, view: FrameId, data: KeysData) -> Self {
        let actions_label = label(
            tree,
            view,
            LabelText::client(ACTIONS_TEXT),
            Some(LABEL_COLOUR),
        );
        let border = |tree: &mut Tree| {
            let id = tree.add(view, FrameSpec::new(Rect::default(), Box::new(BorderBox)));
            tree.set_mouse_enabled(id, false);
            id
        };
        let list_border = border(tree);
        let mut scroll = ScrollView::new(0.0);
        scroll.set_increment(super::super::widgets::scroll_bar::DEFAULT_INCREMENT);
        let list = tree.add(view, FrameSpec::new(Rect::default(), Box::new(scroll)));
        let mut actions = Vec::new();
        let mut action_texts = Vec::new();
        for action in data.names.actions() {
            let Some(name) = data.names.action_name(action) else {
                continue;
            };
            let row = tree.add(
                list,
                FrameSpec::new(Rect::default(), Box::new(ListRow::default())),
            );
            let text = client(name);
            action_texts.push(text.clone());
            let label = row_label(tree, list, text);
            actions.push(Item {
                value: action,
                row,
                label,
            });
        }
        // String 1 is empty: the description waits for a selection.
        let description = label(tree, view, LabelText::client(1), None);
        let current_label = label(
            tree,
            view,
            LabelText::client(CURRENT_TEXT),
            Some(LABEL_COLOUR),
        );
        let key_list_border = border(tree);
        let key_list = tree.add(
            view,
            FrameSpec::new(Rect::default(), Box::new(ScrollView::new(0.0))),
        );
        let type_label = label(tree, view, LabelText::client(TYPE_TEXT), Some(LABEL_COLOUR));
        let key_box = tree.add(
            view,
            FrameSpec::new(Rect::default(), Box::new(KeyBox::default())),
        );
        let key_box_label = label(tree, view, LabelText::client(UNASSIGNED_TEXT), None);
        let assigned = label(tree, view, LabelText::client(ASSIGNED_TEXT), None);
        let assigned_name = label(tree, view, LabelText::client(UNASSIGNED_TEXT), None);
        let button = |tree: &mut Tree, id: u32| {
            let b = Button::new(
                LabelText::client(id),
                TextSource::Authored(id),
                ButtonSkin::Standard,
            );
            tree.add(view, FrameSpec::new(Rect::default(), Box::new(b)))
        };
        let assign = button(tree, ASSIGN_TEXT);
        let remove = button(tree, REMOVE_TEXT);
        let restore = button(tree, RESTORE_TEXT);
        let pad = PadSection::build(tree, view, &data.names, &data.binds);
        let mut this = Self {
            data,
            actions_label,
            current_label,
            type_label,
            list_border,
            list,
            actions,
            action_texts,
            sorted: false,
            description,
            key_list_border,
            key_list,
            keys: Vec::new(),
            key_box,
            key_box_label,
            assigned,
            assigned_name,
            assign,
            remove,
            restore,
            selected: None,
            selected_key: None,
            captured: None,
            armed: false,
            pad,
        };
        let first = this.actions.first().map(|a| a.value);
        if let Some(action) = first {
            this.select(tree, action);
        }
        this
    }

    /// The binds now.
    pub fn binds(&self) -> &KeyBinds {
        &self.data.binds
    }

    /// Binds `slot` to `action` from outside the pane (the Eden System
    /// page's search key, **OURS**); the lists follow.
    pub fn bind(&mut self, tree: &mut Tree, slot: KeySlot, action: u16) {
        self.data.binds.set(slot, action);
        self.refresh(tree);
    }

    /// The key box: a click arms it.
    pub fn key_box(&self) -> FrameId {
        self.key_box
    }

    /// "_Assign".
    pub fn assign_button(&self) -> FrameId {
        self.assign
    }

    /// "_Remove".
    pub fn remove_button(&self) -> FrameId {
        self.remove
    }

    /// "Restore Defaults" (the keys').
    pub fn restore_button(&self) -> FrameId {
        self.restore
    }

    /// The pad rows.
    pub const fn pad(&self) -> &PadSection {
        &self.pad
    }

    /// Row `i` of the selected action's key list.
    pub fn key_row(&self, i: usize) -> Option<FrameId> {
        self.keys.get(i).map(|k| k.row)
    }

    /// Selects `action`: its description, keys and a fresh key box.
    fn select(&mut self, tree: &mut Tree, action: u16) {
        self.selected = Some(action);
        self.selected_key = None;
        self.captured = None;
        self.armed = false;
        for a in &self.actions {
            if let Some(r) = tree.control_mut::<ListRow>(a.row) {
                r.selected = a.value == action;
            }
        }
        if let Some(key) = self.data.names.action_description(action)
            && let Some(l) = tree.control_mut::<Label>(self.description)
        {
            l.set_key(key);
        }
        self.refresh(tree);
    }

    /// The key list and the box follow the binds and the selection.
    fn refresh(&mut self, tree: &mut Tree) {
        for k in self.keys.drain(..) {
            tree.remove(k.row);
            tree.remove(k.label);
        }
        if let Some(action) = self.selected {
            let slots: Vec<KeySlot> = self
                .data
                .binds
                .keys_for(eden_client::keybinds::KeyAction(action))
                .collect();
            for slot in slots {
                let row = tree.add(
                    self.key_list,
                    FrameSpec::new(Rect::default(), Box::new(ListRow::default())),
                );
                if let Some(r) = tree.control_mut::<ListRow>(row) {
                    r.selected = self.selected_key == Some(slot);
                }
                let label = row_label(tree, self.key_list, key_text(&self.data.names, slot));
                self.keys.push(Item {
                    value: slot,
                    row,
                    label,
                });
            }
        }
        if self
            .selected_key
            .is_some_and(|s| !self.keys.iter().any(|k| k.value == s))
        {
            self.selected_key = None;
        }
        // The key box: the captured key, and its current action.
        if let Some(r) = tree.control_mut::<KeyBox>(self.key_box) {
            r.armed = self.armed;
        }
        let shown = match self.captured {
            Some(slot) => key_text(&self.data.names, slot),
            None => LabelText::client(UNASSIGNED_TEXT),
        };
        replace_label(tree, self.key_box_label, shown);
        let now = self
            .captured
            .and_then(|slot| self.data.binds.action(slot))
            .and_then(|a| self.data.names.action_name(a.0));
        let name = now.map_or(LabelText::client(UNASSIGNED_TEXT), client);
        replace_label(tree, self.assigned_name, name);
        tree.set_visible(self.assigned, self.captured.is_some());
        tree.set_visible(self.assigned_name, self.captured.is_some());
        let can_assign = match (self.selected, self.captured) {
            (Some(action), Some(slot)) => self.data.binds.value(slot) != action,
            _ => false,
        };
        tree.set_enabled(self.assign, can_assign);
        tree.set_enabled(self.remove, self.selected_key.is_some());
        tree.set_enabled(
            self.restore,
            !self.data.binds.same_keys(&self.data.defaults),
        );
    }

    /// A key went down while the page is shown: the armed box takes it.
    /// `true` when it did.
    pub fn capture(&mut self, tree: &mut Tree, slot: KeySlot) -> bool {
        if !self.armed || self.selected.is_none() {
            return false;
        }
        self.captured = Some(slot);
        self.armed = false;
        self.refresh(tree);
        true
    }

    /// A notify from the tree.
    pub fn notify(&mut self, tree: &mut Tree, n: Notify) -> KeysEvent {
        match self.pad.notify(tree, &mut self.data.binds, n) {
            PadEvent::Pass => {}
            PadEvent::Handled => return KeysEvent::Handled,
            PadEvent::Changed => return KeysEvent::Changed,
        }
        let Notify::Activated(id) = n else {
            return KeysEvent::Pass;
        };
        if let Some(action) = self.actions.iter().find(|a| a.row == id).map(|a| a.value) {
            self.select(tree, action);
            return KeysEvent::Handled;
        }
        if let Some(slot) = self.keys.iter().find(|k| k.row == id).map(|k| k.value) {
            self.selected_key = Some(slot);
            for k in &self.keys {
                if let Some(r) = tree.control_mut::<ListRow>(k.row) {
                    r.selected = k.value == slot;
                }
            }
            tree.set_enabled(self.remove, true);
            return KeysEvent::Handled;
        }
        if id == self.key_box {
            self.armed = self.selected.is_some();
            self.refresh(tree);
            return KeysEvent::Handled;
        }
        let changed = if id == self.assign {
            match (self.selected, self.captured) {
                (Some(action), Some(slot)) => {
                    self.data.binds.set(slot, action);
                    self.captured = None;
                    true
                }
                _ => false,
            }
        } else if id == self.remove {
            match self.selected_key.take() {
                // Unbound: the slot back to itself.
                Some(slot) => {
                    self.data.binds.set(slot, u16::from(slot.code()));
                    true
                }
                None => false,
            }
        } else if id == self.restore {
            // The keys only: the pad rows have their own.
            let pad = *self.data.binds.pad();
            self.data.binds = self.data.defaults.clone();
            self.data.binds.set_pad_sets(pad);
            true
        } else {
            return KeysEvent::Pass;
        };
        self.refresh(tree);
        if changed {
            KeysEvent::Changed
        } else {
            KeysEvent::Handled
        }
    }

    /// Sorts the actions once every name has landed.
    /// `true` when it re-ordered them (the page then lays out again).
    pub fn sort(&mut self, res: &mut Resources) -> bool {
        if self.sorted {
            return false;
        }
        let mut texts = Vec::with_capacity(self.action_texts.len());
        for t in &self.action_texts {
            let Some(chars) = plain(t, res) else {
                return false;
            };
            texts.push(chars);
        }
        let mut order: Vec<usize> = (0..self.actions.len()).collect();
        order.sort_by(|&a, &b| match (texts.get(a), texts.get(b)) {
            (Some(x), Some(y)) => natural(x, y),
            _ => Ordering::Equal,
        });
        let mut actions: Vec<Option<Item<u16>>> = self.actions.drain(..).map(Some).collect();
        self.actions = order
            .into_iter()
            .filter_map(|i| actions.get_mut(i).and_then(Option::take))
            .collect();
        self.sorted = true;
        true
    }

    /// Lays the page out in `rect` (the page's content area, top-down);
    /// returns the bottom the page's content reaches: `rect`'s, or the right
    /// column's last button where `rect` is shorter (its rows have fixed
    /// heights), so the page's scroll view can reach every row.
    pub fn layout(&self, tree: &mut Tree, rect: Rect) -> Unit {
        let half = ((rect.w - GUTTER) / 2.0).max(0.0);
        let right = rect.x + half + GUTTER;
        set(
            tree,
            self.actions_label,
            Rect::new(rect.x, rect.y, half, LINE),
        );
        let list = Rect::new(rect.x, rect.y + LINE, half, (rect.h - LINE).max(0.0));
        set(tree, self.list_border, list);
        let list = inside_border(list);
        set(tree, self.list, list);
        let row_w = (list.w
            - super::super::widgets::scroll_bar::BAR_WIDTH
            - super::super::widgets::scroll_bar::CONTENT_GAP)
            .max(0.0);
        let mut y = 0.0;
        for a in &self.actions {
            set(tree, a.row, Rect::new(0.0, y, row_w, ROW_HEIGHT));
            set(tree, a.label, Rect::new(6.0, y, row_w - 6.0, ROW_HEIGHT));
            y += ROW_HEIGHT;
        }
        if let Some(v) = tree.control_mut::<ScrollView>(self.list) {
            v.set_content_height(y);
        }
        let mut y = rect.y;
        let put = |tree: &mut Tree, id: FrameId, h: Unit, y: &mut Unit| {
            set(tree, id, Rect::new(right, *y, half, h));
            *y += h + 3.0;
        };
        put(tree, self.description, 3.0 * LINE, &mut y);
        put(tree, self.current_label, LINE, &mut y);
        let [_, bt, _, bb] = BOX_BORDER;
        put(
            tree,
            self.key_list_border,
            4.0 * ROW_HEIGHT + bt + bb,
            &mut y,
        );
        if let Some(r) = tree.rect(self.key_list_border) {
            set(tree, self.key_list, inside_border(r));
        }
        let key_w = (half - BOX_BORDER[0] - BOX_BORDER[2]).max(0.0);
        let mut ky = 0.0;
        for k in &self.keys {
            set(tree, k.row, Rect::new(0.0, ky, key_w - 20.0, ROW_HEIGHT));
            set(tree, k.label, Rect::new(6.0, ky, key_w - 26.0, ROW_HEIGHT));
            ky += ROW_HEIGHT;
        }
        if let Some(v) = tree.control_mut::<ScrollView>(self.key_list) {
            v.set_content_height(ky);
        }
        put(tree, self.type_label, LINE, &mut y);
        let box_rect = Rect::new(right, y, half, ROW_HEIGHT + 4.0);
        set(tree, self.key_box, box_rect);
        set(
            tree,
            self.key_box_label,
            Rect::new(right + 6.0, y, half - 6.0, ROW_HEIGHT + 4.0),
        );
        y += ROW_HEIGHT + 7.0;
        put(tree, self.assigned, LINE, &mut y);
        put(tree, self.assigned_name, LINE, &mut y);
        let row = y;
        set(
            tree,
            self.assign,
            Rect::new(right, row, BUTTON[0], BUTTON[1]),
        );
        set(
            tree,
            self.remove,
            Rect::new(right + BUTTON[0] + 6.0, row, BUTTON[0], BUTTON[1]),
        );
        let restore = Rect::new(
            right,
            row + BUTTON[1] + 6.0,
            BUTTON[0] * 2.0 + 6.0,
            BUTTON[1],
        );
        set(tree, self.restore, restore);
        let keys = restore.bottom().max(rect.bottom());
        self.pad.layout(tree, rect, keys)
    }
}

/// Swaps a label frame's text: a client key in place (its band moves on), an
/// authored text by a fresh label.
fn replace_label(tree: &mut Tree, id: FrameId, text: LabelText) {
    let Some(l) = tree.control_mut::<Label>(id) else {
        return;
    };
    match text {
        LabelText::Client(slot) => l.set_key(slot.key()),
        text => {
            *l = Label::new(
                text,
                TextSource::None,
                u32::MAX,
                0,
                LayoutFlags(LayoutFlags::V_CENTRE),
            );
        }
    }
}

/// The rect inside the border's client border ([`BOX_BORDER`]).
fn inside_border(r: Rect) -> Rect {
    let [l, t, rr, b] = BOX_BORDER;
    Rect::new(
        r.x + l,
        r.y + t,
        (r.w - l - rr).max(0.0),
        (r.h - t - b).max(0.0),
    )
}

/// Sets `id`'s rect when it changed.
fn set(tree: &mut Tree, id: FrameId, r: Rect) {
    if tree.rect(id) != Some(r) {
        tree.set_rect(id, r);
    }
}

#[cfg(test)]
mod tests {
    use super::natural;

    #[test]
    fn digit_runs_compare_as_numbers() {
        let s = |t: &str| t.chars().collect::<Vec<_>>();
        assert!(natural(&s("Skill 2"), &s("Skill 10")).is_lt());
        assert!(natural(&s("Action: A"), &s("Camera: A")).is_lt());
        assert!(natural(&s("Hero 1"), &s("Hero 1")).is_eq());
        assert!(natural(&s("Bag"), &s("Bag 1")).is_lt());
    }
}
