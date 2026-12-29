//! The rest of the guild state the guild window reads: the member table, the
//! invitations, the alliance, the MOTD, the history and the transaction
//! responses (`306`), fed by the same guild messages as
//! [`super::GuildTable`].
//!
//! | Message | Effect | Here |
//! |---|---|---|
//! | `295 MemberAdd` | an upsert by name, stamped with the local clock | [`Roster::members`] |
//! | `296 MemberRemove` | removed by name | removed |
//! | `297`/`299`/`300`/`301` → `298` | the staged member update, mask bits 1 name / 2 note / 4 `{minutes, now, status}` / 8 rank, applied on finalize | [`Roster::apply`] |
//! | `291`/`292` | add / remove by `(Guid, type)` | [`Roster::invitations`] |
//! | `278`/`279` | a member (rank 2) ends the alliance invitations, the leader (rank 3) goes first / the local guild's removal clears it all | [`Roster::alliance`] |
//! | `303 Motd` | the text and its author | [`Roster::motd`] |
//! | `287 EventAdd` | a history event added | [`Roster::events`] |
//! | `306 Response` | a transaction's `{trans, code}` | [`Roster::take_responses`] |
//! | `305 GuildReset` | everything cleared | cleared |
//!
//! **Personal data**: names, notes and the MOTD
//! are [`EncodedText`] (its `Debug` prints a length); the `Guid`s are
//! [`GuildKey`]s (redacted). Nothing here logs.

use std::collections::VecDeque;
use std::time::Instant;

use eden_network::game::typed::{EncodedText, MemberUpdate};

use crate::game::{GuildKey, GuildMisc};

/// Guild rank 1: an invited member not yet joined (the roster's "invited"
/// category).
pub const RANK_INVITED: u8 = 1;

/// The most history events kept. **Eden's** bound.
const MAX_EVENTS: usize = 256;

/// The most unread responses (and new invitations) kept. **Eden's** bound.
const MAX_RESPONSES: usize = 64;

/// One guild member record, the fields the window reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Member {
    /// The member's name, the table's key.
    pub name: EncodedText,
    /// The current character's name (`295`'s second name, or the first when
    /// that is empty).
    pub current: EncodedText,
    /// The inviter's name.
    pub inviter: EncodedText,
    /// The note (`wchar[64]`).
    pub note: EncodedText,
    /// Minutes since the last logon when the message came.
    pub logon_minutes: u32,
    /// The local clock then.
    pub stamped: Instant,
    /// A `295` value of unknown meaning.
    pub value: u32,
    /// The guild rank.
    pub rank: u8,
    /// The guild status (0 offline).
    pub status: u32,
}

/// One guild invitation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Invitation {
    /// The inviting guild's `Guid`.
    pub key: GuildKey,
    /// Guild invite type (0 guild, 1 guest, 2 member).
    pub kind: u8,
    /// The guild's name.
    pub guild: EncodedText,
    /// Its tag.
    pub tag: EncodedText,
    /// The inviter's name.
    pub inviter: EncodedText,
    /// The invitation's date (a small date-time).
    pub date: u32,
    /// Its age in minutes when sent.
    pub age_minutes: u32,
    /// The local clock on arrival.
    pub arrived: Instant,
}

/// The alliance ranks (`278`).
pub mod ally_rank {
    /// Asked, not yet in.
    pub const INVITED: u8 = 1;
    /// A member.
    pub const MEMBER: u8 = 2;
    /// The leading guild.
    pub const LEADER: u8 = 3;
}

/// An alliance invitation's kind.
const ALLIANCE_INVITE: u8 = 0;

/// One alliance member record (`278`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AllianceMember {
    /// The guild's index in the guild table.
    pub guild: u16,
    /// Its `Guid`.
    pub key: GuildKey,
    /// The alliance rank.
    pub rank: u8,
    /// When it joined or was asked in (a small date-time, as a history
    /// event's); 0 for none.
    pub value: u32,
}

/// One history event (`287`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GuildEvent {
    /// The time (a small date-time).
    pub time: u32,
    /// The coded text.
    pub text: EncodedText,
}

/// The staged member update.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Staged {
    mask: u8,
    current: EncodedText,
    note: EncodedText,
    logged: [u32; 2],
    rank: u8,
}

/// The tables.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Roster {
    members: Vec<Member>,
    invitations: Vec<Invitation>,
    alliance: Vec<AllianceMember>,
    motd: EncodedText,
    motd_author: EncodedText,
    events: Vec<GuildEvent>,
    staged: Option<Staged>,
    responses: VecDeque<(u32, u8)>,
    arrived: VecDeque<Invitation>,
    /// Bumped on every change, so a reader can skip an unchanged frame.
    generation: u64,
}

/// Member update mask bits.
mod mask {
    pub(super) const NAME: u8 = 1;
    pub(super) const NOTE: u8 = 2;
    pub(super) const LOGGED: u8 = 4;
    pub(super) const RANK: u8 = 8;
}

impl Roster {
    /// Applies one message as the client does; `own` is the local
    /// guild's `Guid` (`279` of it clears the alliance).
    #[allow(clippy::too_many_lines, reason = "one arm per message")]
    pub fn apply(&mut self, message: &GuildMisc, own: &GuildKey) {
        match message {
            GuildMisc::MemberAdd {
                names: [name, current, inviter],
                note,
                values: [_, minutes, value, status],
                byte,
            } => {
                self.members.retain(|m| m.name != *name);
                let current = if current.0.first().is_some_and(|&u| u != 0) {
                    current.clone()
                } else {
                    name.clone()
                };
                self.members.push(Member {
                    name: name.clone(),
                    current,
                    inviter: inviter.clone(),
                    note: note.clone(),
                    logon_minutes: *minutes,
                    stamped: Instant::now(),
                    value: *value,
                    rank: *byte,
                    status: *status,
                });
            }
            GuildMisc::MemberRemove { name } => self.members.retain(|m| m.name != *name),
            GuildMisc::MemberUpdate(update) => {
                let s = self.staged.get_or_insert_with(Staged::default);
                match update {
                    MemberUpdate::CharName(n) => {
                        s.mask |= mask::NAME;
                        s.current = n.clone();
                    }
                    MemberUpdate::LastActivity(_, n) => {
                        s.mask |= mask::NOTE;
                        s.note = n.clone();
                    }
                    MemberUpdate::LastLogged(v) => {
                        s.mask |= mask::LOGGED;
                        s.logged = *v;
                    }
                    MemberUpdate::Rank(r) => {
                        s.mask |= mask::RANK;
                        s.rank = *r;
                    }
                    _ => {}
                }
            }
            GuildMisc::MemberUpdateFinalize { name } => {
                // Eden drops a `298` for a missing record.
                let staged = self.staged.take().unwrap_or_default();
                if let Some(m) = self.members.iter_mut().find(|m| m.name == *name) {
                    if staged.mask & mask::NAME != 0 {
                        m.current = staged.current;
                    }
                    if staged.mask & mask::NOTE != 0 {
                        m.note = staged.note;
                    }
                    if staged.mask & mask::LOGGED != 0 {
                        let [minutes, status] = staged.logged;
                        m.logon_minutes = minutes;
                        m.stamped = Instant::now();
                        m.status = status;
                    }
                    if staged.mask & mask::RANK != 0 {
                        m.rank = staged.rank;
                    }
                }
            }
            GuildMisc::InviteAdd {
                key,
                name,
                tag,
                inviter,
                values: [date, age],
                id,
            } => {
                self.invitations
                    .retain(|i| !(i.key == *key && i.kind == *id));
                let invitation = Invitation {
                    key: *key,
                    kind: *id,
                    guild: name.clone(),
                    tag: tag.clone(),
                    inviter: inviter.clone(),
                    date: *date,
                    age_minutes: *age,
                    arrived: Instant::now(),
                };
                if self.arrived.len() == MAX_RESPONSES {
                    self.arrived.pop_front();
                }
                self.arrived.push_back(invitation.clone());
                self.invitations.push(invitation);
            }
            GuildMisc::InviteRemove { key, id } => self
                .invitations
                .retain(|i| !(i.key == *key && i.kind == *id)),
            GuildMisc::AllianceMemberAdd {
                guild,
                key,
                rank,
                value,
            } => {
                if *rank == ally_rank::MEMBER {
                    self.invitations.retain(|i| i.kind != ALLIANCE_INVITE);
                }
                self.alliance.retain(|a| a.key != *key);
                let at = if *rank == ally_rank::LEADER {
                    0
                } else {
                    self.alliance.len()
                };
                self.alliance.insert(
                    at,
                    AllianceMember {
                        guild: *guild,
                        key: *key,
                        rank: *rank,
                        value: *value,
                    },
                );
            }
            GuildMisc::AllianceMemberRemove { key } => {
                if key == own {
                    self.alliance.clear();
                } else {
                    self.alliance.retain(|a| a.key != *key);
                }
            }
            GuildMisc::Motd { text, author } => {
                self.motd = text.clone();
                self.motd_author = author.clone();
            }
            GuildMisc::EventAdd { value, text } => {
                if self.events.len() == MAX_EVENTS {
                    self.events.remove(0);
                }
                self.events.push(GuildEvent {
                    time: *value,
                    text: text.clone(),
                });
            }
            GuildMisc::Response { value, code } => {
                if self.responses.len() == MAX_RESPONSES {
                    self.responses.pop_front();
                }
                self.responses.push_back((*value, *code));
            }
            GuildMisc::AssignNone => {
                self.alliance.clear();
                self.motd = EncodedText::default();
                self.motd_author = EncodedText::default();
            }
            GuildMisc::Reset => {
                let generation = self.generation;
                *self = Self {
                    generation,
                    ..Self::default()
                };
            }
            _ => return,
        }
        self.generation = self.generation.wrapping_add(1);
    }

    /// The members, in arrival order.
    #[must_use]
    pub fn members(&self) -> &[Member] {
        &self.members
    }

    /// The member named `name`.
    #[must_use]
    pub fn member(&self, name: &[u16]) -> Option<&Member> {
        self.members.iter().find(|m| m.name.0 == name)
    }

    /// The invitations, in arrival order.
    #[must_use]
    pub fn invitations(&self) -> &[Invitation] {
        &self.invitations
    }

    /// The alliance's guilds.
    #[must_use]
    pub fn alliance(&self) -> &[AllianceMember] {
        &self.alliance
    }

    /// The MOTD and its author.
    #[must_use]
    pub fn motd(&self) -> (&EncodedText, &EncodedText) {
        (&self.motd, &self.motd_author)
    }

    /// The history, oldest first.
    #[must_use]
    pub fn events(&self) -> &[GuildEvent] {
        &self.events
    }

    /// The change counter.
    #[must_use]
    pub const fn generation(&self) -> u64 {
        self.generation
    }

    /// Takes the `306` responses since the last call: `(transaction, code)`.
    pub fn take_responses(&mut self) -> Vec<(u32, u8)> {
        self.responses.drain(..).collect()
    }

    /// Takes the invitations that came since the last call.
    pub fn take_arrived(&mut self) -> Vec<Invitation> {
        self.arrived.drain(..).collect()
    }
}
