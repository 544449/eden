//! GWToolbox's `/target` in the world
//! (`eden_client::qol::target_cmd` has the rules and the provenance).
//!
//! - A number or `nearest` query selects at once, over the targeting pool
//!   (`super::targeting::Targeting::command_pool`), as the targeting actions
//!   select (the drawn selection, local; nothing is sent).
//! - A name query submits every matching agent's coded name to the string
//!   service; [`super::WorldUi::target_search_frame`] waits for all of them
//!   (`SearchAgent::Update`: 3000 ms, then the search is dropped) and selects
//!   the nearest whose decoded name holds a term.
//! - `getid` / `getpos` print the selected character's model id / position as
//!   a local line; `ee`, `hos` / `vipers` pick by angle; the syntax line for
//!   no argument; `priority` is not built (no called targets kept).
//!
//! The hotkeys' `Target` kind runs the same query ([`super::WorldUi::run_target_query`]).
//!
//! Eden-original glue.

use eden_feeds::wire_release::release_all;
use std::time::{Duration, Instant};

use eden_client::eden_text::{EdenText, template};
use eden_client::qol::target_cmd::{self, Query, TargetCommand};
use eden_client::ui_strings::{StringKey, StringService, WireHandle};
use eden_ui::game::Resources;
use eden_ui::game::strings::{StringState, plain_text};

/// A target command's pick: the player's position and range over the agents.
type TargetPick = fn([f32; 2], f32, &[target_cmd::Agent]) -> Option<u32>;

/// A name search waiting for its names.
#[derive(Debug)]
struct Search {
    /// The lowercased terms.
    terms: Vec<String>,
    /// The agents' the pick-type test mask.
    flags: u32,
    /// Each candidate's name handle.
    names: Vec<(u32, WireHandle)>,
    /// When it started (`SearchAgent::started`).
    started: Instant,
}

/// A name search's candidates: id and coded name.
type Named = Vec<(u32, eden_client::ui_strings::WireText)>;

/// The name search in flight, if any.
#[derive(Debug, Default)]
pub(crate) struct SearchHost {
    search: Option<Search>,
    /// A search asked for this frame, submitted at the strings frame.
    queued: Option<(Vec<String>, u32, Named)>,
    /// Handles of a replaced search, released at the strings frame.
    pending_release: Vec<WireHandle>,
}

impl super::WorldUi {
    /// `CmdTarget` `priority [partymember]` (1012–1046): the own
    /// player's called target, or party member N's (players and their heroes
    /// counted, `target_cmd::priority_member`); the agent selected when it
    /// exists (`SafeChangeTarget`).
    fn cmd_target_priority(&mut self, member: Option<&str>) {
        let players: Vec<(u32, u32)> = self
            .party_host
            .client_players()
            .iter()
            .map(|m| (m.player, self.qol_called_target(m.player)))
            .collect();
        if players.is_empty() {
            return;
        }
        let called = match member {
            None => {
                let Some(me) = self
                    .party_host
                    .controlled()
                    .and_then(|a| self.party_host.player_of(a))
                else {
                    return;
                };
                players
                    .iter()
                    .find(|(p, _)| *p == me)
                    .map_or(0, |&(_, c)| c)
            }
            Some(word) => {
                let owners = self.party_host.client_hero_owners();
                let size = players.len().saturating_add(owners.len());
                let n = eden_client::qol::dialog::parse_uint(word, 10)
                    .filter(|&n| n != 0 && usize::try_from(n).is_ok_and(|n| n <= size));
                let Some(n) = n else {
                    let language = self.chat_language();
                    let line = template(EdenText::CmdTargetPriorityInvalid, language)
                        .replace("%1", word)
                        .replace("%2", &size.to_string());
                    self.cmd_text(&line);
                    return;
                };
                let Some(c) = target_cmd::priority_member(&players, &owners, n) else {
                    return;
                };
                c
            }
        };
        if called == 0 || self.targeting.position(called).is_none() {
            return;
        }
        tracing::info!(agent = called, "/target priority: selected");
        self.selections.push(called);
    }

    /// `CmdTarget`, answered.
    pub(super) fn cmd_target(&mut self, command: TargetCommand) {
        match command {
            TargetCommand::Syntax => self.cmd_line(EdenText::CmdTargetSyntax),
            TargetCommand::Priority(member) => self.cmd_target_priority(member.as_deref()),
            TargetCommand::GetId | TargetCommand::GetPos => self.cmd_target_info(&command),
            TargetCommand::Ee | TargetCommand::Vipers => {
                let (flags, pick): (u32, TargetPick) = if command == TargetCommand::Ee {
                    (target_cmd::EE_TARGETS, target_cmd::ee)
                } else {
                    (target_cmd::ANY_LIVING, target_cmd::vipers)
                };
                let Some(pool) = self.target_pool(flags) else {
                    return;
                };
                let agents: Vec<_> = pool.agents.iter().map(|(a, _)| *a).collect();
                if let Some(agent) = pick(pool.me, pool.facing, &agents) {
                    self.selections.push(agent);
                }
            }
            TargetCommand::Nearest { flags, query } => self.run_target_query(flags, &query),
        }
    }

    /// `TargetNearest(query, flags)`: a number selects now, a name starts the
    /// search.
    pub fn run_target_query(&mut self, flags: u32, query: &Query) {
        let Some(pool) = self.target_pool(flags) else {
            return;
        };
        let (model, index) = match query {
            Query::Nearest => (0, 0),
            &Query::Model { model, index } => (model, index),
            Query::Name(terms) => {
                if terms.is_empty() {
                    return;
                }
                self.target_search_start(terms.clone(), flags, pool);
                return;
            }
        };
        let agents: Vec<_> = pool.agents.iter().map(|(a, _)| *a).collect();
        if let Some(agent) = target_cmd::nearest(pool.me, &agents, model, index) {
            self.selections.push(agent);
        }
    }

    /// The pool under `flags`, items' model ids from the inventory store.
    fn target_pool(&self, flags: u32) -> Option<super::targeting::CommandPool> {
        let inventory = &self.inventory_host;
        self.targeting.command_pool(flags, |item| {
            inventory
                .item(item)
                .and_then(|i| i.high.as_ref())
                .map_or(0, |h| h.model_id)
        })
    }

    /// `SearchAgent::Add`: a later query replaces one in flight (GWToolbox ORs
    /// the terms of a burst into one search).
    fn target_search_start(
        &mut self,
        terms: Vec<String>,
        flags: u32,
        pool: super::targeting::CommandPool,
    ) {
        let names = pool
            .agents
            .into_iter()
            .filter(|(a, _)| a.matches)
            .filter_map(|(a, name)| Some((a.id, name?)))
            .collect::<Vec<_>>();
        if let Some(old) = self.target_search.search.take() {
            self.target_search
                .pending_release
                .extend(old.names.into_iter().map(|(_, h)| h));
        }
        self.target_search.queued = Some((terms, flags, names));
    }

    /// Each frame (with the strings): the name search submitted, then
    /// answered once every name decoded.
    pub fn target_search_frame(&mut self, res: &mut Resources, service: &mut StringService) {
        release_all(service, self.target_search.pending_release.drain(..));
        if let Some((terms, flags, names)) = self.target_search.queued.take() {
            let names = names
                .into_iter()
                .map(|(id, wire)| (id, service.submit_wire(wire)))
                .collect();
            self.target_search.search = Some(Search {
                terms,
                flags,
                names,
                started: Instant::now(),
            });
        }
        let Some(search) = self.target_search.search.as_ref() else {
            return;
        };
        if search.started.elapsed() > Duration::from_millis(target_cmd::NAME_TIMEOUT_MS) {
            tracing::warn!("/target: timeout getting NPC names");
            if let Some(s) = self.target_search.search.take() {
                for (_, h) in s.names {
                    service.release(h);
                }
            }
            return;
        }
        let mut decoded = Vec::with_capacity(search.names.len());
        for &(id, h) in &search.names {
            match res.strings().get(StringKey::Wire(h)) {
                StringState::Pending => return,
                StringState::Ready(text) => decoded.push((id, plain_text(&text))),
                // GWToolbox waits for a non-empty string; a failed one never
                // becomes one (it is skipped here).
                StringState::Failed(_) => {}
            }
        }
        let Some(search) = self.target_search.search.take() else {
            return;
        };
        for (_, h) in &search.names {
            service.release(*h);
        }
        let Some(pool) = self.target_pool(search.flags) else {
            return;
        };
        let named: Vec<(target_cmd::Agent, String)> = decoded
            .into_iter()
            .filter_map(|(id, name)| {
                let (a, _) = pool.agents.iter().find(|(a, _)| a.id == id)?;
                Some((*a, name))
            })
            .collect();
        if let Some(agent) = target_cmd::nearest_named(pool.me, &named, &search.terms) {
            self.selections.push(agent);
        }
    }

    /// `getid` / `getpos` on the selection (`GetTargetAsAgentLiving`).
    fn cmd_target_info(&mut self, command: &TargetCommand) {
        let Some((model, position)) = self.selected.and_then(|s| self.targeting.living(s)) else {
            self.cmd_line(EdenText::CmdTargetNone);
            return;
        };
        let language = self.chat_language();
        // `%d` and `%f` (six decimals), as GWToolbox's `Log::Info`.
        let line = if *command == TargetCommand::GetId {
            template(EdenText::CmdTargetModelId, language).replace("%1", &model.to_string())
        } else {
            template(EdenText::CmdTargetPos, language)
                .replace("%1", &format!("{:.6}", position[0]))
                .replace("%2", &format!("{:.6}", position[1]))
        };
        self.cmd_text(&line);
    }
}

impl SearchHost {
    /// Nothing in flight or queued.
    #[cfg(test)]
    pub(crate) fn idle(&self) -> bool {
        self.search.is_none() && self.queued.is_none()
    }
}
