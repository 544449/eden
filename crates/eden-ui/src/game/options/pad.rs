//! The Control page's pad rows (**OURS**): the client sets its three pad
//! tables once at the UI's create and lists no pad binding anywhere (its
//! gamepad options page has the modifier mode, the cursor speed and the
//! targeting box only), so this section is Eden's.
//!
//! - **The set** drop list: the buttons alone, with LT held, with RT held
//!   ([`eden_client::keybinds::gamepad::MODIFIER_KEYS`]). LT and RT stay the
//!   modifiers and are not listed.
//! - **A button's row**: its name, its press action and its hold action
//!   (`(none)` first). No hold: the button sends the press action while it
//!   is down; a hold: a short press sends the press action as a tap, a long
//!   one holds the hold action (the gamepad's tap / hold rule).
//! - **"Restore Defaults"** puts back the client's three tables.
//!
//! The rows edit [`KeyBinds::pad`]; the host writes the pad lines of Eden's
//! local keybind file from it.

use eden_client::eden_text::EdenText;
use eden_client::keybinds::KeyBinds;
use eden_client::keybinds::gamepad::{Binding, DEFAULT_SETS, SETS};
use eden_client::keybinds::names::KeyNames;
use eden_client::ui_art::RichText;

use super::super::strings::TextSlot;
use super::super::text::{LabelText, LayoutFlags};
use super::super::widgets::button::{Button, ButtonSkin};
use super::super::widgets::drop_list::{DropList, DropListPopup, route};
use super::super::widgets::label::Label;
use super::super::{FrameId, FrameSpec, Notify, Rect, TextSource, Tree, Unit};
use super::keys::{LABEL_COLOUR, RESTORE_TEXT};

/// The listed buttons, by bit (`eden_platform`'s `gamepad::button`), with
/// their names: every bound button but LT (9) and RT (10).
pub const BUTTONS: [(usize, PadName); 14] = [
    (1, PadName::Plain("A")),
    (2, PadName::Plain("B")),
    (3, PadName::Plain("X")),
    (4, PadName::Plain("Y")),
    (5, PadName::Eden(EdenText::PadButtonStart)),
    (6, PadName::Eden(EdenText::PadButtonBack)),
    (7, PadName::Plain("LB")),
    (8, PadName::Plain("RB")),
    (11, PadName::Eden(EdenText::PadButtonLeftStick)),
    (12, PadName::Eden(EdenText::PadButtonRightStick)),
    (13, PadName::Eden(EdenText::PadButtonDpadDown)),
    (14, PadName::Eden(EdenText::PadButtonDpadLeft)),
    (15, PadName::Eden(EdenText::PadButtonDpadUp)),
    (16, PadName::Eden(EdenText::PadButtonDpadRight)),
];

/// The gamepad-only actions Eden arms (`0x12a..=0x13d`), with their names:
/// the modifiers (`0x133` / `0x134`) and the codes the game view's key-down
/// takes no arm for are left out.
pub const PAD_ACTIONS: [(u16, EdenText); 13] = [
    (0x12c, EdenText::PadActionTargetCycle),
    (0x12e, EdenText::PadActionBack),
    (0x12f, EdenText::PadActionStartMenu),
    (0x130, EdenText::PadActionNames),
    (0x131, EdenText::PadActionNextOnScreen),
    (0x132, EdenText::PadActionPrevOnScreen),
    (0x135, EdenText::PadActionParty),
    (0x136, EdenText::PadActionInventory),
    (0x137, EdenText::PadActionInteract),
    (0x138, EdenText::PadActionNextInteraction),
    (0x13b, EdenText::PadActionNextWeaponSet),
    (0x13c, EdenText::PadActionPrevWeaponSet),
    (0x13d, EdenText::PadActionCursor),
];

/// A button's name: printed on the pad, or one of Eden's strings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PadName {
    /// The pad's own letters.
    Plain(&'static str),
    /// A translated name.
    Eden(EdenText),
}

/// The set drop list's rows.
const SET_TEXTS: [EdenText; SETS] = [EdenText::PadSetNone, EdenText::PadSetLt, EdenText::PadSetRt];

/// A drop list's width cap and its open list's height cap.
const DROP_W: Unit = 260.0;
const LIST_H: Unit = 320.0;
/// One row (the options' control row).
const ROW: Unit = 30.0;
/// The name column.
const NAME_W: Unit = 150.0;
/// Between columns.
const GAP: Unit = 10.0;
/// Above the section.
const TOP_GAP: Unit = 16.0;

fn label(tree: &mut Tree, parent: FrameId, text: LabelText, colour: Option<[u8; 4]>) -> FrameId {
    let mut l = Label::new(
        text,
        TextSource::None,
        u32::MAX,
        0,
        LayoutFlags(LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP),
    );
    if let Some(c) = colour {
        l = l.with_colour(c);
    }
    let id = tree.add(parent, FrameSpec::new(Rect::default(), Box::new(l)));
    tree.set_mouse_enabled(id, false);
    id
}

/// One button's row.
#[derive(Debug)]
struct PadRow {
    button: usize,
    name: FrameId,
    press: FrameId,
    hold: FrameId,
}

/// The pad rows.
#[derive(Debug)]
pub struct PadSection {
    /// The action codes the drop lists offer, in row order after `(none)`.
    actions: Vec<u16>,
    names: Vec<LabelText>,
    header: FrameId,
    set_label: FrameId,
    set_list: FrameId,
    press_label: FrameId,
    hold_label: FrameId,
    rows: Vec<PadRow>,
    restore: FrameId,
    set: usize,
}

/// What a notify did to the section.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PadEvent {
    /// Not the section's.
    Pass,
    /// The section's; the binds are unchanged.
    Handled,
    /// The binds changed.
    Changed,
}

impl PadSection {
    /// Builds the rows into `view` over `binds`; `names` names the
    /// client's actions.
    pub fn build(tree: &mut Tree, view: FrameId, names: &KeyNames, binds: &KeyBinds) -> Self {
        let mut actions = Vec::new();
        let mut texts = Vec::new();
        for action in names.actions() {
            if let Some(key) = names.action_name(action) {
                actions.push(action);
                texts.push(LabelText::Client(TextSlot::new(key)));
            }
        }
        for (code, text) in PAD_ACTIONS {
            actions.push(code);
            texts.push(LabelText::eden(text));
        }
        let header = label(
            tree,
            view,
            LabelText::eden(EdenText::PadHeader),
            Some(LABEL_COLOUR),
        );
        let set_label = label(tree, view, LabelText::eden(EdenText::PadSet), None);
        let set_list = tree.add(
            view,
            FrameSpec::new(
                Rect::default(),
                Box::new(DropList::new(
                    SET_TEXTS.map(LabelText::eden).to_vec(),
                    TextSource::None,
                    0,
                )),
            ),
        );
        tree.set_identity(set_list, None, Some("PadSet"));
        let press_label = label(
            tree,
            view,
            LabelText::eden(EdenText::PadPress),
            Some(LABEL_COLOUR),
        );
        let hold_label = label(
            tree,
            view,
            LabelText::eden(EdenText::PadHold),
            Some(LABEL_COLOUR),
        );
        let b = Button::new(
            LabelText::client(RESTORE_TEXT),
            TextSource::Authored(RESTORE_TEXT),
            ButtonSkin::Standard,
        );
        let restore = tree.add(view, FrameSpec::new(Rect::default(), Box::new(b)));
        tree.set_identity(restore, None, Some("PadRestore"));
        let mut this = Self {
            actions,
            names: texts,
            header,
            set_label,
            set_list,
            press_label,
            hold_label,
            rows: Vec::new(),
            restore,
            set: 0,
        };
        for (button, name) in BUTTONS {
            let text = match name {
                PadName::Plain(s) => LabelText::Authored(RichText::from_text(s)),
                PadName::Eden(t) => LabelText::eden(t),
            };
            let name = label(tree, view, text, None);
            let press = this.drop(tree, view);
            let hold = this.drop(tree, view);
            this.rows.push(PadRow {
                button,
                name,
                press,
                hold,
            });
        }
        this.refresh(tree, binds);
        this
    }

    /// An action drop list: `(none)`, then every offered action.
    fn drop(&self, tree: &mut Tree, view: FrameId) -> FrameId {
        let mut items = Vec::with_capacity(self.names.len().saturating_add(1));
        items.push(LabelText::eden(EdenText::PadNone));
        items.extend(self.names.iter().cloned());
        let d = DropList::new(items, TextSource::None, 0).with_max_height(LIST_H);
        tree.add(view, FrameSpec::new(Rect::default(), Box::new(d)))
    }

    /// "Restore Defaults" (the pad's).
    pub const fn restore_button(&self) -> FrameId {
        self.restore
    }

    /// The set drop list.
    pub const fn set_list(&self) -> FrameId {
        self.set_list
    }

    /// Button `button`'s press and hold drop lists.
    pub fn drops(&self, button: usize) -> Option<(FrameId, FrameId)> {
        self.rows
            .iter()
            .find(|r| r.button == button)
            .map(|r| (r.press, r.hold))
    }

    /// Drop-list row of `action` (`0`: `(none)`); an action the lists do
    /// not offer is appended to `list` as its code.
    fn row_of(&self, tree: &mut Tree, list: FrameId, action: u16) -> usize {
        if action == 0 {
            return 0;
        }
        if let Some(i) = self.actions.iter().position(|&a| a == action) {
            return i.saturating_add(1);
        }
        let Some(d) = tree.control_mut::<DropList>(list) else {
            return 0;
        };
        let mut items: Vec<LabelText> = Vec::with_capacity(self.names.len().saturating_add(2));
        items.push(LabelText::eden(EdenText::PadNone));
        items.extend(self.names.iter().cloned());
        items.push(LabelText::Authored(RichText::from_text(&format!(
            "0x{action:x}"
        ))));
        let at = items.len().saturating_sub(1);
        d.set_items(items, at);
        at
    }

    /// The action of drop-list row `row`; `None` for an appended code row
    /// (the binding's own value stays).
    fn action_at(&self, row: usize) -> Option<u16> {
        match row.checked_sub(1) {
            None => Some(0),
            Some(i) => self.actions.get(i).copied(),
        }
    }

    /// The drop lists follow `binds` in the shown set.
    pub fn refresh(&self, tree: &mut Tree, binds: &KeyBinds) {
        let set = binds.pad().get(self.set);
        for r in &self.rows {
            let b = set
                .and_then(|s| s.get(r.button))
                .copied()
                .unwrap_or_default();
            let (press, hold) = shown(b);
            let p = self.row_of(tree, r.press, press);
            if let Some(d) = tree.control_mut::<DropList>(r.press) {
                d.set_selected(p);
            }
            let h = self.row_of(tree, r.hold, hold);
            if let Some(d) = tree.control_mut::<DropList>(r.hold) {
                d.set_selected(h);
            }
        }
        tree.set_enabled(self.restore, binds.pad() != &DEFAULT_SETS);
    }

    /// Whether `n` is about one of the section's drop lists or their open
    /// lists.
    fn owns_drop(&self, tree: &mut Tree, n: Notify) -> bool {
        let (Notify::Activated(id) | Notify::Selected { id, .. }) = n else {
            return false;
        };
        let owner = tree
            .control_mut::<DropListPopup>(id)
            .map_or(id, |p| p.owner());
        owner == self.set_list
            || self
                .rows
                .iter()
                .any(|r| r.press == owner || r.hold == owner)
    }

    /// A notify from the tree; a change edits `binds`.
    pub fn notify(&mut self, tree: &mut Tree, binds: &mut KeyBinds, n: Notify) -> PadEvent {
        let n = if self.owns_drop(tree, n) {
            match route(tree, n) {
                Some(n) => n,
                None => return PadEvent::Handled,
            }
        } else {
            n
        };
        let Notify::Activated(id) = n else {
            return PadEvent::Pass;
        };
        if id == self.restore {
            binds.set_pad_sets(DEFAULT_SETS);
            self.refresh(tree, binds);
            return PadEvent::Changed;
        }
        if id == self.set_list {
            self.set = tree
                .control_mut::<DropList>(id)
                .map_or(0, |d| d.selected())
                .min(SETS.saturating_sub(1));
            self.refresh(tree, binds);
            return PadEvent::Handled;
        }
        let Some(row) = self.rows.iter().find(|r| r.press == id || r.hold == id) else {
            return PadEvent::Pass;
        };
        let (button, press_id, hold_id) = (row.button, row.press, row.hold);
        let old = binds
            .pad()
            .get(self.set)
            .and_then(|s| s.get(button))
            .copied()
            .unwrap_or_default();
        let (old_press, old_hold) = shown(old);
        let picked = |tree: &mut Tree, list: FrameId| {
            tree.control_mut::<DropList>(list)
                .map_or(0, |d| d.selected())
        };
        let (p, h) = (picked(tree, press_id), picked(tree, hold_id));
        let press = self.action_at(p).unwrap_or(old_press);
        let hold = self.action_at(h).unwrap_or(old_hold);
        let binding = if hold == 0 {
            Binding {
                key: press,
                tap: 0,
                hold: 0,
            }
        } else {
            Binding {
                key: 0,
                tap: press,
                hold,
            }
        };
        binds.set_pad(self.set, button, binding);
        self.refresh(tree, binds);
        PadEvent::Changed
    }

    /// Lays the section out from `top` across `rect`'s width; returns its
    /// bottom.
    pub fn layout(&self, tree: &mut Tree, rect: Rect, top: Unit) -> Unit {
        let x = rect.x;
        let drop_w = ((rect.w - NAME_W - 2.0 * GAP) / 2.0).clamp(0.0, DROP_W);
        let press_x = x + NAME_W + GAP;
        let hold_x = press_x + drop_w + GAP;
        let mut y = top + TOP_GAP;
        set(tree, self.header, Rect::new(x, y, rect.w, ROW));
        y += ROW;
        set(tree, self.set_label, Rect::new(x, y, NAME_W, ROW));
        set(tree, self.set_list, Rect::new(press_x, y, drop_w, ROW));
        y += ROW + GAP;
        set(tree, self.press_label, Rect::new(press_x, y, drop_w, ROW));
        set(tree, self.hold_label, Rect::new(hold_x, y, drop_w, ROW));
        y += ROW;
        for r in &self.rows {
            set(tree, r.name, Rect::new(x, y, NAME_W, ROW));
            set(tree, r.press, Rect::new(press_x, y, drop_w, ROW));
            set(tree, r.hold, Rect::new(hold_x, y, drop_w, ROW));
            y += ROW + 3.0;
        }
        y += GAP;
        let restore = Rect::new(press_x, y, super::keys::BUTTON[0] * 2.0 + 6.0, 30.0);
        set(tree, self.restore, restore);
        restore.bottom()
    }
}

/// A binding as its two drop lists show it: `(press, hold)`.
const fn shown(b: Binding) -> (u16, u16) {
    if b.tap == 0 && b.hold == 0 {
        (b.key, 0)
    } else {
        (b.tap, b.hold)
    }
}

fn set(tree: &mut Tree, id: FrameId, r: Rect) {
    if tree.rect(id) != Some(r) {
        tree.set_rect(id, r);
    }
}

#[cfg(test)]
mod tests;
