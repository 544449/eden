//! The targeting actions on Eden's selection (`eden_client::target_cycle`):
//! each frame's drawn agents become the
//! selector's pool; a bound action finds in it from the controlled agent.
//!
//! What the pick-type test reads, as Eden has it: a character's relation is
//! the relation read over its record (team token, tagged model id,
//! class flags), dead from its status record; an item or gadget its def.
//! The offline set's agents have no records, so an NPC model reads as a foe and
//! a player model as an ally; the controlled agent is never a candidate.
//!
//! Eden-original glue; the rules are `eden_client::target_cycle`'s.

use std::collections::BTreeMap;

use eden_client::agent_model::AgentKind as ModelKind;
use eden_client::agent_stats::AgentStats;
use eden_client::agent_text::filter::{CharType, LIVING_TYPE_WORD, MissionMap, Relation, status};
use eden_client::target_bar;
use eden_client::target_cycle::{
    Candidate, Origin, Selector, TargetAction, char_weight, object_test, target_action, type_word,
};
use eden_client::world::AgentKind;

use super::TagView;
use super::calls::WorldAction;
pub use eden_feeds::party_feed::client_party::ClientParty;
use eden_world::agent_view::hud::Identity;

/// What the game view's agent selection's viewpoint half orders.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Viewpoint {
    /// `CtoS 68 OrderSetViewpointPlayer {player}`.
    Player(u32),
    /// `CtoS 66 OrderSetViewpointAgent {agent}`.
    Agent(u32),
}

/// What the valid-viewpoint tests (player and agent) read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ViewpointFacts {
    /// The observer flag.
    pub observer: bool,
    /// The mission's player id; `None` for 0.
    pub me: Option<u32>,
    /// The controlled agent; `None` for 0.
    pub controlled: Option<u32>,
    /// The own agent's status `& 0x10` (dead). Assumed: the player's agent is
    /// the controlled one, as Eden derives `me`.
    pub own_dead: bool,
}

/// The client's viewpoint-player test `(player)`:
/// 0 never; observing always; else my own player, or — my agent dead — a
/// player of my party.
fn valid_player(player: u32, facts: &ViewpointFacts, party: &dyn ClientParty) -> bool {
    if player == 0 {
        return false;
    }
    if facts.observer {
        return true;
    }
    let Some(me) = facts.me else {
        return false;
    };
    me == player || (facts.own_dead && party.has_player(player))
}

/// The client's viewpoint-agent test `(agent)`: 0 never; a
/// player's agent as [`valid_player`]; any other agent while observing; else
/// the controlled agent, or — it dead — a henchman or hero of my party.
fn valid_agent(
    agent: u32,
    player: Option<u32>,
    facts: &ViewpointFacts,
    party: &dyn ClientParty,
) -> bool {
    if agent == 0 {
        return false;
    }
    if let Some(player) = player.filter(|&p| p != 0) {
        return valid_player(player, facts, party);
    }
    if facts.observer {
        return true;
    }
    match facts.controlled {
        None => false,
        Some(c) if c == agent => true,
        Some(_) => facts.own_dead && party.has_ally(agent),
    }
}

/// The game view's agent selection `(agent, player)`'s viewpoint half,
/// which every select runs
/// (the world click's agent selection with `player =
/// 0`, the player selection): `player =` the agent's
/// player id when 0; unless the suppress-actions key is held (never in Eden),
/// [`valid_player`] orders `CtoS 68 {player}` and stops, else [`valid_agent`]
/// orders `CtoS 66 {agent}`.
pub fn viewpoint(
    agent: u32,
    player: Option<u32>,
    facts: &ViewpointFacts,
    party: &dyn ClientParty,
) -> Option<Viewpoint> {
    if let Some(p) = player.filter(|&p| valid_player(p, facts, party)) {
        return Some(Viewpoint::Player(p));
    }
    valid_agent(agent, player, facts, party).then_some(Viewpoint::Agent(agent))
}

/// What the mask tests on one pooled agent.
#[derive(Clone, Copy, Debug)]
enum Tested {
    /// A character.
    Char(CharType),
    /// An item or gadget: its type word.
    Object(u32),
}

/// One drawn agent.
#[derive(Clone, Debug)]
struct Pooled {
    id: u32,
    position: [f32; 2],
    tested: Tested,
    /// Its record's type-tagged model id (`32`'s field 1; an
    /// item agent's item id), 0 without a record.
    model: u32,
    /// Its coded name, for `/target <name>`.
    name: Option<eden_client::ui_strings::WireText>,
    /// Its height (`z`) when drawn, for the on-screen cycle.
    z: Option<f32>,
}

/// One agent as the Info window reads it
/// ([`Targeting::facts`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AgentFacts {
    /// Its `x, y`.
    pub position: [f32; 2],
    /// Its height when drawn.
    pub z: Option<f32>,
    /// The agent view's type word (`0xDB` a character, else a gadget's or an
    /// item's).
    pub type_word: u32,
    /// A character's relation to the player.
    pub relation: Option<Relation>,
    /// Its status says dead.
    pub dead: bool,
    /// The controlled agent's facing, radians (`rotation_angle`).
    pub facing: Option<f32>,
}

/// What an action asks of the selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Select {
    /// Select the agent.
    Agent(u32),
    /// The manual selection `(0)`.
    Clear,
}

/// `32`'s model id type tag (`0x2000_0000` NPC, `0x3000_0000` player).
const TAG_MASK: u32 = 0xF000_0000;

/// [`Targeting::command_pool`]'s answer.
#[derive(Clone, Debug)]
pub struct CommandPool {
    /// The controlled agent's `x, y`.
    pub me: [f32; 2],
    /// Its facing, radians (`rotation_angle`).
    pub facing: f32,
    /// The other agents, with their coded names.
    pub agents: Vec<(
        eden_client::qol::target_cmd::Agent,
        Option<eden_client::ui_strings::WireText>,
    )>,
}

/// The selector and this frame's pool.
#[derive(Debug, Default)]
pub struct Targeting {
    selector: Selector,
    pool: Vec<Pooled>,
    /// This frame's camera (the on-screen cycle's projection).
    camera: Option<eden_client::pick::PickCamera>,
    /// The controlled agent and where the scores start.
    origin: Option<(u32, Origin)>,
    /// The viewpoint position (the interaction list's centre), else the
    /// controlled agent's drawn position.
    viewpoint: Option<[f32; 3]>,
    /// The controlled agent's status says dead.
    own_dead: bool,
}

impl Targeting {
    /// This frame's agents (`view`), their records and status, and the
    /// controlled agent (`view.own`, else `409`'s).
    pub fn snapshot(
        &mut self,
        view: Option<&TagView>,
        identities: &BTreeMap<u32, Identity>,
        stats: &AgentStats,
        controlled: Option<u32>,
    ) {
        self.pool.clear();
        self.origin = None;
        self.viewpoint = None;
        self.camera = None;
        let Some(view) = view else {
            return;
        };
        self.viewpoint = view.viewpoint;
        self.camera = Some(view.camera);
        let own = view.own.or(controlled);
        let own_token = own.and_then(|o| identities.get(&o)).map(|i| i.team_token);
        self.own_dead = own
            .and_then(|o| stats.get(o))
            .is_some_and(|h| h.status & target_bar::status::DEAD != 0);
        for a in &view.agents {
            let position = [a.position[0], a.position[1]];
            if Some(a.id) == own {
                self.origin = Some((
                    a.id,
                    Origin {
                        position,
                        facing: a.facing,
                    },
                ));
                self.viewpoint = self.viewpoint.or(Some(a.position));
                continue;
            }
            let dead = stats
                .get(a.id)
                .is_some_and(|h| h.status & target_bar::status::DEAD != 0);
            let tested = match identities.get(&a.id) {
                Some(i) => match i.kind {
                    AgentKind::Item => Tested::Object(type_word::ITEM),
                    AgentKind::Gadget(_) => Tested::Object(type_word::GADGET),
                    _ => Tested::Char(CharType {
                        type_word: LIVING_TYPE_WORD,
                        relation: own_token.map(|own| {
                            target_bar::relation(i.team_token, own, i.model_id, i.class_flags)
                        }),
                        status: if dead { status::DEAD } else { 0 },
                        class_flags: i.class_flags,
                        player: a.player,
                        state_word: 0,
                    }),
                },
                // The offline set (OURS, module docs).
                None => Tested::Char(CharType {
                    type_word: LIVING_TYPE_WORD,
                    relation: match a.kind {
                        Some(ModelKind::Player { .. }) => Some(Relation::Ally),
                        Some(_) => Some(Relation::Enemy),
                        None => None,
                    },
                    player: a.player,
                    ..CharType::default()
                }),
            };
            self.pool.push(Pooled {
                id: a.id,
                position,
                tested,
                model: identities.get(&a.id).map_or(0, |i| i.model_id),
                name: a.name.clone(),
                z: Some(a.position[2]),
            });
        }
        // The client's agents are every agent of the table,
        // drawn or not (a ground item whose model would not load is still a
        // the item agent: its click is a Pickup). The session's agents not
        // drawn join with their records; one without a record stays out.
        for t in &view.table {
            if Some(t.id) == own || self.pool.iter().any(|p| p.id == t.id) {
                continue;
            }
            let Some(i) = identities.get(&t.id) else {
                continue;
            };
            let dead = stats
                .get(t.id)
                .is_some_and(|h| h.status & target_bar::status::DEAD != 0);
            let tested = match i.kind {
                AgentKind::Item => Tested::Object(type_word::ITEM),
                AgentKind::Gadget(_) => Tested::Object(type_word::GADGET),
                _ => Tested::Char(CharType {
                    type_word: LIVING_TYPE_WORD,
                    relation: own_token.map(|own| {
                        target_bar::relation(i.team_token, own, i.model_id, i.class_flags)
                    }),
                    status: if dead { status::DEAD } else { 0 },
                    class_flags: i.class_flags,
                    player: t.player,
                    state_word: 0,
                }),
            };
            self.pool.push(Pooled {
                id: t.id,
                position: t.position,
                tested,
                model: i.model_id,
                name: None,
                z: None,
            });
        }
    }

    /// The default world action's view of `agent` (the agent view's type, its status
    /// and relation) from the last snapshot; `henchman` is
    /// the henchman test's answer. `None`: not in the snapshot.
    pub fn world_target(
        &self,
        agent: u32,
        henchman: bool,
    ) -> Option<eden_client::world_action::TargetKind> {
        use eden_client::world_action::TargetKind as K;
        let p = self.pool.iter().find(|p| p.id == agent)?;
        Some(match p.tested {
            Tested::Object(w) if w == type_word::ITEM => K::Item,
            Tested::Object(_) => K::Gadget,
            Tested::Char(c) => K::Living {
                dead: c.status & status::DEAD != 0,
                relation: c.relation,
                henchman,
            },
        })
    }

    /// `agent`'s `x, y` in the last snapshot, the controlled
    /// agent's included.
    pub fn position(&self, agent: u32) -> Option<[f32; 2]> {
        match self.origin {
            Some((own, origin)) if own == agent => Some(origin.position),
            _ => self.pool.iter().find(|p| p.id == agent).map(|p| p.position),
        }
    }

    /// The last snapshot as `/target` reads it (GWToolbox's
    /// `GetAgentMatchesFlags(agent, flags)` is the pick-type test, the targeting
    /// actions' test): the controlled agent's `x, y` and facing (radians),
    /// and each pooled agent with `GetAgentModelId` (a character's untagged
    /// model id, `item_model(item id)` for an item, a gadget's model id) and
    /// its coded name. `None` without a controlled agent.
    pub fn command_pool(&self, flags: u32, item_model: impl Fn(u32) -> u32) -> Option<CommandPool> {
        let (_, origin) = self.origin?;
        let agents = self
            .pool
            .iter()
            .map(|p| {
                let (matches, model) = match p.tested {
                    Tested::Char(c) => (char_weight(flags, &c).is_some(), p.model & !TAG_MASK),
                    Tested::Object(w) if w == type_word::ITEM => {
                        (object_test(flags, w), item_model(p.model))
                    }
                    Tested::Object(w) => (object_test(flags, w), p.model),
                };
                (
                    eden_client::qol::target_cmd::Agent {
                        id: p.id,
                        position: p.position,
                        model,
                        matches,
                    },
                    p.name.clone(),
                )
            })
            .collect();
        Some(CommandPool {
            me: origin.position,
            facing: origin.facing[1].atan2(origin.facing[0]),
            agents,
        })
    }

    /// `GetTargetAsAgentLiving(agent)`'s model id
    /// (`player_number`, the untagged id) and `x, y`; `None` for a non-character
    /// or an agent not in the snapshot.
    pub fn living(&self, agent: u32) -> Option<(u32, [f32; 2])> {
        self.pool
            .iter()
            .find(|p| p.id == agent && matches!(p.tested, Tested::Char(_)))
            .map(|p| (p.model & !TAG_MASK, p.position))
    }

    /// The controlled agent's `x, y` and facing (radians,
    /// `rotation_angle`) in the last snapshot.
    pub fn own_origin(&self) -> Option<([f32; 2], f32)> {
        self.origin
            .map(|(_, o)| (o.position, o.facing[1].atan2(o.facing[0])))
    }

    /// The last snapshot's camera (the Info window's
    /// Camera section).
    pub const fn camera(&self) -> Option<eden_client::pick::PickCamera> {
        self.camera
    }

    /// What the Info window shows of `agent` from the
    /// last snapshot; `None` when it is not in it.
    pub fn facts(&self, agent: u32) -> Option<AgentFacts> {
        if let Some((own, o)) = self.origin
            && own == agent
        {
            return Some(AgentFacts {
                position: o.position,
                z: None,
                type_word: LIVING_TYPE_WORD,
                relation: None,
                dead: self.own_dead,
                facing: Some(o.facing[1].atan2(o.facing[0])),
            });
        }
        let p = self.pool.iter().find(|p| p.id == agent)?;
        let (type_word, relation, dead) = match p.tested {
            Tested::Char(c) => (c.type_word, c.relation, c.status & status::DEAD != 0),
            Tested::Object(w) => (w, None, false),
        };
        Some(AgentFacts {
            position: p.position,
            z: p.z,
            type_word,
            relation,
            dead,
            facing: None,
        })
    }

    /// `InfoWindow`'s "Enemy count" (`Draw` 1255-1290):
    /// the living enemies not dead, by squared distance from `from`: within
    /// `SqrRange::Spellcast`, within `SqrRange::Spirit`, all (compass), and
    /// those whose untagged model id is in `souls` within `soul_sq`.
    pub fn enemy_counts(&self, from: [f32; 2], souls: &[u32], soul_sq: f32) -> [u32; 4] {
        const SPELLCAST_SQ: f32 = 1248.0 * 1248.0;
        // The client's spirit radius (skill table); GWToolbox/GWCA use 2512.
        const SPIRIT_SQ: f32 = 2500.0 * 2500.0;
        let mut n = [0_u32; 4];
        for p in &self.pool {
            let Tested::Char(c) = p.tested else {
                continue;
            };
            if c.relation != Some(Relation::Enemy) || c.status & status::DEAD != 0 {
                continue;
            }
            let [dx, dy] = [p.position[0] - from[0], p.position[1] - from[1]];
            let sq = dx * dx + dy * dy;
            let bump = |v: &mut u32| *v = v.saturating_add(1);
            if souls.contains(&(p.model & !TAG_MASK)) && sq < soul_sq {
                bump(&mut n[3]);
            }
            if sq < SPELLCAST_SQ {
                bump(&mut n[0]);
            }
            if sq < SPIRIT_SQ {
                bump(&mut n[1]);
            }
            bump(&mut n[2]);
        }
        n
    }

    /// The controlled agent in the last snapshot.
    pub fn own(&self) -> Option<u32> {
        self.origin.map(|(own, _)| own)
    }

    /// The controlled agent's status says dead (the last snapshot's).
    pub const fn own_dead(&self) -> bool {
        self.own_dead
    }

    /// The interaction list's candidates: every other agent in the square
    /// `±KEEP_RANGE` around the viewpoint position, its 3D distance squared
    /// and its default world action, in pool order.
    pub fn proximity_candidates(&self, armed: bool) -> Vec<eden_client::proximity::Candidate> {
        use eden_client::world_action::WorldAction as W;
        let Some([ox, oy, oz]) = self.viewpoint else {
            return Vec::new();
        };
        let reach = eden_client::proximity::KEEP_RANGE;
        self.pool
            .iter()
            .filter(|p| (p.position[0] - ox).abs() <= reach && (p.position[1] - oy).abs() <= reach)
            .map(|p| {
                let [dx, dy] = [p.position[0] - ox, p.position[1] - oy];
                // An agent not drawn has no height: level with the
                // viewpoint.
                let dz = p.z.map_or(0.0, |z| z - oz);
                let action = match self.world_action(p.id, armed) {
                    WorldAction::Attack => Some(W::Attack),
                    WorldAction::Follow => Some(W::Follow),
                    WorldAction::Interact => Some(W::Interact),
                    WorldAction::Pickup => Some(W::Pickup),
                    WorldAction::Use => Some(W::Use),
                    WorldAction::None => None,
                };
                eden_client::proximity::Candidate {
                    agent: p.id,
                    distance_sq: dx * dx + dy * dy + dz * dz,
                    action,
                }
            })
            .collect()
    }

    /// The item id an item agent carries (`None`: not an item agent).
    pub fn item_id(&self, agent: u32) -> Option<u32> {
        self.pool
            .iter()
            .find(|p| {
                p.id == agent && matches!(p.tested, Tested::Object(w) if w == type_word::ITEM)
            })
            .map(|p| p.model)
    }

    /// `agent`'s coded name, when the snapshot drew it.
    pub fn name(&self, agent: u32) -> Option<eden_client::ui_strings::WireText> {
        self.pool.iter().find(|p| p.id == agent)?.name.clone()
    }

    /// The agent validate `(agent)`: the agent is in the last snapshot (every world
    /// agent with a placement, the controlled one included).
    pub fn valid(&self, agent: u32) -> bool {
        self.origin.is_some_and(|(own, _)| own == agent) || self.pool.iter().any(|p| p.id == agent)
    }

    /// `agent`'s status says dead (its status is available `&& status &
    /// 0x10`).
    pub fn dead(&self, agent: u32) -> bool {
        self.pool.iter().any(|p| {
            p.id == agent && matches!(p.tested, Tested::Char(c) if c.status & status::DEAD != 0)
        })
    }

    /// The game view's default world action as the Interact key calls it:
    /// [`WorldAction::None`] for an agent not in the snapshot, for the
    /// controlled agent, or while the controlled agent is missing or dead
    /// (observing and the suppress-actions bit: never in Eden); else the core
    /// default world action: an item picks up, a gadget is used; a dead
    /// character is followed; allies, spirits and minions are followed (the
    /// outpost henchman's Interact is not told apart); a neutral or a foe is
    /// attacked when `armed`, else followed; an NPC is talked to; a character
    /// with no relation is [`WorldAction::None`].
    pub fn world_action(&self, target: u32, armed: bool) -> WorldAction {
        let Some((own, _)) = self.origin else {
            return WorldAction::None;
        };
        if own == target || self.own_dead {
            return WorldAction::None;
        }
        let Some(p) = self.pool.iter().find(|p| p.id == target) else {
            return WorldAction::None;
        };
        match p.tested {
            Tested::Object(type_word::ITEM) => WorldAction::Pickup,
            Tested::Object(type_word::GADGET) => WorldAction::Use,
            Tested::Object(_) => WorldAction::None,
            Tested::Char(c) if c.status & status::DEAD != 0 => WorldAction::Follow,
            Tested::Char(c) => match c.relation {
                Some(Relation::Ally | Relation::SpiritPet | Relation::Minion) => {
                    WorldAction::Follow
                }
                Some(Relation::Neutral | Relation::Enemy) if armed => WorldAction::Attack,
                Some(Relation::Neutral | Relation::Enemy) => WorldAction::Follow,
                Some(Relation::Npc) => WorldAction::Interact,
                None => WorldAction::None,
            },
        }
    }

    /// A bound action: what it does to the selection, `None` when it is not
    /// a targeting action or there is no controlled agent.
    /// `map` is the instance type (an outpost's Tab cycles allies:
    /// `0x2000001`), `observer` the observer flag.
    pub fn action(
        &mut self,
        action: u16,
        shift: bool,
        map: MissionMap,
        observer: bool,
    ) -> Option<Select> {
        let act = target_action(action, shift, map, observer)?;
        let (own, origin) = self.origin?;
        Some(match act {
            TargetAction::SelfTarget => Select::Agent(own),
            TargetAction::Clear => Select::Clear,
            TargetAction::Find { mask, step } => {
                let candidates = self.candidates(mask);
                self.selector
                    .find(step, mask, &origin, &candidates)
                    .map_or(Select::Clear, Select::Agent)
            }
        })
    }
}

impl Targeting {
    /// The pool's agents that pass `mask` (the pick-type test and its weight).
    fn candidates(&self, mask: u32) -> Vec<Candidate> {
        self.pool
            .iter()
            .filter_map(|p| {
                let weight = match p.tested {
                    Tested::Char(c) => char_weight(mask, &c)?,
                    Tested::Object(word) => object_test(mask, word).then_some(0.0)?,
                };
                Some(Candidate {
                    id: p.id,
                    position: p.position,
                    weight,
                })
            })
            .collect()
    }

    /// A pooled agent's drawn position.
    fn point(&self, agent: u32) -> Option<[f32; 3]> {
        let p = self.pool.iter().find(|p| p.id == agent)?;
        Some([p.position[0], p.position[1], p.z?])
    }

    /// The gamepad's target arms: the mask is the foes' (`0x2008` in an
    /// explorable area, else `0x2000001`) for all three. `0x131` / `0x132`:
    /// select the next / previous agent on screen
    /// ([`Selector::find_in_frustum`], the screen through this frame's camera).
    /// `0x12c`: the manual target passing the mask → the next selection; else
    /// the auto target passing it → the manual selection (Eden has no auto
    /// target); else the nearest selection.
    pub fn pad(&mut self, cycle: PadCycle, map: MissionMap, manual: Option<u32>) -> Option<Select> {
        use eden_client::target_cycle::{Step, find};
        let (_, origin) = self.origin?;
        let mask = if matches!(map, MissionMap::Explorable) {
            find::FOES_EXPLORABLE
        } else {
            find::FOES_ELSEWHERE
        };
        let candidates = self.candidates(mask);
        let found = match cycle {
            PadCycle::FoeCycle => {
                let passes = manual.is_some_and(|m| candidates.iter().any(|c| c.id == m));
                let step = if passes { Step::Next } else { Step::Nearest };
                self.selector.find(step, mask, &origin, &candidates)
            }
            PadCycle::NextOnScreen | PadCycle::PrevOnScreen => {
                let camera = self.camera?;
                let current_x = self
                    .selector
                    .current()
                    .and_then(|c| self.point(c))
                    .and_then(|p| screen_x(&camera, p))
                    .unwrap_or(0.0);
                let forward = cycle == PadCycle::NextOnScreen;
                let mut selector = std::mem::take(&mut self.selector);
                let screen = |id: u32| {
                    self.point(id)
                        .and_then(|p| eden_client::agent_text::place::project_point(&camera, p))
                };
                let found = selector.find_in_frustum(
                    forward,
                    mask,
                    &origin,
                    &candidates,
                    screen,
                    current_x,
                );
                self.selector = selector;
                found
            }
        };
        Some(found.map_or(Select::Clear, Select::Agent))
    }
}

/// The gamepad's target arms ([`Targeting::pad`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PadCycle {
    /// `0x12c`.
    FoeCycle,
    /// `0x131`: the next selection in the frustum.
    NextOnScreen,
    /// `0x132`: the previous selection in the frustum.
    PrevOnScreen,
}

/// The current's screen `x` (as the on-screen search computes it: `x / w` with `w >= 0`, else
/// `0`; no bounds test), through `camera` as `project_point` projects.
fn screen_x(camera: &eden_client::pick::PickCamera, p: [f32; 3]) -> Option<f32> {
    let frustum = camera.frustum()?;
    let view = camera.view()?;
    let row = |r: [f32; 4]| r[0] * p[0] + r[1] * p[1] + r[2] * p[2] + r[3];
    let [r0, _, r2] = view.rows;
    let [[half_w, ..], _, [_, _, far, _]] = frustum;
    let (x, w) = (row(r0) * (far / half_w), row(r2));
    Some(if w > 0.0 { x / w } else { 0.0 })
}

#[cfg(test)]
mod tests {
    use super::{ClientParty, Viewpoint, ViewpointFacts, viewpoint};

    /// My party: player 2, hero agent 0x50.
    struct Mine;

    impl ClientParty for Mine {
        fn has_player(&self, player: u32) -> bool {
            player == 2
        }
        fn has_ally(&self, agent: u32) -> bool {
            agent == 0x50
        }
    }

    const OBSERVING: ViewpointFacts = ViewpointFacts {
        observer: true,
        me: None,
        controlled: None,
        own_dead: false,
    };

    /// Observing: a player's agent orders `68 {player}`, any other agent `66
    /// {agent}` (Guild Lord, bodyguard, flag stand); agent 0 nothing. Fails
    /// when `valid_player` has no observer arm.
    #[test]
    fn observing_a_click_follows_the_player_or_the_agent() {
        assert_eq!(
            viewpoint(0x36, Some(1), &OBSERVING, &Mine),
            Some(Viewpoint::Player(1))
        );
        assert_eq!(
            viewpoint(0x16, None, &OBSERVING, &Mine),
            Some(Viewpoint::Agent(0x16))
        );
        assert_eq!(
            viewpoint(0x16, Some(0), &OBSERVING, &Mine),
            Some(Viewpoint::Agent(0x16)),
            "player 0 is no player"
        );
        assert_eq!(viewpoint(0, None, &OBSERVING, &Mine), None);
    }

    /// Playing: my own player only (`68 {1}` on the self row), or my own
    /// agent; another player or an NPC nothing.
    #[test]
    fn playing_only_my_own_viewpoint() {
        let alive = ViewpointFacts {
            observer: false,
            me: Some(1),
            controlled: Some(0x10),
            own_dead: false,
        };
        assert_eq!(
            viewpoint(0x10, Some(1), &alive, &Mine),
            Some(Viewpoint::Player(1))
        );
        assert_eq!(viewpoint(0x11, Some(2), &alive, &Mine), None);
        assert_eq!(viewpoint(0x50, None, &alive, &Mine), None, "my hero");
        assert_eq!(viewpoint(0x30, None, &alive, &Mine), None, "an NPC");
        let no_player = ViewpointFacts { me: None, ..alive };
        assert_eq!(viewpoint(0x11, Some(2), &no_player, &Mine), None);
    }

    /// My agent dead: a player of my party (`68`), or a hero / henchman of
    /// my party (`66`); others nothing.
    #[test]
    fn dead_my_party_takes_the_viewpoint() {
        let dead = ViewpointFacts {
            observer: false,
            me: Some(1),
            controlled: Some(0x10),
            own_dead: true,
        };
        assert_eq!(
            viewpoint(0x11, Some(2), &dead, &Mine),
            Some(Viewpoint::Player(2))
        );
        assert_eq!(viewpoint(0x12, Some(3), &dead, &Mine), None);
        assert_eq!(
            viewpoint(0x50, None, &dead, &Mine),
            Some(Viewpoint::Agent(0x50))
        );
        assert_eq!(viewpoint(0x30, None, &dead, &Mine), None);
        let none = ViewpointFacts {
            controlled: None,
            ..dead
        };
        assert_eq!(viewpoint(0x50, None, &none, &Mine), None);
    }
}
