//! GWToolbox's `/addhero` and `/addhenchman` over Eden's party
//! (`eden_client::qol::party_add`): the profession arm at once, the name arm
//! once every candidate's name has decoded (GWToolbox's worker waits up to
//! 1 s; then "Timed out resolving party member names").
//!
//! Candidates: the character's heroes (`115 HeroDataAdd`'s rows, named by
//! the hero data row's `nameId`), and the instance's henchmen (the
//! server's list, then the agents in view whose class carries the henchman
//! flag; not in a party), named as
//! the name tags named them. The sends: `CtoS 30 HeroActivate` and
//! `CtoS 159 {agent}` (Eden's invite-henchman order).
//!
//! Eden-original glue; the rules are `party_add`'s (GWToolbox-derived).

use std::time::{Duration, Instant};

use eden_client::agent_text::filter::MissionMap;
use eden_client::game_order::GameOrder;
use eden_client::qol::party_add;
use eden_client::session::flow::PartyCommand;
use eden_client::ui_strings::StringKey;
use eden_ui::game::Resources;
use eden_ui::game::strings::{StringState, plain_text};

use super::{WorldRequest, WorldUi};

/// `AddPartyMemberByName`'s wait (`for i < 1000 ms`).
const NAME_WAIT: Duration = Duration::from_millis(1000);

/// One command waiting for its names.
#[derive(Debug)]
struct Pending {
    hero: bool,
    search: String,
    /// `(EHero or agent, its name)`.
    keys: Vec<(u32, StringKey)>,
    since: Instant,
    /// `/hero <behaviour> <name>`'s order: the keys are the
    /// player's hero agents and the pick takes this order, not an add.
    order: Option<eden_client::qol::chat_commands::HeroOrder>,
}

/// The name wait and the instance's henchmen.
#[derive(Debug, Default)]
pub(super) struct PartyAddHost {
    henchmen: Vec<u32>,
    pending: Option<Pending>,
    /// The professions' names in the game's language, by `ProfessionByte`
    /// (`GetProfessionName`; empty until decoded).
    professions: Vec<String>,
}

/// The professions' names in the game's language, by `ProfessionByte` 0..=10
/// (the client's profession strings); empty while a string is undecoded.
pub(super) fn profession_texts(res: &mut Resources) -> Vec<String> {
    (0..=10_u8)
        .map(|p| {
            eden_client::profession_string_id(p).map_or_else(String::new, |id| {
                match res.strings().get(StringKey::Id(id)) {
                    StringState::Ready(text) => plain_text(&text),
                    _ => String::new(),
                }
            })
        })
        .collect()
}

impl PartyAddHost {
    /// The instance's henchman agents this frame.
    pub(super) fn set_henchmen(&mut self, agents: impl IntoIterator<Item = u32>) {
        self.henchmen.clear();
        self.henchmen.extend(agents);
    }

    /// The instance's henchman agents.
    pub(super) fn henchmen(&self) -> &[u32] {
        &self.henchmen
    }

    /// The instance offers a henchman.
    pub(super) const fn offers_henchmen(&self) -> bool {
        !self.henchmen.is_empty()
    }
}

impl WorldUi {
    /// `CmdAddHero` (`hero`) or `CmdAddHenchman`.
    pub(super) fn cmd_add_party(&mut self, search: Option<String>, hero: bool) {
        let Some(search) = search else {
            return;
        };
        // `CanAddToParty`: an outpost, the leader, room in the map's party.
        let outpost = self.name_context.map == Some(MissionMap::Outpost);
        let max = self.alcohol.mission().and_then(|m| {
            let missions = self
                .daily
                .missions
                .get_or_insert_with(|| eden_base::game_tables::exe_tables().0);
            missions.party_size(u16::try_from(m).ok()?)
        });
        let size = self.party_host.client_party_size();
        let max = max.and_then(|m| usize::try_from(m).ok()).unwrap_or(0);
        if !party_add::can_add_to_party(outpost, self.party_host.is_leader(), (size, max)) {
            tracing::debug!("/addhero /addhenchman: cannot add to the party here");
            return;
        }
        let profession = party_add::find_profession(&search, &self.party_add.professions);
        let mut keys = Vec::new();
        if hero {
            let heroes: Vec<u32> = self.party_host.hero_ids().collect();
            for h in heroes {
                if profession.is_some() && self.party_host.hero_primary(h) == profession {
                    self.add_hero(h);
                }
                if let Some(key) = eden_feeds::party_feed::PartyHost::hero_name_key(h) {
                    keys.push((h, key));
                }
            }
        } else {
            let henchmen: Vec<u32> = self
                .party_add
                .henchmen
                .iter()
                .copied()
                .filter(|&a| !self.party_host.is_henchman(a))
                .collect();
            for a in henchmen {
                let (primary, _) = self.party_host.henchman_professions(a);
                if profession == Some(primary) {
                    self.add_henchman(a);
                }
                if self.party_host.henchman_is_named(a)
                    && let Some(key) = self.party_host.name_of(a)
                {
                    keys.push((a, key));
                }
            }
        }
        self.party_add.pending = Some(Pending {
            hero,
            search,
            keys,
            since: Instant::now(),
            order: None,
        });
    }

    /// `CmdHeroBehaviour`'s name arm (935–950). GWToolbox decodes
    /// the flaggable heroes' names (`GetFlaggableHeroNames`) and flags each
    /// whose name starts with the typed word (case kept), else "Failed to
    /// find hero". In Eden the hero is picked by `/addhero`'s rule,
    /// `party_add::best_match` over the player's heroes' names (lowercase, the
    /// lowest position, one hero), once they decode.
    pub(super) fn cmd_hero_named(
        &mut self,
        order: eden_client::qol::chat_commands::HeroOrder,
        search: String,
    ) {
        let keys = self
            .party_host
            .my_heroes()
            .into_iter()
            .filter_map(|agent| {
                let hero = self.inventory_host.hero_of(agent)?;
                Some((
                    agent,
                    eden_feeds::party_feed::PartyHost::hero_name_key(u32::from(hero))?,
                ))
            })
            .collect();
        self.party_add.pending = Some(Pending {
            hero: true,
            search,
            keys,
            since: Instant::now(),
            order: Some(order),
        });
    }

    /// The name arm, once every name has landed.
    pub(super) fn party_add_frame(&mut self, res: &mut Resources) {
        let professions = &self.party_add.professions;
        if professions.is_empty() || professions.iter().skip(1).any(String::is_empty) {
            self.party_add.professions = profession_texts(res);
        }
        let Some(pending) = self.party_add.pending.as_ref() else {
            return;
        };
        let mut names = Vec::with_capacity(pending.keys.len());
        let mut waiting = false;
        for &(id, key) in &pending.keys {
            match res.strings().get(key) {
                StringState::Ready(text) => names.push((id, plain_text(&text))),
                StringState::Pending => waiting = true,
                StringState::Failed(_) => names.push((id, String::new())),
            }
        }
        // GWToolbox's success needs every name non-empty.
        let all = !waiting && names.iter().all(|(_, n)| !n.is_empty());
        if !all {
            if pending.since.elapsed() >= NAME_WAIT {
                tracing::warn!("/addhero /addhenchman: timed out resolving party member names");
                self.party_add.pending = None;
            }
            return;
        }
        let Some(pending) = self.party_add.pending.take() else {
            return;
        };
        let found = party_add::best_match(&pending.search, &names);
        if let Some(order) = pending.order {
            if let Some(agent) = found {
                self.send_hero_order(order, vec![agent]);
            } else {
                tracing::info!(search = %pending.search, "/hero: failed to find hero");
            }
            return;
        }
        if let Some(found) = found {
            if pending.hero {
                self.add_hero(found);
            } else {
                self.add_henchman(found);
            }
        }
    }

    /// `GW::PartyMgr::AddHero`: `CtoS 30`.
    pub(super) fn add_hero(&mut self, hero: u32) {
        if let Ok(hero) = u16::try_from(hero) {
            tracing::info!(hero, "/addhero: CtoS 30 HeroActivate sent");
            self.requests
                .push(WorldRequest::game(GameOrder::HeroActivate { hero }));
        }
    }

    /// `GW::PartyMgr::AddHenchman`: `CtoS 159 {agent}`.
    pub(super) fn add_henchman(&mut self, agent: u32) {
        if let Ok(agent) = u16::try_from(agent) {
            tracing::info!(agent, "/addhenchman: CtoS 159 sent");
            self.requests
                .push(WorldRequest::Party(PartyCommand::InviteHenchman(agent)));
        }
    }
}
