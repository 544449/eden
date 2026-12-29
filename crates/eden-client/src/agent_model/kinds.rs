//! What each agent is drawn as: the model table the messages fill
//! ([`AgentKinds`]) and the snapshot rows mapped onto it ([`frames_from`]).

use super::{
    AgentFrame, AgentKind, BTreeMap, GuildTabard, Placement, WorldSnapshot, class_override, gadget,
    link, sequences,
};

/// Tagged model id (`AGENT_SPAWNED`) to what it is drawn as.
///
/// A live client fills it from `NPC_UPDATE_PROPERTIES` (86, `model_file_id`,
/// GWCA rank 4) for `0x2000_0000 | npc` and from the player records for
/// `0x3000_0000 | id`; `synthetic` fills it directly.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AgentKinds {
    by_model_id: BTreeMap<u32, AgentKind>,
    /// The ground items' kinds by item id: a def-4 agent's model id is its
    /// bare item id, which may equal a gadget's.
    ground_items: BTreeMap<u32, AgentKind>,
    /// Each agent's wield id from its wielded items ([`wield`]); an
    /// agent not here is [`sequences::DEFAULT_WIELD`].
    wields: BTreeMap<u32, u8>,
    /// Each agent's weapon sound ([`wield::weapon_sound`]); an agent not here
    /// is `0`.
    weapon_sounds: BTreeMap<u32, u8>,
    /// Each agent's linked items ([`link`]); an agent not here holds none.
    links: BTreeMap<u32, link::Links>,
    /// The gadget classes (`263`, [`gadget`]) by their untagged class id: a
    /// gadget agent's model id. The model file and the scale byte.
    gadgets: BTreeMap<u32, (AgentKind, u8)>,
    /// Each gadget agent's last state word (`277`, [`gadget`]).
    gadget_states: BTreeMap<u32, u32>,
    /// Each gadget agent's last `274` colour or `276` team
    /// ([`AgentKinds::gadget_colour`]).
    gadget_paints: BTreeMap<u32, gadget::GadgetPaint>,
    /// The instance's team-party table (`428`–`430`), which a
    /// `276` resolves its team's colour through (the team's party id
    /// → the party's colour).
    team_parties: crate::observed_parties::TeamPartyTable,
    /// Each gadget class's second word (`263`'s, or `264`'s `1`), by untagged
    /// class id (`crate::qol::select_guard`).
    gadget_class_words: BTreeMap<u32, u32>,
    /// The ground items being picked up (`345`,
    /// [`crate::qol::select_guard::Pickups`]).
    pickups: crate::qol::select_guard::Pickups,
    /// Each caped player agent's tabard ([`dress::shown_cape`]); an agent
    /// not here shows none.
    capes: BTreeMap<u32, GuildTabard>,
    /// Each `174`-overridden agent's class handle
    /// ([`class_override`]).
    class_overrides: class_override::ClassOverrides,
    /// Each NPC class's adjustment word (`86`'s) by its tagged model id
    /// ([`AgentKinds::scale_for_row`]).
    npc_adjustments: BTreeMap<u32, u32>,
    /// Each agent's own adjustment word (`154 MonsterUniqueAdj`).
    unique_adjustments: BTreeMap<u32, u32>,
}

/// The agent tag of an NPC class.
pub(super) const NPC_CLASS_TAG: u32 = 0x2000_0000;

/// The tag's bits (the adjustment lookup: `tag & 0xF000_0000`).
pub(super) const CLASS_TAG_MASK: u32 = 0xF000_0000;

/// The scale percent of an adjustment word: its fourth byte.
#[must_use]
pub const fn adjustment_scale_percent(adjustment: u32) -> u8 {
    adjustment.to_le_bytes()[3]
}

/// The gadget model's scale: the class byte as a percentage, `100` unscaled.
pub const GADGET_SCALE_UNIT: u8 = 100;

/// The gadget model's `byte * 0.01`.
pub(super) const GADGET_SCALE_PER_PERCENT: f32 = 0.01;

impl AgentKinds {
    /// Records what `model_id` draws as.
    pub fn insert(&mut self, model_id: u32, kind: AgentKind) {
        self.by_model_id.insert(model_id, kind);
    }

    /// What `model_id` draws as, if known.
    #[must_use]
    pub fn get(&self, model_id: u32) -> Option<&AgentKind> {
        self.by_model_id.get(&model_id)
    }

    /// Records what the ground item `item` draws as.
    pub fn insert_ground_item(&mut self, item: u32, kind: AgentKind) {
        self.ground_items.insert(item, kind);
    }

    /// Agent `agent` wields `wield` (the view's wield step).
    pub fn set_wield(&mut self, agent: u32, wield: u8) {
        self.wields.insert(agent, wield);
    }

    /// The agents wielding a weapon: a non-zero weapon sound byte (GWToolbox's
    /// `FlagWeapon`, GWCA's one-byte `weapon_type != 0`). The byte follows the
    /// lead item alone (`wield::weapon_sound`): a lead with a shield counts, a
    /// shield alone, a bundle or item types 28 / 42 do not.
    pub fn armed_agents(&self) -> impl Iterator<Item = u32> + '_ {
        self.weapon_sounds
            .iter()
            .filter(|&(_, &sound)| sound != 0)
            .map(|(&agent, _)| agent)
    }

    /// Agent `agent`'s wield ([`sequences::DEFAULT_WIELD`] when unknown).
    #[must_use]
    pub fn wield(&self, agent: u32) -> u8 {
        self.wields
            .get(&agent)
            .copied()
            .unwrap_or(sequences::DEFAULT_WIELD)
    }

    /// Agent `agent`'s weapon sound is `sound` (the wield step's).
    pub fn set_weapon_sound(&mut self, agent: u32, sound: u8) {
        self.weapon_sounds.insert(agent, sound);
    }

    /// Agent `agent`'s weapon sound (`0` when unknown, the ctor's).
    #[must_use]
    pub fn weapon_sound(&self, agent: u32) -> u8 {
        self.weapon_sounds.get(&agent).copied().unwrap_or(0)
    }

    /// Agent `agent` holds `links` (the composite's item add, [`link`]).
    pub fn set_links(&mut self, agent: u32, links: link::Links) {
        if links.iter().all(Option::is_none) {
            self.links.remove(&agent);
        } else {
            self.links.insert(agent, links);
        }
    }

    /// Agent `agent`'s linked items (none when unknown).
    #[must_use]
    pub fn links(&self, agent: u32) -> link::Links {
        self.links.get(&agent).copied().unwrap_or_default()
    }

    /// `263` (gadget class): gadget class `class` draws `model_file_id`
    /// at `scale_percent` (the gadget's model set).
    pub fn insert_gadget(&mut self, class: u32, model_file_id: u32, scale_percent: u8) {
        self.gadgets
            .insert(class, (AgentKind::Npc { model_file_id }, scale_percent));
    }

    /// `277` (gadget state): gadget agent `agent`'s state word.
    pub fn set_gadget_state(&mut self, agent: u32, state: u32) {
        self.gadget_states.insert(agent, state);
    }

    /// Gadget agent `agent`'s last state word, if one came.
    #[must_use]
    pub fn gadget_state(&self, agent: u32) -> Option<u32> {
        self.gadget_states.get(&agent).copied()
    }

    /// `274` (`Colour`) or `276` (`Team`) on gadget agent
    /// `agent`; the later one stands (`SetTeam` ends in `SetColor`).
    pub fn set_gadget_paint(&mut self, agent: u32, paint: gadget::GadgetPaint) {
        self.gadget_paints.insert(agent, paint);
    }

    /// One team-party message (`428`–`430`) into the table a
    /// `276` reads.
    pub fn apply_team_party(&mut self, update: crate::observed_parties::TeamPartyUpdate) {
        self.team_parties.apply(update);
    }

    /// Gadget agent `agent`'s colour id (the colour shift's
    /// argument; `0` reverts), if a `274` or `276` came: a `276`'s is its
    /// team's first party's colour (the gadget's team set),
    /// `0` while the table has no party for it.
    #[must_use]
    pub fn gadget_colour(&self, agent: u32) -> Option<u32> {
        Some(match *self.gadget_paints.get(&agent)? {
            gadget::GadgetPaint::Colour(colour) => u32::from(colour),
            gadget::GadgetPaint::Team(team) => self.team_colour(team).unwrap_or(0),
        })
    }

    /// Team `team`'s first party's guild cape
    /// (the party's tabard: its guild record when its flags carry `4`; Eden's:
    /// once `430` came).
    #[must_use]
    pub fn team_tabard(&self, team: u32) -> Option<GuildTabard> {
        self.team_parties
            .party_of(team, 0)
            .and_then(|party| self.team_parties.tabard(party))
    }

    /// Gadget agent `agent`'s `276` team and its colour id, when its
    /// last colour message was a `276`.
    #[must_use]
    pub fn gadget_team(&self, agent: u32) -> Option<(u32, u32)> {
        match *self.gadget_paints.get(&agent)? {
            gadget::GadgetPaint::Team(team) => Some((team, self.team_colour(team).unwrap_or(0))),
            gadget::GadgetPaint::Colour(_) => None,
        }
    }

    /// Team `team`'s first party's colour id
    /// (the team's party id `(team, 0)` → the party's colour),
    /// `None` while the table has no party for it.
    #[must_use]
    pub fn team_colour(&self, team: u32) -> Option<u32> {
        self.team_parties
            .party_of(team, 0)
            .map(|party| self.team_parties.colour(party))
    }

    /// A new instance: its gadgets' paints and its team-party
    /// table start empty.
    pub fn clear_instance_paints(&mut self) {
        self.gadget_paints.clear();
        self.team_parties.clear();
    }

    /// Gadget class `class`'s second word is `word` — `263` (gadget class)
    /// writes its second word there, `264` (gadget class invisible) writes `1`
    /// ([`crate::qol::select_guard::GADGET_CLASS_INVISIBLE`]); the later one
    /// stands.
    pub fn set_gadget_class_word(&mut self, class: u32, word: u32) {
        self.gadget_class_words.insert(class, word);
    }

    /// Gadget class `class`'s second word, if `263` or `264` named it.
    #[must_use]
    pub fn gadget_class_word(&self, class: u32) -> Option<u32> {
        self.gadget_class_words.get(&class).copied()
    }

    /// The ground items being picked up, for the select guard.
    #[must_use]
    pub const fn pickups(&self) -> &crate::qol::select_guard::Pickups {
        &self.pickups
    }

    /// The same, to record a `345` or resolve a frame's rows.
    pub const fn pickups_mut(&mut self) -> &mut crate::qol::select_guard::Pickups {
        &mut self.pickups
    }

    /// Agent `agent` shows `cape` (the view's team apply,
    /// `dress::shown_cape`); `None` none.
    pub fn set_cape(&mut self, agent: u32, cape: Option<GuildTabard>) {
        match cape {
            Some(tabard) => self.capes.insert(agent, tabard),
            None => self.capes.remove(&agent),
        };
    }

    /// Every caped agent's tabard at once, the rest showing none.
    pub fn replace_capes(&mut self, capes: impl IntoIterator<Item = (u32, GuildTabard)>) {
        self.capes = capes.into_iter().collect();
    }

    /// Agent `agent`'s cape (none when unknown).
    #[must_use]
    pub fn cape(&self, agent: u32) -> Option<GuildTabard> {
        self.capes.get(&agent).copied()
    }

    /// `174` (class override) `(agent, class)` ([`class_override`]):
    /// `true` when the agent's override changed.
    pub fn set_class_override(&mut self, agent: u32, class: u32) -> bool {
        self.class_overrides.apply(agent, class)
    }

    /// A new instance's agents: no overrides, and no agent's own adjustment
    /// or gadget state (agent ids are the instance's, so a later agent with
    /// the same id must not take the old one's scale or state).
    pub fn clear_class_overrides(&mut self) {
        self.class_overrides.clear();
        self.unique_adjustments.clear();
        self.gadget_states.clear();
    }

    /// What `row` draws as: a ground item's by its item id, a gadget's by
    /// its class, any other agent's by its model id — or by its `174`
    /// override class once that class is known.
    #[must_use]
    pub fn for_row(&self, row: &crate::world::AgentSnapshot) -> Option<&AgentKind> {
        match row.kind {
            crate::world::AgentKind::Item => self.ground_items.get(&row.model_id),
            crate::world::AgentKind::Gadget(_) => self.gadgets.get(&row.model_id).map(|(k, _)| k),
            _ => self
                .class_overrides
                .tag(row.id.0)
                .filter(|_| row.kind == crate::world::AgentKind::Living)
                .and_then(|tag| self.by_model_id.get(&tag))
                .or_else(|| self.by_model_id.get(&row.model_id)),
        }
    }

    /// `86`: NPC class `model_id`'s adjustment word.
    pub fn set_npc_adjustment(&mut self, model_id: u32, adjustment: u32) {
        self.npc_adjustments.insert(model_id, adjustment);
    }

    /// `154 MonsterUniqueAdj`: agent `agent`'s own adjustment word.
    pub fn set_unique_adjustment(&mut self, agent: u32, adjustment: u32) {
        self.unique_adjustments.insert(agent, adjustment);
    }

    /// `row`'s model scale: a gadget class's, an NPC's adjustment, else
    /// `1.0`.
    ///
    /// An NPC's is the client's adjustment lookup: the
    /// agent's own `154` record when its scale byte is set, else its class's
    /// (`86`'s); the class is the `174` override's while one is in force, as
    /// [`AgentKinds::for_row`]. The monster composite scales the model by
    /// `percent * 0.01` and the agent's scale set takes `0` as `1.0`.
    ///
    /// A player's is its appearance's height
    /// (the view's composite model set: a non-zero
    /// appearance → the player composite's out scale →
    /// the scale set;
    /// [`crate::ui_creation::appearance_scale`]).
    #[must_use]
    pub fn scale_for_row(&self, row: &crate::world::AgentSnapshot) -> f32 {
        match row.kind {
            crate::world::AgentKind::Gadget(_) => match self.gadgets.get(&row.model_id) {
                Some(&(_, percent)) if percent != GADGET_SCALE_UNIT => {
                    f32::from(percent) * GADGET_SCALE_PER_PERCENT
                }
                _ => 1.0,
            },
            crate::world::AgentKind::Living => {
                let tag = self.class_overrides.tag(row.id.0).unwrap_or(row.model_id);
                if tag & CLASS_TAG_MASK != NPC_CLASS_TAG {
                    return match self.for_row(row) {
                        Some(AgentKind::Player { appearance, .. }) if *appearance != 0 => {
                            crate::ui_creation::appearance_scale(*appearance)
                        }
                        _ => 1.0,
                    };
                }
                let own = self
                    .unique_adjustments
                    .get(&row.id.0)
                    .copied()
                    .filter(|&adj| adjustment_scale_percent(adj) != 0);
                match own.or_else(|| self.npc_adjustments.get(&tag).copied()) {
                    Some(adj) if adjustment_scale_percent(adj) != 0 => {
                        f32::from(adjustment_scale_percent(adj)) * GADGET_SCALE_PER_PERCENT
                    }
                    _ => 1.0,
                }
            }
            _ => 1.0,
        }
    }
}

/// The rows of `snapshot` that can be drawn: a known model and a ground
/// height. The rest are counted in the second value, not drawn.
///
/// The thin mapping from the world's row: `point` and `z` to the position,
/// `direction` to the facing, `movement_animation` to the state. Scale is a
/// gadget class's, an NPC's adjustment or a player's appearance height
/// ([`AgentKinds::scale_for_row`]), else `1.0`.
#[must_use]
pub fn frames_from(snapshot: &WorldSnapshot, kinds: &AgentKinds) -> (Vec<AgentFrame>, usize) {
    let mut skipped = 0_usize;
    let frames = snapshot
        .agents
        .iter()
        .filter_map(|row| {
            let (Some(kind), Some(z)) = (kinds.for_row(row), row.z) else {
                skipped = skipped.saturating_add(1);
                return None;
            };
            Some(AgentFrame {
                agent_id: row.id.0,
                kind: kind.clone(),
                placement: Placement {
                    position: [row.point.x, row.point.y, z],
                    facing: row.direction,
                    scale: kinds.scale_for_row(row),
                },
                state: row.movement_animation,
                wield: kinds.wield(row.id.0),
                cape: matches!(kind, AgentKind::Player { .. })
                    .then(|| kinds.cape(row.id.0))
                    .flatten(),
            })
        })
        .collect();
    (frames, skipped)
}
