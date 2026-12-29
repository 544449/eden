//! GWToolbox's social switches on the world UI
//! (`eden_client::qol::social`), each frame with the friend table:
//!
//! - **Auto-accept**: each invitation the party feed saw arrive (`453`)
//!   is looked at once, after the table took it (`OnPartyInviteReceived` is
//!   a post-packet callback); an accepted one is the join panel's Accept
//!   (`PartyCommand::InviteAccept`). The inviter is the inviting party's
//!   first player: a friend found by character name (category 1), a
//!   guildmate or an ally by its agent's guild index (the guild notify,
//!   the name tag's guild id / the alliance rank).
//! - **Away / online**: the window's input (`WorldUi::qol_input`)
//!   restarts the idle time and may set Online; the idle time may set Away.
//!   A status set is the friends window's own request
//!   (`WorldRequest::PlayerStatus`, `CtoA 14`).
//! - **The tick toggle** goes to the party window.
//!
//! Nothing is sent while a switch is off.
//!
//! Source: GWToolbox++ `GameSettings.cpp`
//! (`origin/dev` `090f4ef59`).

use std::time::Instant;

use eden_client::friends::{FriendTable, category};
use eden_client::qol::social::{AwayClock, InviteFacts, accepts_invitation};

use super::super::{WorldRequest, WorldUi};

/// The away clock and the input not yet looked at.
#[derive(Debug, Default)]
pub(super) struct SocialHost {
    /// Started at the first frame.
    clock: Option<AwayClock>,
    /// The last input since the last frame.
    input: Option<Instant>,
}

/// An inviter's guild relations: (in my guild, in my alliance).
pub(super) type GuildOf<'a> = &'a dyn Fn(u32) -> (bool, bool);

/// `WndProc`'s activity: every window message but `WM_KEYUP` ("when someone
/// was typing `/afk message` he was put online directly, because enter-up was
/// captured"). Eden's: the user's input events but a key release; the
/// window's own (focus, a pointer gone, a screenshot) are not input.
fn is_user_input(event: &egui::Event) -> bool {
    use egui::Event as E;
    match event {
        E::Key { pressed, .. } => *pressed,
        E::Text(_)
        | E::Copy
        | E::Cut
        | E::Paste(_)
        | E::PointerMoved(_)
        | E::MouseMoved(_)
        | E::PointerButton { .. }
        | E::MouseWheel { .. }
        | E::Zoom(_)
        | E::Touch { .. }
        | E::Ime(_) => true,
        _ => false,
    }
}

impl WorldUi {
    /// The window's events at `now` (before the layer takes
    /// them, `map_view`); any user input restarts the idle time.
    pub fn qol_input_events(&mut self, events: &[egui::Event], now: Instant) {
        if events.iter().any(is_user_input) {
            self.hud.social.input = Some(now);
        }
    }

    /// The social switches, each frame (`pump_friends`), with the session's
    /// guild records for the inviters.
    pub fn qol_social(
        &mut self,
        table: &FriendTable,
        world: &eden_session::session_world::SessionWorld,
    ) {
        let guild_of = |agent: u32| {
            let guild = world.agent_guild(agent);
            if guild == 0 {
                return (false, false);
            }
            world
                .with_guild(|g| (g.own_index() == guild, g.ally_rank(guild).is_some()))
                .unwrap_or((false, false))
        };
        self.qol_social_with(table, &guild_of, Instant::now());
    }

    /// [`Self::qol_social`] at `now`, the guild relations from `guild_of`.
    pub(super) fn qol_social_with(
        &mut self,
        table: &FriendTable,
        guild_of: GuildOf<'_>,
        now: Instant,
    ) {
        let prefs = self.qol_prefs();
        // `TickIsToggle`.
        self.party_host.set_tick_toggle(prefs.tick_is_toggle);
        // Pref flag `0x6d` places the mission button.
        let legacy = self
            .options
            .prefs()
            .flag(eden_client::options::flag::LEGACY_MISSION_BUTTON);
        self.party_host.set_legacy_mission(legacy);
        // Every arrival is looked at once, the switches as they are now.
        for party in self.party_host.take_invite_taps() {
            if !prefs.invites.any() {
                continue;
            }
            let Some(parties) = self.party_host.invite_parties(party) else {
                continue;
            };
            let name = parties
                .inviter
                .and_then(|p| self.hud.qol.name(Some(p)))
                .map(<[u16]>::to_vec);
            let agent = parties.inviter.and_then(|p| self.party_host.agent_of(p));
            let (guildmate, ally) = agent.map_or((false, false), guild_of);
            let facts = InviteFacts {
                outpost: parties.outpost,
                leader: parties.leader,
                ticked: parties.ticked,
                mine: parties.mine,
                theirs: parties.theirs,
                friend: name
                    .as_deref()
                    .and_then(|n| table.find_by_character(n))
                    .is_some_and(|f| f.category == category::FRIEND),
                guildmate,
                ally,
            };
            if accepts_invitation(prefs.invites, facts) {
                tracing::info!(
                    party,
                    "qol: party invitation accepted (GWToolbox's auto-accept)"
                );
                self.party_host.accept_invite(party);
            }
        }
        // `AutoSetAway` / `AutoSetOnline`.
        let mine = table.player_status();
        let clock = self
            .hud
            .social
            .clock
            .get_or_insert_with(|| AwayClock::new(now));
        let mut set = self
            .hud
            .social
            .input
            .take()
            .and_then(|at| clock.input(prefs.away, at, mine));
        if set.is_none() {
            set = clock.tick(prefs.away, now, mine);
        }
        if let Some(status) = set {
            tracing::info!(
                status,
                "qol: player status set (GWToolbox's auto away / online)"
            );
            self.requests.push(WorldRequest::PlayerStatus(status));
        }
    }
}

#[cfg(test)]
mod tests;
