//! The skillbar: the skill bar and its eight skill slots in the retained
//! frame tree.
//!
//! ```text
//! SkillBar (bar style: BarKind::bar_style)        background art on the HUD
//! └── Slot 0..7  (code = hotkey)                  SkillSlot: icon + effects, layer order
//! ```
//!
//! The bar draws state, it holds none: [`SkillBarUi::sync`] computes each
//! slot's [`SlotModel`] from `eden_client::skillbar` and feeds the broadcasts
//! ([`UiEvent`]) the state raised; [`SkillBarUi::advance`] runs the sweeps on frame time.
//! A press on a slot comes back from the tree as `Notify::Activated(slot)`, and
//! [`SkillBarUi::pressed`] names the hotkey; what it does is
//! `eden_client::skillbar::press`'s. The tooltip is [`super::widgets::skill_tooltip`],
//! placed by the bar's edge record.
//!
//! Source: [`SkillBarUi::set_overlay`] carries GWToolbox's `SkillbarWidget` overlay
//! (`super::widgets::countdown`).

pub mod demo;
pub mod layout;
pub mod slot;
pub mod wedge;

use eden_client::skillbar::press::{BarKind, style};
use eden_client::skillbar::view::{
    EffectInputs, StipulationInputs, adrenaline_charge, adrenaline_ratio, border_cell, ready_gate,
    recharge_pair, stipulations,
};
use eden_client::skillbar::{HotKeyState, MapKind, SkillId, SkillRow, SkillRows, Slot, UiEvent};
use eden_client::world::AgentId;

use self::layout::{
    Edge, ModeType, SLOTS, edge_from_position, mode_record, slot_layout_for, slot_rects,
};
use self::slot::{SkillSlot, SlotModel};
use super::mobile_hud::thumbs::{Cluster, ClusterForm};
use super::skin;
use super::tree::{
    FrameId, Tree, control::Control, control::FrameView, input::Notify, spec::FrameSpec,
};
use super::widgets::skill_tooltip::{SkillTip, SkillTipLayer};
use super::widgets::tooltip::TipPlacement;
use super::{Blend, DrawList, Rect, Resources, Unit};

/// The bar frame's control: the mode-edge background (HUD only).
#[derive(Debug)]
pub struct SkillBarFrame {
    /// The bar style word.
    pub style: u32,
    /// The lock mode.
    pub mode: ModeType,
    /// The screen side the bar sits on.
    pub edge: Edge,
    /// The mobile interface's cluster: the points between its slots are the
    /// world's.
    pub open_between: bool,
}

/// The background's tint: drawn untinted.
const BACKGROUND_TINT: [u8; 4] = [255; 4];

impl Control for SkillBarFrame {
    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        if self.style & style::BACKGROUND == 0 {
            return;
        }
        let rec = mode_record(self.mode, self.edge);
        skin::nine_slice(
            out,
            res,
            rec.art,
            rec.background(view.rect),
            view.scale,
            BACKGROUND_TINT,
            Blend::Alpha,
        );
    }

    fn hit_test(&self, _: [Unit; 2], _: [Unit; 2]) -> bool {
        !self.open_between
    }

    /// The size query: the grid the slot layout calculation picks for
    /// `size`, `pitch · cols` by `pitch · rows`, so a resize snaps to 8 × 1,
    /// 4 × 2, 2 × 4 or 1 × 8.
    fn size_query(&self, size: [Unit; 2]) -> Option<[Unit; 2]> {
        let grid = slot_layout_for(size, self.style & style::SINGLE_ROW != 0, false);
        let n = |v: usize| u16::try_from(v).map_or(1.0, f32::from);
        Some([grid.pitch * n(grid.cols), grid.pitch * n(grid.rows)])
    }

    fn kind(&self) -> &'static str {
        "SkillBar"
    }
}

/// What [`SkillBarUi::sync`] reads besides the bar's own state.
pub struct BarSync<'a> {
    /// Every agent's bar.
    pub state: &'a HotKeyState,
    /// The skill table.
    pub rows: &'a dyn SkillRows,
    /// The millisecond clock now.
    pub now_ms: u32,
    /// The map.
    pub map: MapKind,
    /// A skills window is open: pickers darken.
    pub window_open: bool,
    /// The skill is accessible for a filled slot
    /// (`eden_client::skillbar::view::skill_is_accessible`).
    pub accessible: &'a dyn Fn(SkillId, &SkillRow) -> bool,
    /// The stipulation inputs (selected target, equipped weapon).
    pub stipulation: StipulationInputs,
    /// Whether the content is tame.
    pub tame_content: bool,
    /// Pref `HdUi` (`0x61`).
    pub hd_ui: bool,
    /// Per slot, the key badge cell of the key bound to that slot's skill use
    /// (`eden_client::keybinds::KeyBinds::badge_cell`); all `None` unless this
    /// is the controlled agent's bar.
    pub key_badges: [Option<u32>; 8],
}

impl std::fmt::Debug for BarSync<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BarSync")
            .field("now_ms", &self.now_ms)
            .field("map", &self.map)
            .finish_non_exhaustive()
    }
}

/// One bar's frames.
#[derive(Debug)]
pub struct SkillBarUi {
    /// The bar frame.
    pub bar: FrameId,
    /// The slot frames, by hotkey.
    pub slots: [FrameId; SLOTS],
    /// The bar's agent.
    pub agent: AgentId,
    kind: BarKind,
    map: MapKind,
    mode: ModeType,
    edge: Edge,
    synced: bool,
    /// The slot a skill drag hovers and would drop on.
    drop_target: Option<u8>,
    /// The bar's rect at the last [`Self::relayout`].
    laid: Option<Rect>,
    /// The mobile interface's other buttons and its slot places.
    cluster: Option<Cluster>,
}

impl SkillBarUi {
    /// The bar at `rect` (parent-relative) with eight slots, hotkey = creation
    /// parameter = child code.
    pub fn open(
        tree: &mut Tree,
        parent: FrameId,
        rect: Rect,
        kind: BarKind,
        map: MapKind,
        agent: AgentId,
    ) -> Self {
        let mode = if map == MapKind::Outpost {
            ModeType::Unlocked
        } else {
            ModeType::Locked
        };
        let frame = SkillBarFrame {
            style: kind.bar_style(map),
            mode,
            edge: Edge::Bottom,
            open_between: kind == BarKind::Mobile,
        };
        let bar = tree.add(parent, FrameSpec::new(rect, Box::new(frame)));
        tree.set_identity(bar, None, Some("SkillBar"));
        let mut slots = [FrameId(0); SLOTS];
        for (hot_key, id) in (0u8..).zip(slots.iter_mut()) {
            *id = tree.add(
                bar,
                FrameSpec::new(Rect::default(), Box::new(SkillSlot::new(hot_key))),
            );
            tree.set_identity(*id, Some(u32::from(hot_key)), None);
        }
        let mut ui = Self {
            bar,
            slots,
            agent,
            kind,
            map,
            mode,
            edge: Edge::Bottom,
            synced: false,
            drop_target: None,
            laid: None,
            cluster: None,
        };
        ui.relayout(tree);
        ui
    }

    /// The mobile interface's action cluster under the root: the player's
    /// slots and the other buttons where `form` puts them.
    pub fn open_cluster(
        tree: &mut Tree,
        rect: Rect,
        map: MapKind,
        agent: AgentId,
        form: ClusterForm,
    ) -> Self {
        let root = tree.root();
        let mut ui = Self::open(tree, root, rect, BarKind::Mobile, map, agent);
        ui.cluster = Some(Cluster::open(tree, ui.bar, form));
        ui.relayout(tree);
        ui
    }

    /// The action cluster's other buttons ([`Self::open_cluster`]).
    pub const fn cluster(&self) -> Option<&Cluster> {
        self.cluster.as_ref()
    }

    /// The layout when the bar's rect changed since the last layout (customize
    /// mode's resize or move): [`Self::relayout`].
    pub fn follow(&mut self, tree: &mut Tree) {
        if tree.rect(self.bar) != self.laid {
            self.relayout(tree);
        }
    }

    /// The grid from the bar's size, the slots packed, the edge from where the
    /// bar sits.
    pub fn relayout(&mut self, tree: &mut Tree) {
        let Some(bar) = tree.rect(self.bar) else {
            return;
        };
        self.laid = Some(bar);
        if let Some(cluster) = self.cluster.as_ref() {
            cluster.layout(tree, [bar.w, bar.h], &self.slots);
        } else {
            let single = self.kind.bar_style(self.map) & style::SINGLE_ROW != 0;
            let grid = slot_layout_for([bar.w, bar.h], single, false);
            let local = Rect::new(0.0, 0.0, bar.w, bar.h);
            for (id, r) in self.slots.iter().zip(slot_rects(local, &grid)) {
                tree.set_rect(*id, r);
            }
        }
        let parent = tree
            .parent(self.bar)
            .and_then(|p| tree.rect(p))
            .map_or([0.0, 0.0], |p| [p.w, p.h]);
        // When the edge changed the slots re-place their tips.
        self.edge = edge_from_position(bar, parent);
        if let Some(frame) = tree.control_mut::<SkillBarFrame>(self.bar) {
            frame.edge = self.edge;
        }
    }

    /// The bar's edge.
    pub const fn edge(&self) -> Edge {
        self.edge
    }

    /// The hotkey of the slot a notify activated (a press: fire on down).
    pub fn pressed(&self, notify: Notify) -> Option<u8> {
        let Notify::Activated(frame) = notify else {
            return None;
        };
        self.slots
            .iter()
            .position(|&s| s == frame)
            .and_then(|i| u8::try_from(i).ok())
    }

    /// The map the bar was created for (its style follows it).
    #[must_use]
    pub const fn map(&self) -> MapKind {
        self.map
    }

    /// The slot whose rect holds `point` (absolute units): a drag's drop
    /// target, which the hover does not follow while a button is held.
    #[must_use]
    pub fn slot_at(&self, tree: &Tree, point: [Unit; 2]) -> Option<u8> {
        (0u8..)
            .zip(self.slots.iter())
            .find(|&(_, &id)| tree.abs_rect(id).is_some_and(|r| r.hit(point)))
            .map(|(i, _)| i)
    }

    /// The slot a skill drag hovers and would drop on shows the skill targetted
    /// frame highlight; `None` clears it.
    pub fn set_drop_target(&mut self, tree: &mut Tree, slot: Option<u8>) {
        if self.drop_target == slot {
            return;
        }
        self.drop_target = slot;
        for (i, &frame) in (0u8..).zip(self.slots.iter()) {
            if let Some(control) = tree.control_mut::<SkillSlot>(frame) {
                let mut model = *control.model();
                model.drop_target = slot == Some(i);
                control.set_model(model);
            }
        }
    }

    /// The slot under the pointer, if any.
    pub fn hovered_slot(&self, tree: &Tree) -> Option<u8> {
        let hovered = tree.hovered()?;
        self.slots
            .iter()
            .position(|&s| s == hovered)
            .and_then(|i| u8::try_from(i).ok())
    }

    /// Where a slot's tooltip goes (the bar's mode record for its edge).
    pub const fn tip_placement(&self) -> TipPlacement {
        mode_record(self.mode, self.edge).tip_placement()
    }

    /// Paints `tip` for the hovered slot, over everything (call it after the
    /// tree's popups: the tip draws above them). Nothing when
    /// no slot is hovered. The caller decides whether the slot shows a tip
    /// ([`Self::shows_tip`]) and builds it.
    pub fn paint_tip(
        &self,
        tree: &Tree,
        tip: &SkillTip,
        layer: &mut SkillTipLayer,
        out: &mut DrawList,
        res: &mut Resources,
    ) {
        let Some(owner) = self
            .hovered_slot(tree)
            .and_then(|i| self.slots.get(usize::from(i)))
        else {
            return;
        };
        let Some(rect) = tree.abs_rect(*owner) else {
            return;
        };
        let scale = *tree.scale();
        layer.paint(tip, rect, &self.tip_placement(), out, res, &scale);
    }

    /// The tip's condition: a filled slot shows a tip when its style overrides the
    /// pref, or pref `0x34` (`CheckSkillHotkeyDisableTip`) is clear.
    #[must_use]
    pub const fn shows_tip(&self, has_skill: bool, pref_disable_tips: bool) -> bool {
        let tip_override = self.kind.bar_style(self.map) & style::TIP_OVERRIDE != 0;
        has_skill && (tip_override || !pref_disable_tips)
    }

    /// Updates every slot and applies the broadcasts since the last sync: a
    /// [`UiEvent::HotKeys`] for the bar's agent (or the first sync) re-reads every slot's
    /// recharge from the state; a [`UiEvent::Recharge`] re-seats that slot's sweep with its
    /// own pair.
    pub fn sync(&mut self, tree: &mut Tree, input: &BarSync<'_>, events: &[UiEvent]) {
        let full = !self.synced
            || events
                .iter()
                .any(|e| matches!(e, UiEvent::HotKeys { agent } if *agent == self.agent));
        self.synced = true;
        let slot_style = self.kind.slot_style(input.map);
        let bar = input.state.bar(self.agent);
        for (i, &frame) in self.slots.iter().enumerate() {
            let slot = bar.and_then(|b| b.slot(i)).copied().unwrap_or_default();
            let row = (!slot.skill.is_none())
                .then(|| input.rows.row(slot.skill))
                .flatten();
            let mut model = slot_model(&slot, row.as_ref(), i, bar, slot_style, input);
            model.drop_target = self.drop_target.is_some_and(|t| usize::from(t) == i);
            let Some(control) = tree.control_mut::<SkillSlot>(frame) else {
                continue;
            };
            control.set_model(model);
            if full {
                control.set_recharge(recharge_pair(&slot, input.now_ms, row.as_ref()));
            }
            for e in events {
                if let UiEvent::Recharge {
                    agent,
                    skill,
                    copy,
                    remaining,
                    total,
                } = *e
                    && agent == self.agent
                    && (skill, copy) == slot.key()
                    && !skill.is_none()
                {
                    control.set_recharge(eden_client::skillbar::view::RechargePair {
                        remaining,
                        total,
                    });
                }
            }
        }
    }

    /// GWToolbox's overlay per slot, by hotkey ([`slot::SlotOverlay`]).
    pub fn set_overlay(&self, tree: &mut Tree, overlays: &[slot::SlotOverlay; SLOTS]) {
        for (&frame, &overlay) in self.slots.iter().zip(overlays) {
            if let Some(slot) = tree.control_mut::<SkillSlot>(frame) {
                slot.set_overlay(overlay);
            }
        }
    }

    /// Frame time for the sweeps and loops. `true` when a sweep finished
    /// (the slot's effects changed: ready may now show).
    pub fn advance(&mut self, tree: &mut Tree, dt: f32) -> bool {
        let focus = self.has_mouse(tree);
        let mut finished = false;
        for &frame in &self.slots {
            if let Some(slot) = tree.control_mut::<SkillSlot>(frame) {
                finished |= slot.advance(dt);
                slot.set_bar_focus(focus);
            }
        }
        finished
    }

    /// The mouse focus is the bar or a frame inside it (the picker hover's test).
    fn has_mouse(&self, tree: &Tree) -> bool {
        let mut at = tree.hovered();
        while let Some(f) = at {
            if f == self.bar {
                return true;
            }
            at = tree.parent(f);
        }
        false
    }

    /// Removes the bar and its slots.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.bar);
    }
}

/// One slot's model.
fn slot_model(
    slot: &Slot,
    row: Option<&SkillRow>,
    index: usize,
    bar: Option<&eden_client::skillbar::HotKeyBar>,
    slot_style: u32,
    input: &BarSync<'_>,
) -> SlotModel {
    let filled = !slot.skill.is_none();
    let stip = row
        .filter(|_| filled)
        .map(|r| stipulations(r, input.stipulation))
        .filter(eden_client::skillbar::view::Stipulations::shown);
    let charge = adrenaline_charge(slot, input.map, row);
    let hot_key = u8::try_from(index).unwrap_or(u8::MAX);
    let picker = slot_style & style::PICKER != 0;
    SlotModel {
        icon: row.filter(|_| filled).and_then(|_| {
            input
                .rows
                .icon_file(slot.skill, input.hd_ui, input.tame_content)
        }),
        border_cell: border_cell(row),
        inputs: EffectInputs {
            inaccessible: filled && row.is_some_and(|r| !(input.accessible)(slot.skill, r)),
            recharging: false,
            pending: bar.is_some_and(|b| b.is_pending(index)),
            charging: charge.is_some(),
            requirements_failed: stip.is_some_and(|s| s.failed),
            ready_gate: ready_gate(slot_style, slot, input.map),
        },
        charge_ratio: charge.map_or(0.0, |(have, need)| adrenaline_ratio(have, need)),
        stipulations: stip,
        prioritized: filled && bar.is_some_and(|b| b.prioritized() == hot_key),
        ai_disabled: filled && bar.is_some_and(|b| b.ai_disabled(hot_key)),
        darkened: picker && input.window_open,
        hover_allowed: !picker,
        drop_target: false,
        // Empty slots too: the badge follows the key, not the skill.
        key_badge: (slot_style & style::CAST != 0)
            .then(|| input.key_badges.get(index).copied().flatten())
            .flatten(),
    }
}

/// The default HUD bar rect: [`layout::HUD_DEFAULT`] centred at the bottom
/// of `screen` — HUD window row `0x72 SkillBar`, `288,712 448x56 b` at
/// 1024 × 768: **flush with the bottom edge**, centred. The background art's bottom outset (11
/// units) therefore runs past the screen's edge, as the client's does. ⚠ **Pending**: the layout
/// system's placement (HUD window row `0x72`); this stands in until the bar is placed by it.
#[must_use]
pub fn hud_default_rect(screen: [Unit; 2]) -> Rect {
    let [w, h] = layout::HUD_DEFAULT;
    Rect::new(((screen[0] - w) / 2.0).trunc(), screen[1] - h, w, h)
}

#[cfg(test)]
mod tests;
