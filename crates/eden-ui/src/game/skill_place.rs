//! The skill place dialog (`DlgSkillPlace`): `StoC 130 InteractPlaceSkill {agent, skill}`
//! offers a skill; the
//! player picks one of the 8 bar slots and Equip answers `CtoS 60
//! OrderInteractSetHotKey {slot}`, Cancel / the close box / Escape
//! `{0xFFFFFFFF}` (the host sends).
//!
//! The parts, placed by the form `GmSkillPlace` (owned) or
//! `GmSkillPlace-NotOwned`:
//!
//! | name | content |
//! |---|---|
//! | `TxtTitle` | string `0x366` |
//! | `TxtLearned` | owned `0x367`, else `0xdb70` |
//! | `SkillInfo` | the offered skill's description (the host's [`SkillTipText`]) |
//! | `TxtNoRoom` | owned `0x368`, else `0xdb71` |
//! | `TxtLater` | `0x369`, owned only |
//! | `BtnEquip` | owned `0x36a`, else `0xdb6f`; disabled until a slot is picked |
//! | `BtnCancel` | owned `0x36b`, else `0x18` |
//! | `IconBorder` | the slots' frame |
//! | (none) | the offered skill's image, hidden; moves above the picked slot |
//! | `SkillIcon1..8` | the player's bar |
//!
//! A slot click selects it, shows the offered skill's image at `slot.top - height - 2`
//! and enables Equip. Default focus: the selected slot, else the first empty one,
//! else slot 0. No compatibility or elite check (the server decides).
//!
//! The art: `IconBorder` is the rounded box 134698; the slots and the marker
//! are skill images (icon and border quad, no outline). A slot under the mouse
//! draws its image grown by a tenth of its size on each side; the picked slot
//! wears the skill image's "invalid" effect (265557, a red box with a slash)
//! over its rect.
//!
//! Eden's choice: the window frame is the vendor windows' captioned frame, with no
//! caption text (the title is `TxtTitle`); the texts take no parameters (assumed).

use eden_client::ui_forms::UiForms;
use eden_client::ui_strings::StringKey;

use super::forms::{SafeZone, place_form};
use super::skin;
use super::strings::TextSlot;
use super::text::{LabelText, LayoutFlags};
use super::widgets::button::{Button, ButtonSkin, ButtonState};
use super::widgets::dialog_button::DialogSkill;
use super::widgets::label::Label;
use super::widgets::skill_tooltip::SkillTipText;
use super::widgets::window_frame::{Window, client_border};
use super::{
    Blend, Control, DrawList, FrameEvent, FrameId, FrameSpec, FrameView, Notify, Rect, Resources,
    TextSource, Tree, Unit,
};

/// The form of an owned skill.
pub const FORM_OWNED: &str = "GmSkillPlace";
/// The form of a skill the account has not unlocked.
pub const FORM_NOT_OWNED: &str = "GmSkillPlace-NotOwned";
/// The frame code.
pub const CODE: u32 = 0x40;
/// The frame name.
pub const FRAME_NAME: &str = "DlgSkillPlace";
/// The bar's slots.
pub const SLOTS: usize = 8;
/// `CtoS 60`'s slot for Cancel / close.
pub const NO_SLOT: u32 = u32::MAX;
/// The window style (the vendor windows' caption and close box).
const WINDOW_STYLE: u32 = 0x159;
/// The images' tint: none.
const WHITE: [u8; 4] = [0xff; 4];
/// The marker's gap above the picked slot.
const MARKER_GAP: Unit = 2.0;
/// The skill image's "invalid" effect: the picked slot's mark, over its full
/// rect, a 56 cell of a 64 sheet (as the drop-target highlight's).
const PICKED_ART: u32 = 265_557;
/// See [`PICKED_ART`].
const PICKED_CELL: crate::game::skin::ImageCell = crate::game::skin::ImageCell {
    index: 0,
    cell: [56, 56],
    sheet: [64, 64],
};
/// A bar slot under the mouse draws grown by this share of its size on
/// each side.
const HOVER_GROW: Unit = 0.1;

/// The texts, `(owned, not owned)`.
mod text {
    pub(super) const TITLE: u32 = 0x366;
    pub(super) const LEARNED: (u32, u32) = (0x367, 0xdb70);
    pub(super) const NO_ROOM: (u32, u32) = (0x368, 0xdb71);
    pub(super) const LATER: u32 = 0x369;
    pub(super) const EQUIP: (u32, u32) = (0x36a, 0xdb6f);
    pub(super) const CANCEL: (u32, u32) = (0x36b, 0x18);
}

/// What the dialog shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SkillPlaceView {
    /// The account has the skill.
    pub owned: bool,
    /// The offered skill's image.
    pub offered: DialogSkill,
    /// The player's bar, slot by slot.
    pub bar: [DialogSkill; SLOTS],
}

/// What a press asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkillPlaceAction {
    /// A slot was picked (Equip enabled).
    Picked(usize),
    /// Equip: `CtoS 60 {slot}`.
    Equip(u32),
    /// Cancel, the close box or Escape: `CtoS 60 {0xFFFFFFFF}`.
    Cancel,
}

/// A bar slot or the offered skill's marker: a skill image; a slot grows
/// under the mouse and wears the picked mark while selected.
#[derive(Debug, Default)]
struct PlaceSlot {
    skill: DialogSkill,
    selected: bool,
    state: ButtonState,
}

impl Control for PlaceSlot {
    fn kind(&self) -> &'static str {
        "SkillPlaceSlot"
    }

    fn text_source(&self) -> TextSource {
        TextSource::None
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let rect = drawn_rect(view.rect, view.enabled && self.state.hovered);
        crate::game::skillbar::slot::draw_skill_icon(
            self.skill.icon,
            u32::from(self.skill.elite),
            rect,
            WHITE,
            out,
            res,
            view.scale,
        );
        if self.selected {
            skin::image(
                out,
                res,
                PICKED_ART,
                Some(PICKED_CELL),
                // A child frame over the slot's own rect: it does not grow.
                view.rect,
                view.scale,
                WHITE,
                Blend::Alpha,
            );
        }
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        self.state
            .on(ev, view.enabled)
            .then_some(Notify::Activated(view.id))
    }
}

/// A slot's image rect: `rect`, grown by [`HOVER_GROW`] of its size on each
/// side while `hovered`.
fn drawn_rect(rect: Rect, hovered: bool) -> Rect {
    if !hovered {
        return rect;
    }
    let (dx, dy) = (rect.w * HOVER_GROW, rect.h * HOVER_GROW);
    Rect::new(
        rect.x - dx,
        rect.y - dy,
        rect.w + 2.0 * dx,
        rect.h + 2.0 * dy,
    )
}

/// `SkillInfo`: the offered skill's description, the host's tip texts at
/// the pane's width.
#[derive(Debug, Default)]
struct InfoPane {
    text: Option<SkillTipText>,
}

impl Control for InfoPane {
    fn kind(&self) -> &'static str {
        "SkillPlaceInfo"
    }

    fn text_source(&self) -> TextSource {
        TextSource::None
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        if let Some(text) = &self.text {
            text.draw(view.rect, out, res, view.scale);
        }
    }
}

/// The open dialog's frames.
#[derive(Debug)]
pub struct SkillPlace {
    /// The window.
    pub window: FrameId,
    /// `SkillInfo`.
    pub info: FrameId,
    /// `BtnEquip`.
    pub equip: FrameId,
    /// `BtnCancel`.
    pub cancel: FrameId,
    /// The offered skill's marker.
    pub marker: FrameId,
    /// The bar slots.
    pub slots: [FrameId; SLOTS],
    selected: Option<usize>,
}

impl SkillPlace {
    /// Opens the dialog for `view`, placed by its form; `None` without the
    /// form.
    #[allow(clippy::too_many_lines, reason = "the create, child by child")]
    pub fn open(tree: &mut Tree, forms: &UiForms, view: &SkillPlaceView) -> Option<Self> {
        let form_name = if view.owned {
            FORM_OWNED
        } else {
            FORM_NOT_OWNED
        };
        let form = forms.form(form_name)?;
        let [dw, dh] = form.def_size.map(Unit::from);
        let [left, top, right, below] = client_border(WINDOW_STYLE);
        let screen = tree.scale().screen;
        let size = [dw + left + right, dh + top + below];
        let rect = Rect::new(
            ((screen[0] - size[0]) * 0.5).max(0.0).trunc(),
            ((screen[1] - size[1]) * 0.5).max(0.0).trunc(),
            size[0],
            size[1],
        );
        let mut spec = FrameSpec::new(
            rect,
            Box::new(Window::new(
                LabelText::Authored(eden_client::ui_art::RichText::default()),
                TextSource::None,
                WINDOW_STYLE,
                [0; 4],
            )),
        );
        spec.nonclient = Some(super::window_styles::dialog(CODE).nonclient_min(top, [0.0; 2]));
        let root = tree.root();
        let window = tree.add(root, spec);
        tree.set_identity(window, Some(CODE), Some(FRAME_NAME));
        tree.set_content_inset(window, [left, top, right, below]);
        let pick = |pair: (u32, u32)| if view.owned { pair.0 } else { pair.1 };
        // A form row with a zero height keeps the frame's own (native) height:
        // one line of the default style for a text, that plus the border for
        // a button (`button::native_height`).
        let line_h = super::screens::char_select::text_height(u32::MAX, tree.scale());
        let button_h = super::widgets::button::native_height(tree.scale());
        let add_h = |tree: &mut Tree,
                     (code, name): (u32, Option<&'static str>),
                     h: Unit,
                     control: Box<dyn Control>| {
            let id = tree.add(window, FrameSpec::new(Rect::new(0.0, 0.0, 0.0, h), control));
            tree.set_identity(id, Some(code), name);
            id
        };
        let add = |tree: &mut Tree, at: (u32, Option<&'static str>), control: Box<dyn Control>| {
            add_h(tree, at, 0.0, control)
        };
        let text = |tree: &mut Tree, at: (u32, &'static str), id: u32| {
            let label = Label::new(
                LabelText::Client(TextSlot::new(StringKey::Id(id))),
                TextSource::Authored(id),
                u32::MAX,
                0,
                LayoutFlags(LayoutFlags::H_CENTRE | LayoutFlags::V_CENTRE),
            );
            let f = add_h(tree, (at.0, Some(at.1)), line_h, Box::new(label));
            tree.set_mouse_enabled(f, false);
            f
        };
        text(tree, (0, "TxtTitle"), text::TITLE);
        text(tree, (1, "TxtLearned"), pick(text::LEARNED));
        let info = add(tree, (2, Some("SkillInfo")), Box::<InfoPane>::default());
        tree.set_mouse_enabled(info, false);
        text(tree, (3, "TxtNoRoom"), pick(text::NO_ROOM));
        if view.owned {
            text(tree, (4, "TxtLater"), text::LATER);
        }
        let button = |tree: &mut Tree, at: (u32, &'static str), id: u32, style: u32| {
            let b = Button::new(
                LabelText::Client(TextSlot::new(StringKey::Id(id))),
                TextSource::Authored(id),
                ButtonSkin::Standard,
            )
            .with_style(style);
            add_h(tree, (at.0, Some(at.1)), button_h, Box::new(b))
        };
        // `BtnEquip` is the default button, created disabled.
        let equip = button(tree, (5, "BtnEquip"), pick(text::EQUIP), 0x4_4000);
        tree.set_enabled(equip, false);
        let cancel = button(tree, (6, "BtnCancel"), pick(text::CANCEL), 0x4_2000);
        // The rounded box.
        let border = add(
            tree,
            (7, Some("IconBorder")),
            Box::new(super::skills_window::parts::BorderBox),
        );
        tree.set_mouse_enabled(border, false);
        let marker = add(
            tree,
            (8, None),
            Box::new(PlaceSlot {
                skill: view.offered,
                ..PlaceSlot::default()
            }),
        );
        tree.set_mouse_enabled(marker, false);
        tree.set_visible(marker, false);
        let mut slots = [window; SLOTS];
        // The slots' codes run 9 up.
        for ((k, (slot, skill)), code) in slots.iter_mut().zip(view.bar).enumerate().zip(9u32..) {
            let name = SLOT_NAMES.get(k).copied();
            *slot = add(
                tree,
                (code, name),
                Box::new(PlaceSlot {
                    skill,
                    ..PlaceSlot::default()
                }),
            );
        }
        let _ = place_form(tree, window, forms, form_name, SafeZone::NONE);
        // The marker is a slot's size.
        if let Some(r) = tree.rect(slots[0]) {
            tree.set_rect(marker, Rect::new(r.x, r.y, r.w, r.h));
        }
        tree.raise_top_level(window);
        let w = Self {
            window,
            info,
            equip,
            cancel,
            marker,
            slots,
            selected: None,
        };
        tree.set_key_focus(w.slots.get(w.default_focus(view)).copied());
        Some(w)
    }

    /// The default focus: the selected slot, else the first empty one, else
    /// slot 0.
    #[must_use]
    pub fn default_focus(&self, view: &SkillPlaceView) -> usize {
        self.selected
            .or_else(|| view.bar.iter().position(|s| s.icon.is_none()))
            .unwrap_or(0)
    }

    /// The picked slot.
    #[must_use]
    pub const fn selected(&self) -> Option<usize> {
        self.selected
    }

    /// The offered skill's description at `SkillInfo`'s width: its rect.
    #[must_use]
    pub fn info_rect(&self, tree: &Tree) -> Option<Rect> {
        tree.rect(self.info)
    }

    /// Shows the offered skill's description (the host's texts).
    pub fn show_info(&self, tree: &mut Tree, text: SkillTipText) {
        if let Some(p) = tree.control_mut::<InfoPane>(self.info) {
            p.text = Some(text);
        }
    }

    /// A notify of the dialog's, as an action.
    pub fn notify(&mut self, tree: &mut Tree, n: Notify) -> Option<SkillPlaceAction> {
        match n {
            Notify::Activated(id) if id == self.equip => {
                let slot = self.selected?;
                u32::try_from(slot).ok().map(SkillPlaceAction::Equip)
            }
            Notify::Activated(id) if id == self.cancel => Some(SkillPlaceAction::Cancel),
            Notify::CloseClicked(id) if id == self.window => Some(SkillPlaceAction::Cancel),
            Notify::Activated(id) => {
                let k = self.slots.iter().position(|&s| s == id)?;
                if self.selected == Some(k) {
                    return None;
                }
                self.select(tree, k);
                Some(SkillPlaceAction::Picked(k))
            }
            _ => None,
        }
    }

    /// Selects slot `k`: lights it, unlights the last, moves the marker over
    /// it and enables Equip.
    fn select(&mut self, tree: &mut Tree, k: usize) {
        if let Some(prev) = self.selected.and_then(|p| self.slots.get(p).copied())
            && let Some(s) = tree.control_mut::<PlaceSlot>(prev)
        {
            s.selected = false;
        }
        let Some(&slot) = self.slots.get(k) else {
            return;
        };
        if let Some(s) = tree.control_mut::<PlaceSlot>(slot) {
            s.selected = true;
        }
        if let (Some(r), Some(m)) = (tree.rect(slot), tree.rect(self.marker)) {
            tree.set_rect(
                self.marker,
                Rect::new(r.x, r.y - m.h - MARKER_GAP, m.w, m.h),
            );
            tree.set_visible(self.marker, true);
        }
        tree.set_enabled(self.equip, true);
        self.selected = Some(k);
    }

    /// Removes it.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.window);
    }
}

/// The slots' form names (`SkillIcon%u`, index + 1).
const SLOT_NAMES: [&str; SLOTS] = [
    "SkillIcon1",
    "SkillIcon2",
    "SkillIcon3",
    "SkillIcon4",
    "SkillIcon5",
    "SkillIcon6",
    "SkillIcon7",
    "SkillIcon8",
];

#[cfg(test)]
mod tests;
