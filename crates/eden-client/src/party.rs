//! The party client's membership: the party table, kept from the party
//! protocol's messages and read by the party window.
//!
//! | Here | What it is |
//! |---|---|
//! | [`PartyTable::apply`] | Members and heroes joining, leaving and signalling ready |
//! | [`Party::rows`] | The rows: each player, then the heroes it owns |
//! | [`Member::signalled`] | Whether the member is ready: flag `0x02` |
//!
//! **Server-authoritative**: nothing here adds a member on its own;
//! the ready menu and Leave send and wait. A membership stream builds a
//! fresh copy that replaces the party's members at its end, and the adds
//! inside it are silent: [`PartyTable::apply`] reports no change for
//! them. Henchmen (`447`–`449`), the two invitation lists (`452`–`457`) and
//! leadership (`458`) are kept; team agents and hard mode are not.
//!
//! `eden-client` has no `eden-network` edge: the composition root copies the
//! link's party messages into [`PartyUpdate`] field for field.

use std::collections::BTreeMap;

use crate::ui_strings::NO_STRING;

pub mod battle;
pub mod sort;

/// How many party warnings there are.
pub const WARNING_COUNT: usize = 8;

/// The text id of each party warning.
pub const PARTY_WARNINGS: [u32; WARNING_COUNT] =
    [0x83d2, 0xa3c, 0xa3d, 0xa3e, 0xa3f, 0xa40, 0xa41, 0xca5c];

/// The heroes the client knows, 0..=39; hero 0 is none.
const HEROES: usize = 40;

/// Each hero's name string id.
const HERO_NAMES: [u32; HEROES] = [
    NO_STRING,
    0xb6e1,
    0xb6df,
    0x8db2,
    0xb6dd,
    0xa4c3,
    0xb6a8,
    0xb6aa,
    0xa4c2,
    0xb6ac,
    0xb6b1,
    0xb6e3,
    0xb6c7,
    0xb711,
    0xb6fb,
    0xb6fa,
    0x0001_435b,
    0x0001_6cdd,
    0x0001_035c,
    0x0001_0353,
    0x0001_0358,
    0xf5b0,
    0x0001_0351,
    0x0001_035e,
    0x0001_0eaf,
    0x0001_0360,
    0x0001_034f,
    0x0001_0356,
    0x0001_6dd8,
    0x0001_6dd9,
    0x0001_6dda,
    0x0001_6ddb,
    0x0001_6ddc,
    0x0001_6ddd,
    0x0001_6dde,
    0x0001_6ddf,
    0x0001_7412,
    0x0001_8233,
    0x0001_3864,
    0x0001_386c,
];

/// Each hero's description string id.
const HERO_BLURBS: [u32; HEROES] = [
    NO_STRING,
    0xdc5b,
    0xdc5a,
    0xdc54,
    0xdc59,
    0xdc56,
    0xdc51,
    0xdc52,
    0xdc55,
    0xdc53,
    0xdc57,
    0xdc5c,
    0xdc58,
    0xdc5e,
    0xdc5d,
    0xb7ae,
    0x0001_32a6,
    0x0001_6aa5,
    0x380,
    0x312,
    0x9725,
    0x29a,
    0x29c,
    0x382,
    0x97fd,
    0x8704,
    0x297,
    0x37e,
    0x0001_6dd8,
    0x0001_6dd9,
    0x0001_6dda,
    0x0001_6ddb,
    0x0001_6ddc,
    0x0001_6ddd,
    0x0001_6dde,
    0x0001_6ddf,
    0x0001_7413,
    0x0001_8235,
    0x0001_3866,
    0x0001_386e,
];

/// Each hero's description string id; hero 0's is [`NO_STRING`].
#[must_use]
pub fn hero_blurb_ids() -> &'static [u32] {
    &HERO_BLURBS
}

/// Each hero's name string id: it names a hero's agent that has no name of its
/// own. Hero 0's is [`NO_STRING`].
#[must_use]
pub fn hero_name_ids() -> &'static [u32] {
    &HERO_NAMES
}

/// The chat line for an unlocked hero (string `0xd9ea` with the hero's name as
/// its parameter), terminated; `None` when it does not validate.
#[must_use]
pub fn hero_unlocked_line(name_id: u32) -> Option<Vec<u16>> {
    /// The template.
    const TEMPLATE: u32 = 0xd9ea;
    let mut units = eden_text::encode_u32(TEMPLATE);
    units.push(eden_text::PARAM_SEGMENT_FIRST);
    units.extend(eden_text::encode_u32(name_id));
    units.extend([eden_text::TERM_INTERMEDIATE, eden_text::TERM_FINAL]);
    crate::chat::line::valid(&units).then_some(units)
}

/// What a hero's doll draws: the two model words of the hero's data row (`115
/// HeroDataAdd`), not the world agent's model. `model_file` is a skeleton with
/// `piece_file` as its one piece, or `model_file` alone when `piece_file` is 0.
/// `None` without a model file.
#[must_use]
pub fn hero_doll_kind(model_file: u32, piece_file: u32) -> Option<crate::agent_model::AgentKind> {
    use crate::agent_model::AgentKind;
    Some(match (model_file, piece_file) {
        (0, _) => return None,
        (model_file_id, 0) => AgentKind::Npc { model_file_id },
        (skeleton_file_id, piece) => AgentKind::CompositeNpc {
            skeleton_file_id,
            parts: vec![piece],
        },
    })
}

/// `Player.flags` bit `0x02`: signalled ("ready").
pub const FLAG_SIGNALLED: u32 = 0x2;
/// `Player.flags` bit `0x01`: copied from the add; set by `462
/// MemberEnterWorld` and cleared by `463 MemberLeaveWorld` — the member is in
/// the world.
pub const FLAG_LOW: u32 = 0x1;
/// `Player.flags` bit `0x04`: soft-disconnected (`461` sets it, `460` clears
/// it).
pub const FLAG_SOFT_DISCONNECTED: u32 = 0x4;

/// One party message, as the link typed it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PartyUpdate {
    /// `466 MembershipBegin`.
    Begin {
        /// The party.
        party: u32,
    },
    /// `467 MembershipEnd`.
    End {
        /// The party.
        party: u32,
    },
    /// `459 MemberAdd`.
    MemberAdd {
        /// The party.
        party: u32,
        /// The player.
        player: u32,
        /// The message's flag word.
        flags: u32,
    },
    /// `464 MemberRemove`.
    MemberRemove {
        /// The party.
        party: u32,
        /// The player.
        player: u32,
    },
    /// `465 MemberSignal`.
    Signal {
        /// The party.
        party: u32,
        /// The player.
        player: u32,
        /// Signalled.
        signalled: bool,
    },
    /// `450 HeroAdd`.
    HeroAdd {
        /// The party.
        party: u32,
        /// The owning player.
        owner: u32,
        /// The hero's agent.
        agent: u32,
        /// The hero id.
        hero: u32,
        /// Its level.
        level: u32,
    },
    /// `451 HeroRemove`.
    HeroRemove {
        /// The party.
        party: u32,
        /// The owning player.
        owner: u32,
        /// The hero's agent.
        agent: u32,
    },
    /// `447 HenchmanAdd`.
    HenchmanAdd {
        /// The party.
        party: u32,
        /// The henchman's agent.
        agent: u32,
        /// The profession id.
        profession: u32,
        /// Its level.
        level: u32,
    },
    /// `448 HenchmanRemove`.
    HenchmanRemove {
        /// The party.
        party: u32,
        /// The henchman's agent.
        agent: u32,
    },
    /// `449 HenchmanRemoveAll`.
    HenchmanRemoveAll {
        /// The party.
        party: u32,
    },
    /// `452` / `453`: `party` joins the sent or received invitation list.
    InviteAdd {
        /// The other party.
        party: u32,
        /// The sent list (`452`), else the received one (`453`).
        sent: bool,
    },
    /// `454`–`457`: `party` leaves the sent list (`454` we cancelled, `457`
    /// they declined) or the received one (`455` they cancelled, `456` we
    /// declined).
    InviteRemove {
        /// The other party.
        party: u32,
        /// The sent list.
        sent: bool,
    },
    /// `458 Leadership`.
    Leadership {
        /// The local player leads.
        leader: bool,
    },
    /// `460`–`463`: a member's [`FLAG_LOW`] or [`FLAG_SOFT_DISCONNECTED`]
    /// set or cleared.
    MemberFlag {
        /// The party.
        party: u32,
        /// The player.
        player: u32,
        /// The bit.
        flag: u32,
        /// Set, else cleared.
        set: bool,
    },
}

/// The party's player record: the player id and its flags.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Member {
    /// The player id.
    pub player: u32,
    /// [`FLAG_SIGNALLED`], [`FLAG_LOW`].
    pub flags: u32,
}

impl Member {
    /// Whether the member is signalled.
    pub const fn signalled(&self) -> bool {
        self.flags & FLAG_SIGNALLED != 0
    }

    /// Whether the member is in the world ([`FLAG_LOW`]): the party window
    /// greys the bar of one who is not.
    pub const fn in_world(&self) -> bool {
        self.flags & FLAG_LOW != 0
    }
}

/// The party's hero record, less the professions the wire does not carry here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hero {
    /// The hero's agent.
    pub agent: u32,
    /// The owning player.
    pub owner: u32,
    /// The hero id.
    pub hero: u32,
    /// Its level.
    pub level: u32,
}

/// The party's henchman record, less the name: the bar names the agent as the
/// name tags do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Henchman {
    /// The henchman's agent.
    pub agent: u32,
    /// The profession id.
    pub profession: u32,
    /// Its level.
    pub level: u32,
}

/// One party's members.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Party {
    /// The party id.
    pub id: u32,
    /// The players, in the server's order.
    pub players: Vec<Member>,
    /// The heroes, in the server's order.
    pub heroes: Vec<Hero>,
    /// The henchmen, in the server's order (the rows list them after every
    /// player and its heroes).
    pub henchmen: Vec<Henchman>,
    /// The party's team-agent record (bare agent ids, deduplicated): the
    /// team's NPCs, a guild hall's Guild Lord and bodyguards among them (`StoC
    /// 170`, [`PartyTable::add_team_agent`]). Not counted by `count`.
    pub team_agents: Vec<u32>,
}

/// One roster row: a player and the heroes it owns.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row<'a> {
    /// The player.
    pub member: Member,
    /// Its heroes, in order.
    pub heroes: Vec<&'a Hero>,
}

impl Party {
    fn new(id: u32) -> Self {
        Self {
            id,
            ..Self::default()
        }
    }

    /// The rows' order: each player, then its heroes.
    pub fn rows(&self) -> Vec<Row<'_>> {
        self.players
            .iter()
            .map(|&member| Row {
                member,
                heroes: self
                    .heroes
                    .iter()
                    .filter(|h| h.owner == member.player)
                    .collect(),
            })
            .collect()
    }

    /// The party roster count: members + heroes +
    /// henchmen + reservations (not kept here).
    pub fn count(&self) -> usize {
        self.players
            .len()
            .saturating_add(self.heroes.len())
            .saturating_add(self.henchmen.len())
    }

    /// `player`'s place among the players.
    pub fn slot(&self, player: u32) -> Option<usize> {
        self.players.iter().position(|m| m.player == player)
    }

    /// Whether `player` is a member.
    pub fn has_player(&self, player: u32) -> bool {
        self.players.iter().any(|m| m.player == player)
    }
}

/// The flags a member is added with: only [`FLAG_SIGNALLED`] and [`FLAG_LOW`]
/// are kept.
const fn add_flags(f: u32) -> u32 {
    if f & (FLAG_SIGNALLED | FLAG_LOW) == 0 {
        0
    } else if f & FLAG_SIGNALLED != 0 {
        FLAG_SIGNALLED | (f & FLAG_LOW)
    } else {
        FLAG_LOW
    }
}

/// The parties the client knows, by id, and the one being streamed.
#[derive(Clone, Debug, Default)]
pub struct PartyTable {
    parties: BTreeMap<u32, Party>,
    building: Option<Party>,
    /// The parties that invited the local one, in arrival order.
    invites_received: Vec<u32>,
    /// The parties the local one invited.
    invites_sent: Vec<u32>,
    /// `458`'s bit, once the server said.
    leader: Option<bool>,
}

impl PartyTable {
    /// An empty table.
    pub fn new() -> Self {
        Self::default()
    }

    /// The party `id`, if known.
    pub fn party(&self, id: u32) -> Option<&Party> {
        self.parties.get(&id)
    }

    /// Every known party (GWToolbox's `PartyContext::parties`).
    pub fn parties(&self) -> impl Iterator<Item = &Party> {
        self.parties.values()
    }

    /// Every known party's heroes.
    pub fn heroes(&self) -> impl Iterator<Item = &Hero> {
        self.parties.values().flat_map(|p| p.heroes.iter())
    }

    /// The party `player` is in, if any.
    pub fn party_of(&self, player: u32) -> Option<&Party> {
        self.parties.values().find(|p| p.has_player(player))
    }

    /// The party an add or remove for `id` lands in: the streamed copy while
    /// one is open for it (silent), else the known party.
    fn target(&mut self, id: u32) -> Option<(&mut Party, bool)> {
        match &mut self.building {
            Some(b) if b.id == id => Some((b, false)),
            _ => self.parties.get_mut(&id).map(|p| (p, true)),
        }
    }

    /// [`Self::target`] for a member-state message: party 0 is the local
    /// one, which holds `player`.
    fn member_target(&mut self, id: u32, player: u32) -> Option<(&mut Party, bool)> {
        let id = if id == 0 {
            self.party_of(player)?.id
        } else {
            id
        };
        self.target(id)
    }

    /// Takes `player` and its heroes out of every known party but `party`.
    /// Who accepts an invitation gets `459` for the new party and no `464`
    /// for the old one: here a player is in the party it joined last.
    fn left_for(&mut self, party: u32, player: u32) {
        for p in self.parties.values_mut().filter(|p| p.id != party) {
            p.players.retain(|m| m.player != player);
            p.heroes.retain(|h| h.owner != player);
        }
    }

    /// Adds a team agent: the agent joins the party's team agents once, the
    /// party created when the table has none (the only mutator that creates
    /// one). `true` when it was new.
    pub fn add_team_agent(&mut self, party: u32, agent: u32) -> bool {
        let p = self
            .parties
            .entry(party)
            .or_insert_with(|| Party::new(party));
        if p.team_agents.contains(&agent) {
            return false;
        }
        p.team_agents.push(agent);
        true
    }

    /// Removes a team agent: the agent's first entry leaves the party's team
    /// agents; an unknown party is left alone (no party is created). `true`
    /// when one went.
    pub fn remove_team_agent(&mut self, party: u32, agent: u32) -> bool {
        let Some(p) = self.parties.get_mut(&party) else {
            return false;
        };
        let Some(i) = p.team_agents.iter().position(|&a| a == agent) else {
            return false;
        };
        p.team_agents.remove(i);
        true
    }

    /// Applies one message; `true` when a known party's members or flags
    /// changed (what the window re-projects on).
    #[allow(clippy::too_many_lines, reason = "one arm per party message")]
    pub fn apply(&mut self, update: PartyUpdate) -> bool {
        match update {
            PartyUpdate::Begin { party } => {
                self.building = Some(Party::new(party));
                false
            }
            PartyUpdate::End { party } => {
                let Some(built) = self.building.take() else {
                    return false;
                };
                if built.id != party {
                    // The ids must match; drop the copy.
                    return false;
                }
                for member in &built.players {
                    self.left_for(party, member.player);
                }
                let slot = self
                    .parties
                    .entry(party)
                    .or_insert_with(|| Party::new(party));
                slot.players = built.players;
                slot.heroes = built.heroes;
                slot.henchmen = built.henchmen;
                true
            }
            PartyUpdate::MemberAdd {
                party,
                player,
                flags,
            } => {
                let loud = self.target(party).is_some_and(|(p, loud)| {
                    p.players.retain(|m| m.player != player);
                    p.players.push(Member {
                        player,
                        flags: add_flags(flags),
                    });
                    loud
                });
                if loud {
                    self.left_for(party, player);
                }
                loud
            }
            PartyUpdate::MemberRemove { party, player } => {
                self.target(party).is_some_and(|(p, loud)| {
                    p.players.retain(|m| m.player != player);
                    loud
                })
            }
            PartyUpdate::Signal {
                party,
                player,
                signalled,
            } => self.target(party).is_some_and(|(p, loud)| {
                for m in p.players.iter_mut().filter(|m| m.player == player) {
                    if signalled {
                        m.flags |= FLAG_SIGNALLED;
                    } else {
                        m.flags &= !FLAG_SIGNALLED;
                    }
                }
                loud
            }),
            PartyUpdate::HeroAdd {
                party,
                owner,
                agent,
                hero,
                level,
            } => self.target(party).is_some_and(|(p, loud)| {
                p.heroes.retain(|h| h.agent != agent);
                p.heroes.push(Hero {
                    agent,
                    owner,
                    hero,
                    level,
                });
                loud
            }),
            PartyUpdate::HeroRemove {
                party,
                owner,
                agent,
            } => self.target(party).is_some_and(|(p, loud)| {
                p.heroes.retain(|h| !(h.owner == owner && h.agent == agent));
                loud
            }),
            // Assumed: an add for an agent already listed replaces it, as the hero
            // add here does.
            PartyUpdate::HenchmanAdd {
                party,
                agent,
                profession,
                level,
            } => self.target(party).is_some_and(|(p, loud)| {
                p.henchmen.retain(|h| h.agent != agent);
                p.henchmen.push(Henchman {
                    agent,
                    profession,
                    level,
                });
                loud
            }),
            PartyUpdate::HenchmanRemove { party, agent } => {
                self.target(party).is_some_and(|(p, loud)| {
                    p.henchmen.retain(|h| h.agent != agent);
                    loud
                })
            }
            PartyUpdate::HenchmanRemoveAll { party } => {
                self.target(party).is_some_and(|(p, loud)| {
                    p.henchmen.clear();
                    loud
                })
            }
            // A repeat is ignored.
            PartyUpdate::InviteAdd { party, sent } => {
                let list = self.invites_mut(sent);
                if list.contains(&party) {
                    return false;
                }
                list.push(party);
                true
            }
            PartyUpdate::InviteRemove { party, sent } => {
                let list = self.invites_mut(sent);
                let before = list.len();
                list.retain(|&p| p != party);
                list.len() != before
            }
            PartyUpdate::Leadership { leader } => self.leader.replace(leader) != Some(leader),
            PartyUpdate::MemberFlag {
                party,
                player,
                flag,
                set,
            } => self.member_target(party, player).is_some_and(|(p, loud)| {
                for m in p.players.iter_mut().filter(|m| m.player == player) {
                    if set {
                        m.flags |= flag;
                    } else {
                        m.flags &= !flag;
                    }
                }
                loud
            }),
        }
    }

    fn invites_mut(&mut self, sent: bool) -> &mut Vec<u32> {
        if sent {
            &mut self.invites_sent
        } else {
            &mut self.invites_received
        }
    }

    /// The parties that invited the local one, in arrival order.
    pub fn invites_received(&self) -> &[u32] {
        &self.invites_received
    }

    /// The parties the local one invited.
    pub fn invites_sent(&self) -> &[u32] {
        &self.invites_sent
    }

    /// `458`'s leader bit, `None` until the server said.
    pub const fn leader(&self) -> Option<bool> {
        self.leader
    }

    /// Forgets every party (a new instance's stream refills it).
    pub fn clear(&mut self) {
        self.parties.clear();
        self.building = None;
        self.invites_received.clear();
        self.invites_sent.clear();
        self.leader = None;
    }
}

#[cfg(test)]
mod joining_tests {
    use super::{PartyTable, PartyUpdate};

    /// `party` streamed with one member, as `466`, `459`, `467`.
    fn stream(table: &mut PartyTable, party: u32, player: u32) {
        for update in [
            PartyUpdate::Begin { party },
            PartyUpdate::MemberAdd {
                party,
                player,
                flags: 1,
            },
            PartyUpdate::End { party },
        ] {
            table.apply(update);
        }
    }

    /// An accepted invitation: `456`, then `459` for the inviter's party, and
    /// no `464` for the player's own. The player is in the joined party
    /// whichever id is lower, with nobody left in the old one.
    ///
    /// Fails when `459` does not call `left_for` (the old party is found).
    #[test]
    fn who_accepts_an_invitation_is_in_the_inviters_party() {
        const ME: u32 = 0x12;
        const INVITER: u32 = 0x0f;
        for (own, theirs) in [(0x16, 0x25), (0x25, 0x16)] {
            let mut table = PartyTable::new();
            stream(&mut table, own, ME);
            table.apply(PartyUpdate::HeroAdd {
                party: own,
                owner: ME,
                agent: 90,
                hero: 4,
                level: 20,
            });
            stream(&mut table, theirs, INVITER);
            table.apply(PartyUpdate::InviteAdd {
                party: theirs,
                sent: false,
            });
            table.apply(PartyUpdate::InviteRemove {
                party: theirs,
                sent: false,
            });
            assert!(table.apply(PartyUpdate::MemberAdd {
                party: theirs,
                player: ME,
                flags: 1,
            }));
            let mine = table.party_of(ME).expect("in a party");
            assert_eq!((mine.id, mine.count()), (theirs, 2), "own party {own}");
            assert_eq!(table.party(own).map(super::Party::count), Some(0));

            // Leaving: `464`, then a new party of one.
            table.apply(PartyUpdate::MemberRemove {
                party: theirs,
                player: ME,
            });
            stream(&mut table, own, ME);
            let mine = table.party_of(ME).expect("in a party");
            assert_eq!((mine.id, mine.count()), (own, 1));
        }
    }

    /// A stream moves its members too, and an add for a party the table does
    /// not know moves nobody.
    ///
    /// Fails when `467` does not call `left_for`.
    #[test]
    fn a_streamed_member_leaves_its_old_party() {
        let mut table = PartyTable::new();
        stream(&mut table, 3, 7);
        table.apply(PartyUpdate::MemberAdd {
            party: 99,
            player: 7,
            flags: 1,
        });
        assert_eq!(table.party_of(7).map(|p| p.id), Some(3));
        stream(&mut table, 5, 7);
        assert_eq!(table.party_of(7).map(|p| p.id), Some(5));
    }
}

#[cfg(test)]
mod hero_doll_tests {
    use super::hero_doll_kind;
    use crate::agent_model::AgentKind;

    /// Hero 4 (`115`: `0x3f4b`, `0x3bd21`) is its skeleton with one piece; no
    /// piece is the model alone; no model none.
    #[test]
    fn a_heros_doll_is_its_data_rows_model_and_piece() {
        assert_eq!(
            hero_doll_kind(0x3f4b, 0x3_bd21),
            Some(AgentKind::CompositeNpc {
                skeleton_file_id: 0x3f4b,
                parts: vec![0x3_bd21],
            })
        );
        assert_eq!(
            hero_doll_kind(0x3f4b, 0),
            Some(AgentKind::Npc {
                model_file_id: 0x3f4b
            })
        );
        assert_eq!(hero_doll_kind(0, 0x3_bd21), None);
    }
}

#[cfg(test)]
mod hero_name_tests {
    use super::{hero_blurb_ids, hero_name_ids};
    use crate::ui_strings::NO_STRING;

    /// Hero 0 is no hero and names nothing; every real hero of the 40 has a
    /// name and a description, and heroes 28..=35 use one text for both.
    #[test]
    fn every_hero_but_the_first_has_a_name_and_a_description() {
        let (names, blurbs) = (hero_name_ids(), hero_blurb_ids());
        assert_eq!((names.len(), blurbs.len()), (40, 40));
        assert_eq!(
            (names.first(), blurbs.first()),
            (Some(&NO_STRING), Some(&NO_STRING))
        );
        for (name, blurb) in names.iter().zip(blurbs).skip(1) {
            assert!(*name != NO_STRING && *blurb != NO_STRING);
        }
        let shared = names.get(28..36).zip(blurbs.get(28..36));
        assert!(shared.is_some_and(|(n, b)| n == b));
    }
}
