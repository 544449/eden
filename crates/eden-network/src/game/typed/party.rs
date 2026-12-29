//! The party protocol's membership messages (`StoC` 434–486): the ones the party window
//! reads. Numbers only — ids, flags, levels; no text.
//!
//! Field widths are the receive table's rows (`0x204` = `u16`, `0x104` =
//! `u8`). The member signal is `{opcode, partyId, playerId, signalled}`.
//! `HeroAdd`'s order is owner, agent, hero, level (Assumed). The member-state
//! messages `460`–`463` are `{partyId, playerId}`.

use super::wire::{Value, text, u};
use super::{Reader, TypedError};
use crate::game::opcode::StocOpcode;

/// One membership message. `party` is the server's party id (0 stands for the
/// local party elsewhere).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum PartyMessage {
    /// `466 MembershipBegin`: a membership stream for `party` starts; adds
    /// until its end build a fresh copy.
    MembershipBegin {
        /// The party.
        party: u16,
    },
    /// `467 MembershipEnd`: the stream's copy replaces the party's members.
    MembershipEnd {
        /// The party.
        party: u16,
    },
    /// `459 MemberAdd`: a player joins (or is streamed).
    MemberAdd {
        /// The party.
        party: u16,
        /// The player id.
        player: u16,
        /// Bit `0x02` signalled, bit `0x01` unknown (only the low two bits
        /// are kept).
        flags: u8,
    },
    /// `464 MemberRemove`: a player leaves.
    MemberRemove {
        /// The party.
        party: u16,
        /// The player id.
        player: u16,
    },
    /// `465 MemberSignal`: a player's ready flag.
    MemberSignal {
        /// The party.
        party: u16,
        /// The player id.
        player: u16,
        /// Non-zero: signalled.
        signalled: u8,
    },
    /// `450 HeroAdd`: a hero joins under its owner.
    HeroAdd {
        /// The party.
        party: u16,
        /// The owning player.
        owner: u16,
        /// The hero's agent.
        agent: u16,
        /// The hero id.
        hero: u8,
        /// Its level.
        level: u8,
    },
    /// `451 HeroRemove`.
    HeroRemove {
        /// The party.
        party: u16,
        /// The owning player.
        owner: u16,
        /// The hero's agent.
        agent: u16,
    },
    /// `446 HardMode`: the party's hard mode, the authoritative bit (the echo
    /// of `CtoS 155`, and sent with every new party).
    HardMode {
        /// Non-zero: hard mode.
        on: u8,
    },
    /// `447 HenchmanAdd` `(partyId, agentId, wchar_t const*, profession,
    /// level)`. Henchmen belong to the party, not a player.
    HenchmanAdd {
        /// The party.
        party: u16,
        /// The henchman's agent.
        agent: u16,
        /// The henchman's name (`wchar_t[20]`, a bounded copy).
        name: HenchmanName,
        /// The profession id.
        profession: u8,
        /// Its level.
        level: u8,
    },
    /// `448 HenchmanRemove` `(partyId, agentId)`.
    HenchmanRemove {
        /// The party.
        party: u16,
        /// The henchman's agent.
        agent: u16,
    },
    /// `449 HenchmanRemoveAll` `(partyId)`.
    HenchmanRemoveAll {
        /// The party.
        party: u16,
    },
    /// `452`–`457`: an invitation between the local party and `party`
    /// (by party id; [`InvitationEvent`]).
    Invitation {
        /// The other party.
        party: u16,
        /// Which of the six.
        event: InvitationEvent,
    },
    /// `458 Leadership` `(int)`: whether the local player leads the party.
    Leadership {
        /// Non-zero: the local player leads.
        leader: u8,
    },
    /// `460`–`463`: one of a member's `Player.flags` bits changes
    /// (by party and player id; [`MemberEvent`]).
    /// Party 0 is the local party.
    MemberState {
        /// The party.
        party: u16,
        /// The player id.
        player: u16,
        /// Which of the four.
        event: MemberEvent,
    },
}

/// The four member-state messages and the `Player.flags` bit each moves
/// (an unknown player is not accepted).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum MemberEvent {
    /// `460 MemberConnectSoft`: clears `0x4`.
    ConnectSoft,
    /// `461 MemberDisconnectSoft`: sets `0x4` (soft-disconnected).
    DisconnectSoft,
    /// `462 MemberEnterWorld`: sets `0x1` (in the world).
    EnterWorld,
    /// `463 MemberLeaveWorld`: clears `0x1`.
    LeaveWorld,
}

impl MemberEvent {
    /// The opcode.
    const fn opcode(self) -> StocOpcode {
        use StocOpcode as S;
        match self {
            Self::ConnectSoft => S::MemberConnectSoft,
            Self::DisconnectSoft => S::MemberDisconnectSoft,
            Self::EnterWorld => S::MemberEnterWorld,
            Self::LeaveWorld => S::MemberLeaveWorld,
        }
    }
}

/// The six invitation messages. The party moves into or out of one of the two
/// invitation lists, received and sent; a removal carries a reason.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum InvitationEvent {
    /// `452 InvitationSent`: into the sent list.
    Sent,
    /// `453 InvitationReceived`: into the received list.
    Received,
    /// `454 InvitationCancelSent`: out
    /// of the sent list (we cancelled), reason 1.
    CancelSent,
    /// `455 InvitationCancelReceived`: out of the received list (they cancelled), reason 0.
    CancelReceived,
    /// `456 InvitationDeclineSent`: out of the received list (we declined), reason 2.
    DeclineSent,
    /// `457 InvitationDeclineReceived`: out of the sent list (they declined). Assumed, by
    /// symmetry.
    DeclineReceived,
}

impl InvitationEvent {
    /// The opcode.
    const fn opcode(self) -> StocOpcode {
        use StocOpcode as S;
        match self {
            Self::Sent => S::InvitationSent,
            Self::Received => S::InvitationReceived,
            Self::CancelSent => S::InvitationCancelSent,
            Self::CancelReceived => S::InvitationCancelReceived,
            Self::DeclineSent => S::InvitationDeclineSent,
            Self::DeclineReceived => S::InvitationDeclineReceived,
        }
    }
}

/// `Henchman.name`'s units (`wchar_t[20]`; the wire's `wstr` is below 20).
pub const HENCHMAN_NAME_UNITS: usize = 20;

/// `447`'s name, as the wire has it. Whether it is an encoded string or text
/// is not known. `Debug` prints the length only.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct HenchmanName {
    /// The units; past `len` zero.
    pub units: [u16; HENCHMAN_NAME_UNITS],
    /// The live count.
    pub len: u8,
}

impl HenchmanName {
    /// The live units.
    #[must_use]
    pub fn as_units(&self) -> &[u16] {
        self.units.get(..usize::from(self.len)).unwrap_or(&[])
    }
}

impl core::fmt::Debug for HenchmanName {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "HenchmanName([{} units])", self.len)
    }
}

impl PartyMessage {
    /// The message `named` is, if it is one of these.
    pub(super) fn read(
        named: StocOpcode,
        r: &mut Reader<'_, '_>,
    ) -> Result<Option<Self>, TypedError> {
        use StocOpcode as S;
        Ok(Some(match named {
            S::MembershipBegin => Self::MembershipBegin { party: r.u16()? },
            S::MembershipEnd => Self::MembershipEnd { party: r.u16()? },
            S::MemberAdd => Self::MemberAdd {
                party: r.u16()?,
                player: r.u16()?,
                flags: r.u8()?,
            },
            S::MemberRemove => Self::MemberRemove {
                party: r.u16()?,
                player: r.u16()?,
            },
            S::MemberSignal => Self::MemberSignal {
                party: r.u16()?,
                player: r.u16()?,
                signalled: r.u8()?,
            },
            S::HeroAdd => Self::HeroAdd {
                party: r.u16()?,
                owner: r.u16()?,
                agent: r.u16()?,
                hero: r.u8()?,
                level: r.u8()?,
            },
            S::HeroRemove => Self::HeroRemove {
                party: r.u16()?,
                owner: r.u16()?,
                agent: r.u16()?,
            },
            S::HardMode => Self::HardMode { on: r.u8()? },
            S::HenchmanAdd => {
                let party = r.u16()?;
                let agent = r.u16()?;
                let (units, len) = r.units_fixed::<HENCHMAN_NAME_UNITS>()?;
                Self::HenchmanAdd {
                    party,
                    agent,
                    name: HenchmanName { units, len },
                    profession: r.u8()?,
                    level: r.u8()?,
                }
            }
            S::HenchmanRemove => Self::HenchmanRemove {
                party: r.u16()?,
                agent: r.u16()?,
            },
            S::HenchmanRemoveAll => Self::HenchmanRemoveAll { party: r.u16()? },
            S::InvitationSent => invitation(r, InvitationEvent::Sent)?,
            S::InvitationReceived => invitation(r, InvitationEvent::Received)?,
            S::InvitationCancelSent => invitation(r, InvitationEvent::CancelSent)?,
            S::InvitationCancelReceived => invitation(r, InvitationEvent::CancelReceived)?,
            S::InvitationDeclineSent => invitation(r, InvitationEvent::DeclineSent)?,
            S::InvitationDeclineReceived => invitation(r, InvitationEvent::DeclineReceived)?,
            S::Leadership => Self::Leadership { leader: r.u8()? },
            S::MemberConnectSoft => member_state(r, MemberEvent::ConnectSoft)?,
            S::MemberDisconnectSoft => member_state(r, MemberEvent::DisconnectSoft)?,
            S::MemberEnterWorld => member_state(r, MemberEvent::EnterWorld)?,
            S::MemberLeaveWorld => member_state(r, MemberEvent::LeaveWorld)?,
            _ => return Ok(None),
        }))
    }

    /// The opcode and the values in descriptor order, for
    /// [`super::GameMessage::to_wire`].
    pub(super) fn values(&self) -> (StocOpcode, Vec<Value>) {
        use StocOpcode as S;
        match *self {
            Self::MembershipBegin { party } => (S::MembershipBegin, vec![u(party)]),
            Self::MembershipEnd { party } => (S::MembershipEnd, vec![u(party)]),
            Self::MemberAdd {
                party,
                player,
                flags,
            } => (S::MemberAdd, vec![u(party), u(player), u(flags)]),
            Self::MemberRemove { party, player } => (S::MemberRemove, vec![u(party), u(player)]),
            Self::MemberSignal {
                party,
                player,
                signalled,
            } => (S::MemberSignal, vec![u(party), u(player), u(signalled)]),
            Self::HeroAdd {
                party,
                owner,
                agent,
                hero,
                level,
            } => (
                S::HeroAdd,
                vec![u(party), u(owner), u(agent), u(hero), u(level)],
            ),
            Self::HeroRemove {
                party,
                owner,
                agent,
            } => (S::HeroRemove, vec![u(party), u(owner), u(agent)]),
            Self::HardMode { on } => (S::HardMode, vec![u(on)]),
            Self::HenchmanAdd {
                party,
                agent,
                name,
                profession,
                level,
            } => (
                S::HenchmanAdd,
                vec![
                    u(party),
                    u(agent),
                    text(name.as_units()),
                    u(profession),
                    u(level),
                ],
            ),
            Self::HenchmanRemove { party, agent } => (S::HenchmanRemove, vec![u(party), u(agent)]),
            Self::HenchmanRemoveAll { party } => (S::HenchmanRemoveAll, vec![u(party)]),
            Self::Invitation { party, event } => (event.opcode(), vec![u(party)]),
            Self::Leadership { leader } => (S::Leadership, vec![u(leader)]),
            Self::MemberState {
                party,
                player,
                event,
            } => (event.opcode(), vec![u(party), u(player)]),
        }
    }
}

/// One `{u16 party, u16 player}` member-state message.
fn member_state(r: &mut Reader<'_, '_>, event: MemberEvent) -> Result<PartyMessage, TypedError> {
    Ok(PartyMessage::MemberState {
        party: r.u16()?,
        player: r.u16()?,
        event,
    })
}

/// One `{u16 party}` invitation message.
fn invitation(r: &mut Reader<'_, '_>, event: InvitationEvent) -> Result<PartyMessage, TypedError> {
    Ok(PartyMessage::Invitation {
        party: r.u16()?,
        event,
    })
}

#[cfg(test)]
pub(super) mod tests;
