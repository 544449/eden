//! Who is in the party: players, heroes, henchmen, their names and bars.

use eden_client::ui_strings::{StringKey, WireText};
use eden_ui::game::Tree;
use eden_ui::game::party::{BarFill, BarView, profession_tag};

use super::{PartyHost, RosterExtras};

/// Each hero's name string id (`eden_client::party::hero_name_ids`).
#[expect(
    clippy::unnecessary_wraps,
    reason = "callers chain it with ? beside other lookups"
)]
pub(super) fn hero_names() -> Option<&'static [u32]> {
    Some(eden_client::party::hero_name_ids())
}

/// The coded name of an agent with no name of
/// its own: a hero's text from its hero data's `nameId`.
/// Not done: a mercenary hero's own name.
fn hero_name(party: &eden_client::party::Party, agent: u32) -> Option<StringKey> {
    let hero = party.heroes.iter().find(|h| h.agent == agent)?.hero;
    let id = *hero_names()?.get(usize::try_from(hero).ok()?)?;
    Some(StringKey::Id(id))
}

impl PartyHost {
    /// My party's agents in the window's order — each
    /// player, then the heroes, then the henchmen (GWToolbox's party indices
    /// below `pets_start_idx`, `PartyDamage.cpp:548`).
    pub fn party_members(&self) -> Vec<u32> {
        let Some(p) = self.client_party() else {
            return Vec::new();
        };
        let players = p
            .players
            .iter()
            .filter_map(|m| self.agents.get(&m.player).copied());
        players
            .chain(p.heroes.iter().map(|h| h.agent))
            .chain(p.henchmen.iter().map(|h| h.agent))
            .collect()
    }

    /// The character's henchman test: a henchman of a known party (`447`).
    pub fn is_henchman(&self, agent: u32) -> bool {
        self.me()
            .and_then(|me| self.table.party_of(me))
            .is_some_and(|p| p.henchmen.iter().any(|h| h.agent == agent))
    }

    /// The party size the consider colour reads for `agent`'s player in an
    /// outpost (more than one → the
    /// party colour): the character client's `176` value
    /// for the player's `177` party (`CharParties`). Before those arrived
    /// (offline sets), the party table's member count, 1 without one.
    pub fn party_size_of(&self, agent: u32) -> u32 {
        let Some(player) = self.player_of(agent) else {
            return 1;
        };
        self.char_parties.size(player).unwrap_or_else(|| {
            self.table
                .party_of(player)
                .map_or(1, |p| u32::try_from(p.count()).unwrap_or(u32::MAX))
        })
    }

    /// The size of the party `agent`'s player leads, by the server's `176`
    /// and `177`; `None` for anyone else.
    pub fn led_party_size(&self, agent: u32) -> Option<u32> {
        self.char_parties.led(self.player_of(agent)?)
    }

    /// The client party's players in the server's order, the
    /// leader first, with their flags (GWToolbox's `MessageOnPartyChange` and
    /// `ResignLogModule` read `GetPartyInfo()->players`); empty without one.
    pub fn client_players(&self) -> Vec<eden_client::party::Member> {
        self.client_party().map_or_default(|p| p.players.clone())
    }

    /// The client party's heroes (`HeroID`s) in the
    /// server's order (GWToolbox's `party_info->heroes[i].hero_id`).
    pub fn client_hero_ids(&self) -> Vec<u32> {
        self.client_party()
            .map_or_default(|p| p.heroes.iter().map(|h| h.hero).collect())
    }

    /// The client party's hero (`HeroID`) whose agent is `agent`.
    pub fn client_hero(&self, agent: u32) -> Option<u32> {
        self.client_party()?
            .heroes
            .iter()
            .find_map(|h| (h.agent == agent).then_some(h.hero))
    }

    /// The client party's heroes' players in the server's order
    /// (GWToolbox's `party->heroes[i].owner_player_id`).
    pub fn client_hero_owners(&self) -> Vec<u32> {
        self.client_party()
            .map_or_default(|p| p.heroes.iter().map(|h| h.owner).collect())
    }

    /// Every known party as `(leader player, players,
    /// heroes + henchmen)` (GWToolbox's `FromLocalParty`); a party without
    /// players is skipped.
    pub fn local_parties(&self) -> Vec<(u32, usize, usize)> {
        self.table
            .parties()
            .filter_map(|p| {
                let leader = p.players.first()?.player;
                Some((
                    leader,
                    p.players.len(),
                    p.heroes.len().saturating_add(p.henchmen.len()),
                ))
            })
            .collect()
    }

    /// The player id of `agent`: the player whose agent it is (`89`).
    pub fn player_of(&self, agent: u32) -> Option<u32> {
        self.agents
            .iter()
            .find_map(|(&player, &a)| (a == agent).then_some(player))
    }

    /// `agent`'s profession / level tag, once `166` named its professions.
    pub fn tag_of(&self, agent: u32) -> Option<StringKey> {
        let &(primary, secondary) = self.professions.get(&agent)?;
        let level = self.stats.get(agent).map_or(0, |h| h.level);
        profession_tag(primary, secondary, level)
    }

    /// Hero `hero`'s primary profession (`115`'s row).
    pub fn hero_primary(&self, hero: u32) -> Option<u8> {
        self.hero_data.get(&hero).map(|&(p, _, _)| p)
    }

    /// A mercenary hero's own name (`116`'s), if the server sent one.
    pub fn merc_name(&self, hero: u32) -> Option<&str> {
        self.merc_names.get(&hero).map(String::as_str)
    }

    /// Hero `hero`'s name (its hero data row's `nameId`, from the
    /// run's game executable), `None` without the table.
    pub fn hero_name_key(hero: u32) -> Option<StringKey> {
        let id = *hero_names()?.get(usize::try_from(hero).ok()?)?;
        Some(StringKey::Id(id))
    }

    /// `agent`'s name as the name tags submitted it, else
    /// a hero's: the coded name
    /// gives an agent with no name of its own its hero's
    /// the text of the hero data's `nameId`, as the roster
    /// bars ([`hero_name`]) and the hero panel's title update read it.
    pub fn name_of(&self, agent: u32) -> Option<StringKey> {
        self.name_with(agent, hero_names())
    }

    /// [`Self::name_of`] with the hero name ids `ids` (hero id → string).
    pub(super) fn name_with(&self, agent: u32, ids: Option<&[u32]>) -> Option<StringKey> {
        self.names.get(&agent).map(|&(_, key)| key).or_else(|| {
            let hero = self.table.heroes().find(|h| h.agent == agent)?.hero;
            let id = *ids?.get(usize::try_from(hero).ok()?)?;
            Some(StringKey::Id(id))
        })
    }

    /// Player `player`'s agent, from the class records.
    pub fn agent_of(&self, player: u32) -> Option<u32> {
        self.agents.get(&player).copied()
    }

    /// Hero `hero`'s doll from its `115` row; `None` before the row.
    pub fn hero_doll_kind(&self, hero: u32) -> Option<eden_client::agent_model::AgentKind> {
        let &(model, piece) = self.hero_models.get(&hero)?;
        eden_client::party::hero_doll_kind(model, piece)
    }

    /// An agent's (primary, secondary) professions for the Skills window:
    /// `183`'s profession manager row (the primary profession), else `166`'s
    /// (Eden's fallback: the client reads the profession manager alone, `11` without a
    /// row; the mock party sends `166` only).
    pub fn professions_of(&self, agent: u32) -> Option<(u8, u8)> {
        self.char_professions
            .get(&agent)
            .or_else(|| self.professions.get(&agent))
            .copied()
    }

    /// The local player's heroes' agents in party order (the posse:
    /// the client party's heroes, owner `== playerId`).
    pub fn my_heroes(&self) -> Vec<u32> {
        let Some(me) = self.me() else {
            return Vec::new();
        };
        self.table.party_of(me).map_or_default(|party| {
            party
                .heroes
                .iter()
                .filter(|h| h.owner == me)
                .map(|h| h.agent)
                .collect()
        })
    }

    /// The local player's heroes in party order, as `(agent, hero id)`: the
    /// hero command panels' rows.
    pub fn my_hero_records(&self) -> Vec<(u32, u32)> {
        let Some(me) = self.me() else {
            return Vec::new();
        };
        self.table.party_of(me).map_or_default(|party| {
            party
                .heroes
                .iter()
                .filter(|h| h.owner == me)
                .map(|h| (h.agent, h.hero))
                .collect()
        })
    }

    /// Any party's members' bars, as the window builds its rows: each player
    /// with their heroes, then the henchmen (GWToolbox's Observer Module
    /// reads those three lists of `GetPartyInfo`; a pet or an ally is no
    /// member). `None` for a party the table does not hold.
    pub fn party_bars(&self, id: u32) -> Option<Vec<BarView>> {
        self.party_roster(id).map(|(bars, _)| bars)
    }

    /// [`Self::party_bars`] and the team agents apart,
    /// by section (pets, allies: the roster's lists 3 and 4 under their
    /// headers, `eden_ui::game::party::allies`), for the observed parties' HUD.
    pub fn party_roster(&self, id: u32) -> Option<(Vec<BarView>, [Vec<BarView>; 2])> {
        let party = self.table.party(id)?;
        let mut bars = Vec::new();
        for row in party.rows() {
            bars.push(self.player_bar(party, row.member));
            bars.extend(
                row.heroes
                    .iter()
                    .map(|h| self.roster_bar(party, Some(h.agent))),
            );
        }
        bars.extend(party.henchmen.iter().map(|h| self.henchman_bar(party, h)));
        // Another party's roster has the same sections, in their order;
        // GWToolbox's NPCs are the local party's.
        Some((bars, self.team_agent_bars(party, false)))
    }

    /// Every known hero's agent and coded name (the text of `nameId`), for
    /// the name tags (the agent's coded name's hero arm).
    pub fn hero_names(&self) -> Vec<(u32, eden_client::ui_strings::WireText)> {
        let Some(ids) = hero_names() else {
            return Vec::new();
        };
        self.table
            .heroes()
            .filter_map(|h| {
                let id = *ids.get(usize::try_from(h.hero).ok()?)?;
                Some((h.agent, eden_client::agent_text::names::hero_name(id)?))
            })
            .collect()
    }

    /// A bar's name: the agent's own, else a hero's ([`hero_name`]), else
    /// string 0.
    fn bar_name(&self, party: &eden_client::party::Party, agent: Option<u32>) -> StringKey {
        agent
            .and_then(|a| {
                self.names
                    .get(&a)
                    .map(|&(_, key)| key)
                    .or_else(|| hero_name(party, a))
            })
            .unwrap_or(StringKey::Id(0))
    }

    /// The name/profession frame's tag: the profession tag text `(primary, secondary,
    /// level)`; a hero `166` has not named reads its hero data row
    /// (`115`).
    pub(super) fn bar_tag(
        &self,
        party: &eden_client::party::Party,
        agent: u32,
    ) -> Option<StringKey> {
        let Some(&(primary, secondary)) = self.professions.get(&agent) else {
            let hero = party.heroes.iter().find(|h| h.agent == agent)?.hero;
            let &(primary, secondary, level) = self.hero_data.get(&hero)?;
            return profession_tag(primary, secondary, u32::from(level));
        };
        let level = self.stats.get(agent).map_or(0, |h| h.level);
        profession_tag(primary, secondary, level)
    }

    /// One roster bar: the fill, the tag, the name ([`Self::bar_name`]).
    /// The party window and the observed parties' bars both build their
    /// rows here (one row source for both windows).
    pub(super) fn roster_bar(
        &self,
        party: &eden_client::party::Party,
        agent: Option<u32>,
    ) -> BarView {
        BarView {
            fill: agent.map_or(BarFill::Placeholder, |a| self.fill(a)),
            tag: agent.and_then(|a| self.bar_tag(party, a)),
            name: self.bar_name(party, agent),
            agent,
            absent: agent.is_none_or(|a| self.roster.absent.contains(&a)),
        }
    }

    /// A player's bar: [`Self::roster_bar`], greyed while the player is not
    /// in the world. Their heroes keep their own.
    pub(super) fn player_bar(
        &self,
        party: &eden_client::party::Party,
        member: eden_client::party::Member,
    ) -> BarView {
        let mut bar = self.roster_bar(party, self.agent_of(member.player));
        if !member.in_world() {
            bar.fill = BarFill::NotConnected;
        }
        bar
    }

    /// Every party's members' agents: the players, the heroes, the henchmen
    /// and the team's.
    pub fn roster_agents(&self) -> impl Iterator<Item = u32> + '_ {
        self.table.parties().flat_map(|p| {
            p.players
                .iter()
                .filter_map(|m| self.agent_of(m.player))
                .chain(p.heroes.iter().map(|h| h.agent))
                .chain(p.henchmen.iter().map(|h| h.agent))
                .chain(p.team_agents.iter().copied())
        })
    }

    /// A henchman's bar: `447`'s own profession and level
    /// (the party table's henchman add); the name is the agent's, as for the
    /// heroes.
    pub(super) fn henchman_bar(
        &self,
        party: &eden_client::party::Party,
        h: &eden_client::party::Henchman,
    ) -> BarView {
        BarView {
            tag: u8::try_from(h.profession)
                .ok()
                .and_then(|p| profession_tag(p, 0, h.level)),
            ..self.roster_bar(party, Some(h.agent))
        }
    }

    /// The team agents' bars by section (pets to list 3, minions and spirits to
    /// none, the rest to list 4), named as any agent (by the agent's coded
    /// name); GWToolbox's special NPCs join as team agents would, after the
    /// server's. Sorted at every projection, not once at the add (Eden's class
    /// flags and pet records can arrive after `170`).
    pub(super) fn team_agent_bars(
        &self,
        party: &eden_client::party::Party,
        with_special: bool,
    ) -> [Vec<BarView>; 2] {
        let mut out = [Vec::new(), Vec::new()];
        let special = self
            .roster
            .special
            .iter()
            .filter(|a| with_special && !party.team_agents.contains(a));
        for &agent in party.team_agents.iter().chain(special) {
            // A player of the party is list 0's, never an ally row.
            if party
                .players
                .iter()
                .any(|m| self.agent_of(m.player) == Some(agent))
                || Some(agent) == self.controlled()
            {
                continue;
            }
            let class = self.roster.classes.get(&agent).copied().unwrap_or(0);
            if let Some(s) =
                eden_ui::game::party::allies::section(self.roster.pets.contains(&agent), class)
            {
                s.of_mut(&mut out).push(self.roster_bar(party, Some(agent)));
            }
        }
        out
    }

    /// The minion list's rows (`eden_ui::game::party_minions`): the local
    /// party's team agents by their class flags, minions to list 1 and
    /// spirits to list 2, in the party's order, named as the roster's rows.
    pub fn minion_bars(&self) -> [Vec<BarView>; 2] {
        let mut out = [Vec::new(), Vec::new()];
        let Some(party) = self.client_party() else {
            return out;
        };
        for &agent in &party.team_agents {
            let class = self.roster.classes.get(&agent).copied().unwrap_or(0);
            if let Some(s) = eden_ui::game::party_minions::section(class) {
                s.of_mut(&mut out).push(self.roster_bar(party, Some(agent)));
            }
        }
        out
    }

    /// The local party's team agents.
    pub fn team_agents(&self) -> Vec<u32> {
        self.client_party()
            .map_or_default(|p| p.team_agents.clone())
    }

    /// The roster's sorting inputs and the special NPCs; a
    /// change re-projects the window.
    pub fn set_roster(&mut self, tree: &mut Tree, roster: RosterExtras) {
        if self.roster != roster {
            self.roster = roster;
            self.project(tree);
        }
    }

    /// Every party the table holds, in id order (the
    /// Observer Module's `SynchroniseParties` walks the party context's).
    pub fn party_ids(&self) -> Vec<u32> {
        let mut ids: Vec<u32> = self.table.parties().map(|p| p.id).collect();
        ids.sort_unstable();
        ids
    }

    /// The character's heroes (the hero manager's rows, `115`),
    /// for GWToolbox's Completion window.
    pub fn hero_ids(&self) -> impl Iterator<Item = u32> + '_ {
        self.hero_data.keys().copied()
    }

    /// The roster inputs as last set.
    #[cfg(any(test, feature = "test-support"))]
    pub const fn roster(&self) -> &RosterExtras {
        &self.roster
    }

    /// `170 NotifyTeamDisplay {agent, team token, _}` on an explorable map
    /// (the team-display notify): an agent already
    /// recorded adds nothing; else its `token` is recorded and it joins
    /// every party of its team (the team party id `(token, i)`, here
    /// `parties`) as a team agent.
    pub fn team_display(&mut self, tree: &mut Tree, agent: u32, token: u32, parties: &[u32]) {
        if self.team_records.contains_key(&agent) {
            return;
        }
        self.team_records.insert(agent, token);
        let mut changed = false;
        for &party in parties {
            changed |= self.table.add_team_agent(party, agent);
        }
        if changed {
            self.project(tree);
        }
    }

    /// The `170` team token recorded for `agent`, if any.
    pub fn team_record(&self, agent: u32) -> Option<u32> {
        self.team_records.get(&agent).copied()
    }

    /// `62 BlankAgent` for a recorded agent:
    /// it leaves every party of its recorded team (`parties`, empty off an
    /// explorable map: an instance type of 1 gates only the removal) and its
    /// record goes.
    pub fn blank_agent(&mut self, tree: &mut Tree, agent: u32, parties: &[u32]) {
        if self.team_records.remove(&agent).is_none() {
            return;
        }
        let mut changed = false;
        for &party in parties {
            changed |= self.table.remove_team_agent(party, agent);
        }
        if changed {
            self.project(tree);
        }
    }

    /// The hero picker's list: for each primary profession 1..=10 in turn, the
    /// account's heroes of it not in the party, labelled tag and name. A
    /// disabled hero is listed greyed by the client; Eden's drop list has no
    /// disabled rows, so it is left out; a mercenary's own name is not read.
    pub(super) fn hero_picks(&self, party: &eden_client::party::Party) -> Vec<(u32, StringKey)> {
        let names = hero_names();
        let mut out = Vec::new();
        for profession in 1..=10u8 {
            for (&hero, &(primary, secondary, level)) in &self.hero_data {
                if primary != profession
                    || party.heroes.iter().any(|h| h.hero == hero)
                    || self.disabled_heroes.contains(&hero)
                {
                    continue;
                }
                let name = names
                    .and_then(|n| n.get(usize::try_from(hero).ok()?).copied())
                    .unwrap_or(0);
                if let Some(label) = eden_ui::game::party::hero_pick_label(
                    primary,
                    secondary,
                    u32::from(level),
                    name,
                ) {
                    out.push((hero, label));
                }
            }
        }
        out
    }

    /// The account's heroes as the client lists them, by primary profession:
    /// each with its professions and level.
    pub fn hero_rows(&self) -> impl Iterator<Item = (u32, (u8, u8, u8))> + '_ {
        (1..=10u8).flat_map(move |profession| {
            let heroes = self.hero_data.iter();
            heroes
                .filter(move |(_, row)| row.0 == profession)
                .map(|(&hero, &row)| (hero, row))
        })
    }

    /// `agent`'s own name as the name tags have it, coded.
    pub fn coded_name(&self, agent: u32) -> Option<&WireText> {
        self.names.get(&agent).map(|(name, _)| name)
    }

    /// The instance's henchmen: the listed ones, then those only in view;
    /// `in_view` with their classes' primary professions.
    pub fn henchmen_with(&mut self, in_view: impl IntoIterator<Item = (u32, u8)>) -> Vec<u32> {
        self.henchmen.with(in_view)
    }

    /// Henchman `agent`'s professions: the server's, the primary else its
    /// class's; 0: not known.
    pub fn henchman_professions(&self, agent: u32) -> (u8, u8) {
        match self.professions_of(agent).unwrap_or_default() {
            (0, secondary) => (self.henchmen.primary(agent), secondary),
            known => known,
        }
    }

    /// Henchman `agent`'s level, once the server said it.
    pub fn henchman_level(&self, agent: u32) -> Option<u32> {
        self.henchmen.level(agent)
    }

    /// Whether the name kept for `agent` is this instance's henchman's, not
    /// that of the last map's agent.
    pub fn henchman_is_named(&self, agent: u32) -> bool {
        self.henchmen.is_named(agent)
    }
}
