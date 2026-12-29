//! A HUD bar showing one slot per visual state, for the headless UI shot
//! (`EDEN_UI_WORLD_SHOT`) and its picture tests: ready, recharging, pending,
//! charging, inaccessible, requirements failed, empty, elite — and the skill
//! tip over slot 0.
//!
//! Two sources, one path. [`SkillbarDemo::open`] uses invented rows over the
//! client's empty-skill art ([`slot::art::EMPTY`]) and an authored tip: no
//! client data. [`SkillbarDemo::open_real`] puts the first table ids of the
//! user's own game executable ([`SkillData`], read at runtime) on
//! the same slots, so the icons, names and costs are the client's. Either way
//! the states come from the real `eden_client::skillbar` state machine fed
//! synthetic messages.

use eden_client::skill::{DescribeContext, SkillData};
use eden_client::skillbar::press::BarKind;
use eden_client::skillbar::state::ApplyContext;
use eden_client::skillbar::view::{StipulationInputs, weapon_bit};
use eden_client::skillbar::{
    HotKeyState, MapKind, SkillId, SkillRow, SkillRows, SkillbarEvent, UiEvent,
    slot_tip_description,
};
use eden_client::ui_art::RichText;
use eden_client::ui_strings::StringKey;
use eden_client::world::AgentId;

use super::super::mobile_hud::thumbs::ClusterForm;
use super::super::strings::TextSlot;
use super::super::text::LabelText;
use super::super::tree::{Tree, input::GameInput};
use super::super::widgets::skill_tooltip::{SkillTip, SkillTipLayer, stats_for};
use super::super::{DrawList, Resources};
use super::{BarSync, SkillBarUi, hud_default_rect, slot};

/// The demo bar's agent (a hero's id range: not the player, so `228` marks
/// pending as the server would).
const AGENT: AgentId = AgentId(7);
/// The demo clock.
const NOW: u32 = 10_000;
/// The invented skill ids, one per slot (0 = empty).
const SKILLS: [u32; 8] = [1, 2, 3, 4, 5, 6, 0, 8];
/// The real page: the table's first ids, slot 6 empty.
const REAL_SKILLS: [u32; 8] = [1, 2, 3, 4, 5, 6, 0, 7];
/// Which slot shows which state.
mod at {
    /// Re-seated to 4 s of a 10 s recharge.
    pub(super) const RECHARGE: usize = 1;
    /// Pending.
    pub(super) const PENDING: usize = 2;
    /// Half its adrenaline (shown only for an adrenal skill).
    pub(super) const CHARGE: usize = 3;
    /// Inaccessible here.
    pub(super) const INACCESSIBLE: usize = 4;
}
/// The recharge re-seat: total, remaining seconds.
const RECHARGE: (u32, f32) = (10, 4.0);
/// The adrenaline set on the charging slot.
const CHARGE: u32 = 50;
/// The invented tip's energy.
const ENERGY: u32 = 5;

/// Invented rows: every icon the empty-skill art; id 4 adrenal, id 6 needs a
/// dagger, id 8 elite.
#[derive(Debug)]
struct Rows;

impl SkillRows for Rows {
    fn row(&self, skill: SkillId) -> Option<SkillRow> {
        /// An activation the tip shows as a mixed number.
        const ACTIVATION: f32 = 0.75;
        /// The demo's adrenaline cost: four strikes.
        const ADRENALINE: u16 = 100;
        /// The elite flag.
        const ELITE: u32 = 4;
        /// A nominal recharge, seconds.
        const RECHARGE_S: u32 = 8;
        let base = SkillRow {
            kind: eden_client::skill::SkillType::SPELL.0,
            target: 0,
            icon: slot::art::EMPTY,
            recharge: RECHARGE_S,
            activation: ACTIVATION,
            ..SkillRow::default()
        };
        match skill.0 {
            0 => None,
            4 => Some(SkillRow {
                adrenaline: ADRENALINE,
                ..base
            }),
            6 => Some(SkillRow {
                weapon_req: weapon_bit::DAGGER,
                ..base
            }),
            8 => Some(SkillRow {
                flags: ELITE,
                ..base
            }),
            _ => Some(base),
        }
    }

    fn icon_file(&self, skill: SkillId, _hd_ui: bool, _tame_content: bool) -> Option<u32> {
        self.row(skill).map(|r| r.icon)
    }
}

/// The demo: the bar, its state, its table and the tip.
pub struct SkillbarDemo {
    /// The bar's frames.
    pub ui: SkillBarUi,
    state: HotKeyState,
    rows: Box<dyn SkillRows>,
    skills: [u32; 8],
    tip: SkillTip,
    tips: SkillTipLayer,
}

impl std::fmt::Debug for SkillbarDemo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SkillbarDemo")
            .field("ui", &self.ui)
            .field("skills", &self.skills)
            .finish_non_exhaustive()
    }
}

impl SkillbarDemo {
    /// The invented bar (no client data) at the HUD's default place.
    pub fn open(tree: &mut Tree) -> Self {
        let tip = SkillTip {
            name: LabelText::from(RichText::plain("Demo Skill")),
            body: Some(LabelText::from(RichText::plain(
                "An invented skill over the client's empty-skill art. Every state on the bar comes from the client state machine.",
            ))),
            stats: Rows
                .row(SkillId(SKILLS[0]))
                .map_or_default(|r| stats_for(&r, ENERGY)),
        };
        Self::build(tree, Box::new(Rows), SKILLS, tip, None)
    }

    /// The same states over the table's first ids: the client's icons,
    /// names and costs, and the tip's body the client's description
    /// (`StringKey::Description`, resolved by the scene's `StringService`
    /// once it has the same tables, `set_skills`). The demo agent has no
    /// attributes and no titles, so the slot's mode-0 rank is 0.
    ///
    /// `cluster`: in the mobile interface's action cluster.
    pub fn open_real(tree: &mut Tree, data: SkillData, cluster: Option<ClusterForm>) -> Self {
        let first = SkillId(REAL_SKILLS[0]);
        let row = data.row(first).unwrap_or_default();
        // The demo has no prefs: the account default of pref `0x32`
        // ("Show concise skill descriptions", on).
        let ctx = DescribeContext {
            concise_pref: true,
            costume_mission: false,
        };
        let body = slot_tip_description(&data, first, |_| 0, |_| 0, ctx)
            .map(|key| LabelText::Client(TextSlot::new(StringKey::Description(key))));
        let tip = SkillTip {
            name: LabelText::client(row.name),
            body,
            stats: stats_for(&row, data.energy_cost(first).unwrap_or(0)),
        };
        Self::build(tree, Box::new(data), REAL_SKILLS, tip, cluster)
    }

    /// The tip over slot 0 (tests).
    #[cfg(test)]
    pub(crate) const fn tip(&self) -> &SkillTip {
        &self.tip
    }

    fn build(
        tree: &mut Tree,
        rows: Box<dyn SkillRows>,
        skills: [u32; 8],
        tip: SkillTip,
        cluster: Option<ClusterForm>,
    ) -> Self {
        let id = |i: usize| SkillId(skills.get(i).copied().unwrap_or(0));
        let mut state = HotKeyState::new();
        let mut events = Vec::new();
        let ctx = ApplyContext {
            now_ms: NOW,
            player_agent: None,
            controlled: None,
            defer_latch: false,
        };
        let messages = [
            SkillbarEvent::HotKeys {
                agent: AGENT,
                count: 8,
                skills: skills.map(SkillId),
                copies: [0; 8],
                flag: 1,
            },
            SkillbarEvent::RechargeSet {
                agent: AGENT,
                skill: id(at::RECHARGE),
                copy: 0,
                total_seconds: RECHARGE.0,
                remaining_seconds: RECHARGE.1,
            },
            SkillbarEvent::OrderIssue {
                agent: AGENT,
                skill: id(at::PENDING),
                copy: 0,
            },
            SkillbarEvent::AdrenalineSet {
                agent: AGENT,
                skill: id(at::CHARGE),
                copy: 0,
                value: CHARGE,
            },
        ];
        for m in messages {
            // Synthetic and well-formed: none is refused.
            let _ = state.apply(m, &ctx, rows.as_ref(), &mut events);
        }
        let screen = tree.scale().screen;
        let root = tree.root();
        let at = hud_default_rect(screen);
        let ui = if let Some(form) = cluster {
            let ui = SkillBarUi::open_cluster(tree, at, MapKind::Explorable, AGENT, form);
            tree.set_hud_key(ui.bar, super::super::layout::hud::SKILL_BAR);
            ui
        } else {
            SkillBarUi::open(tree, root, at, BarKind::Hud, MapKind::Explorable, AGENT)
        };
        let mut demo = Self {
            ui,
            state,
            rows,
            skills,
            tip,
            tips: SkillTipLayer::default(),
        };
        demo.sync(tree, &events);
        demo
    }

    /// Moves the pointer over slot `hot_key` (the shot's hover).
    pub fn hover(&self, tree: &mut Tree, hot_key: usize) {
        let Some(r) = self.ui.slots.get(hot_key).and_then(|&s| tree.abs_rect(s)) else {
            return;
        };
        let k = tree.scale().px_per_unit;
        let _ = tree.input(GameInput::PointerMoved([
            (r.x + r.w / 2.0) * k,
            (r.y + r.h / 2.0) * k,
        ]));
    }

    /// The demo's state (for tests).
    #[must_use]
    pub const fn state(&self) -> &HotKeyState {
        &self.state
    }

    /// The tip over the hovered slot, after the tree's popups.
    pub fn paint_over(&mut self, tree: &Tree, out: &mut DrawList, res: &mut Resources) {
        self.ui.paint_tip(tree, &self.tip, &mut self.tips, out, res);
    }

    fn sync(&mut self, tree: &mut Tree, events: &[UiEvent]) {
        let inaccessible = SkillId(self.skills.get(at::INACCESSIBLE).copied().unwrap_or(0));
        let accessible = |s: SkillId, _: &SkillRow| s != inaccessible;
        let input = BarSync {
            state: &self.state,
            rows: self.rows.as_ref(),
            now_ms: NOW,
            map: MapKind::Explorable,
            window_open: false,
            accessible: &accessible,
            stipulation: StipulationInputs {
                controlled: true,
                weapon_bit: Some(0),
                ..StipulationInputs::default()
            },
            tame_content: false,
            hd_ui: false,
            key_badges: [None; 8],
        };
        self.ui.sync(tree, &input, events);
    }
}
