//! The pet panels (`PetCommanderPlayer`, `PetCommanderHero0..6`): the pet's
//! head, its three behaviour buttons and its health.
//!
//! | Here | Client |
//! |---|---|
//! | [`PetPanel`] | the floating dialogs `PetCommanderPlayer` (`60,90`) and `PetCommanderHero0..6` (`70,100`, `80,110`, then `90,120`), `159 × 85` at 1024 × 768, centre-relative |
//! | the title | "Pet N: name" (`0xf727`), built by the host |
//! | [`PetModeButton`] | the three behaviour buttons (mode 0 fight, 1 guard, 2 avoid combat): cell `mode·2 + selected` of 283999 (128 × 64, 32 × 32 cells), the highlight 152636 under the mouse, both stretched over the button's rect; tips `0xe596` / `0xe597` / `0xe598`, Fight's replaced by the named one the host builds (`PetView::fight_tip`) |
//! | the doll | the pet's head, drawn as the hero panels' |
//! | the health | the numeric readout without the globe ([`StatGlobe::framed`]) |
//!
//! Layout: the client rect trimmed 3 at its left; the doll a square of its
//! height at the left; then 2 off the top and bottom; the three buttons,
//! squares of that height less 20, side by side after the doll at the top; the
//! health under them, 2 below, to the right edge.
//!
//! A button's click follows `eden_client::qol::pet_hotkey::orders`: the panel
//! only reports which button.
//!
//! A button's click is the client's rule (`eden_client::qol::pet_hotkey::orders`):
//! the panel only reports which button.
//!
//! Fight takes a click only while the pet has a priority target or the
//! selection is a living neutral or enemy character (checked on each
//! selection); the other two always.
//!
//! The effect rows over the frame (26-unit icons, each row at its native size
//! for the frame's width, [`row_size`], at the frame's left): the upkeep row,
//! the buffs the pet maintains, 9 over the frame; the effects on the pet, 3
//! over the upkeep row. An empty row has no size, so with no upkeep the effects
//! row sits 12 over the frame. The upkeep row is the upkeep monitor's list
//! ([`UpkeepUi`]): the same icons, tip and clicks, but its icons' pop peaks at
//! 1.6 rather than 4.
//! The rows sit outside the window's rect and still take the pointer (a
//! plain frame does not clip its children's hits). Eden's: a disabled Fight
//! draws as an enabled one (the button's content has no disabled cell).

use eden_client::buffs::{AgentId, BuffStore};
use eden_client::skill::SkillData;
use eden_client::ui_art::RichText;
use eden_client::ui_strings::StringKey;

use super::hero_panel::{CellButton, CommanderDoll};
use super::inventory::posse;
use super::stat_globe::{Stat, StatGlobe, StatView};
use super::upkeep::UpkeepUi;
use super::widgets::window_frame::{Window, client_border};
use super::{
    Control, DrawList, FrameEvent, FrameId, FrameSpec, FrameView, Nonclient, Notify, Rect,
    Resources, TextSource, Tree, Unit, ViewportId,
};

/// The panels: the player's pet (slot 0), then the pets of the hero
/// commander slots 0–6 (slots 1–7).
pub const SLOTS: usize = 8;
/// Each slot's frame name.
pub const NAMES: [&str; SLOTS] = [
    "PetCommanderPlayer",
    "PetCommanderHero0",
    "PetCommanderHero1",
    "PetCommanderHero2",
    "PetCommanderHero3",
    "PetCommanderHero4",
    "PetCommanderHero5",
    "PetCommanderHero6",
];
/// Slot 0's frame code; the hero slots' follow.
pub const FIRST_CODE: u32 = 0x32;
/// Each slot's preference-window id.
const PREF_WINDOWS: [u16; SLOTS] = [0x4e, 0x4f, 0x50, 0x51, 0x66, 0x67, 0x68, 0x69];
/// The dialog style (the floating-dialog table's row).
const STYLE_FALLBACK: u32 = 0x563;
/// The default size.
pub const PANEL_SIZE: [Unit; 2] = [159.0, 85.0];
/// Each slot's default top-left at 1024 × 768.
const PANEL_AT: [[Unit; 2]; SLOTS] = [
    [60.0, 90.0],
    [70.0, 100.0],
    [80.0, 110.0],
    [90.0, 120.0],
    [90.0, 120.0],
    [90.0, 120.0],
    [90.0, 120.0],
    [90.0, 120.0],
];
/// The layout's reference screen.
const REFERENCE: [Unit; 2] = [1024.0, 768.0];
/// The pet commander button's image list: 128 × 64, 32 × 32 cells, two per mode.
pub const MODE_ART: u32 = 283_999;
/// 283999's sheet.
const MODE_SHEET: [u32; 2] = [128, 64];
/// The number of behaviour modes.
pub const AI_MODES: u32 = 3;
/// The buttons' tips by mode (Fight, Guard, Avoid Combat).
pub const MODE_TIPS: [u32; 3] = [0xe596, 0xe597, 0xe598];
/// The trim at the client rect's left.
const LEFT_TRIM: Unit = 3.0;
/// The trim at the area's top and bottom after the doll.
const AREA_TRIM: Unit = 2.0;
/// The buttons' side is the area's height less this.
const BUTTON_SHRINK: Unit = 20.0;
/// The gap between the buttons and the health.
const HEALTH_GAP: Unit = 2.0;
/// Slot 0's portrait scene; slot `n`'s is `n` past it.
pub const PET_DOLL: ViewportId = ViewportId(0x2800);

/// Slot `slot`'s frame code.
#[must_use]
pub fn code(slot: usize) -> u32 {
    FIRST_CODE.saturating_add(u32::try_from(slot).unwrap_or(u32::MAX))
}

/// The style the floating-dialog table gives the rows (one for all).
fn style() -> u32 {
    eden_client::floating_dialogs::row(FIRST_CODE).map_or(STYLE_FALLBACK, |(_, s)| s)
}

/// Slot `slot`'s default rect on a `screen`-sized root: the 1024 × 768 rect
/// moved with the screen's centre, kept on the screen.
#[must_use]
pub fn default_rect(slot: usize, screen: [Unit; 2]) -> Rect {
    let at = PANEL_AT.get(slot).copied().unwrap_or(PANEL_AT[0]);
    let x = at[0] + (screen[0] - REFERENCE[0]) * 0.5;
    let y = at[1] + (screen[1] - REFERENCE[1]) * 0.5;
    Rect::new(x.max(0.0), y.max(0.0), PANEL_SIZE[0], PANEL_SIZE[1])
}

/// Slot `slot`'s preference window (`None` past the last slot).
#[must_use]
pub fn slot_window(slot: usize) -> Option<super::layout::WindowKey> {
    PREF_WINDOWS
        .get(slot)
        .copied()
        .map(super::layout::WindowKey)
}

/// What the panel shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PetView {
    /// The pet.
    pub agent: u32,
    /// Its name.
    pub name: StringKey,
    /// Its behaviour mode, as the server last said (`None`: unknown).
    pub mode: Option<u32>,
    /// The pet's health.
    pub health: StatView,
    /// The Fight button's tip naming the pet and its target; `None` keeps the
    /// mode's own tip.
    pub fight_tip: Option<StringKey>,
    /// Whether Fight takes a click: the pet has a priority target, or the
    /// selection is a living neutral or enemy character. Guard and Avoid Combat
    /// are always enabled.
    pub fight_enabled: bool,
}

/// What a click asks for. Nothing changes until the server says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PetAction {
    /// A behaviour button (0 fight, 1 guard, 2 avoid combat).
    Mode {
        /// The pet.
        agent: u32,
        /// The button's mode.
        mode: u32,
    },
    /// The close box.
    Closed {
        /// The pet.
        agent: u32,
    },
}

/// The dialog's chrome and its title.
#[derive(Debug)]
pub struct PetFrame {
    window: Window,
}

impl Control for PetFrame {
    fn kind(&self) -> &'static str {
        "pet_commander"
    }

    fn text_source(&self) -> TextSource {
        TextSource::None
    }

    fn skin_rect(&self, frame: Rect) -> Option<Rect> {
        self.window.skin_rect(frame)
    }

    fn client_border(&self) -> Option<[Unit; 4]> {
        self.window.client_border()
    }

    fn window(&self) -> Option<&Window> {
        Some(&self.window)
    }

    fn clips_self(&self) -> bool {
        self.window.clips_self()
    }

    fn claims_point(&self, local: [Unit; 2], size: [Unit; 2]) -> bool {
        self.window.claims_point(local, size)
    }

    /// The title is the window's own (`0xf727`), so it stops short of the
    /// tools and a title wider than its band is cut, as every window's.
    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        self.window.draw(view, out, res);
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        self.window.event(view, ev)
    }
}

/// One behaviour button.
#[derive(Debug)]
pub struct PetModeButton {
    button: CellButton,
    mode: u32,
    /// The Fight button's named tip ([`PetView::fight_tip`]).
    named: Option<StringKey>,
}

impl PetModeButton {
    /// The image-list cell drawn.
    #[must_use]
    pub const fn cell(&self) -> u32 {
        self.button.cell
    }

    /// The tip under the mouse.
    #[must_use]
    pub fn tip(&self) -> Option<StringKey> {
        if let Some(key) = self.named {
            return Some(key);
        }
        let i = usize::try_from(self.mode).ok()?;
        MODE_TIPS.get(i).map(|&id| StringKey::Id(id))
    }
}

impl Control for PetModeButton {
    fn kind(&self) -> &'static str {
        "pet_mode_button"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        // The cell and the highlight fill the button's own rect.
        self.button.draw_in(view, out, res, view.rect);
        if view.hovered
            && let Some(key) = self.tip()
        {
            super::widgets::tooltip::draw_line_tip(out, res, view.scale, view.rect, &[key]);
        }
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        self.button.event(view, ev)
    }
}

/// The effect rows' icon side, units.
pub const ROW_ICON: Unit = 26.0;
/// The upkeep row's gap over the frame, units.
const UPKEEP_GAP: Unit = 9.0;
/// The effects row's gap over the upkeep row, units.
const EFFECTS_GAP: Unit = 3.0;

/// An effect row's native size for `icons` icons of side [`ROW_ICON`],
/// asked with the frame's `width` ([`super::effects::row_size`]).
#[must_use]
pub fn row_size(icons: usize, width: Unit) -> [Unit; 2] {
    super::effects::row_size(icons, width, ROW_ICON)
}

/// The open panel.
#[derive(Debug)]
pub struct PetPanel {
    /// The dialog.
    pub window: FrameId,
    modes: [FrameId; 3],
    doll: FrameId,
    health: FrameId,
    /// The effects on the pet, over the frame.
    effects: FrameId,
    /// The buffs the pet maintains, between the frame and the effects row.
    upkeep: UpkeepUi,
    agent: u32,
    slot: usize,
}

impl PetPanel {
    /// Opens slot `slot`'s panel (0 the player's pet, `1 + n` hero
    /// commander slot `n`'s) at its default rect for `view`.
    pub fn open(tree: &mut Tree, slot: usize, view: &PetView) -> Self {
        let slot = slot.min(SLOTS - 1);
        let root = tree.root();
        let screen = tree.rect(root).map_or(REFERENCE, |r| [r.w, r.h]);
        let style = style();
        // Its title, the window's own, is set by `update` below.
        let window = Window::new(RichText::default(), TextSource::None, style, [0; 4]);
        let mut spec = FrameSpec::new(default_rect(slot, screen), Box::new(PetFrame { window }));
        spec.nonclient = Some(Nonclient::new(
            Rect::new(0.0, 0.0, 0.0, client_border(style)[1]),
            super::window_styles::WindowKind::Style(style),
            PANEL_SIZE,
        ));
        let window = tree.add(root, spec);
        tree.set_identity(window, Some(code(slot)), NAMES.get(slot).copied());
        if let Some(key) = slot_window(slot) {
            tree.anchor_window(window, key, 0);
        }
        let zero = Rect::default();
        let modes = [0_u32, 1, 2].map(|mode| {
            tree.add(
                window,
                FrameSpec::new(
                    zero,
                    Box::new(PetModeButton {
                        button: CellButton {
                            art: MODE_ART,
                            sheet: MODE_SHEET,
                            cell: mode.saturating_mul(2),
                            enabled: true,
                            held: false,
                        },
                        mode,
                        named: None,
                    }),
                ),
            )
        });
        let doll = tree.add(
            window,
            FrameSpec::new(
                zero,
                Box::new(CommanderDoll {
                    doll: posse::doll_viewport(PET_DOLL, slot),
                }),
            ),
        );
        let health = tree.add(
            window,
            FrameSpec::new(zero, Box::new(StatGlobe::framed(Stat::Health))),
        );
        for id in [doll, health] {
            tree.set_mouse_enabled(id, false);
        }
        let effects = tree.add(
            window,
            FrameSpec::new(zero, Box::new(super::effects::EffectListFrame::default())),
        );
        let upkeep = UpkeepUi::open_nested(tree, window, ROW_ICON, SkillData::default());
        let mut out = Self {
            window,
            modes,
            doll,
            health,
            effects,
            upkeep,
            agent: view.agent,
            slot,
        };
        out.update(tree, view);
        out.layout(tree);
        out
    }

    /// The pet.
    #[must_use]
    pub const fn agent(&self) -> u32 {
        self.agent
    }

    /// The scene the doll draws (the composition root loads the pet's head).
    #[must_use]
    pub fn doll(&self) -> ViewportId {
        posse::doll_viewport(PET_DOLL, self.slot)
    }

    /// The panel's slot.
    #[must_use]
    pub const fn slot(&self) -> usize {
        self.slot
    }

    /// The button for `mode`.
    #[must_use]
    pub fn mode_button(&self, mode: usize) -> Option<FrameId> {
        self.modes.get(mode).copied()
    }

    /// Re-projects `view`.
    pub fn update(&mut self, tree: &mut Tree, view: &PetView) {
        self.agent = view.agent;
        if let Some(f) = tree.control_mut::<PetFrame>(self.window)
            && f.window.title_key() != Some(view.name)
        {
            f.window.set_title_key(view.name);
        }
        for &id in &self.modes {
            if let Some(b) = tree.control_mut::<PetModeButton>(id) {
                let selected = u32::from(view.mode == Some(b.mode));
                b.button.cell = b.mode.saturating_mul(2).saturating_add(selected);
                b.named = if b.mode == 0 { view.fight_tip } else { None };
                b.button.enabled = b.mode != 0 || view.fight_enabled;
            }
        }
        if let Some(b) = tree.control_mut::<StatGlobe>(self.health) {
            b.set_view(view.health);
        }
    }

    /// Places the parts for the window's size (module docs).
    pub fn layout(&mut self, tree: &mut Tree) {
        let Some(frame) = tree.rect(self.window) else {
            return;
        };
        let [left, top, right, bottom] = client_border(style());
        let w = (frame.w - left - right).max(0.0);
        let h = (frame.h - top - bottom).max(0.0);
        let x = left + LEFT_TRIM;
        tree.set_rect(self.doll, Rect::new(x, top, h, h));
        let area_y = top + AREA_TRIM;
        let area_h = (h - 2.0 * AREA_TRIM).max(0.0);
        let side = (area_h - BUTTON_SHRINK).max(0.0);
        let after = x + h;
        let mut bx = after;
        for &id in &self.modes {
            tree.set_rect(id, Rect::new(bx, area_y, side, side));
            bx += side;
        }
        let hy = area_y + side + HEALTH_GAP;
        tree.set_rect(
            self.health,
            Rect::new(
                after,
                hy,
                (left + w - after).max(0.0),
                (area_y + area_h - hy).max(0.0),
            ),
        );
        // The upkeep row at its native size 9 over the frame, the effects row
        // at its own 3 over that, both at the frame's left.
        let [uw, uh] = row_size(self.upkeep.len(tree), frame.w);
        let upkeep_y = -UPKEEP_GAP - uh;
        tree.set_rect(self.upkeep.frame, Rect::new(0.0, upkeep_y, uw, uh));
        self.upkeep.relayout(tree);
        let icons = tree
            .control_mut::<super::effects::EffectListFrame>(self.effects)
            .map_or(0, |f| f.len());
        let [ew, eh] = row_size(icons, frame.w);
        tree.set_rect(
            self.effects,
            Rect::new(0.0, upkeep_y - EFFECTS_GAP - eh, ew, eh),
        );
    }

    /// The buffs the pet maintains (bound to the pet) from the
    /// source store, drawn from `skills`; the rows are laid out again.
    pub fn set_upkeep(&mut self, tree: &mut Tree, store: &BuffStore, skills: Option<SkillData>) {
        if let Some(skills) = skills {
            self.upkeep.set_skills(tree, skills);
        }
        self.upkeep.sync(tree, Some(AgentId(self.agent)), store);
        self.layout(tree);
    }

    /// The upkeep row.
    #[must_use]
    pub const fn upkeep_row(&self) -> &UpkeepUi {
        &self.upkeep
    }

    /// The effects on the pet, from its list; the row is laid out again for
    /// their count.
    pub fn set_effects(
        &mut self,
        tree: &mut Tree,
        list: &eden_client::effects::EffectList,
        rows: &dyn eden_client::skillbar::SkillRows,
    ) {
        super::effects::sync_list(tree, self.effects, list, rows);
        self.layout(tree);
    }

    /// The effects row.
    #[must_use]
    pub const fn effects_row(&self) -> FrameId {
        self.effects
    }

    /// A notify on this panel's frames, as an action; `None` otherwise.
    #[must_use]
    pub fn action(&self, notify: Notify) -> Option<PetAction> {
        let agent = self.agent;
        match notify {
            Notify::Activated(id) => {
                let mode = self.modes.iter().position(|&m| m == id)?;
                let mode = u32::try_from(mode).ok().filter(|&m| m < AI_MODES)?;
                Some(PetAction::Mode { agent, mode })
            }
            Notify::CloseClicked(id) if id == self.window => Some(PetAction::Closed { agent }),
            _ => None,
        }
    }

    /// Removes the panel.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.window);
    }
}

#[cfg(test)]
mod tests;
