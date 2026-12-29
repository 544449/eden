//! What a click asks of the host, and what a press can select.

use crate::game::Notify;

/// What a click asks of the host.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PartyAction {
    /// The local ready menu: `CtoS` 175.
    Ready(bool),
    /// Kick on the selected member.
    Kick(MemberSelection),
    /// Leave the party (`CtoS` 162).
    Leave,
    /// The mission button: `CtoS` 165.
    EnterMission,
    /// A hard mode button: the hard mode set `(its mode)` (`CtoS` 155).
    HardMode(bool),
    /// Open the party search.
    Search,
    /// The invite button.
    Invite,
    /// The join panel's Accept on the selected received invitation: the
    /// other party (`CtoS` 156).
    AcceptInvite(u32),
    /// Its Decline (`CtoS` 158).
    DeclineInvite(u32),
    /// Kick on the selected sent invitation (`CtoS` 157).
    CancelInvite(u32),
    /// A hero picked in the hero picker (`CtoS` 30).
    AddHero(u32),
    /// A hero's commander button: open its commander panel when closed, else
    /// close it; the hero's agent.
    HeroCommander(u32),
    /// A pet's button: open its pet panel when closed, else close it; the pet's
    /// agent.
    PetCommander(u32),
}

/// A roster member selection.
/// Invitation selections (received and sent) stay `PartyWindow`'s.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemberSelection {
    /// A henchman, by agent (Kick: `CtoS 168`).
    Henchman(u32),
    /// A hero, by agent and owner (Kick: `CtoS 31`).
    Hero {
        /// The hero's agent.
        agent: u32,
        /// The owner's player id.
        owner: u32,
    },
    /// A player (Kick: `CtoS 169`).
    Player(u32),
}

impl MemberSelection {
    /// Who can be kicked: a hero only by its owner (no leader test); a player
    /// not oneself, by the leader; a henchman by the leader.
    #[must_use]
    pub fn can_kick(self, me: Option<u32>, leader: bool) -> bool {
        match self {
            Self::Hero { owner, .. } => Some(owner) == me,
            Self::Player(p) => Some(p) != me && leader,
            Self::Henchman(_) => leader,
        }
    }
}

/// The invite frame's manual target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InviteTarget {
    /// An agent (a henchman).
    Agent(u32),
    /// A player, by player id.
    Player(u32),
}

/// The prompt for a target whose name is empty.
pub const INVITE_NO_NAME: u32 = 0x2c0;

/// What `PartyWindow::notify` made of a notify.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PartyNotify {
    /// A click the host acts on.
    Action(PartyAction),
    /// Used here (the ready menu opened, closed or was dismissed).
    Consumed,
    /// Not the window's: route it on.
    Pass(Notify),
}
