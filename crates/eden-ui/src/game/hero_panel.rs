//! The hero command panels (`AgentCommander0`.`6`): one floating dialog per
//! hero in the player's party, its AI mode buttons, the target lock and the two
//! bars.
//!
//! - [`CommanderPanel`]: `60,90` / `60,220` / `60,350`, `302 × 104` at
//!   1024 × 768, centre-relative.
//! - The title: the string `0xc541` with the ordinal, profession and name.
//! - [`AiModeButton`]: three of them, cell `mode·2 + selected` of 265563; a
//!   click sends `CtoS 21` and changes nothing locally.
//! - [`LockButton`]: 265564 cells normal / locked / disabled / bundle; a click
//!   toggles the priority target (`CtoS 22`).
//! - The bars: health (the upper half) and energy (the lower half), the numeric
//!   readout without the HUD globe ([`StatGlobe::framed`]).
//! - [`CommanderDoll`]: the hero's head; viewport [`PANEL_DOLLS`] + slot.
//! - The skill bar: the hero's ([`BarKind::Hero`]).
//! - The effect rows: the effects on the hero
//!   ([`super::effects::EffectListFrame`]) and the buffs the hero maintains
//!   ([`UpkeepUi`]), over the frame as the pet panel's.
//!
//! The layout: the lock a fixed 32 × 32 at the bottom-LEFT, the skill bar
//! across the rest of that strip; above it, trimmed 3 at its bottom and left,
//! the flag control a square of the row's height at the left, the row then 2
//! off its top and bottom; the three mode buttons, squares of that height less
//! 4, stacked from the RIGHT (the last mode rightmost); the bars between, 4
//! after the flag and 2 before the buttons, health over energy, half each.
//!
//! The effect rows (as the pet panel's) are sized natively for the frame's
//! width ([`super::effects::row_size`]), at the frame's left. The maintained
//! buffs' icons are the skill bar's placed height, at most 26; that row sits 9
//! over the frame. The effects' icons are the bar's height uncapped; that row
//! sits 3 over the maintained one. An empty row has no size.
//!
//! The buttons draw their cell as a 32 × 32 image centred in the frame
//! (`w/2 ± 16`), and under the mouse the highlight list (152636, blended
//! [`Blend::Mod2x`]) the same size over it.
//!
//! Eden's, recorded: the title is "N. " + the profession tag + " " + the
//! name (Eden's names are wire keys a nested key cannot take); the bar's placed
//! height is the strip's (the lock's 32), not the bar's own native height.
//!
//! The default rects come from the archive file 96337.

use eden_client::buffs::BuffStore;
use eden_client::skill::SkillData;
use eden_client::skillbar::MapKind;
use eden_client::skillbar::press::BarKind;
use eden_client::ui_art::RichText;
use eden_client::ui_strings::StringKey;
use eden_client::world::AgentId;

use super::inventory::posse;
use super::skillbar::SkillBarUi;
use super::skills_window::parts::DOLL_BOX_ART;
use super::skin::{self, ImageCell};
use super::stat_globe::{Stat, StatGlobe, StatView};
use super::strings::{TextSlot, shown};
use super::text::{self, LayoutFlags, TextRequest, effect};
use super::upkeep::UpkeepUi;
use super::widgets::window_frame::{Chrome, TITLE_COLOUR, Window, client_border};
use super::{
    Blend, Control, DrawList, FrameEvent, FrameId, FrameSpec, FrameView, Nonclient, Notify, Rect,
    Resources, TextSource, Tree, Unit, ViewportId,
};

/// The number of hero panels.
pub const PANELS: usize = 7;
/// The panels' window style.
pub const PANEL_STYLE: u32 = 0x563;
/// The default size (`[GmView-Dialog]` `AgentCommander0..6`: `302, 104`).
pub const PANEL_SIZE: [Unit; 2] = [302.0, 104.0];
/// The default left edge at 1024 × 768 (the same rows: x 60).
const PANEL_X: Unit = 60.0;
/// The default top edges at 1024 × 768, by slot (slots 3–6 share slot 2's).
const PANEL_Y: [Unit; PANELS] = [90.0, 220.0, 350.0, 350.0, 350.0, 350.0, 350.0];
/// The layout's reference screen (`[GmView-Dialog]` `DefSize`).
const REFERENCE: [Unit; 2] = [1024.0, 768.0];
/// The frame names.
pub const NAMES: [&str; PANELS] = [
    "AgentCommander0",
    "AgentCommander1",
    "AgentCommander2",
    "AgentCommander3",
    "AgentCommander4",
    "AgentCommander5",
    "AgentCommander6",
];
/// The panels' snap group ([`CommanderPanel::snap`]).
const SNAP_GROUP: u8 = 1;
/// How far a joined panel's chrome runs past the cut at a join: more than
/// the body art's border margin.
const JOIN_RUN: Unit = 48.0;
/// The first panel's frame code; each slot the next.
const CODE_BASE: u32 = 0x13;
/// Each slot's saved-position key.
const PREF_WINDOWS: [u16; PANELS] = [0x37, 0x38, 0x39, 0x62, 0x63, 0x64, 0x65];

/// Slot `slot`'s saved-position key (`None` past the seventh).
#[must_use]
pub fn slot_window(slot: usize) -> Option<super::layout::WindowKey> {
    PREF_WINDOWS
        .get(slot)
        .copied()
        .map(super::layout::WindowKey)
}
/// The number of AI modes.
pub const AI_MODES: u32 = 3;
/// The AI mode buttons' image list: 128 × 64, 32 × 32 cells.
pub const AI_MODE_ART: u32 = 265_563;
/// The target lock button's image list: 128 × 32, 32 × 32 cells.
pub const LOCK_ART: u32 = 265_564;
/// The highlight image list, both buttons'.
pub const HIGHLIGHT_ART: u32 = 152_636;
/// One button cell, texels.
const CELL: [u32; 2] = [32, 32];
/// 265563's sheet.
const AI_SHEET: [u32; 2] = [128, 64];
/// 265564's sheet.
const LOCK_SHEET: [u32; 2] = [128, 32];
/// The lock's side (a fixed 32 × 32).
const LOCK_SIDE: Unit = 32.0;
/// A button's image and highlight: 32 × 32 centred (`w/2 ± 16`, `h/2 ± 16`).
const BUTTON_IMAGE: Unit = 32.0;
/// The row's trim at its bottom (over the strip) and left.
const STRIP_GAP: Unit = 3.0;
/// The mode buttons' side is the area's height less this.
const MODE_SHRINK: Unit = 4.0;
/// The bars' gap after the flag control…
const BARS_LEFT: Unit = 4.0;
/// …and before the buttons.
const BARS_RIGHT: Unit = 2.0;
/// The area's trim at its top and bottom.
const BARS_TOP: Unit = 2.0;
/// The upkeep row's largest icon side, units.
const UPKEEP_ICON: Unit = 26.0;
/// The upkeep row's gap over the frame, units.
const UPKEEP_GAP: Unit = 9.0;
/// The effects row's gap over the upkeep row, units.
const EFFECTS_GAP: Unit = 3.0;
/// Untinted.
const WHITE: [u8; 4] = [0xff; 4];
/// The panels' portrait scenes: [`PANEL_DOLLS`] + slot (Eden's numbering).
pub const PANEL_DOLLS: ViewportId = ViewportId(0x1f00);

/// Slot `slot`'s portrait scene.
#[must_use]
pub fn panel_doll(slot: usize) -> ViewportId {
    posse::doll_viewport(PANEL_DOLLS, slot)
}

/// 265564's cells.
pub mod lock_cell {
    /// No priority target.
    pub const NORMAL: u32 = 0;
    /// A priority target is set.
    pub const LOCKED: u32 = 1;
    /// Disabled.
    pub const DISABLED: u32 = 2;
    /// The bundle state.
    pub const BUNDLE: u32 = 3;
}

/// The panel's default rect for `slot` on a `screen`-sized root: the
/// 1024 × 768 rect moved with the screen's centre (the forms entry has no
/// lock letters: centre-relative).
///
/// **OURS**: on a screen too short for it (a large interface size), the
/// client leaves the stack's top rows above the screen; Eden keeps windows
/// in view, which clamped each to the top on its own and laid them over
/// one another. The whole stack moves down together instead, so the rows
/// keep their spacing.
#[must_use]
pub fn default_rect(slot: usize, screen: [Unit; 2]) -> Rect {
    let y = PANEL_Y.get(slot).copied().unwrap_or(PANEL_Y[PANELS - 1]);
    let centre = (screen[1] - REFERENCE[1]) * 0.5;
    let down = (-(PANEL_Y[0] + centre)).max(0.0);
    Rect::new(
        PANEL_X + (screen[0] - REFERENCE[0]) * 0.5,
        y + centre + down,
        PANEL_SIZE[0],
        PANEL_SIZE[1],
    )
}

/// What one panel shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CommanderView {
    /// The bound agent.
    pub agent: u32,
    /// The hero's ordinal, 0-based.
    pub ordinal: u32,
    /// The profession tag.
    pub tag: Option<StringKey>,
    /// The name.
    pub name: StringKey,
    /// The hero's behaviour mode, as the server last said (`None`: unknown).
    pub mode: Option<u32>,
    /// A priority target is set.
    pub locked: bool,
    /// The health bar.
    pub health: StatView,
    /// The energy bar.
    pub energy: StatView,
    /// The map: the skill bar's style (an outpost adds the
    /// picker).
    pub map: MapKind,
}

/// What a click on a panel asks for. Nothing changes until the server says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommanderAction {
    /// Set the AI mode `(agent, mode)`: `CtoS 21`.
    AiMode {
        /// The hero's agent.
        agent: u32,
        /// The mode.
        mode: u32,
    },
    /// The target lock button's click: `CtoS 22` with `0` when locked, else
    /// the player's selection.
    Lock {
        /// The hero's agent.
        agent: u32,
        /// It was locked (the send clears).
        locked: bool,
    },
    /// The close box: the panel hides.
    Closed {
        /// The hero's agent.
        agent: u32,
    },
}

/// The panel: the dialog's chrome and its own title.
#[derive(Debug)]
pub struct CommanderFrame {
    window: Window,
    ordinal: u32,
    tag: Option<TextSlot>,
    name: TextSlot,
    /// Joined to a panel over it and under it ([`CommanderPanel::snap`]).
    joined: [bool; 2],
}

impl Control for CommanderFrame {
    fn kind(&self) -> &'static str {
        "agent_commander"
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

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        if self.joined == [false; 2] {
            self.window.draw(view, out, res);
        } else {
            // Joined: a panel under another keeps its own caption art (the
            // top cap and its rounded corners); the one over it ends its
            // body where that cap starts, with no bottom border, so the
            // join reads as two client frames touching, not a cut.
            let skin = self.window.skin_extent(view.rect);
            let top = skin.y;
            let bottom = if self.joined[1] {
                view.rect.bottom()
            } else {
                skin.bottom()
            };
            let cut = Rect::new(skin.x, top, skin.w, (bottom - top).max(0.0));
            // Joined under: the body runs on past the cut, so its rounded
            // bottom border falls outside it.
            let run = if self.joined[1] { JOIN_RUN } else { 0.0 };
            let long = FrameView {
                rect: Rect {
                    h: view.rect.h + run,
                    ..view.rect
                },
                ..*view
            };
            out.with_clip(view.scale.to_device(cut), |out| {
                self.window.draw(&long, out, res);
            });
        }
        let Some((rect, title_style)) = Chrome::new(view.rect, PANEL_STYLE, [0; 4]).title else {
            return;
        };
        let mut rich = RichText::from_text(&format!("{}. ", self.ordinal.saturating_add(1)));
        let mut generation = 0u32;
        let parts = self.tag.iter().chain(std::iter::once(&self.name));
        for (i, slot) in parts.enumerate() {
            let Some((text, g)) = shown(slot, res.strings()) else {
                continue;
            };
            if i > 0 && self.tag.is_some() {
                rich.runs.extend(RichText::from_text(" ").runs);
            }
            rich.runs.extend(text.rich().runs.iter().cloned());
            // Each is monotonic, so the sum is.
            generation = generation.wrapping_add(g);
        }
        let req = TextRequest {
            text: &rich,
            rect,
            style: title_style,
            extra_effects: effect::SOFT_SHADOW,
            colour: Some(TITLE_COLOUR),
            flags: LayoutFlags(LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP),
            hovered_anchor: None,
            slots: &[],
            frame: view.id,
            generation,
        };
        text::frame_layer_text(out, res, &req, view);
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        self.window.event(view, ev)
    }
}

/// A 32 × 32 image-list button: a press released over it is
/// [`Notify::Activated`].
#[derive(Debug)]
pub(super) struct CellButton {
    pub(super) art: u32,
    pub(super) sheet: [u32; 2],
    pub(super) cell: u32,
    pub(super) enabled: bool,
    pub(super) held: bool,
}

impl CellButton {
    /// The cell and, under the mouse, the highlight: each 32 × 32 centred
    /// in the frame (module docs).
    pub(super) fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let f = view.rect;
        let half = BUTTON_IMAGE * 0.5;
        let r = Rect::new(
            f.x + f.w * 0.5 - half,
            f.y + f.h * 0.5 - half,
            BUTTON_IMAGE,
            BUTTON_IMAGE,
        );
        self.draw_in(view, out, res, r);
    }

    /// The cell and, under the mouse, the highlight, each stretched over `r`.
    pub(super) fn draw_in(
        &self,
        view: &FrameView<'_>,
        out: &mut DrawList,
        res: &mut Resources,
        r: Rect,
    ) {
        let cell = ImageCell {
            index: self.cell,
            cell: CELL,
            sheet: self.sheet,
        };
        skin::image(
            out,
            res,
            self.art,
            Some(cell),
            r,
            view.scale,
            WHITE,
            Blend::Alpha,
        );
        if view.hovered {
            skin::image(
                out,
                res,
                HIGHLIGHT_ART,
                None,
                r,
                view.scale,
                WHITE,
                Blend::Mod2x,
            );
        }
    }

    pub(super) fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        match ev {
            FrameEvent::Press(_) if self.enabled => {
                self.held = true;
                None
            }
            FrameEvent::Release { inside } if self.held => {
                self.held = false;
                (inside && self.enabled).then_some(Notify::Activated(view.id))
            }
            _ => None,
        }
    }
}

/// One AI mode's button.
#[derive(Debug)]
pub struct AiModeButton {
    button: CellButton,
    mode: u32,
}

impl Control for AiModeButton {
    fn kind(&self) -> &'static str {
        "ai_mode_button"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        self.button.draw(view, out, res);
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        self.button.event(view, ev)
    }
}

/// The target lock button.
#[derive(Debug)]
pub struct LockButton {
    button: CellButton,
}

impl Control for LockButton {
    fn kind(&self) -> &'static str {
        "target_lock_button"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        self.button.draw(view, out, res);
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        self.button.event(view, ev)
    }
}

/// The hero's head scene and the border box over it. **No background**: the
/// panel's body shows behind the head.
#[derive(Debug)]
pub struct CommanderDoll {
    /// The scene the composition root loads the agent into.
    pub doll: ViewportId,
}

impl Control for CommanderDoll {
    fn kind(&self) -> &'static str {
        "agent_doll"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        out.push_viewport(self.doll, view.scale.to_device(view.rect));
        skin::nine_slice(
            out,
            res,
            DOLL_BOX_ART,
            view.rect,
            view.scale,
            WHITE,
            Blend::Alpha,
        );
    }
}

/// One open panel.
#[derive(Debug)]
pub struct CommanderPanel {
    /// The dialog.
    pub window: FrameId,
    modes: [FrameId; 3],
    lock: FrameId,
    health: FrameId,
    energy: FrameId,
    doll: FrameId,
    /// The hero's skill bar.
    bar: SkillBarUi,
    /// The effects on the hero, over the frame.
    effects: FrameId,
    /// The buffs the hero maintains, between the frame and the effects.
    upkeep: UpkeepUi,
    slot: usize,
    agent: u32,
    locked: bool,
}

impl CommanderPanel {
    /// **OURS** (an Eden option): `on` puts the panel in the panels' snap
    /// group (`tree::snap`: dragged near another panel's top or bottom it
    /// snaps flush; flush ones join into one frame and move as a stack),
    /// off takes it out. Each frame, so the join follows every move.
    pub fn snap(&self, tree: &mut Tree, on: bool) {
        tree.set_snap_group(self.window, on.then_some(SNAP_GROUP));
        self.rejoin(tree);
    }

    /// The joins over and under the panel read again from where the panels
    /// are ([`Self::snap`] without the switch).
    pub fn rejoin(&self, tree: &mut Tree) {
        let joined = tree.snap_joins(self.window);
        if let Some(f) = tree.control_mut::<CommanderFrame>(self.window) {
            f.joined = joined;
        }
    }

    /// The panel's joins over and under it ([`Self::snap`]).
    pub fn joined(&self, tree: &mut Tree) -> [bool; 2] {
        tree.control_mut::<CommanderFrame>(self.window)
            .map_or([false; 2], |f| f.joined)
    }

    /// The pin of [`PANEL_STYLE`] is shown only while the dialog pinning
    /// option is on.
    pub fn show_pin(&self, tree: &mut Tree, shown: bool) {
        if let Some(f) = tree.control_mut::<CommanderFrame>(self.window) {
            f.window.show_pin(shown);
        }
    }

    /// Whether the panel shows its pin ([`Self::show_pin`]).
    pub fn pin_shown(&self, tree: &mut Tree) -> bool {
        tree.control_mut::<CommanderFrame>(self.window)
            .is_some_and(|f| f.window.style() & super::widgets::window_frame::style::PIN != 0)
    }

    /// Opens slot `slot`'s panel at its default rect for `view`. A caller
    /// restoring a remembered place calls `Tree::set_rect` before the first
    /// draw.
    pub fn open(tree: &mut Tree, slot: usize, view: &CommanderView) -> Self {
        let window = Self::open_frame(tree, slot, view);
        let zero = Rect::default();
        let (modes, lock) = Self::open_buttons(tree, window);
        let doll = tree.add(
            window,
            FrameSpec::new(
                zero,
                Box::new(CommanderDoll {
                    doll: panel_doll(slot),
                }),
            ),
        );
        let effects = tree.add(
            window,
            FrameSpec::new(zero, Box::new(super::effects::EffectListFrame::default())),
        );
        let bar = SkillBarUi::open(
            tree,
            window,
            zero,
            BarKind::Hero,
            view.map,
            AgentId(view.agent),
        );
        let health = tree.add(
            window,
            FrameSpec::new(zero, Box::new(StatGlobe::framed(Stat::Health))),
        );
        let energy = tree.add(
            window,
            FrameSpec::new(zero, Box::new(StatGlobe::framed(Stat::Energy))),
        );
        for id in [doll, health, energy] {
            tree.set_mouse_enabled(id, false);
        }
        let upkeep = UpkeepUi::open_nested(tree, window, UPKEEP_ICON, SkillData::default());
        let mut out = Self {
            window,
            modes,
            lock,
            health,
            energy,
            doll,
            bar,
            effects,
            upkeep,
            slot,
            agent: view.agent,
            locked: view.locked,
        };
        out.update(tree, view);
        out.layout(tree);
        out
    }

    /// The panel's window frame for slot `slot`, at its default rect, with
    /// its identity and its placed-window anchor.
    fn open_frame(tree: &mut Tree, slot: usize, view: &CommanderView) -> FrameId {
        let root = tree.root();
        let screen = tree.rect(root).map_or(REFERENCE, |r| [r.w, r.h]);
        let mut spec = FrameSpec::new(
            default_rect(slot, screen),
            Box::new(CommanderFrame {
                window: Window::new(RichText::default(), TextSource::None, PANEL_STYLE, [0; 4]),
                ordinal: view.ordinal,
                tag: view.tag.map(TextSlot::new),
                name: TextSlot::new(view.name),
                joined: [false; 2],
            }),
        );
        spec.nonclient = Some(Nonclient::new(
            Rect::new(0.0, 0.0, 0.0, client_border(PANEL_STYLE)[1]),
            super::window_styles::WindowKind::Style(PANEL_STYLE),
            PANEL_SIZE,
        ));
        let window = tree.add(root, spec);
        let code = u32::try_from(slot).map_or(CODE_BASE, |s| CODE_BASE.saturating_add(s));
        tree.set_identity(window, Some(code), NAMES.get(slot).copied());
        // Centre-relative placed windows, re-resolved on a resize.
        if let Some(&pref) = PREF_WINDOWS.get(slot) {
            tree.anchor_window(window, super::layout::WindowKey(pref), 0);
        }
        window
    }

    /// The three AI-mode buttons and the lock button under `window`.
    fn open_buttons(tree: &mut Tree, window: FrameId) -> ([FrameId; 3], FrameId) {
        let zero = Rect::default();
        let modes = [0_u32, 1, 2].map(|mode| {
            tree.add(
                window,
                FrameSpec::new(
                    zero,
                    Box::new(AiModeButton {
                        button: CellButton {
                            art: AI_MODE_ART,
                            sheet: AI_SHEET,
                            cell: mode.saturating_mul(2),
                            enabled: true,
                            held: false,
                        },
                        mode,
                    }),
                ),
            )
        });
        let lock = tree.add(
            window,
            FrameSpec::new(
                zero,
                Box::new(LockButton {
                    button: CellButton {
                        art: LOCK_ART,
                        sheet: LOCK_SHEET,
                        cell: lock_cell::NORMAL,
                        enabled: true,
                        held: false,
                    },
                }),
            ),
        );
        (modes, lock)
    }

    /// The bound agent.
    #[must_use]
    pub const fn agent(&self) -> u32 {
        self.agent
    }

    /// Re-projects `view`.
    pub fn update(&mut self, tree: &mut Tree, view: &CommanderView) {
        self.agent = view.agent;
        self.locked = view.locked;
        if let Some(f) = tree.control_mut::<CommanderFrame>(self.window) {
            f.ordinal = view.ordinal;
            match (&mut f.tag, view.tag) {
                (Some(slot), Some(key)) if slot.key() == key => {}
                (slot, key) => *slot = key.map(TextSlot::new),
            }
            if f.name.key() != view.name {
                f.name.set_key(view.name);
            }
        }
        for &id in &self.modes {
            if let Some(b) = tree.control_mut::<AiModeButton>(id) {
                let selected = u32::from(view.mode == Some(b.mode));
                b.button.cell = b.mode.saturating_mul(2).saturating_add(selected);
            }
        }
        if let Some(b) = tree.control_mut::<LockButton>(self.lock) {
            b.button.cell = if view.locked {
                lock_cell::LOCKED
            } else {
                lock_cell::NORMAL
            };
        }
        for (id, stat) in [(self.health, view.health), (self.energy, view.energy)] {
            if let Some(b) = tree.control_mut::<StatGlobe>(id) {
                b.set_view(stat);
            }
        }
        // The bar's style follows the map it was made for: a new map makes a
        // new bar.
        if self.bar.map() != view.map {
            let rect = tree.rect(self.bar.bar).unwrap_or_default();
            let old = std::mem::replace(
                &mut self.bar,
                SkillBarUi::open(
                    tree,
                    self.window,
                    rect,
                    BarKind::Hero,
                    view.map,
                    AgentId(view.agent),
                ),
            );
            old.close(tree);
        }
        self.bar.agent = AgentId(view.agent);
    }

    /// The doll's scene (the composition root loads the agent's head into it).
    #[must_use]
    pub fn doll(&self) -> ViewportId {
        panel_doll(self.slot)
    }

    /// The AI mode button for `mode` (0 fight, 1 guard, 2 avoid).
    #[must_use]
    pub fn mode_button(&self, mode: usize) -> Option<FrameId> {
        self.modes.get(mode).copied()
    }

    /// The hero's skill bar, for the host to sync.
    pub fn bar_mut(&mut self) -> &mut SkillBarUi {
        &mut self.bar
    }

    /// Places the panel's parts (module docs).
    pub fn layout(&mut self, tree: &mut Tree) {
        let Some(frame) = tree.rect(self.window) else {
            return;
        };
        let [left, top, right, bottom] = client_border(PANEL_STYLE);
        let w = (frame.w - left - right).max(0.0);
        let h = (frame.h - top - bottom).max(0.0);
        // The bottom strip: the lock at the bottom-left, the skill bar across
        // the rest.
        let strip = LOCK_SIDE.min(h);
        tree.set_rect(
            self.lock,
            Rect::new(left, top + h - strip, LOCK_SIDE, strip),
        );
        tree.set_rect(
            self.bar.bar,
            Rect::new(
                left + LOCK_SIDE,
                top + h - strip,
                (w - LOCK_SIDE).max(0.0),
                strip,
            ),
        );
        self.bar.relayout(tree);
        // The row above it, trimmed 3 at its bottom and left: the doll a square
        // of its height at the left; then 2 off the top and bottom.
        let row_x = left + STRIP_GAP;
        let row_h = (h - strip - STRIP_GAP).max(0.0);
        tree.set_rect(self.doll, Rect::new(row_x, top, row_h, row_h));
        let area_y = top + BARS_TOP;
        let area_h = (row_h - 2.0 * BARS_TOP).max(0.0);
        // The mode buttons, squares of the area less 4: the last at the right
        // edge, the others left of it.
        let side = (area_h - MODE_SHRINK).max(0.0);
        let right_edge = left + w;
        for (i, &id) in self.modes.iter().enumerate().rev() {
            let k = Unit::from(u8::try_from(self.modes.len().saturating_sub(i)).unwrap_or(u8::MAX));
            tree.set_rect(
                id,
                Rect::new(
                    right_edge - k * side,
                    area_y + (area_h - side) * 0.5,
                    side,
                    side,
                ),
            );
        }
        // The bars between, 4 in from the flag, 2 off the buttons: health
        // over energy, half the area each.
        let modes_w = side * Unit::from(u8::try_from(self.modes.len()).unwrap_or(u8::MAX));
        let x = row_x + row_h + BARS_LEFT;
        let bars_w = (right_edge - modes_w - BARS_RIGHT - x).max(0.0);
        let half = area_h * 0.5;
        tree.set_rect(self.health, Rect::new(x, area_y, bars_w, half));
        tree.set_rect(self.energy, Rect::new(x, area_y + half, bars_w, half));
        // The effect rows: the maintained buffs (icons the bar's height, at
        // most 26) at their native size 9 over the frame, the effects (the bar's
        // height) 3 over them, both at the frame's left.
        let upkeep_icon = strip.min(UPKEEP_ICON);
        self.upkeep.set_icon_size(tree, upkeep_icon);
        let [uw, uh] = super::effects::row_size(self.upkeep.len(tree), frame.w, upkeep_icon);
        let upkeep_y = -UPKEEP_GAP - uh;
        tree.set_rect(self.upkeep.frame, Rect::new(0.0, upkeep_y, uw, uh));
        self.upkeep.relayout(tree);
        let icons = tree
            .control_mut::<super::effects::EffectListFrame>(self.effects)
            .map_or(0, |f| f.len());
        let [ew, eh] = super::effects::row_size(icons, frame.w, strip);
        tree.set_rect(
            self.effects,
            Rect::new(0.0, upkeep_y - EFFECTS_GAP - eh, ew, eh),
        );
    }

    /// The buffs the hero maintains from the source store, drawn from
    /// `skills`; the rows are laid out again.
    pub fn set_upkeep(&mut self, tree: &mut Tree, store: &BuffStore, skills: Option<SkillData>) {
        if let Some(skills) = skills {
            self.upkeep.set_skills(tree, skills);
        }
        self.upkeep
            .sync(tree, Some(eden_client::buffs::AgentId(self.agent)), store);
        self.layout(tree);
    }

    /// The upkeep row.
    #[must_use]
    pub const fn upkeep_row(&self) -> &UpkeepUi {
        &self.upkeep
    }

    /// The effects on the hero, from its list; the row is laid out again for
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
    pub fn action(&self, notify: Notify) -> Option<CommanderAction> {
        let agent = self.agent;
        match notify {
            Notify::Activated(id) => {
                if id == self.lock {
                    return Some(CommanderAction::Lock {
                        agent,
                        locked: self.locked,
                    });
                }
                let mode = self.modes.iter().position(|&m| m == id)?;
                let mode = u32::try_from(mode).ok().filter(|&m| m < AI_MODES)?;
                Some(CommanderAction::AiMode { agent, mode })
            }
            Notify::CloseClicked(id) if id == self.window => {
                Some(CommanderAction::Closed { agent })
            }
            _ => None,
        }
    }

    /// A press on the hero's skill bar: the hero and the slot.
    pub fn skill_pressed(&self, notify: Notify) -> Option<(u32, u8)> {
        Some((self.agent, self.bar.pressed(notify)?))
    }

    /// Removes the panel.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.window);
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "test fixtures")]

    use super::*;
    use crate::game::test_support::unit_tree as tree;

    fn view(map: MapKind) -> CommanderView {
        CommanderView {
            agent: 14,
            ordinal: 0,
            tag: None,
            name: StringKey::Id(0),
            mode: Some(1),
            locked: false,
            health: StatView::unavailable(),
            energy: StatView::unavailable(),
            map,
        }
    }

    /// The default stack keeps its spacing on a short screen (1280 × 800
    /// at the largest interface size, 369 units high): the first row at the
    /// top, the next 130 below, none over another; at 1024 × 768 the
    /// client's rows as they are. **Fails if** the rows are placed apart
    /// and each clamped on its own (rows 0 and 1 then overlap).
    #[test]
    fn the_default_stack_keeps_its_spacing_on_a_short_screen() {
        let short = [590.8, 369.2];
        let rows: Vec<Rect> = (0..3).map(|s| default_rect(s, short)).collect();
        assert!(rows[0].y.abs() < 1e-3, "{rows:?}");
        for pair in rows.windows(2) {
            assert!(pair[1].y >= pair[0].bottom(), "{rows:?}");
        }
        assert!(rows[2].bottom() <= short[1], "the stack fits");
        let reference = (0..3).map(|s| default_rect(s, REFERENCE).y);
        assert!(reference.eq([90.0, 220.0, 350.0]));
    }

    /// The panel has its doll at the left of the bars' row, a square of the
    /// row, and the hero's bar right of the lock; a new map makes a new bar for
    /// the same agent.
    #[test]
    fn the_panel_has_its_doll_and_the_heros_bar() {
        let mut tree = tree();
        let mut panel = CommanderPanel::open(&mut tree, 2, &view(MapKind::Outpost));
        assert_eq!(panel.doll(), ViewportId(PANEL_DOLLS.0 + 2));
        let doll = tree.rect(panel.doll).unwrap();
        assert!(doll.w > 0.0 && (doll.w - doll.h).abs() < 1e-3, "{doll:?}");
        let lock = tree.rect(panel.lock).unwrap();
        let bar = tree.rect(panel.bar.bar).unwrap();
        assert!((bar.x - (lock.x + LOCK_SIDE)).abs() < 1e-3 && (bar.y - lock.y).abs() < 1e-3);
        assert_eq!(panel.bar_mut().agent, AgentId(14));
        let old = panel.bar.bar;
        panel.update(&mut tree, &view(MapKind::Explorable));
        assert_ne!(panel.bar.bar, old);
        let slot = panel.bar.slots[3];
        assert_eq!(panel.skill_pressed(Notify::Activated(slot)), Some((14, 3)));
        assert_eq!(panel.skill_pressed(Notify::Activated(panel.lock)), None);
        assert_eq!(panel.bar.map(), MapKind::Explorable);
        assert!(tree.rect(old).is_none());
    }

    /// The effect rows: the maintained buffs (icons the bar's height capped
    /// at 26) 9 over the frame, the effects on the hero (icons the bar's height) 3
    /// over them; both at the left, empty with no size; the upkeep row takes the
    /// pointer over the window. The hero's morale icon has a place in the
    /// effects row. Fails with no cap on the upkeep icons, the effects at 26, or
    /// the morale left out of `sync_list`.
    #[test]
    fn the_effect_rows_sit_over_the_frame() {
        use eden_client::buffs::{BuffEvent, BuffId, SkillId};
        use eden_client::effects::{BuffStore as Effects, BuffUpdate, EffectList};
        use eden_client::skillbar::{SkillRow, SkillRows};
        struct NoRows;
        impl SkillRows for NoRows {
            fn row(&self, _: SkillId) -> Option<SkillRow> {
                None
            }
            fn icon_file(&self, _: SkillId, _: bool, _: bool) -> Option<u32> {
                None
            }
        }
        let mut tree = tree();
        let mut panel = CommanderPanel::open(&mut tree, 0, &view(MapKind::Outpost));
        let upkeep = panel.upkeep_row().frame;
        assert_eq!(tree.rect(upkeep).unwrap().h, 0.0, "empty: no size");
        assert_eq!(tree.rect(panel.effects_row()).unwrap().h, 0.0);
        let bar_h = tree.rect(panel.bar.bar).unwrap().h;
        assert_eq!(bar_h, LOCK_SIDE);

        let mut store = BuffStore::new();
        for buff in [1, 2] {
            let _ = store.apply(BuffEvent::SourceAdd {
                target: eden_client::buffs::AgentId(1),
                agent: eden_client::buffs::AgentId(14),
                skill: SkillId(5),
                value: 0,
                buff_id: BuffId(buff),
            });
        }
        panel.set_upkeep(&mut tree, &store, None);
        let u = tree.rect(upkeep).unwrap();
        assert_eq!([u.x, u.y, u.w, u.h], [0.0, -9.0 - 26.0, 2.0 * 26.0, 26.0]);

        let mut effects = Effects::default();
        let _ = effects.apply(
            BuffUpdate::TargetAddTimed {
                agent: eden_client::buffs::AgentId(14),
                skill: SkillId(10),
                level: 0,
                buff_id: 9,
                duration: 30.0,
            },
            0,
        );
        let mut list = EffectList::default();
        list.set_agent(Some(eden_client::buffs::AgentId(14)), &effects, &NoRows, 0);
        panel.set_effects(&mut tree, &list, &NoRows);
        let e = tree.rect(panel.effects_row()).unwrap();
        assert_eq!([e.x, e.y, e.w, e.h], [0.0, u.y - 3.0 - bar_h, bar_h, bar_h]);
        list.morale = Some(85);
        panel.set_effects(&mut tree, &list, &NoRows);
        let e = tree.rect(panel.effects_row()).unwrap();
        assert_eq!([e.w, e.h], [2.0 * bar_h, bar_h], "the hero's morale");

        let icon = panel.upkeep_row().icon_rect(&mut tree, 0).unwrap();
        tree.input(crate::game::GameInput::PointerMoved([
            icon.x + icon.w * 0.5,
            icon.y + icon.h * 0.5,
        ]));
        assert_eq!(tree.hovered(), Some(upkeep), "the upkeep row is hovered");
    }

    /// The doll has no background of its own: with no art loaded it adds no
    /// quad, only its viewport. Fails with the posse's solid back.
    #[test]
    fn the_commander_doll_has_no_background() {
        let tree = tree();
        let doll = CommanderDoll {
            doll: ViewportId(PANEL_DOLLS.0),
        };
        let mut res = crate::game::test_support::resources();
        let mut out = DrawList::new(crate::game::DeviceRect {
            x: 0.0,
            y: 0.0,
            w: 1280.0,
            h: 800.0,
        });
        let view = FrameView::new(FrameId(1), Rect::new(10.0, 10.0, 40.0, 40.0), tree.scale());
        doll.draw(&view, &mut out, &mut res);
        assert!(out.draws().is_empty(), "{} draws", out.draws().len());
    }
}
