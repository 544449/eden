//! The agents' name tags: the session's name context, each agent's type
//! and name flag word, the tags made, recoloured and placed, the ground
//! items' names and the alert set the types read.

use std::collections::{BTreeMap, BTreeSet};

use eden_client::agent_text::filter::{
    CharType, LIVING_TYPE_WORD, MissionMap, char_test_type, consider_colour,
};
use eden_client::agent_text::names::synthetic_name;
use eden_client::agent_text::{CharText, name_flag, place};
use eden_client::target_cycle::{object_test, type_word};
use eden_client::ui_strings::{StringService, WireText};
use eden_ui::game::agent_text::TagInput;
use eden_ui::game::{Resources, Tree};

use super::{AgentType, NameContext, TagAgent, TagView, WorldUi};
use eden_feeds::chat_feed::Sinks;
pub(crate) use eden_maps::maps_hud::dots::tag_key;

/// `32`'s model id without its type tag (`0x2000_0000` NPC, `0x3000_0000`
/// player): GWCA's `player_number`.
const MODEL_ID_MASK: u32 = 0x0FFF_FFFF;

/// The shot page with a name tag per category ([`WorldUi::tag_rules_shot_frame`]).
pub(super) const RULES_SHOT_PAGE: &str = "hud_name_tag_rules";

/// The shot page's first invented agent id.
const SHOT_AGENT: u32 = 0x7f00;

/// A shot key: `kind`, allegiance, relations.
const fn shot_key(
    kind: eden_client::qol::agent_appearance::AgentType,
    allegiance: Option<u8>,
    relations: u32,
) -> eden_client::qol::agent_appearance::MatchKey {
    eden_client::qol::agent_appearance::MatchKey {
        kind,
        identifier: 0,
        allegiance,
        profession: 0,
        flags: 0,
        relations,
        enc_name: 0,
    }
}

/// The shot page's tags: an invented name, its agent's key, the client's
/// tag colour (`agent_text::filter::consider`; an item's common white).
const SHOT_TAGS: [(&str, eden_client::qol::agent_appearance::MatchKey, u32); 13] = {
    use eden_client::agent_text::filter::{GADGET_TAG_COLOUR, consider};
    use eden_client::qol::agent_appearance::{AgentType as K, relation as r};
    [
        ("Ally", shot_key(K::Npc, Some(1), 0), consider::FRIENDLY),
        ("Neutral", shot_key(K::Npc, Some(2), 0), consider::FRIENDLY),
        ("Enemy", shot_key(K::Npc, Some(3), 0), consider::ENEMY),
        ("Spirit", shot_key(K::Npc, Some(4), 0), consider::FRIENDLY),
        ("Minion", shot_key(K::Npc, Some(5), 0), consider::FRIENDLY),
        ("Merchant", shot_key(K::Npc, Some(6), 0), consider::NPC),
        ("Myself", shot_key(K::Player, None, r::ME), consider::OWN),
        ("Stranger", shot_key(K::Player, None, 0), consider::ALONE),
        (
            "Friend",
            shot_key(K::Player, None, r::FRIEND),
            consider::ALONE,
        ),
        (
            "Guildmate",
            shot_key(K::Player, None, r::GUILD),
            consider::ALONE,
        ),
        (
            "Partymate",
            shot_key(K::Player, None, r::MY_PARTY | r::IN_PARTY),
            consider::PARTY,
        ),
        ("Chest", shot_key(K::Gadget, None, 0), GADGET_TAG_COLOUR),
        ("Bow", shot_key(K::Item, None, 0), 0xFFFF_FFFF),
    ]
};

/// The shot page's example rules: type, allegiance, relation, the tag
/// colour (one per category).
const SHOT_RULES: [(
    eden_client::qol::agent_appearance::AgentType,
    Option<u8>,
    eden_client::qol::agent_appearance::Relation,
    u32,
); 9] = {
    use eden_client::qol::agent_appearance::{AgentType as K, Relation as R};
    [
        (K::Npc, Some(1), R::Any, 0xFF00_FFFF),
        (K::Npc, Some(3), R::Any, 0xFFFF_8000),
        (K::Npc, Some(6), R::Any, 0xFFFF_FFFF),
        (K::Player, None, R::Me, 0xFFFF_FF00),
        (K::Player, None, R::Friend, 0xFFFF_60FF),
        (K::Player, None, R::Guild, 0xFF40_80FF),
        (K::Player, None, R::MyParty, 0xFFA0_60FF),
        (K::Gadget, None, R::Any, 0xFFFF_4040),
        (K::Item, None, R::Any, 0xFFA0_A0A0),
    ]
};

/// One [`SHOT_RULES`] row as a rule with its name tag colour.
fn shot_rule(
    (kind, allegiance, relation, colour): (
        eden_client::qol::agent_appearance::AgentType,
        Option<u8>,
        eden_client::qol::agent_appearance::Relation,
        u32,
    ),
) -> eden_client::qol::agent_appearance::Rule {
    use eden_client::qol::agent_appearance::{Rule, allegiance_bit, type_bit};
    Rule {
        agent_types: type_bit(kind),
        allegiances: allegiance.map_or(0, allegiance_bit),
        relation,
        override_text_color: true,
        color_text: colour,
        ..Rule::default()
    }
}

/// What the pick-type test reads off a tagged agent: a living character, a player
/// or not, and — where the session has its record (`identity`) and the
/// player's team token (`own_token`) — its relation
/// (`eden_client::target_bar::relation`), class flags, and the own (`own`,
/// assumed bit) and dead status bits, as the targeting pool reads them
/// (`targeting`). No record (the offline set): no relation, so the masks admit
/// it only through their shortcuts. `quest`: the agent holds an NPC bang, so
/// its quest status bit is set (`status::QUEST`, [`WorldUi::set_quest_npcs`]).
/// Eden has no `state_word` value yet (`eden_client::agent_text::filter`'s module
/// docs).
#[allow(
    clippy::fn_params_excessive_bools,
    reason = "the typed key's modifier states"
)]
pub(super) fn char_type(
    player: bool,
    identity: Option<&eden_world::agent_view::hud::Identity>,
    own_token: Option<u32>,
    own: bool,
    dead: bool,
    quest: bool,
) -> CharType {
    use eden_client::agent_text::filter::status;
    let living = identity.filter(|i| {
        !matches!(
            i.kind,
            eden_client::world::AgentKind::Item | eden_client::world::AgentKind::Gadget(_)
        )
    });
    let mut word = 0;
    if own {
        word |= status::OWN;
    }
    if dead {
        word |= status::DEAD;
    }
    if quest {
        word |= status::QUEST;
    }
    CharType {
        type_word: LIVING_TYPE_WORD,
        relation: living.zip(own_token).map(|(i, own)| {
            eden_client::target_bar::relation(i.team_token, own, i.model_id, i.class_flags)
        }),
        status: word,
        class_flags: living.map_or(0, |i| i.class_flags),
        player,
        state_word: 0,
    }
}

/// [`typed_name_word`] for an agent with no record (the offline set's).
#[cfg(test)]
pub(super) fn name_word(
    agent: &TagAgent,
    viewpoint: Option<[f32; 3]>,
    show: u32,
    near: u32,
) -> u32 {
    let ty = char_type(agent.player, None, None, false, false, false);
    typed_name_word(agent, &ty, None, viewpoint, show, near)
}

/// `agent`'s name flag word: `0x10` hovered, `0x80`
/// selected, `0x20` within 1500 of the viewpoint, `0x400`/`0x1000` through
/// the `ShowNames`/`ShowNamesNear` masks (the pick-type test over `ty`, or for a
/// ground item or gadget over its `object` type word: the Alt hold's mask
/// carries `0x400` items and `0x200` gadgets).
pub(super) fn typed_name_word(
    agent: &TagAgent,
    ty: &CharType,
    object: Option<u32>,
    viewpoint: Option<[f32; 3]>,
    show: u32,
    near: u32,
) -> u32 {
    let test = |m: u32| object.map_or_else(|| char_test_type(m, ty), |w| object_test(m, w));
    let mut word = 0;
    if agent.hovered {
        word |= name_flag::HIGHLIGHTED;
    }
    if agent.selected {
        word |= name_flag::EVALUATED_TARGET;
    }
    if viewpoint.is_some_and(|v| place::in_range(agent.position, v)) {
        word |= name_flag::IN_RANGE;
    }
    if test(show) {
        word |= name_flag::PASSES_FILTER;
    }
    if test(near) {
        word |= name_flag::PASSES_TRANSIENT_FILTER;
    }
    word
}

impl WorldUi {
    /// The session's armed agents for this frame
    /// (`SessionWorld::armed_agents`).
    pub fn set_armed(&mut self, armed: BTreeSet<u32>) {
        self.armed = armed;
    }

    /// The session's half of this frame's name tag input, before
    /// [`Self::name_tags`]: the instance type, the records, the names.
    pub fn set_name_context(&mut self, mut context: NameContext) {
        self.inventory_host.set_mission_map(context.map);
        // The relation's own token is the session's (`242`), not the player
        // agent's spawn token; it replaces the own record's wherever Eden reads
        // it. The records map is never written; the controlled agent's record
        // takes the token where it is read ([`Self::name_identity`]).
        if let Some(token) = self.own_team_token
            && let Some(own) = context.own.as_mut()
        {
            own.team_token = token;
        }
        self.name_context = context;
    }

    /// The override as `(controlled agent, token)`, when set.
    pub fn own_token_override(&self) -> Option<(u32, u32)> {
        self.party_host.controlled().zip(self.own_team_token)
    }

    /// `name_context.identities[id]` with the controlled agent's record
    /// carrying the session's own token ([`Self::set_name_context`]).
    pub fn name_identity(&self, id: u32) -> Option<eden_world::agent_view::hud::Identity> {
        let mut identity = *self.name_context.identities.get(&id)?;
        if let Some((own, token)) = self.own_token_override()
            && own == id
        {
            identity.team_token = token;
        }
        Some(identity)
    }

    /// `242 TeamToken`, the session's own team token.
    pub fn set_own_team_token(&mut self, token: u32) {
        // Outposts show their real enemies:
        // a zero token is "none", and the agent's own token stays the
        // reading (never "everyone is an ally").
        self.own_team_token = (token != 0).then_some(token);
    }

    /// The agents whose status carries the bang's quest bit this frame (the
    /// challenge-available notify sets it, `0x0C` clears it). [`char_type`] ORs
    /// `status::QUEST` for them, which the pick-type test's mask `4` admits:
    /// the nearby-names masks (the show-names-near masks, `0x404` /
    /// `0x0A00249F`) carry it, so a quest NPC's name shows near.
    pub fn set_quest_npcs(&mut self, agents: BTreeSet<u32>) {
        self.quest_npcs = agents;
    }

    /// The ground items' names:
    /// an item agent's create data is its item id (assumed: `32`'s model field
    /// carries it, as GWToolbox's `ItemDrops` reads it). It is named with the
    /// item's coded name, flags `0xff`, or `0xfe` while reserved for another
    /// agent (`filter::item_tag`). An item the store does not know (another
    /// player's drop has no detail until the server sends one) stays unnamed.
    pub fn name_ground_items(
        &self,
        view: &mut TagView,
        identities: &BTreeMap<u32, eden_world::agent_view::hud::Identity>,
    ) {
        for agent in view.agents.iter_mut().filter(|a| a.name.is_none()) {
            if let Some(identity) = identities.get(&agent.id)
                && identity.kind == eden_client::world::AgentKind::Item
            {
                let reserved = self.item_reserved(identity.model_id, identities);
                let (flags, _) = eden_client::agent_text::filter::item_tag::of(reserved);
                agent.name = self.inventory_host.item_name(identity.model_id, flags);
            }
        }
    }

    /// The ground item's owner test in its text data for `item`: its
    /// `309` reservation's owner is a known agent other than the controlled
    /// one. The session's agents stand for the client's agent validity test.
    fn item_reserved(
        &self,
        item: u32,
        identities: &BTreeMap<u32, eden_world::agent_view::hud::Identity>,
    ) -> bool {
        let owner = self
            .inventory_host
            .reservation_owner(item)
            .map_or(0, u32::from);
        eden_client::agent_text::filter::item_reserved_for_other(
            owner,
            identities.contains_key(&owner),
            self.party_host.controlled(),
        )
    }

    /// Frame stage 6, the name tags: each drawn agent's
    /// name flag word (`name_word`) and type (`agent_types`, also the
    /// table's undrawn agents), the messages its change makes, the agents that
    /// left, coloured by the Agent Appearance rules ([`tag_key`]). Reads the
    /// map and name masks read at the frame's start, the controlled agent
    /// re-read after the party stages; runs after the party and trade stages
    /// (the bar names, the trade partner's name). The stages after it read the
    /// `agent_types` it fills.
    #[allow(clippy::too_many_lines, reason = "one tag pass")]
    #[allow(clippy::too_many_arguments, reason = "the frame-start masks")]
    pub(super) fn name_tags(
        &mut self,
        tree: &mut Tree,
        res: &mut Resources,
        service: &mut StringService,
        view: Option<&TagView>,
        map: MissionMap,
        show: u32,
        near: u32,
        controlled: Option<u32>,
    ) {
        let agents = view.map_or(&[][..], |v| v.agents.as_slice());
        // The viewpoint position: the offline set's player, else the
        // controlled agent where it is drawn.
        let viewpoint = view.and_then(|v| v.viewpoint).or_else(|| {
            agents
                .iter()
                .find(|a| Some(a.id) == controlled)
                .map(|a| a.position)
        });
        self.report_unnamed(agents);
        let mut events = Vec::new();
        self.agent_types.clear();
        // The team count. Assumed: the observed teams' count (the `429`
        // tables); 0 when nothing is observed.
        let team_count = self.hud.observed_team_count();
        // The Agent Appearance rules the tags' colours come from; a change
        // re-sends.
        let outpost = self.name_context.map == Some(MissionMap::Outpost);
        let refresh = self.qol_tag_rules(self.alcohol.mission().unwrap_or(0), outpost);
        let relations = self.tag_relations(agents);
        let target = agents.iter().find(|a| a.selected).map(|a| a.id);
        let mut tag_colours = BTreeMap::new();
        // Hiding the UI as a cinematic starts sets `Suppressed` on every
        // agent's word: no tag while a cinematic plays.
        let suppressed = if self.cinematic_playing() {
            eden_client::agent_text::name_flag::SUPPRESSED
        } else {
            0
        };
        for agent in agents {
            let mut typed = self.agent_type((agent.id, agent.player), controlled, map);
            // `GetAgentEncName`: the agent's coded name (not the plate's).
            typed.enc_name = agent.name.as_ref().map_or(0, WireText::enc_name_hash);
            let word =
                typed_name_word(agent, &typed.ty, typed.object, viewpoint, show, near) | suppressed;
            typed.word = word;
            let key = tag_key(
                agent,
                &typed,
                target,
                relations.get(&agent.id).copied().unwrap_or(0),
            );
            if let Some(colour) = self.qol_tag_colour(&key) {
                tag_colours.insert(agent.id, colour);
            }
            self.agent_types.insert(agent.id, typed);
            // The text data: a gadget's tag is yellow, a character's its
            // consider colour, an item's its name's (grey while reserved for
            // another agent).
            // The consider colour's team arm: a team map's tags in the team's
            // text colour.
            let consider = eden_client::agent_text::filter::team_consider(
                typed.consider,
                &typed.ty,
                self.party_host.stats().team(agent.id),
                map,
                self.party_host.mission_flags(),
                team_count,
            );
            let colour = eden_client::agent_text::filter::tag_colour(
                typed.object == Some(type_word::GADGET),
                consider,
            );
            let item = (typed.object == Some(type_word::ITEM)).then(|| {
                self.name_context
                    .identities
                    .get(&agent.id)
                    .is_some_and(|i| self.item_reserved(i.model_id, &self.name_context.identities))
            });
            let text = || {
                let name = agent
                    .plate
                    .clone()
                    .or_else(|| agent.name.clone())
                    .or_else(|| agent.kind.as_ref().and_then(synthetic_name))?;
                Some(match item {
                    Some(reserved) => CharText::item(name, reserved),
                    None => CharText::character(name, colour),
                })
            };
            events.extend(self.tags.set_forced(agent.id, word, refresh, text));
        }
        // The table's agents not drawn: typed for the agent enumeration's readers
        // (the observer mission map's dots), with no name word.
        for t in view.map_or(&[][..], |v| &v.table) {
            if !self.agent_types.contains_key(&t.id) {
                let typed = self.agent_type((t.id, t.player), controlled, map);
                self.agent_types.insert(t.id, typed);
            }
        }
        let present: eden_core::ids::IdSet = agents.iter().map(|a| a.id).collect();
        events.extend(self.tags.retain(|id| present.contains(&id)));
        let mut sinks = Sinks {
            service,
            strings: res.strings(),
        };
        for event in events {
            let event = eden_client::qol::name_colours::recolour_event(event, |a| {
                tag_colours.get(&a).copied()
            });
            self.names.apply(tree, &mut sinks, event);
        }
    }

    /// Each drawn player's Agent Appearance relations
    /// (`RefreshMatches`' `relations`): a friend (the friend table), a
    /// guild member (the guild roster's current names), in my party, in a
    /// party of more than one. The own character's bit is the key's.
    fn tag_relations(&self, agents: &[TagAgent]) -> BTreeMap<u32, u32> {
        use eden_client::qol::agent_appearance::relation;
        let mine: BTreeSet<u32> = self.party_host.party_members().into_iter().collect();
        let guild: BTreeSet<String> = self
            .hud
            .guild
            .roster_names()
            .into_iter()
            .map(|(_, current, _)| {
                let end = current
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(current.len());
                String::from_utf16_lossy(current.get(..end).unwrap_or_default())
            })
            .collect();
        agents
            .iter()
            .filter(|a| a.player)
            .map(|a| {
                let player = self.party_host.player_of(a.id);
                let name = player.and_then(|p| self.qol_player_name(Some(p)));
                let bits = [
                    (
                        player.is_some_and(|p| self.qol_friend_player(p)),
                        relation::FRIEND,
                    ),
                    (
                        !guild.is_empty() && name.is_some_and(|n| guild.contains(&n)),
                        relation::GUILD,
                    ),
                    (mine.contains(&a.id), relation::MY_PARTY),
                    (self.party_host.party_size_of(a.id) > 1, relation::IN_PARTY),
                ]
                .into_iter()
                .filter(|(on, _)| *on)
                .fold(0, |acc, (_, bit)| acc | bit);
                (a.id, bits)
            })
            .collect()
    }

    /// GWToolbox's rule identifier per type (`RefreshMatches`): a living
    /// agent's player number (the untagged model id), a gadget's gadget id
    /// (its create's model id), a ground item's item model id (from its
    /// high-detail record; 0 until one came).
    pub(super) fn appearance_identifier(&self, i: &eden_world::agent_view::hud::Identity) -> u32 {
        match i.kind {
            eden_client::world::AgentKind::Living => i.model_id & MODEL_ID_MASK,
            eden_client::world::AgentKind::Gadget(_) => i.model_id,
            eden_client::world::AgentKind::Item => self
                .inventory_host
                .item(i.model_id)
                .and_then(|item| item.high.as_ref())
                .map_or(0, |h| h.model_id),
            eden_client::world::AgentKind::Other(_) => 0,
        }
    }

    /// The [`RULES_SHOT_PAGE`] page: one tag per category, the left column
    /// by GWToolbox's seeded rules (the client's colours), the right by
    /// [`SHOT_RULES`] ahead of them; off the page, its tags go.
    pub(super) fn tag_rules_shot_frame(
        &mut self,
        tree: &mut Tree,
        res: &mut Resources,
        service: &mut StringService,
    ) {
        use eden_client::qol::agent_appearance::{Rules, default_rules};
        let mut events = Vec::new();
        if self.tag_rules_shot {
            let seeded = Rules::compile(default_rules(100.0), 0, false);
            let mut rules: Vec<_> = SHOT_RULES.iter().copied().map(shot_rule).collect();
            rules.extend(default_rules(100.0));
            let shot = Rules::compile(rules, 0, false);
            let rows = SHOT_TAGS.len();
            for (column, set) in [&seeded, &shot].into_iter().enumerate() {
                for (row, (label, key, client)) in SHOT_TAGS.iter().enumerate() {
                    let index = column.saturating_mul(rows).saturating_add(row);
                    let id = SHOT_AGENT.saturating_add(u32::try_from(index).unwrap_or(0));
                    let colour = eden_client::qol::name_colours::tag_colour(&set.matches(key))
                        .unwrap_or(*client);
                    let units: Vec<u16> = label.encode_utf16().collect();
                    let name = eden_client::agent_text::names::player_name(&units);
                    events.extend(self.tags.set_forced(id, name_flag::HIGHLIGHTED, true, || {
                        name.map(|n| CharText::character(n, colour))
                    }));
                }
            }
        } else {
            let first = SHOT_AGENT;
            events.extend(self.tags.retain(|id| !(first..first + 64).contains(&id)));
            if events.is_empty() {
                return;
            }
        }
        let mut sinks = Sinks {
            service,
            strings: res.strings(),
        };
        for event in events {
            self.names.apply(tree, &mut sinks, event);
        }
        self.tag_rules_shot_place(tree, res);
    }

    /// The [`RULES_SHOT_PAGE`] tags placed in two columns (again once their
    /// names land, `shot_strings_landed`); false off the page.
    pub(super) fn tag_rules_shot_place(&mut self, tree: &mut Tree, res: &mut Resources) -> bool {
        if !self.tag_rules_shot {
            return false;
        }
        let rows = SHOT_TAGS.len();
        let inputs: BTreeMap<u32, TagInput> = (0..rows.saturating_mul(2))
            .map(|i| {
                #[allow(clippy::cast_precision_loss, reason = "a row index")]
                let y = 0.65 - 0.1 * i.checked_rem(rows).unwrap_or(0) as f32;
                let x = if i < rows { -0.35 } else { 0.35 };
                let id = SHOT_AGENT.saturating_add(u32::try_from(i).unwrap_or(0));
                let input = TagInput {
                    ndc: Some([x, y]),
                    opacity: 1.0,
                };
                (id, input)
            })
            .collect();
        self.names.place(tree, res, &inputs);
        true
    }

    /// Frame stage 10, the tags' placement: every tag is placed on its
    /// anchor and faded; no camera yet (`None`): nothing is placed. Reads
    /// the drawn agents and the tags `name_tags` made or dropped this frame.
    pub(super) fn place_tags(
        &mut self,
        tree: &mut Tree,
        res: &mut Resources,
        view: Option<&TagView>,
        agents: &[TagAgent],
    ) {
        let Some(view) = view else {
            return;
        };
        let no_fade = self.filter.prefs().no_fade;
        let inputs: BTreeMap<u32, TagInput> = agents
            .iter()
            .map(|a| {
                let input = TagInput {
                    ndc: place::project(&view.camera, a.position),
                    opacity: place::fade_opacity(view.camera.eye, a.position, no_fade),
                };
                (a.id, input)
            })
            .collect();
        self.party_marks(tree, view, agents);
        self.names.place(tree, res, &inputs);
    }

    /// Logs once per selection a selected agent with no name to tag (no
    /// `86`/`89`/`155` record reached it): the trace for a tag that does not
    /// show.
    fn report_unnamed(&mut self, agents: &[TagAgent]) {
        let selected = agents.iter().find(|a| a.selected);
        let unnamed = selected
            .filter(|a| a.name.is_none() && a.kind.is_none())
            .map(|a| a.id);
        if unnamed.is_some() && unnamed != self.unnamed_reported {
            tracing::info!(
                agent = unnamed,
                "name tag: the selected agent has no name record"
            );
        }
        self.unnamed_reported = unnamed;
    }

    /// Agent `id` (`player`: a player's character) as the pick-type test and
    /// the consider colour read it ([`char_type`] over the session's record,
    /// its player's party size, `map`).
    fn agent_type(
        &self,
        (id, player): (u32, bool),
        controlled: Option<u32>,
        map: MissionMap,
    ) -> AgentType {
        let dead = self
            .party_host
            .stats()
            .get(id)
            .is_some_and(|h| h.status & eden_client::target_bar::status::DEAD != 0);
        // The relation compares with the session's own token, which a game
        // disconnect zeroes and only `242` sets; an observed game is assumed to
        // send no `242`. So an observer relates every agent to token 0: the
        // teams' players are relation 3, the non-combatants 6 — never "no
        // relation".
        let own_token = self
            .name_context
            .own
            .map(|i| i.team_token)
            .or_else(|| self.observer().then_some(0));
        let identity = self.name_identity(id);
        let ty = char_type(
            player,
            identity.as_ref(),
            own_token,
            Some(id) == controlled,
            dead,
            self.quest_npcs.contains(&id),
        );
        let party_size = self.party_host.party_size_of(id);
        // The consider colour with its team arm: the compass's and the observer
        // mission map's dots and the rings.
        let team = self.party_host.stats().team(id);
        let flags = self.party_host.mission_flags();
        let consider = eden_client::agent_text::filter::team_consider_plain(
            consider_colour(&ty, map, party_size),
            &ty,
            team,
            map,
            flags,
            self.hud.observed_team_count(),
        );
        AgentType {
            ty,
            party_size,
            consider,
            team: eden_client::agent_text::filter::team_dot_colour(team, map, flags),
            word: 0,
            health: self
                .party_host
                .stats()
                .get(id)
                .map_or(1.0, eden_client::agent_stats::AgentHealth::fraction),
            living: !identity.is_some_and(|i| {
                matches!(
                    i.kind,
                    eden_client::world::AgentKind::Item | eden_client::world::AgentKind::Gadget(_)
                )
            }),
            object: identity.and_then(|i| match i.kind {
                eden_client::world::AgentKind::Item => Some(type_word::ITEM),
                eden_client::world::AgentKind::Gadget(_) => Some(type_word::GADGET),
                _ => None,
            }),
            identifier: identity.map_or(0, |i| self.appearance_identifier(&i)),
            profession: self
                .party_host
                .professions_of(id)
                .map(|(primary, _)| primary)
                .filter(|&p| p != 0)
                .or_else(|| identity.map(|i| i.primary))
                .unwrap_or(0),
            boss: self.boss_glow.contains_key(&id),
            weapon: self.armed.contains(&id),
            combat: self
                .alerts
                .get(&id)
                .is_some_and(|&end| end > std::time::Instant::now()),
            enc_name: 0,
        }
    }

    /// `CastFeed::take_alerts`' agents, each for
    /// `ALERT_SECONDS` from now.
    pub fn note_alert_agents(&mut self, agents: &[u32]) {
        use eden_client::qol::agent_appearance::ALERT_SECONDS;
        let now = std::time::Instant::now();
        let end = now
            .checked_add(std::time::Duration::from_secs_f32(ALERT_SECONDS))
            .unwrap_or(now);
        for &agent in agents {
            self.alerts.insert(agent, end);
        }
    }

    /// The cast views' alerts
    /// (`eden_client::qol::agent_appearance::alerted_by`), each for
    /// `ALERT_SECONDS` from now; the ended ones dropped;
    /// a death clears (`cleared_by`).
    pub fn note_alerts(&mut self, views: &[eden_client::casting::CastView]) {
        use eden_client::qol::agent_appearance::{ALERT_SECONDS, alerted_by, cleared_by};
        let now = std::time::Instant::now();
        self.alerts.retain(|_, end| *end > now);
        let end = now
            .checked_add(std::time::Duration::from_secs_f32(ALERT_SECONDS))
            .unwrap_or(now);
        // In order: an alert sets, a death clears.
        // (The other callers' alerts: [`Self::note_alert_agents`].)
        for view in views {
            if let Some(agent) = alerted_by(view) {
                self.alerts.insert(agent, end);
            }
            if let Some(agent) = cleared_by(view) {
                self.alerts.remove(&agent);
            }
        }
    }

    /// This frame's drawn agents' the pick-type test inputs and consider colours
    /// ([`Self::name_tags`]), by agent.
    pub fn agent_types(&self) -> &BTreeMap<u32, AgentType> {
        &self.agent_types
    }

    /// The name tag frames.
    pub const fn names(&self) -> &eden_ui::game::agent_text::AgentNames {
        &self.names
    }
}
