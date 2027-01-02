//! What the party messages change.

use eden_client::party::PartyUpdate;
use eden_link::game::{ItemMessage, MissionMessage, PartyEvent, PartyMessage};
use eden_ui::game::Tree;

use super::invites::MAX_INVITE_TAPS;
use super::{CharParties, PartyFeedItem, PartyHost, henchmen, toast_trigger};

/// One link party message as the table's input; `None` for a message this
/// build of the link adds and the table does not know.
#[allow(clippy::too_many_lines, reason = "one arm per party message")]
pub fn update(message: PartyMessage) -> Option<PartyUpdate> {
    let w = u32::from;
    Some(match message {
        PartyMessage::MembershipBegin { party } => PartyUpdate::Begin { party: w(party) },
        PartyMessage::MembershipEnd { party } => PartyUpdate::End { party: w(party) },
        PartyMessage::MemberAdd {
            party,
            player,
            flags,
        } => PartyUpdate::MemberAdd {
            party: w(party),
            player: w(player),
            flags: u32::from(flags),
        },
        PartyMessage::MemberRemove { party, player } => PartyUpdate::MemberRemove {
            party: w(party),
            player: w(player),
        },
        PartyMessage::MemberSignal {
            party,
            player,
            signalled,
        } => PartyUpdate::Signal {
            party: w(party),
            player: w(player),
            signalled: signalled != 0,
        },
        PartyMessage::HeroAdd {
            party,
            owner,
            agent,
            hero,
            level,
        } => PartyUpdate::HeroAdd {
            party: w(party),
            owner: w(owner),
            agent: w(agent),
            hero: u32::from(hero),
            level: u32::from(level),
        },
        PartyMessage::HeroRemove {
            party,
            owner,
            agent,
        } => PartyUpdate::HeroRemove {
            party: w(party),
            owner: w(owner),
            agent: w(agent),
        },
        PartyMessage::HenchmanAdd {
            party,
            agent,
            profession,
            level,
            ..
        } => PartyUpdate::HenchmanAdd {
            party: w(party),
            agent: w(agent),
            profession: u32::from(profession),
            level: u32::from(level),
        },
        PartyMessage::HenchmanRemove { party, agent } => PartyUpdate::HenchmanRemove {
            party: w(party),
            agent: w(agent),
        },
        PartyMessage::HenchmanRemoveAll { party } => {
            PartyUpdate::HenchmanRemoveAll { party: w(party) }
        }
        PartyMessage::Invitation { party, event } => {
            use eden_link::game::InvitationEvent as E;
            let party = w(party);
            // The window's invitation rows follow the table's lists
            // (`eden_ui::game::party::invite`).
            tracing::info!(party, ?event, "party: invitation");
            match event {
                E::Sent => PartyUpdate::InviteAdd { party, sent: true },
                E::Received => PartyUpdate::InviteAdd { party, sent: false },
                E::CancelSent | E::DeclineReceived => {
                    PartyUpdate::InviteRemove { party, sent: true }
                }
                E::CancelReceived | E::DeclineSent => {
                    PartyUpdate::InviteRemove { party, sent: false }
                }
                _ => return None,
            }
        }
        PartyMessage::Leadership { leader } => PartyUpdate::Leadership {
            leader: leader != 0,
        },
        PartyMessage::MemberState {
            party,
            player,
            event,
        } => {
            use eden_client::party::{FLAG_LOW, FLAG_SOFT_DISCONNECTED};
            use eden_link::game::MemberEvent as E;
            let (flag, set) = match event {
                E::ConnectSoft => (FLAG_SOFT_DISCONNECTED, false),
                E::DisconnectSoft => (FLAG_SOFT_DISCONNECTED, true),
                E::EnterWorld => (FLAG_LOW, true),
                E::LeaveWorld => (FLAG_LOW, false),
                _ => return None,
            };
            PartyUpdate::MemberFlag {
                party: w(party),
                player: w(player),
                flag,
                set,
            }
        }
        _ => return None,
    })
}

impl PartyHost {
    /// Takes the items into the table and re-projects the window.
    pub fn pump(&mut self, tree: &mut Tree, items: Vec<PartyFeedItem>) {
        let mut changed = false;
        for item in items {
            match item {
                // `446 HardMode`: the server's authoritative bit.
                PartyFeedItem::Event(PartyEvent::Message(PartyMessage::HardMode { on })) => {
                    self.hard_mode = on != 0;
                    changed = true;
                }
                PartyFeedItem::Event(PartyEvent::Message(message)) => {
                    if let PartyMessage::MemberState { player, event, .. } = message {
                        // The roster place, from 0: never who it is.
                        let slot = self
                            .table
                            .party_of(u32::from(player))
                            .and_then(|p| p.slot(u32::from(player)));
                        tracing::info!(slot, ?event, "party: member state");
                    }
                    if let Some(u) = update(message) {
                        // The answer to a kick or a leave, for a bug report.
                        if matches!(u, eden_client::party::PartyUpdate::HeroRemove { .. }) {
                            eden_base::report(&format_args!("party: a hero left (StoC 451)"));
                        }
                        changed |= self.table.apply(u);
                    }
                    // `OnPartyInviteReceived` runs after the
                    // table took it (a post-packet callback).
                    if let PartyMessage::Invitation {
                        party,
                        event: eden_link::game::InvitationEvent::Received,
                    } = message
                        && self.invite_taps.len() < MAX_INVITE_TAPS
                    {
                        self.invite_taps.push(u32::from(party));
                    }
                    // The invite and ready-check toasts.
                    let mine = self.client_party().map(|p| (p.id, p.players.as_slice()));
                    let (me, leading) = (self.me(), self.table.leader());
                    let map = self.instance_map;
                    if let Some(t) = toast_trigger::party_trigger(&message, me, mine, leading, map)
                        && self.toast_taps.len() < toast_trigger::MAX_PARTY_TAPS
                    {
                        self.toast_taps.push(t);
                    }
                }
                PartyFeedItem::Event(PartyEvent::Controlled(agent)) => {
                    self.controlled = Some(agent);
                    self.reported = true;
                    changed = true;
                }
                // A map load (`405`, each instance's): the game view the
                // warning box belongs to is rebuilt, so the box goes with it.
                // Nothing is sent.
                PartyFeedItem::ServerTime { .. } => {
                    if let Some(w) = self.warning.take() {
                        tracing::info!("mission entry warning closed: map load");
                        w.close(tree);
                    }
                    self.reported = false;
                    self.team_records.clear();
                    // The server change empties the party
                    // table (every party, the streamed copy, both invite lists,
                    // the leader and hard-mode bits) and the player records.
                    // The new instance's stream refills both after `405`.
                    self.table.clear();
                    self.battle_reset(tree);
                    self.agents.clear();
                    // Player, party and agent ids are the instance's: what
                    // the old one said of an id is not the new one's.
                    // (Its agents come only once `405` is answered.)
                    self.stats.clear();
                    self.char_parties = CharParties::default();
                    self.professions.clear();
                    self.char_professions.clear();
                    self.henchmen = henchmen::Henchmen::default();
                    self.combo.clear();
                    self.hard_mode = false;
                    // The new instance's party assign
                    // re-creates the window: a toggled-off one comes back.
                    self.closed = false;
                    changed = true;
                }
                PartyFeedItem::Event(_)
                | PartyFeedItem::HeldItem { .. }
                | PartyFeedItem::TeamToken { .. } => {}
                PartyFeedItem::Professions {
                    agent,
                    primary,
                    secondary,
                } => {
                    self.professions.insert(agent, (primary, secondary));
                    changed = true;
                }
                // No bar reads it (the tags are `166`'s): no re-projection.
                PartyFeedItem::CharProfessions {
                    agent,
                    primary,
                    secondary,
                } => {
                    self.char_professions.insert(agent, (primary, secondary));
                }
                PartyFeedItem::Henchman(fact) => self.henchmen.apply(fact),
                PartyFeedItem::PlayerAgent { player, agent } => {
                    // An agent id is used again once its player has left:
                    // it is the newest player's alone.
                    self.agents.retain(|_, held| *held != agent);
                    self.agents.insert(player, agent);
                    changed = true;
                }
                PartyFeedItem::Mission { kind, flags } => {
                    changed |= self.mission.replace((kind, flags)) != Some((kind, flags));
                }
                PartyFeedItem::Map { id } => {
                    self.select_map(tree, id);
                    changed |= self.sort.set_map(id);
                }
            }
        }
        if changed {
            self.project(tree);
        }
    }

    /// The agents' health and status (`ItemMessage::AgentNotify` /
    /// `AgentStatus`); the window follows when a shown bar changed.
    pub fn pump_stats(&mut self, tree: &mut Tree, messages: &[ItemMessage]) {
        let mut changed = false;
        for m in messages {
            // `176` / `177`, the consider colour's party.
            if self.char_parties.pump(m) {
                continue;
            }
            match *m {
                ItemMessage::AgentNotify {
                    id,
                    agent,
                    value,
                    float,
                    ..
                } => changed |= self.stats.notify(id, agent, value, float),
                ItemMessage::AgentStatus { agent, status, .. } => {
                    self.stats.status(agent, status);
                    changed = true;
                }
                // The character's destroy: the client drops the kept data of
                // a player of another team, and keeps everyone else's.
                ItemMessage::AgentDestroyed { agent } if self.other_teams.contains(&agent) => {
                    self.stats.forget(agent);
                    changed = true;
                }
                ItemMessage::BlankAgent { agent } => {
                    self.stats.forget(agent);
                    changed = true;
                }
                ItemMessage::HardModeAllowed { allowed } => {
                    self.hard_mode_allowed = allowed != 0;
                    changed = true;
                }
                ItemMessage::Mission(MissionMessage::SelectWarning { warning }) => {
                    self.select_answered();
                    self.battle_apply(eden_client::party::battle::BattleUpdate::SelectAnswered);
                    self.select_warning(tree, warning);
                }
                ItemMessage::Mission(MissionMessage::RedirectState { state, .. }) => {
                    self.battle_apply(eden_client::party::battle::BattleUpdate::Redirect(
                        state != 0,
                    ));
                }
                ItemMessage::PartyBattle(ref m) => self.battle_message(m),
                // `471`: the Select Mission dialog's list.
                ItemMessage::RedirectList {
                    ref missions,
                    ref options,
                } => self.select_list(tree, missions, options),
                ItemMessage::HeroData(ref d) => {
                    self.hero_data
                        .insert(u32::from(d.hero), (d.primary, d.secondary, d.level));
                    self.hero_models
                        .insert(u32::from(d.hero), (d.word_14, d.word_18));
                    if let Some(m) = &d.mercenary {
                        // The row keeps the name only with a non-zero id.
                        let units = m.name.0.split(|&u| u == 0).next().unwrap_or_default();
                        let name = if m.id == 0 {
                            String::new()
                        } else {
                            String::from_utf16_lossy(units)
                        };
                        if name.is_empty() {
                            self.merc_names.remove(&u32::from(d.hero));
                        } else {
                            self.merc_names.insert(u32::from(d.hero), name);
                        }
                    }
                    changed = true;
                }
                ItemMessage::HeroEnabled { hero, enabled } => {
                    tracing::debug!(hero, enabled, "hero enabled (118/119)");
                    if enabled {
                        self.disabled_heroes.remove(&u32::from(hero));
                    } else {
                        self.disabled_heroes.insert(u32::from(hero));
                    }
                }
                _ => {}
            }
        }
        if changed {
            self.project(tree);
        }
    }
}
