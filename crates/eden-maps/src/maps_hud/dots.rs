//! The maps' agent dots: the player sample, the gather over the tag view's
//! agents (and the observer's table agents), and the agent appearance
//! rules: with them on, the compass draws each agent as its rules' shapes
//! (GWToolbox's markers) in place of the dot sprite.

use std::collections::BTreeMap;

use eden_client::agent_text::filter::{CharType, LIVING_TYPE_WORD};
use eden_client::maps::compass::symbols::Triangles;
use eden_client::maps::compass::{CompassBasis, GamePos, Rect4f};
use eden_client::maps::dots::{Dot, DotAgent, DotFrame, TargetRing, gather_by};
use eden_client::maps::transform::world_to_compass;
use eden_client::maps::world_map::{AgentSample, PlayerSample};
use eden_client::target_cycle::type_word;

use eden_base::saved_file::Held;

use eden_base::saved_file::Saved;

use eden_base::saved_file::write;
use eden_base::world_types::AgentType;

use eden_base::world_types::TagAgent;

use eden_base::world_types::TagView;

/// The player's world-space position's inputs from the tag view: the
/// controlled agent's drawn position (its facing is not read), the
/// camera vector, the map rect query (zero without a map).
pub(super) fn player_sample(view: Option<&TagView>, map: Option<[f32; 4]>) -> PlayerSample {
    let [x0, y0, x1, y1] = map.unwrap_or_default();
    PlayerSample {
        agent: view.and_then(|v| v.viewpoint).map(|[x, y, _]| AgentSample {
            pos: GamePos { x, y },
            facing: 0.0,
        }),
        camera: view.map_or([0.0, 0.0], |v| {
            [
                v.camera.target[0] - v.camera.eye[0],
                v.camera.target[1] - v.camera.eye[1],
            ]
        }),
        map_rect: Rect4f { x0, y0, x1, y1 },
    }
}

/// The gather over the tag view's agents, each as the name tags read it
/// (`types`: `crate::world_ui::name_tags`'s `char_type` — the session's relation,
/// class flags, own and dead bits — and its player's party size); an agent
/// the tags did not type is a living character, a player or not, with no
/// relation (only the players' shortcuts pass). The viewpoint agent is the
/// one drawn at `view.viewpoint` (the view carries no id); the target is the
/// selection (the active selection); `map` is the instance's type.
pub(super) fn dots(
    view: &TagView,
    types: &BTreeMap<u32, AgentType>,
    (origin, basis): (GamePos, CompassBasis),
    (rotation_locked, rules): (
        bool,
        Option<(
            &eden_client::qol::agent_appearance::Rules,
            eden_client::qol::agent_appearance::Defaults,
        )>,
    ),
    (map, show_hidden): (eden_client::agent_text::filter::MissionMap, bool),
) -> (Vec<Dot>, Option<TargetRing>, Triangles) {
    let agents = dot_agents(view, types);
    let frame = DotFrame {
        origin,
        basis,
        viewpoint: viewpoint_agent(view),
        rotation_locked,
        target: view.agents.iter().find(|a| a.selected).map(|a| a.id),
        map,
        party_size: 1,
        show_hidden,
    };
    // Without the rules: the client's dot sprites, in the colours the tags typed
    // (a team's on a map with teams).
    let Some((rules, defaults)) = rules else {
        set_appearance_target(None);
        let (dots, ring) = gather_by(&agents, &frame, |a| types.get(&a.id).map(|t| t.consider));
        return (dots, ring, Triangles::default());
    };
    let key_of = |a: &eden_client::maps::dots::DotAgent| match_key(view, types, frame.target, a);
    let team_of = |id: u32| types.get(&id).filter(|t| t.object.is_none())?.team;
    // The target's resolve, for the window's readout.
    set_appearance_target(
        frame
            .target
            .and_then(|t| agents.iter().find(|a| a.id == t))
            .map(|a| {
                let matched = rules.matches(&key_of(a));
                let appearance = eden_client::qol::agent_appearance::resolve_in_team(
                    &matched,
                    &defaults,
                    (true, false),
                    team_of(a.id),
                );
                (a.id, matched.len(), appearance)
            }),
    );
    // Each drawn dot's appearance and its queue, for the markers.
    let drawn = std::cell::RefCell::new(Vec::new());
    let seen = std::cell::RefCell::new(std::collections::BTreeSet::new());
    let queued = |a: &eden_client::maps::dots::DotAgent, object: bool| {
        use eden_client::agent_text::filter::status;
        let key = key_of(a);
        let (matched, selectable) = rules.matches_selectable(&key);
        let targeted = Some(a.id) == frame.target;
        let appearance = eden_client::qol::agent_appearance::resolve_in_team(
            &matched,
            &defaults,
            (targeted, false),
            team_of(a.id),
        );
        let queue = draw_queue(QueueInput {
            controlled: Some(a.id) == frame.viewpoint,
            target: targeted && selectable,
            object,
            player: a.ty.player,
            dead: a.ty.status & status::DEAD != 0,
            marked: key.flags & eden_client::qol::agent_appearance::flag::MARKED != 0 && selectable,
            first_rule: matched.first().and_then(|r| rules.index_of(r)),
        });
        // One entry per agent, as `AgentRenderer` enqueues each once (a
        // character the client's passes meet twice keeps its first).
        if let Some(queue) = queue
            && seen.borrow_mut().insert(a.id)
        {
            drawn.borrow_mut().push((queue, a.id, a.pos, appearance));
        }
        appearance
    };
    // GWToolbox's minimap draws the gadgets and items too (`AgentRenderer`:
    // a rule's appearance, else the default); the client's passes admit no
    // object, so they take no dot.
    for a in agents
        .iter()
        .filter(|a| object_of(view, types, a.id).is_some())
    {
        if world_to_compass(origin, basis, a.pos).is_some() {
            queued(a, true);
        }
    }
    let gathered = std::cell::Cell::new(0usize);
    let (dots, ring) = gather_by(&agents, &frame, |a| {
        gathered.set(gathered.get().saturating_add(1));
        Some(queued(a, false).layers[0].color)
    });
    // GWToolbox's markers replace the dot sprites: every layer's shape at
    // its size, turned by the agent's facing, in its queues' order.
    let mut markers = eden_client::maps::compass::symbols::Triangles::default();
    let mut drawn = drawn.into_inner();
    drawn.sort_by_key(|&(queue, ..)| queue);
    let drawn_count = gathered.get();
    for (_, id, pos, appearance) in drawn {
        let facing = view
            .agents
            .iter()
            .find(|t| t.id == id)
            .map_or([1.0, 0.0], |t| t.facing);
        eden_client::maps::compass::markers::appearance(
            &mut markers,
            [pos.x, pos.y],
            facing,
            &appearance,
        );
    }
    let markers = eden_client::maps::compass::symbols::on_compass(&markers, origin, basis);
    // The hidden agents' dots (after the gathered ones) stay sprites.
    let hidden = dots
        .get(drawn_count..)
        .map_or_else(Vec::new, <[Dot]>::to_vec);
    (hidden, ring, markers)
}

/// [`dots`]' rule key of `a`: a gadget's or item's the name tags' key, else
/// the dot's key with what the tags typed (identifier, profession, encoded
/// name, boss glow, wielded weapon, combat alert, `/marktarget`).
fn match_key(
    view: &TagView,
    types: &BTreeMap<u32, AgentType>,
    target: Option<u32>,
    a: &eden_client::maps::dots::DotAgent,
) -> eden_client::qol::agent_appearance::MatchKey {
    // A gadget or item: the name tags' key.
    if let Some((tag, object)) = object_of(view, types, a.id) {
        return tag_key(tag, object, target, 0);
    }
    // The identifier and profession the tags typed.
    // And the encoded name the tags read.
    let ids = types
        .get(&a.id)
        .map_or((0, 0, 0), |t| (t.identifier, t.profession, t.enc_name));
    let mut key = eden_client::maps::dots::appearance_key(a, target, ids);
    // The boss glow the tags typed.
    if types.get(&a.id).is_some_and(|t| t.boss) {
        key.flags |= eden_client::qol::agent_appearance::flag::BOSS;
    }
    // A wielded weapon.
    if types.get(&a.id).is_some_and(|t| t.weapon) {
        key.flags |= eden_client::qol::agent_appearance::flag::WEAPON;
    }
    // The combat bit (the agent's combat alert).
    if types.get(&a.id).is_some_and(|t| t.combat) {
        key.flags |= eden_client::qol::agent_appearance::flag::COMBAT;
    }
    // `/marktarget`.
    if let Some(t) = types.get(&a.id) {
        key.flags |= marked_flag(a.id, t);
    }
    key
}

/// Where GWToolbox's minimap draws an agent (`AgentRenderer`'s queues, drawn
/// in this order): dead characters, then the other agents, then the
/// rule-matched ones (a later rule first, so the first rule's lands on
/// top), the marked (alive only), the target unless a player, the players,
/// a player target, and the controlled character last. `None`: not drawn
/// (a dead marked character).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum DrawQueue {
    Dead,
    Other,
    /// By the first matching rule's index, descending.
    Custom(std::cmp::Reverse<usize>),
    Marked,
    Target,
    Player,
    PlayerTarget,
    Controlled,
}

/// What the queue reads of one agent.
#[derive(Clone, Copy, Debug)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "the queue's independent tests"
)]
struct QueueInput {
    controlled: bool,
    /// The target, and the rules leave it selectable (`IsSelectable`).
    target: bool,
    object: bool,
    player: bool,
    dead: bool,
    /// Marked, and selectable.
    marked: bool,
    /// The first matching rule's index.
    first_rule: Option<usize>,
}

fn draw_queue(a: QueueInput) -> Option<DrawQueue> {
    let custom = || {
        a.first_rule.map_or(DrawQueue::Other, |i| {
            DrawQueue::Custom(std::cmp::Reverse(i))
        })
    };
    Some(if a.controlled {
        DrawQueue::Controlled
    } else if a.target {
        if a.player && !a.object {
            DrawQueue::PlayerTarget
        } else {
            DrawQueue::Target
        }
    } else if a.object {
        custom()
    } else if a.marked {
        if a.dead {
            return None;
        }
        DrawQueue::Marked
    } else if a.player {
        DrawQueue::Player
    } else if a.dead {
        DrawQueue::Dead
    } else {
        custom()
    })
}

/// The tag view agent `id` and its typing when the tags typed it a gadget or
/// a ground item.
fn object_of<'a>(
    view: &'a TagView,
    types: &'a BTreeMap<u32, AgentType>,
    id: u32,
) -> Option<(&'a TagAgent, &'a AgentType)> {
    let object = types.get(&id).filter(|t| t.object.is_some())?;
    Some((view.agents.iter().find(|a| a.id == id)?, object))
}

/// The compass's target as the Agent Appearance
/// window's readout reads it (agent id, matching rules, appearance; `None`
/// with no target or the compass's agent appearance off). One value written
/// by the compass each frame, as [`APPEARANCE_GENERATION`] is.
pub static APPEARANCE_TARGET: std::sync::Mutex<
    Option<(u32, usize, eden_client::qol::agent_appearance::Appearance)>,
> = std::sync::Mutex::new(None);

fn set_appearance_target(t: Option<(u32, usize, eden_client::qol::agent_appearance::Appearance)>) {
    if let Ok(mut slot) = APPEARANCE_TARGET.lock() {
        *slot = t;
    }
}

/// Observer mode's mission-map dots: every agent of the table,
/// drawn or not (the agent enumeration; the drawn ones alone
/// offline), through the agent-dots layer's passes, coloured as the tags typed
/// it (`AgentType::consider`, the consider colour with the team arm); an
/// untyped one by its relation alone.
pub(super) fn mission_dots(
    view: &TagView,
    types: &BTreeMap<u32, AgentType>,
    map: eden_client::agent_text::filter::MissionMap,
) -> Vec<eden_client::maps::mission_map::layers::MapDot> {
    let agents = table_dot_agents(view, types);
    eden_client::maps::mission_map::layers::agent_dots(&agents, |a| {
        types.get(&a.id).map_or_else(
            || {
                let size = a.party_size.unwrap_or(1);
                eden_client::agent_text::filter::consider_colour(&a.ty, map, size)
            },
            |t| t.consider,
        )
    })
}

/// Bumped by every save of the rules file
/// ([`save_appearance_rules`]); the compass recompiles on a change. One
/// counter, not state: the file is the state.
pub static APPEARANCE_GENERATION: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);

/// GWToolbox's marked targets (`/marktarget`), read by the compass's and
/// the name tags' keys; one set, as [`APPEARANCE_TARGET`] is one value.
pub static MARKED_TARGETS: std::sync::Mutex<
    eden_client::qol::agent_appearance::marks::MarkedTargets,
> = std::sync::Mutex::new(eden_client::qol::agent_appearance::marks::MarkedTargets::new());

/// What a typed agent is, as a mark holds it (`MarkedTarget`).
pub const fn mark_of(typed: &AgentType) -> eden_client::qol::agent_appearance::marks::Mark {
    eden_client::qol::agent_appearance::marks::Mark {
        object: typed.object,
        identifier: typed.identifier,
        enc_name: typed.enc_name,
    }
}

/// GWToolbox's `RefreshMatches` key for a tag's agent: the compass's key
/// (`maps::dots::appearance_key`, the typed boss, weapon and combat
/// states, a `/marktarget` mark), a gadget or item as its own type with no
/// allegiance (a selectable gadget targettable), and a player's `relations`
/// (`WorldUi::tag_relations`). The compass keys its gadgets and items here.
pub fn tag_key(
    agent: &TagAgent,
    typed: &AgentType,
    target: Option<u32>,
    relations: u32,
) -> eden_client::qol::agent_appearance::MatchKey {
    use eden_client::qol::agent_appearance::{AgentType as Kind, flag};
    let dot = eden_client::maps::dots::DotAgent {
        id: agent.id,
        pos: eden_client::maps::transform::GamePos {
            x: agent.position[0],
            y: agent.position[1],
        },
        ty: typed.ty,
        party_size: Some(typed.party_size),
    };
    let mut key = eden_client::maps::dots::appearance_key(
        &dot,
        target,
        (typed.identifier, typed.profession, typed.enc_name),
    );
    for (on, bit) in [
        (typed.boss, flag::BOSS),
        (typed.weapon, flag::WEAPON),
        (typed.combat, flag::COMBAT),
    ] {
        if on {
            key.flags |= bit;
        }
    }
    // `/marktarget`.
    key.flags |= marked_flag(agent.id, typed);
    let object = match typed.object {
        Some(type_word::GADGET) => Some(Kind::Gadget),
        Some(type_word::ITEM) => Some(Kind::Item),
        _ => None,
    };
    if let Some(kind) = object {
        key.kind = kind;
        key.allegiance = None;
        key.relations = 0;
        // A gadget the gadget filter admits: the gadget type test's
        // selectable bits (`TagAgent::pickable`).
        if kind == Kind::Gadget && agent.pickable {
            key.flags |= flag::TARGETTABLE;
        }
    } else if key.kind == Kind::Player {
        key.relations |= relations;
    }
    key
}

/// `flag::MARKED` when `agent` (typed as `typed`) is marked; a stale mark
/// is dropped.
pub fn marked_flag(agent: u32, typed: &AgentType) -> u32 {
    let marked = MARKED_TARGETS
        .lock()
        .is_ok_and(|mut m| m.is_marked(agent, mark_of(typed)));
    if marked {
        eden_client::qol::agent_appearance::flag::MARKED
    } else {
        0
    }
}

/// The marks' change count (a change re-sends the tags).
pub fn marks_generation() -> u64 {
    MARKED_TARGETS.lock().map_or(0, |m| m.generation())
}

/// The Agent Appearance rules compiled for one map (`RebuildRuleMatchers`:
/// a rule's map ids and outpost-only switch read the current map), compiled
/// again on a save ([`APPEARANCE_GENERATION`]) or a map change.
#[derive(Debug, Default)]
pub struct AppearanceRules {
    /// The generation, map id and outpost state compiled for.
    key: Option<(u64, u32, bool)>,
    rules: eden_client::qol::agent_appearance::Rules,
}

impl AppearanceRules {
    /// The rules for `map` (mission id, 0 unknown) and `outpost`, and whether
    /// they were compiled again past the first time.
    pub fn get(
        &mut self,
        map: u32,
        outpost: bool,
    ) -> (&eden_client::qol::agent_appearance::Rules, bool) {
        self.get_with(map, outpost, || appearance_rules(&mut Held::default()))
    }

    /// [`Self::get`] with the rules from `load` (tests).
    pub fn get_with(
        &mut self,
        map: u32,
        outpost: bool,
        load: impl FnOnce() -> Vec<eden_client::qol::agent_appearance::Rule>,
    ) -> (&eden_client::qol::agent_appearance::Rules, bool) {
        let generation = APPEARANCE_GENERATION.load(std::sync::atomic::Ordering::Relaxed);
        let key = Some((generation, map, outpost));
        let changed = self.key != key;
        let again = changed && self.key.is_some();
        if changed {
            self.rules = eden_client::qol::agent_appearance::Rules::compile(load(), map, outpost);
            self.key = key;
        }
        (&self.rules, again)
    }

    /// The compiled rules, if compiled.
    pub fn compiled(&self) -> Option<&eden_client::qol::agent_appearance::Rules> {
        self.key.map(|_| &self.rules)
    }
}

/// The Agent Appearance window's edit, saved as the
/// rules file (`rules_file::to_json`); a failure is reported. The compass
/// reads it again ([`APPEARANCE_GENERATION`]).
pub fn save_appearance_rules(
    held: &mut Held,
    rules: &mut Vec<eden_client::qol::agent_appearance::Rule>,
) {
    if let Some(path) = eden_base::profile::local_file(APPEARANCE_ENV, APPEARANCE_FILE) {
        save_rules_at(&path, held, rules);
    }
    APPEARANCE_GENERATION.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

/// `rules` to `path`. Once a held file reads, its rules replace `rules`,
/// whose edit was made on the defaults.
fn save_rules_at(
    path: &std::path::Path,
    held: &mut Held,
    rules: &mut Vec<eden_client::qol::agent_appearance::Rule>,
) {
    use eden_client::qol::agent_appearance::rules_file;
    match held.before_save(path, APPEARANCE_MAX_BYTES, rules_file::parse) {
        Saved::Unreadable(_) => {}
        Saved::Loaded(Some(on_disk)) => *rules = on_disk,
        Saved::Loaded(None) | Saved::Absent => write(path, &rules_file::to_json(rules)),
    }
}

/// The Agent Appearance rules file's variable and
/// its name in Eden's settings folder (GWToolbox's `"Game Settings"`
/// section format, `qol::agent_appearance::rules_file`).
const APPEARANCE_ENV: &str = "EDEN_AGENT_APPEARANCE";

const APPEARANCE_FILE: &str = "agent-appearance.json";
/// The most bytes read of it: the most the JSON reader takes.
const APPEARANCE_MAX_BYTES: u64 = eden_client::qol::builds::json::MAX_INPUT as u64;

/// The rules file's rules; GWToolbox's seeded defaults when it is absent,
/// has no `appearance_rules`, or will not parse (reported).
pub fn appearance_rules(held: &mut Held) -> Vec<eden_client::qol::agent_appearance::Rule> {
    eden_base::profile::local_file(APPEARANCE_ENV, APPEARANCE_FILE).map_or_else(
        || eden_client::qol::agent_appearance::default_rules(100.0),
        |path| rules_at(&path, held),
    )
}

/// [`appearance_rules`] of the file at `path`.
fn rules_at(
    path: &std::path::Path,
    held: &mut Held,
) -> Vec<eden_client::qol::agent_appearance::Rule> {
    use eden_client::qol::agent_appearance::{default_rules, rules_file};
    held.load(path, APPEARANCE_MAX_BYTES, rules_file::parse)
        .flatten()
        .unwrap_or_else(|| default_rules(100.0))
}

/// The viewpoint agent: the drawn agent at `view.viewpoint` (the view carries
/// no id).
pub(super) fn viewpoint_agent(view: &TagView) -> Option<u32> {
    let p = view.viewpoint?.map(f32::to_bits);
    view.agents
        .iter()
        .find(|a| a.position.map(f32::to_bits) == p)
        .map(|a| a.id)
}

/// The table's agents as the dots read them: a drawn one where it is drawn,
/// any other at its table point (`types`: the name tags' typing, the table's
/// included); the drawn agents when there is no table (the offline set).
fn table_dot_agents(view: &TagView, types: &BTreeMap<u32, AgentType>) -> Vec<DotAgent> {
    let drawn = dot_agents(view, types);
    if view.table.is_empty() {
        return drawn;
    }
    view.table
        .iter()
        .map(|t| {
            drawn
                .iter()
                .find(|d| d.id == t.id)
                .copied()
                .unwrap_or_else(|| {
                    let known = types.get(&t.id);
                    DotAgent {
                        id: t.id,
                        pos: GamePos {
                            x: t.position[0],
                            y: t.position[1],
                        },
                        ty: known.map_or(
                            CharType {
                                type_word: LIVING_TYPE_WORD,
                                player: t.player,
                                ..CharType::default()
                            },
                            |k| k.ty,
                        ),
                        party_size: known.map(|k| k.party_size),
                    }
                })
        })
        .collect()
}

/// The tag view's agents as the dots read them (`types`: the name tags'
/// typing).
fn dot_agents(view: &TagView, types: &BTreeMap<u32, AgentType>) -> Vec<DotAgent> {
    view.agents
        .iter()
        .map(|a| {
            let known = types.get(&a.id);
            DotAgent {
                id: a.id,
                pos: GamePos {
                    x: a.position[0],
                    y: a.position[1],
                },
                ty: known.map_or(
                    CharType {
                        type_word: LIVING_TYPE_WORD,
                        player: a.player,
                        ..CharType::default()
                    },
                    |t| t.ty,
                ),
                party_size: known.map(|t| t.party_size),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A view of `agents` and the map's `table`, looking north from the
    /// origin.
    fn view(
        agents: Vec<eden_base::world_types::TagAgent>,
        table: Vec<eden_base::world_types::TableAgent>,
    ) -> TagView {
        TagView {
            camera: eden_client::pick::PickCamera {
                eye: [0.0, 0.0, -100.0],
                target: [0.0, 100.0, -100.0],
                up: [0.0, 0.0, -1.0],
                fov_y_radians: 1.0,
                aspect: 1.0,
                far: 48_000.0,
            },
            viewpoint: None,
            viewpoint_plane: 0,
            own: None,
            agents,
            table,
        }
    }

    /// A rule with map ids matches on its maps only, and an outpost-only
    /// rule in an outpost only; the rules compile again when the map
    /// changes, not while it stays. **Fails if** the rules compile for map
    /// 0 again, or a map change keeps the old map's rules.
    #[test]
    fn a_map_limited_rule_matches_on_its_map_only() {
        use eden_client::qol::agent_appearance::{AgentType, MatchKey, Rule, type_bit};
        let load = || {
            vec![
                Rule {
                    map_ids: vec![248],
                    agent_types: type_bit(AgentType::Npc),
                    override_text_color: true,
                    color_text: 0xff00_ffff,
                    ..Rule::default()
                },
                Rule {
                    outpost_only: true,
                    agent_types: type_bit(AgentType::Npc),
                    override_text_color: true,
                    color_text: 0xffff_00ff,
                    ..Rule::default()
                },
            ]
        };
        let key = MatchKey {
            kind: AgentType::Npc,
            ..MatchKey::default()
        };
        let mut cache = AppearanceRules::default();
        let colour = |cache: &mut AppearanceRules, map, outpost| {
            let (rules, again) = cache.get_with(map, outpost, load);
            (
                eden_client::qol::name_colours::tag_colour(&rules.matches(&key)),
                again,
            )
        };
        assert_eq!(colour(&mut cache, 248, false), (Some(0xff00_ffff), false));
        assert_eq!(
            colour(&mut cache, 248, false),
            (Some(0xff00_ffff), false),
            "kept"
        );
        assert_eq!(colour(&mut cache, 249, false), (None, true), "another map");
        assert_eq!(
            colour(&mut cache, 249, true),
            (Some(0xffff_00ff), true),
            "an outpost"
        );
        assert_eq!(colour(&mut cache, 0, false), (None, true), "no map known");
    }

    fn player(id: u32, position: [f32; 3]) -> TagAgent {
        TagAgent {
            id,
            position,
            height: 0.0,
            facing: [1.0, 0.0],
            hovered: false,
            selected: false,
            player: true,
            name: None,
            plate: None,
            kind: None,
            pickable: true,
        }
    }

    /// GWToolbox's minimap queue order: dead, other, rule-matched (a later
    /// rule under an earlier one), marked, target, players, a player
    /// target, the controlled character; an object goes by its rules even
    /// when marked; a dead marked character is not drawn; an unselectable
    /// target queues as any agent. **Fails if** the order or a branch
    /// differs from `AgentRenderer`'s.
    #[test]
    fn the_compass_draws_in_gwtoolboxs_queue_order() {
        use std::cmp::Reverse;
        let base = QueueInput {
            controlled: false,
            target: false,
            object: false,
            player: false,
            dead: false,
            marked: false,
            first_rule: None,
        };
        let q = |f: fn(&mut QueueInput)| {
            let mut a = base;
            f(&mut a);
            draw_queue(a)
        };
        let order = [
            q(|a| a.dead = true),
            q(|_| {}),
            q(|a| a.first_rule = Some(5)),
            q(|a| a.first_rule = Some(1)),
            q(|a| a.marked = true),
            q(|a| a.target = true),
            q(|a| a.player = true),
            q(|a| {
                a.player = true;
                a.target = true;
            }),
            q(|a| {
                a.controlled = true;
                a.target = true;
            }),
        ];
        assert!(order.iter().all(Option::is_some));
        assert!(order.is_sorted(), "{order:?}");
        assert_eq!(
            q(|a| a.first_rule = Some(1)),
            Some(DrawQueue::Custom(Reverse(1)))
        );
        assert_eq!(
            q(|a| {
                a.object = true;
                a.marked = true;
            }),
            Some(DrawQueue::Other),
            "an object by its rules"
        );
        assert_eq!(
            q(|a| {
                a.marked = true;
                a.dead = true;
            }),
            None
        );
        assert_eq!(
            q(|a| {
                a.player = true;
                a.dead = true;
            }),
            Some(DrawQueue::Player),
            "a dead player is a player"
        );
    }

    /// GWToolbox's minimap draws gadgets and items (`AgentRenderer`): with
    /// the rules on, a gadget in the compass takes a marker (the default
    /// one, or its gadget rule's colour) and no dot sprite; one past the
    /// rim takes nothing.
    /// **Fails if** the compass keys only characters again.
    #[test]
    fn the_compass_marks_gadgets_with_their_rules() {
        use eden_client::qol::agent_appearance::{AgentType as Kind, Rule, Rules, type_bit};
        const COLOUR: u32 = 0xff12_3456;
        let rules = Rules::compile(
            vec![Rule {
                agent_types: type_bit(Kind::Gadget),
                override_color: true,
                color: COLOUR,
                ..Rule::default()
            }],
            0,
            false,
        );
        let defaults = eden_client::qol::agent_appearance::defaults::from_prefs(
            &eden_client::options::OptionsPrefs::new(),
        );
        let gadget = |id, position| TagAgent {
            player: false,
            ..player(id, position)
        };
        let gadget_type = AgentType {
            ty: CharType::default(),
            party_size: 1,
            consider: 0,
            team: None,
            word: 0,
            health: 1.0,
            living: false,
            object: Some(eden_client::target_cycle::type_word::GADGET),
            identifier: 8141,
            profession: 0,
            boss: false,
            weapon: false,
            combat: false,
            enc_name: 0,
        };
        let types: BTreeMap<u32, AgentType> =
            [(7, gadget_type), (8, gadget_type)].into_iter().collect();
        let run = |agents, rules: &Rules| {
            let view = view(agents, Vec::new());
            dots(
                &view,
                &types,
                (GamePos { x: 0.0, y: 0.0 }, CompassBasis { x: 1.0, y: 0.0 }),
                (false, Some((rules, defaults))),
                (
                    eden_client::agent_text::filter::MissionMap::Explorable,
                    false,
                ),
            )
        };
        let (sprites, _, near) = run(vec![gadget(7, [100.0, 200.0, 0.0])], &rules);
        assert!(sprites.is_empty(), "no dot sprite");
        assert!(!near.positions.is_empty(), "a marker");
        let (_, _, plain) = run(
            vec![gadget(7, [100.0, 200.0, 0.0])],
            &Rules::compile(Vec::new(), 0, false),
        );
        assert!(!plain.positions.is_empty(), "no rule: the default marker");
        assert_ne!(plain.colours, near.colours, "the gadget rule's colour");
        let (_, _, both) = run(
            vec![
                gadget(7, [100.0, 200.0, 0.0]),
                gadget(8, [90_000.0, 0.0, 0.0]),
            ],
            &rules,
        );
        assert_eq!(both, near, "past the rim: nothing");
        let (_, _, twice) = run(
            vec![
                gadget(7, [100.0, 200.0, 0.0]),
                gadget(7, [100.0, 200.0, 0.0]),
            ],
            &rules,
        );
        assert_eq!(twice, near, "an agent met twice is queued once");
    }

    /// On a map with teams an agent's dot has its team's colour on the compass,
    /// as on the mission map: over its relation's without the rules, over the
    /// seeded rules' with them. A rule of the player's own wins.
    ///
    /// Fails when `gather_by` runs without the typed colour, `team_of` is
    /// always `None`, or `seeded_colour` is always `true` or `false`.
    #[test]
    fn the_compass_shows_the_teams_colours() {
        use eden_client::agent_text::filter::{MissionMap, Relation};
        use eden_client::qol::agent_appearance::{Rule, Rules, default_rules, type_bit};
        const BLUE: u32 = 0xff00_00ff;
        const OWN_RULE: u32 = 0xff12_3456;
        let agent_type = |team: Option<u32>| AgentType {
            ty: CharType {
                type_word: LIVING_TYPE_WORD,
                relation: Some(Relation::Ally),
                player: true,
                ..CharType::default()
            },
            party_size: 1,
            consider: team.unwrap_or(eden_client::agent_text::filter::consider::FRIENDLY),
            team,
            word: 0,
            health: 1.0,
            living: true,
            object: None,
            identifier: 0,
            profession: 0,
            boss: false,
            weapon: false,
            combat: false,
            enc_name: 0,
        };
        let view = view(vec![player(7, [100.0, 200.0, 0.0])], Vec::new());
        let run = |team, rules: Option<&Rules>| {
            let defaults = eden_client::qol::agent_appearance::defaults::from_prefs(
                &eden_client::options::OptionsPrefs::new(),
            );
            let types = std::iter::once((7, agent_type(team))).collect();
            let (dots, _, markers) = dots(
                &view,
                &types,
                (GamePos { x: 0.0, y: 0.0 }, CompassBasis { x: 1.0, y: 0.0 }),
                (false, rules.map(|r| (r, defaults))),
                (MissionMap::Explorable, false),
            );
            let map = mission_dots(&view, &types, MissionMap::Explorable);
            (dots, markers.colours, map.first().map(|d| d.colour))
        };
        let (sprites, _, on_map) = run(Some(BLUE), None);
        assert_eq!(sprites.first().map(|d| d.colour), Some(BLUE));
        assert_eq!(on_map, Some(BLUE), "the mission map's");
        let (sprites, ..) = run(None, None);
        assert_ne!(sprites.first().map(|d| d.colour), Some(BLUE), "no team");

        let seeded = Rules::compile(default_rules(100.0), 0, false);
        let (_, plain, _) = run(None, Some(&seeded));
        let (_, blue, _) = run(Some(BLUE), Some(&seeded));
        assert!(!blue.is_empty() && blue != plain, "over the seeded colour");
        let bare = Rules::compile(Vec::new(), 0, false);
        assert_eq!(run(Some(BLUE), Some(&bare)).1, blue, "the team's alone");

        let mut own = default_rules(100.0);
        own.insert(
            0,
            Rule {
                agent_types: type_bit(eden_client::qol::agent_appearance::AgentType::Player),
                override_color: true,
                color: OWN_RULE,
                ..Rule::default()
            },
        );
        let own = Rules::compile(own, 0, false);
        let (_, ruled, _) = run(Some(BLUE), Some(&own));
        assert_ne!(ruled, blue, "the player's rule wins");
        assert_eq!(ruled, run(None, Some(&own)).1);
    }

    /// The observer mission map dots every agent of the table
    /// (the agent enumeration), not only the drawn ones; a
    /// drawn one sits where it is drawn, another at its table point.
    /// **Fails if** the dots come from the drawn agents alone.
    #[test]
    fn the_observer_map_dots_the_tables_undrawn_agents() {
        use eden_base::world_types::TableAgent;
        let view = view(
            vec![player(3, [10.0, 20.0, 0.0])],
            vec![
                TableAgent {
                    id: 3,
                    position: [11.0, 21.0],
                    player: true,
                },
                TableAgent {
                    id: 9,
                    position: [5_000.0, -7_000.0],
                    player: true,
                },
            ],
        );
        let dots = mission_dots(
            &view,
            &BTreeMap::new(),
            eden_client::agent_text::filter::MissionMap::Explorable,
        );
        let at = |id: u32| {
            dots.iter()
                .find(|d| d.agent == id)
                .map(|d| [d.pos.x, d.pos.y])
        };
        assert_eq!(at(3), Some([10.0, 20.0]), "drawn: its drawn point");
        assert_eq!(at(9), Some([5_000.0, -7_000.0]), "undrawn: its table point");
    }

    /// Catches the player's rules replaced by the defaults and one edit when
    /// the rules file did not read, and the edit written over them once it
    /// reads.
    ///
    /// Fails if the save does not ask `Held`.
    #[test]
    fn an_unreadable_rules_file_is_kept_and_taken_in_once_it_reads() {
        use eden_client::qol::agent_appearance::{Rule, rules_file};
        let path =
            std::env::temp_dir().join(format!("eden-rules-held-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let mut held = Held::default();
        let mut mine = vec![Rule {
            name: "Mine".to_owned(),
            ..Rule::default()
        }];
        save_rules_at(&path, &mut held, &mut mine);
        let good = std::fs::read(&path).expect("an absent file is created");

        let bad = b"{ \"appearance_rules\": ";
        std::fs::write(&path, bad).expect("write");
        let mut shown = rules_at(&path, &mut held);
        shown.truncate(1);
        save_rules_at(&path, &mut held, &mut shown);
        assert_eq!(std::fs::read(&path).expect("read"), bad);

        std::fs::write(&path, &good).expect("write");
        save_rules_at(&path, &mut held, &mut shown);
        assert_eq!(std::fs::read(&path).expect("read"), good);
        let text = String::from_utf8(good).expect("text");
        assert_eq!(Some(shown), rules_file::parse(&text).expect("parses"));
        let _ = std::fs::remove_file(&path);
    }
}
