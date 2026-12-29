//! The heroes' and the pet's pages.

use eden_client::buffs::{AgentId, BuffEvent, BuffId, BuffStore};
use eden_client::skillbar::SkillId;
use eden_client::ui_strings::StringKey;
use eden_ui::game::Tree;
use eden_ui::game::hero_panel::{CommanderPanel, CommanderView};
use eden_ui::game::party::profession_tag;

use super::{HudShot, ME, Opened, SKILLS, TARGET, caption_drag, hover, name};

/// A profession's name as a stand-in for a coded name.
/// The pet page's pet (**invented** agent).
pub(crate) const PET_AGENT: u32 = 301;

/// The hero rows page's first hero (the heroes page's first, **invented**).
pub(crate) const HERO_ROWS_AGENT: u32 = 201;

/// The pet page's doll: a moa, a charmable animal (the transmo list's
/// `moa` model file).
pub(crate) const PET_MODEL_FILE: u32 = 16_689;

/// The pet title, "Pet %num1%: %str1%".
const PET_TITLE: u32 = 0xf727;

/// The name of a pet with no pet data (the shot has no coded pet name).
const PET_NAME: u32 = 0x2c0;

/// The Fight button's tip naming the pet alone.
const PET_FIGHT_ALONE: u32 = 0xdbdf;

impl HudShot {
    /// The page's hero panels' portraits: `(viewport, agent)`.
    pub(crate) fn hero_dolls(&self) -> Vec<(eden_ui::game::ViewportId, u32)> {
        self.opened
            .iter()
            .filter_map(|w| match w {
                Opened::Hero(p) => Some((p.doll(), p.agent())),
                Opened::Pet(p) => Some((p.doll(), p.agent())),
                _ => None,
            })
            .collect()
    }

    /// The page's first hero panel, if it opened one.
    pub(crate) fn hero_panel_mut(&mut self) -> Option<&mut CommanderPanel> {
        self.opened.iter_mut().find_map(|w| match w {
            Opened::Hero(p) => Some(p),
            _ => None,
        })
    }

    /// The pet page's panel, when open.
    pub(crate) fn pet_panel_mut(&mut self) -> Option<&mut eden_ui::game::pet_panel::PetPanel> {
        self.opened.iter_mut().find_map(|w| match w {
            Opened::Pet(p) => Some(p),
            _ => None,
        })
    }

    /// Two invented heroes' command panels at their slots' defaults: a
    /// warrior on Guard at 80 %, a poisoned necromancer on Fight at 40 %
    /// (the profession names stand in for coded names).
    pub(super) fn heroes(&mut self, tree: &mut Tree) {
        use eden_client::agent_stats::AgentHealth;
        use eden_ui::game::party::bar::status::POISONED;
        use eden_ui::game::stat_globe::StatView;
        /// The invented heroes' maxima: health, energy.
        const MAX: (u32, u32) = (480, 25);
        // (agent, primary, secondary, mode, health, status).
        const HEROES: [(u32, u8, u8, u32, f32, u32); 2] =
            [(201, 1, 3, 1, 0.8, 0), (202, 4, 2, 0, 0.4, POISONED)];
        for (slot, &(agent, primary, secondary, mode, fraction, st)) in HEROES.iter().enumerate() {
            let ordinal = u32::try_from(slot).unwrap_or(0);
            let health = AgentHealth {
                cur: fraction,
                max: MAX.0,
                status: st,
                ..AgentHealth::default()
            };
            let energy = AgentHealth {
                cur: fraction,
                max: MAX.1,
                ..AgentHealth::default()
            };
            let view = CommanderView {
                agent,
                ordinal,
                tag: profession_tag(primary, secondary, 20),
                name: name(primary),
                mode: Some(mode),
                locked: slot == 1,
                health: StatView::health(Some(&health)),
                energy: StatView::energy(true, Some(&energy), false),
                map: eden_client::skillbar::MapKind::Outpost,
            };
            let mut panel = CommanderPanel::open(tree, slot, &view);
            self.seed_hero_bar(tree, &mut panel, agent, slot);
            self.opened.push(Opened::Hero(panel));
        }
        // The pointer over the first panel's "avoid" button: the highlight.
        let button = self.opened.iter().find_map(|w| match w {
            Opened::Hero(p) => p.mode_button(2),
            _ => None,
        });
        if let Some(r) = button.and_then(|b| tree.abs_rect(b)) {
            hover(tree, r);
        }
    }

    /// The player's pet panel (**invented** pet: Guard, 70% health, titled
    /// "Pet 4:" and the no-name string, drawn as [`PET_MODEL_FILE`]), the pointer over
    /// its Fight button (the highlight and its tip).
    pub(super) fn pet(&mut self, tree: &mut Tree) {
        use eden_client::agent_stats::AgentHealth;
        use eden_ui::game::pet_panel::{PetPanel, PetView};
        use eden_ui::game::stat_globe::StatView;
        let health = AgentHealth {
            cur: 0.7,
            max: 380,
            ..AgentHealth::default()
        };
        let view = PetView {
            agent: PET_AGENT,
            name: StringKey::nested_numbered(PET_TITLE, &[PET_NAME], 4).unwrap_or(name(2)),
            mode: Some(1),
            health: StatView::health(Some(&health)),
            // The hovered Fight button's tip with no target: the pet alone.
            fight_tip: StringKey::nested(PET_FIGHT_ALONE, &[PET_NAME]),
            // No target and nothing selected: Fight takes no click.
            fight_enabled: false,
        };
        let panel = PetPanel::open(tree, 0, &view);
        let fight = panel.mode_button(0);
        self.opened.push(Opened::Pet(panel));
        if let Some(r) = fight.and_then(|b| tree.abs_rect(b)) {
            hover(tree, r);
        }
    }

    /// The pet page's panel with its upkeep row: two **invented** buffs the pet
    /// maintains, on the player and on a party member; the pointer on the first
    /// upkeep icon shows its tip (the row sits over the window, outside its
    /// rect). The effects row over it is filled as on the pet page.
    pub(super) fn pet_rows(&mut self, tree: &mut Tree) {
        self.pet(tree);
        let skills = self.skills();
        let mut store = BuffStore::new();
        for (buff, (skill, target)) in (1..).zip([(SKILLS[0], ME), (SKILLS[1], TARGET)]) {
            let _ = store.apply(BuffEvent::SourceAdd {
                target: AgentId(target),
                agent: AgentId(PET_AGENT),
                skill: SkillId(skill),
                value: 0,
                buff_id: BuffId(buff),
            });
        }
        let Some(panel) = self.pet_panel_mut() else {
            return;
        };
        panel.set_upkeep(tree, &store, skills);
        let icon = panel.upkeep_row().icon_rect(tree, 0);
        if let Some(r) = icon {
            hover(tree, r);
        }
    }

    /// The heroes page with the first panel's effect rows: two **invented**
    /// buffs hero [`HERO_ROWS_AGENT`] maintains, on the player and on a party
    /// member, the pointer on the first (its tip); the effects row over it is
    /// filled by the page's host.
    pub(super) fn hero_rows(&mut self, tree: &mut Tree) {
        self.heroes(tree);
        let skills = self.skills();
        let mut store = BuffStore::new();
        for (buff, (skill, target)) in (1..).zip([(SKILLS[0], ME), (SKILLS[1], TARGET)]) {
            let _ = store.apply(BuffEvent::SourceAdd {
                target: AgentId(target),
                agent: AgentId(HERO_ROWS_AGENT),
                skill: SkillId(skill),
                value: 0,
                buff_id: BuffId(buff),
            });
        }
        let Some(panel) = self.hero_panel_mut() else {
            return;
        };
        panel.set_upkeep(tree, &store, skills);
        let icon = panel.upkeep_row().icon_rect(tree, 0);
        if let Some(r) = icon {
            hover(tree, r);
        }
    }

    /// **OURS** (`EdenPref::HeroPanelSnap` on): four panels (**invented**
    /// heroes). Caption drags through the tree's own input stack panels 2
    /// and 3 under panel 1, then stack panel 4 under them and pull it out.
    pub(super) fn heroes_snap(&mut self, tree: &mut Tree) {
        use eden_ui::game::stat_globe::StatView;
        // (agent, primary, secondary, mode).
        const HEROES: [(u32, u8, u8, u32); 4] = [
            (201, 1, 3, 1),
            (202, 4, 2, 0),
            (203, 5, 6, 2),
            (204, 3, 1, 1),
        ];
        let mut windows = Vec::new();
        for (slot, &(agent, primary, secondary, mode)) in HEROES.iter().enumerate() {
            let view = CommanderView {
                agent,
                ordinal: u32::try_from(slot).unwrap_or(0),
                tag: profession_tag(primary, secondary, 20),
                name: name(primary),
                mode: Some(mode),
                locked: false,
                health: StatView::unavailable(),
                energy: StatView::unavailable(),
                map: eden_client::skillbar::MapKind::Outpost,
            };
            let mut panel = CommanderPanel::open(tree, slot, &view);
            panel.snap(tree, true);
            self.seed_hero_bar(tree, &mut panel, agent, slot);
            windows.push(panel.window);
            self.opened.push(Opened::Hero(panel));
        }
        // Each drop a few units off the edge it snaps to.
        for pair in windows.windows(2) {
            if let &[upper, w] = pair
                && let Some(upper) = tree.rect(upper)
            {
                caption_drag(tree, w, [upper.x + 5.0, upper.bottom() + 6.0]);
            }
        }
        // Panel 4 pulled out right of the stack, level with its bottom (at the
        // large sizes the screen clamps it there, clear of panels 1 and 2).
        if let (Some(&top), Some(&third), Some(&last)) =
            (windows.first(), windows.get(2), windows.last())
            && let (Some(r), Some(bottom)) = (tree.rect(top), tree.rect(third))
        {
            caption_drag(tree, last, [r.right() + 40.0, bottom.bottom()]);
        }
        for w in &self.opened {
            if let Opened::Hero(p) = w {
                p.rejoin(tree);
            }
        }
        // The top panel focused last (a click on it): the panels joined
        // under it still draw over it (their caption corners bright).
        if let Some(&top) = windows.first() {
            tree.raise_top_level(top);
        }
    }

    /// Child 5 of a hero panel through the HUD's own path: a synthetic
    /// `SkillHotKeys` for `agent` (the exe's first skills, offset by
    /// `slot`) into the bar state, then `SkillBarUi::sync`, its last two
    /// locked. No table (no game executable beside the dat): the bar stays
    /// empty.
    fn seed_hero_bar(
        &mut self,
        tree: &mut Tree,
        panel: &mut CommanderPanel,
        agent: u32,
        slot: usize,
    ) {
        use eden_client::skillbar::state::ApplyContext;
        use eden_client::skillbar::view::StipulationInputs;
        use eden_client::skillbar::{HotKeyState, SkillbarEvent};
        use eden_client::world::AgentId;
        /// The bar's first table id per panel.
        const FIRST: u32 = 1;
        let Some(data) = self.skills() else {
            return;
        };
        let base = FIRST.saturating_add(u32::try_from(slot).unwrap_or(0).saturating_mul(8));
        let skills: [SkillId; 8] =
            std::array::from_fn(|i| SkillId(base.saturating_add(u32::try_from(i).unwrap_or(0))));
        let mut state = HotKeyState::new();
        let mut events = Vec::new();
        let ctx = ApplyContext {
            now_ms: 0,
            player_agent: None,
            controlled: None,
            defer_latch: false,
        };
        let hot_keys = SkillbarEvent::HotKeys {
            agent: AgentId(agent),
            count: 8,
            skills,
            copies: [0; 8],
            flag: 1,
        };
        // Synthetic and well-formed: not refused.
        let _ = state.apply(hot_keys, &ctx, &data, &mut events);
        let accessible =
            |id: SkillId, _: &eden_client::skillbar::SkillRow| !skills[6..].contains(&id);
        let input = eden_ui::game::skillbar::BarSync {
            state: &state,
            rows: &data,
            now_ms: 0,
            map: eden_client::skillbar::MapKind::Outpost,
            window_open: false,
            accessible: &accessible,
            stipulation: StipulationInputs::default(),
            tame_content: false,
            hd_ui: false,
            key_badges: [None; 8],
        };
        panel.bar_mut().sync(tree, &input, &events);
    }
}
