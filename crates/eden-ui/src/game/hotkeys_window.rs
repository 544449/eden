//! GWToolbox's Hotkeys window
//! (`Windows/HotkeysWindow.cpp` `Draw` 371–486, `TBHotkey::Draw` /
//! `DrawSettings`): the hotkeys listed, a hotkey added by kind, and the
//! selected one's editor — its keys (the "Select Hotkey" popup's capture,
//! Clear and Save), what it does, the per-hotkey switches (active, block
//! the key, key up, exact keys, block others, the automatic triggers) and
//! the map / profession / instance conditions; Delete. The rules and the
//! file are the host's (`eden_client::qol::hotkeys`).
//!
//! **OURS**: the client's captioned window at [`SIZE`], resizable (the form keeps
//! its shares of the width, the list takes the height); one editor under the list
//! for the selected hotkey (GWToolbox opens each hotkey's settings in place,
//! collapsible); the list has no scroll bar (rows past its bottom are not drawn);
//! the key capture is a toggle button (GWToolbox's popup: keys held add up, Save /
//! Cancel / Clear). A Hotkey Group is a row with a fold mark (`[+]` / `[-]`,
//! GWToolbox's collapsing header): open, its members follow it indented; every
//! editor has GWToolbox's "Hotkey Group" combo and "New Group" before the label.
//! Duplicate / Move up / Move down as buttons beside Delete (GWToolbox: Duplicate
//! beside Delete, the moves as arrow icons in the hotkey's header). One full-width
//! "Create Hotkey..." button opens the popup of [`CREATE`] (Eden's drop menu,
//! [`MenuPopup`]); its entries carry no tooltips (GWToolbox's `SetTooltip` per
//! entry), and a `Toggle`'s target is the editor's list ([`TOGGLE_TARGETS`]), as
//! GWToolbox's combo.
//!
//! Source: layout and switches from GWToolbox++ `HotkeysWindow.cpp`,
//! `Hotkeys/TBHotkey.cpp` (`origin/dev`, MIT). The preset skill ids are checked
//! against the client's names (`eden_client::client_ids`); GWCA names are
//! labels only.

mod build;
mod fit;
mod kind_row;
mod model;
mod rows;

pub use model::{
    ACTION_ROWS, AddKind, BUFF_OTHER, BUFF_PRESETS, CREATE, CREATE_SEPARATOR, EQUIP_PARTS,
    EditorKind, EditorView, FLAG_PARTS, FLAGS, Field, Flag, HotkeysAction, HotkeysView, INSTANCES,
    MOVE_PARTS, MOVE_TYPES, PARTS, PET_BEHAVIORS, TARGET_TYPES, TOGGLE_TARGETS, USE_BY,
    buff_preset,
};

use super::list_window::Piece;
use super::skills_window::menu::{MenuItem, MenuKind, MenuPopup};
use super::skills_window::parts::ImageList;
use super::text::LabelText;
use super::widgets::button::Button;
use super::widgets::check_box::CheckBox;
use super::widgets::drop_list::DropList;
use super::widgets::edit_box::EditBox;
use super::widgets::{check_box, drop_list};
use super::{FrameId, Notify, Rect, Tree, Unit};
use build::Editor;
use eden_client::eden_text::EdenText;
use eden_client::ui_strings::StringKey;
use kind_row::{part_prompts, value_prompt};
use model::{PICK_CANCEL, PICK_HEADER};
use rows::{PieceLines, RowPart, active_tip, run_text};

/// The window's frame name.
pub const FRAME_NAME: &str = "EdenHotkeys";
/// The window's style word: a caption and a close box.
pub const WINDOW_STYLE: u32 = super::salvage::WINDOW_STYLE;
/// The client size (**OURS**; 660 wide, as at Small the
/// glyphs keep Normal's size and "Trigger hotkey when using keyboard/mouse"
/// wrapped in its half-width row at 600; 520 high: the tighter check box rows
/// left the list a large empty area).
pub const SIZE: [Unit; 2] = [660.0, 520.0];
/// The smallest client a resize leaves: four fifths of the
/// width, the list three rows (**OURS**).
const MIN_SIZE: [Unit; 2] = [MIN_W, SIZE[1] - LIST_H + 3.0 * ROW_H];
/// The least client width: four fifths of [`SIZE`]'s (**OURS**).
const MIN_W: Unit = SIZE[0] * 0.8;
/// A standard button's label sides (`button::label_rect`'s
/// 10 + 10, plus one pushed) and a unit to spare.
const BUTTON_SIDES: Unit = 23.0;
/// A line's height and the gap under it (**OURS**).
const LINE_H: Unit = 22.0;
/// A check box's width beside its label: the box, its
/// gap (`check_box::check_rects`) and a unit to spare.
const CHECK_SIDES: Unit = check_box::CHECK_SIZE + check_box::CHECK_GAP + 1.0;
/// A drop list's height and the two lists' widths: the bar's nine-slice
/// border (`drop_list::DROP_BAR_BORDER`, 14 + 36 wide, 9 + 11 tall) leaves
/// the text room as the Options page's 30-high lists do (**OURS**).
const DROP_H: Unit = 30.0;
const CHANNEL_W: Unit = 80.0;
const INSTANCE_W: Unit = 170.0;
/// "Include maps" (and its "(?)") / "Exclude maps" right of their pickers
/// (**OURS**).
const MAP_LABEL_W: Unit = 92.0;
/// The map pickers' captions' line (**OURS**).
const CAPTION_H: Unit = 16.0;
/// The "Actions" list, room for "Reapply appropriate
/// Title" at s4 (**OURS**).
const ACTION_W: Unit = 1.5 * INSTANCE_W;
const LINE_GAP: Unit = 2.0;
/// The list's height: eight rows of [`ROW_H`] (**OURS**).
const LIST_H: Unit = 8.0 * ROW_H;
/// The former Add rows (five) less the Create button's one,
/// given to the list (**OURS**); one less, for the
/// filter boxes' second row; one, the list's eight rows
/// and one more (the rest was an empty area under a few hotkeys).
const FREED_ROWS: Unit = 1.0;

/// A list row's height (**OURS**).
pub const ROW_H: Unit = 18.0;
/// The inner padding (**OURS**).
const PAD: Unit = 6.0;
/// White text; the selected row's gold (`0xffffeab8`).
const TEXT_WHITE: [u8; 4] = [0xff; 4];
const TEXT_GOLD: [u8; 4] = [0xff, 0xea, 0xb8, 0xff];

/// A hotkey's map ids as text (`texts[1]` / `[2]`: comma separated) for its
/// picker.
fn map_ids(text: &str) -> Vec<u32> {
    text.split(',')
        .filter_map(|t| t.trim().parse().ok())
        .collect()
}

/// `text`'s key, without a number.
const fn key(text: EdenText) -> StringKey {
    StringKey::Eden { text, num: None }
}

/// `list` shows row `row`.
fn select(tree: &mut Tree, list: FrameId, row: usize) {
    if let Some(d) = tree.control_mut::<DropList>(list) {
        d.set_selected(row);
    }
}

/// The edit box `field` holds `text`.
fn fill(tree: &mut Tree, field: FrameId, text: &str) {
    if let Some(b) = tree.control_mut::<EditBox>(field) {
        let _ = b.set_text(&text.encode_utf16().collect::<Vec<_>>());
    }
}

/// A popup of `items` under `anchor`; no icons.
fn menu(anchor: FrameId, items: Vec<MenuItem>) -> MenuPopup {
    let icons = ImageList {
        file: 0,
        cell: [0, 0],
        sheet: [0, 0],
    };
    MenuPopup::new(MenuKind::HotkeyCreate, anchor, items, icons, None).with_button(0.0)
}

/// The open window.
#[derive(Debug)]
pub struct HotkeysWindow {
    /// The window.
    pub window: FrameId,
    /// The scrolled view over the client area and the
    /// body inside it (sideways), the form's parent.
    scroll: FrameId,
    body: FrameId,
    /// Every child's rect at the design size (`relayout` scales
    /// them).
    design: Vec<(FrameId, Rect)>,
    /// The design client height: [`SIZE`]'s, or the form's
    /// when its lines are taller at this scale.
    design_h: Unit,
    /// The least client width [`Self::measure`] last set.
    least_w: Unit,
    /// The value row's label column's least width ([`label_row`]),
    /// [`Self::measure`]'s.
    label_w: Unit,
    /// GWToolbox's full-width "Create Hotkey..." button; its
    /// popup lists [`CREATE`].
    create: FrameId,
    /// The list's rounded box.
    frame: FrameId,
    list: FrameId,
    editor: Editor,
    view: HotkeysView,
}

impl HotkeysWindow {
    /// Opens the "Create Hotkey" popup under its button, or
    /// closes it when open (`ImGui::OpenPopup("Create Hotkey")`).
    pub fn toggle_create_menu(&self, tree: &mut Tree) {
        let id = self.create;
        if let Some(open) = tree.popup_of(id) {
            tree.close_popup(open);
            return;
        }
        let items = CREATE
            .iter()
            .zip(0u32..)
            .map(|(&(_, text), value)| MenuItem {
                value,
                icon: 0,
                text: key(text),
                enabled: true,
            })
            .collect();
        let popup = menu(id, items).with_separators(&[CREATE_SEPARATOR]);
        let size = popup.size();
        let _ = tree.open_popup(id, size, Box::new(popup));
    }

    /// Opens the "Choose Item to Equip" picker
    /// under the Edit button (GWToolbox's modal `BeginPopupModal`): each
    /// bag's name (a disabled row), its equippable items, then Cancel; or
    /// closes it when open.
    pub fn toggle_equip_picker(&self, tree: &mut Tree) {
        let id = self.editor.equip_edit;
        if let Some(open) = tree.popup_of(id) {
            tree.close_popup(open);
            return;
        }
        let entry = |value, text, enabled| MenuItem {
            value,
            icon: 0,
            text,
            enabled,
        };
        let mut items = Vec::new();
        for (bag, list) in &self.view.equip_items {
            items.push(entry(PICK_HEADER, key(*bag), false));
            items.extend(list.iter().map(|&(item, name)| entry(item, name, true)));
        }
        items.push(entry(PICK_CANCEL, key(EdenText::HotkeysEquipCancel), true));
        let popup = menu(id, items);
        let size = popup.size();
        let _ = tree.open_popup(id, size, Box::new(popup));
    }

    /// Re-projects `view`; the text fields are refilled only when the
    /// selection (or its kind) changes, so typing is never overwritten.
    #[allow(clippy::too_many_lines, reason = "one window's parts, in order")]
    pub fn update(&mut self, tree: &mut Tree, view: &HotkeysView) {
        self.relayout(tree);
        if *view == self.view {
            return;
        }
        let refill = self.view.selected.as_ref().map(|(i, e)| (*i, e.kind))
            != view.selected.as_ref().map(|(i, e)| (*i, e.kind));
        let old_groups = self.view.selected.as_ref().map(|(_, e)| e.groups.clone());
        self.view = view.clone();
        if let Some(l) = tree.control_mut::<PieceLines>(self.list) {
            l.rows.clone_from(&view.rows);
            l.selected = view.selected.as_ref().map(|(i, _)| *i);
            l.generation = l.generation.wrapping_add(1);
            l.header = view.header;
            l.active.clone_from(&view.active);
            l.ongoing.clone_from(&view.ongoing);
            l.nest.clone_from(&view.nest);
        }
        // The group combo's rows: "(No Group)", then the groups.
        if let Some((_, e)) = view.selected.as_ref()
            && let Some(d) = tree.control_mut::<DropList>(self.editor.group)
        {
            let stale = old_groups.as_ref() != Some(&e.groups);
            if stale || d.len() != e.groups.len().saturating_add(1) {
                let rows: Vec<LabelText> =
                    std::iter::once(LabelText::eden(EdenText::HotkeysNoGroup))
                        .chain(e.groups.iter().map(|g| match g {
                            Some(name) => {
                                LabelText::Authored(eden_client::ui_art::RichText::from_text(name))
                            }
                            None => LabelText::eden(EdenText::HotkeysGroupUnnamed),
                        }))
                        .collect();
                d.set_items(rows, e.group);
            }
            d.set_selected(e.group);
        }
        let shown = view.selected.is_some();
        for f in self.editor.all() {
            tree.set_visible(f, shown);
        }
        if !shown {
            self.editor.maps.close(tree);
            self.editor.maps_exclude.close(tree);
        }
        // The header's Active box and Run button
        // replace the editor's (`TBHotkey.cpp` 680, 727).
        if let Some(&active) = self.editor.flags.first() {
            tree.set_visible(active, shown && !view.header[0]);
        }
        tree.set_visible(self.editor.run, shown && !view.header[1]);
        let Some((_, e)) = view.selected.as_ref() else {
            return;
        };
        let ed = &self.editor;
        if let Some(l) = tree.control_mut::<PieceLines>(ed.keys) {
            l.rows = vec![e.keys.clone()];
            l.generation = l.generation.wrapping_add(1);
        }
        if let Some(b) = tree.control_mut::<Button>(ed.capture) {
            let text = if e.capturing {
                EdenText::HotkeysSaveKeys
            } else {
                EdenText::HotkeysSetKeys
            };
            b.set_label_key(key(text));
        }
        let ongoing = view
            .selected
            .as_ref()
            .and_then(|(i, _)| view.ongoing.get(*i))
            .copied()
            .unwrap_or(false);
        if let Some(b) = tree.control_mut::<Button>(ed.run) {
            b.set_label_key(key(run_text(ongoing)));
        }
        for (&frame, &on) in ed.flags.iter().zip(&e.flags) {
            if let Some(c) = tree.control_mut::<CheckBox>(frame) {
                c.set_checked(on);
            }
        }
        if let Some(c) = ed
            .flags
            .first()
            .and_then(|&f| tree.control_mut::<CheckBox>(f))
        {
            c.set_tip(active_tip(e.kind == EditorKind::Group));
        }
        for (&frame, &on) in ed.professions.iter().zip(&e.professions) {
            if let Some(c) = tree.control_mut::<CheckBox>(frame) {
                c.set_checked(on);
            }
        }
        select(tree, ed.instance, e.instance);
        // The kind's own list, where the channel list is. Equip Item's "Equip
        // By" is Use Item's Item / Slot list.
        let chosen = match e.kind {
            EditorKind::Chat { channel } => Some((ed.channel, channel)),
            EditorKind::Target { target } => Some((ed.target, target)),
            EditorKind::Move { to_target } => Some((ed.move_type, usize::from(to_target))),
            EditorKind::CommandPet { behavior } => Some((ed.pet, behavior)),
            EditorKind::DropUseBuff { preset } => Some((ed.buff, preset)),
            EditorKind::Toggle { target } => Some((ed.toggle, target)),
            EditorKind::Item { by_slot } => Some((ed.use_by, usize::from(by_slot))),
            EditorKind::EquipItem { by_item } => Some((ed.use_by, usize::from(!by_item))),
            EditorKind::Action { row } => Some((ed.action, row)),
            _ => None,
        };
        for list in [
            ed.channel,
            ed.target,
            ed.move_type,
            ed.pet,
            ed.buff,
            ed.toggle,
            ed.use_by,
            ed.action,
        ] {
            tree.set_visible(list, chosen.is_some_and(|(shown, _)| shown == list));
        }
        if let Some((list, row)) = chosen {
            select(tree, list, row);
        }
        let (_, value_on, prompt) = value_prompt(e.kind);
        let part_prompts = part_prompts(e.kind);
        let picking = e.kind == (EditorKind::EquipItem { by_item: true });
        tree.set_visible(ed.equip_name, picking);
        tree.set_visible(ed.equip_edit, picking);
        if let Some(l) = tree.control_mut::<PieceLines>(ed.equip_name) {
            l.rows = vec![if e.equip_name.is_empty() {
                vec![Piece::Key(key(EdenText::HotkeysEquipNone))]
            } else {
                e.equip_name.clone()
            }];
            l.generation = l.generation.wrapping_add(1);
        }
        for ((&frame, prompt), text) in ed.parts.iter().zip(part_prompts).zip(&e.parts) {
            tree.set_visible(frame, prompt.is_some());
            if let Some(b) = tree.control_mut::<EditBox>(frame) {
                b.set_prompt(prompt.map(key));
            }
            if refill {
                fill(tree, frame, text);
            }
        }
        tree.set_visible(ed.value, value_on);
        if let Some(b) = tree.control_mut::<EditBox>(ed.value) {
            b.set_prompt(Some(key(prompt)));
        }
        if refill {
            self.editor.maps.close(tree);
            self.editor.maps_exclude.close(tree);
            self.editor.maps.set_selected(tree, map_ids(&e.texts[1]));
            self.editor
                .maps_exclude
                .set_selected(tree, map_ids(&e.texts[2]));
        }
        let ed = &self.editor;
        if refill {
            // The kind's name goes on the value's row.
            let fields = [
                (ed.value, 0),
                (ed.names, 3),
                (ed.range[0], 4),
                (ed.range[1], 5),
                (ed.label, 6),
                (ed.name, 7),
            ];
            for (field, k) in fields {
                if let Some(text) = e.texts.get(k) {
                    fill(tree, field, text);
                }
            }
        }
        // From the design places again: the kind's name placed on the rows
        // placed for the last kind split them twice.
        self.relayout(tree);
    }

    /// The view shown last.
    #[must_use]
    pub fn view(&self) -> &HotkeysView {
        &self.view
    }

    /// A notify from the tree: what it asks, or `None` when it is not the
    /// window's.
    #[allow(
        clippy::too_many_lines,
        reason = "one dispatch over the window's controls"
    )]
    pub fn notify(&mut self, tree: &mut Tree, n: Notify) -> Option<HotkeysAction> {
        // The map pickers open, search and pick themselves; a changed pick
        // is the hotkey's `map_ids` / `map_ids_exclude` (`TBHotkey.cpp` 626,
        // 631), as their ids comma separated.
        for (field, picker) in [
            (Field::Maps, &mut self.editor.maps),
            (Field::MapsExclude, &mut self.editor.maps_exclude),
        ] {
            if let Some(changed) = picker.on_notify(tree, n) {
                let ids: Vec<String> = picker.selected(tree).iter().map(u32::to_string).collect();
                return changed.then(|| HotkeysAction::Text(field, ids.join(",")));
            }
        }
        let ed = &self.editor;
        let text = |tree: &mut Tree, f: FrameId| {
            tree.control_mut::<EditBox>(f)
                .map_or_default(|e| String::from_utf16_lossy(e.typed_units()))
        };
        match n {
            Notify::CloseClicked(id) if id == self.window => Some(HotkeysAction::Closed),
            Notify::Activated(id) if id == self.list => {
                let l = tree.control_mut::<PieceLines>(id)?;
                let (row, part) = l.pressed.take()?;
                Some(match part {
                    RowPart::Title => HotkeysAction::Select(row),
                    RowPart::Fold => HotkeysAction::Fold(row),
                    RowPart::Run => HotkeysAction::RunRow(row),
                    RowPart::Active => {
                        HotkeysAction::ActiveRow(row, !l.active.get(row).copied().unwrap_or(false))
                    }
                })
            }
            Notify::Activated(id) if id == ed.capture => Some(HotkeysAction::Capture),
            Notify::Activated(id) if id == ed.clear => Some(HotkeysAction::ClearKeys),
            Notify::Activated(id) if id == ed.delete => Some(HotkeysAction::Delete),
            Notify::Activated(id) if id == ed.duplicate => Some(HotkeysAction::Duplicate),
            Notify::Activated(id) if id == ed.up => Some(HotkeysAction::MoveUp),
            Notify::Activated(id) if id == ed.down => Some(HotkeysAction::MoveDown),
            Notify::Activated(id) if id == ed.run => Some(HotkeysAction::Run),
            Notify::Activated(id) if id == ed.new_group => Some(HotkeysAction::NewGroup),
            // "Edit" opens (or closes) the picker.
            Notify::Activated(id) if id == ed.equip_edit => {
                self.toggle_equip_picker(tree);
                None
            }
            // The button opens (or closes) the popup
            // (`ImGui::OpenPopup("Create Hotkey")`).
            Notify::Activated(id) if id == self.create => {
                self.toggle_create_menu(tree);
                None
            }
            Notify::Activated(id) => {
                // A popup entry: its kind (`new_hotkey = new Hotkey…`).
                if tree.control_mut::<MenuPopup>(id).map(|p| p.owner()) == Some(self.create) {
                    let picked = tree
                        .control_mut::<MenuPopup>(id)
                        .and_then(MenuPopup::take_picked);
                    tree.close_popup(id);
                    return picked
                        .and_then(|v| CREATE.get(usize::try_from(v).ok()?))
                        .map(|&(kind, _)| HotkeysAction::Add(kind));
                }
                // A picker entry (Cancel picks 0).
                if tree.control_mut::<MenuPopup>(id).map(|p| p.owner()) == Some(ed.equip_edit) {
                    let picked = tree
                        .control_mut::<MenuPopup>(id)
                        .and_then(MenuPopup::take_picked);
                    tree.close_popup(id);
                    return picked
                        .filter(|&v| v != PICK_CANCEL)
                        .map(HotkeysAction::EquipPick);
                }
                self.list_picked(tree, n, id)
            }
            Notify::EditChanged(id) => {
                let part = ed.parts.iter().position(|&p| p == id).map(Field::Part);
                let field = [
                    (ed.value, Field::Value),
                    (ed.names, Field::PlayerNames),
                    (ed.range[0], Field::RangeDistance),
                    (ed.range[1], Field::RangeNpc),
                    (ed.name, Field::Name),
                    (ed.label, Field::Label),
                ]
                .into_iter()
                .find_map(|(frame, field)| (frame == id).then_some(field))
                .or(part)?;
                Some(HotkeysAction::Text(field, text(tree, id)))
            }
            Notify::CheckedOn(id) | Notify::CheckedOff(id) => {
                let on = matches!(n, Notify::CheckedOn(_));
                if let Some(i) = ed.flags.iter().position(|&f| f == id) {
                    return FLAGS.get(i).map(|&(flag, _)| HotkeysAction::Flag(flag, on));
                }
                ed.professions
                    .iter()
                    .position(|&f| f == id)
                    .and_then(|i| u8::try_from(i.saturating_add(1)).ok())
                    .map(|p| HotkeysAction::Profession(p, on))
            }
            _ => None,
        }
    }

    /// `n` (about `id`) as a drop list's pick: its list, or the list's open
    /// popup, routed.
    fn list_picked(&self, tree: &mut Tree, n: Notify, id: FrameId) -> Option<HotkeysAction> {
        type Ask = fn(usize) -> HotkeysAction;
        let ed = &self.editor;
        let lists: [(FrameId, Ask); 10] = [
            (ed.target, HotkeysAction::TargetType),
            (ed.toggle, HotkeysAction::ToggleTarget),
            (ed.buff, HotkeysAction::BuffPreset),
            (ed.group, HotkeysAction::Group),
            (ed.pet, HotkeysAction::PetBehavior),
            (ed.use_by, |row| HotkeysAction::UseBy(row == 1)),
            (ed.action, HotkeysAction::ActionRow),
            (ed.move_type, |row| HotkeysAction::MoveType(row == 1)),
            (ed.channel, HotkeysAction::Channel),
            (ed.instance, HotkeysAction::Instance),
        ];
        let owner = tree
            .control_mut::<drop_list::DropListPopup>(id)
            .map_or(id, |p| p.owner());
        let (list, ask) = lists.into_iter().find(|&(list, _)| list == owner)?;
        match drop_list::route(tree, n) {
            Some(Notify::Activated(o)) if o == list => tree
                .control_mut::<DropList>(list)
                .map(|d| ask(d.selected())),
            _ => None,
        }
    }

    /// Removes it.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.window);
    }
}

#[cfg(test)]
mod tests;
