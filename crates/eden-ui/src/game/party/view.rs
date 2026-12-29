//! What the window projects: the host's party, and what it shows of it.

use super::{BarFill, Invites, TITLE, observe};
use eden_client::ui_strings::StringKey;

/// One party member's bar as the host sees it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BarView {
    /// The health fill.
    pub fill: BarFill,
    /// The profession tag, if any.
    pub tag: Option<StringKey>,
    /// The name: the host's coded name (a `Wire` key) or a table string.
    pub name: StringKey,
    /// The member's agent, which a press on the bar selects (`None`: not
    /// known yet).
    pub agent: Option<u32>,
    /// The agent is not in view: the name greys.
    pub absent: bool,
}

impl BarView {
    /// Whether a press reaches the bar: out of an outpost not that of a
    /// player who is not connected.
    #[must_use]
    pub fn takes_press(&self, outpost: bool) -> bool {
        self.agent.is_some() && (outpost || self.fill != BarFill::NotConnected)
    }
}

/// One player row: a player and the heroes they own.
#[derive(Clone, Debug, PartialEq)]
pub struct PlayerRow {
    /// The player id.
    pub player: u32,
    /// The local player.
    pub me: bool,
    /// The party signal (`Player.flags` bit 2).
    pub ready: bool,
    /// The player's bar.
    pub bar: BarView,
    /// Their heroes' bars.
    pub heroes: Vec<BarView>,
}

/// What the window projects: the local party.
#[derive(Clone, Debug, PartialEq)]
#[allow(clippy::struct_excessive_bools, reason = "independent party flags")]
pub struct PartyView {
    /// The mission's party size.
    pub max: u32,
    /// The players in slot order.
    pub players: Vec<PlayerRow>,
    /// The henchmen's bars, after every player row (the roster's list 1).
    pub henchmen: Vec<BarView>,
    /// The team agents' bars by `Section` (pets, then allies), after the
    /// henchmen (`allies`); not in [`Self::count`]
    /// (the client's roster count counts no team agent).
    pub sections: [Vec<BarView>; 2],
    /// Each pets-section row's pet button (shown for an agent with pet data):
    /// its number, `None` for no button.
    /// Rows past the end have none.
    pub pet_numbers: Vec<Option<u32>>,
    /// The party's minions and spirits (`MinionSection`'s order): the roster's
    /// minion frame, shown only on the mobile interface in an explorable area
    /// (`minions_shown`).
    pub minions: [Vec<BarView>; 2],
    /// The leader flag: `458 Leadership`'s bit; `None` until the server said
    /// (then the first player is assumed to be the leader; a host that reorders
    /// [`Self::players`] fills it from its own order first).
    pub leader: Option<bool>,
    /// Membership is locked.
    pub locked: bool,
    /// The party is registered for a battle. **OURS**: its leader keeps the
    /// mission button, as "Cancel"; the client hides it with the lock and
    /// leaves the battle guide as the only way out.
    pub registered: bool,
    /// The instance type is 0 and not observing: the party signal shows
    /// (the local ready button, the others' ticks).
    pub signals: bool,
    /// Ready status is enabled; without it the local row has no ready button.
    pub ready_status: bool,
    /// The player can ready: the local ready button takes clicks.
    pub can_ready: bool,
    /// The local player may add heroes here, the party has room for one and
    /// they have one left to add (the picker shows).
    pub can_add_heroes: bool,
    /// The picker's heroes after "Add a Hero": (hero id, label).
    pub hero_picks: Vec<(u32, StringKey)>,
    /// The mission button's label (`mission_label`); `None`: the map has
    /// none.
    pub mission: Option<u32>,
    /// The hard mode buttons: the party's mode = the server's bit (`446`);
    /// `None` when they do not exist (hard mode is not allowed to the player).
    pub hard_mode: Option<bool>,
    /// The leader may invite and the party has room (the invite row shows).
    pub can_invite: bool,
    /// The invitations, both ways (`invite`).
    pub invites: Invites,
    /// Parties form here (`!(mission_flags() & 0x80000)`). Without it there is
    /// no manage frame (the invite row), Kick, Leave, hard mode or join panel,
    /// and the window is named "Party Members" (`0x4b7`).
    pub can_form: bool,
    /// The instance type is 1. The window then has the roster's view and **no
    /// formation**: no invite row, Kick, Leave, Search, mission button, hard
    /// mode or join panel, and it is named `0x4b7`.
    pub explorable: bool,
}

impl PartyView {
    /// The formation's controls exist: an outpost
    /// ([`Self::explorable`] clear) where parties form ([`Self::can_form`]).
    pub fn formation(&self) -> bool {
        self.can_form && !self.explorable
    }

    /// The roster count: players, heroes and henchmen (reservations are not
    /// shown).
    pub fn count(&self) -> u32 {
        let n = self.players.iter().fold(self.henchmen.len(), |n, p| {
            n.saturating_add(p.heroes.len()).saturating_add(1)
        });
        u32::try_from(n).unwrap_or(u32::MAX)
    }

    /// Leave shows with anyone else in the party.
    pub fn shows_leave(&self) -> bool {
        self.formation() && !self.locked && self.count() > 1
    }

    /// [`Self::leader`], else the first player.
    pub fn is_leader(&self) -> bool {
        self.leader
            .unwrap_or_else(|| self.players.first().is_some_and(|p| p.me))
    }

    /// The mission button is the leader's, while membership is unlocked, or to
    /// withdraw ([`Self::registered`]).
    pub fn shows_mission(&self) -> bool {
        self.mission.is_some()
            && !self.explorable
            && self.is_leader()
            && (!self.locked || self.registered)
    }

    /// The hard mode buttons take clicks for the leader while membership is
    /// unlocked.
    pub fn hard_mode_enabled(&self) -> bool {
        self.is_leader() && !self.locked
    }

    /// Kick shows while membership is unlocked.
    pub fn shows_kick(&self) -> bool {
        self.formation() && !self.locked
    }

    /// The ready button, only on the controlled player's row, with the ready
    /// status and the signals; other rows' bars start at the row's left.
    pub fn has_ready_button(&self, row: &PlayerRow) -> bool {
        row.me && self.ready_status && self.signals
    }

    /// Another member's bar gets the tick where parties signal. Its
    /// room is taken from their name whether it shows or not.
    pub fn has_tick(&self, row: &PlayerRow) -> bool {
        !row.me && self.signals
    }

    /// The tick shows while that member signals.
    pub fn shows_tick(&self, row: &PlayerRow) -> bool {
        self.has_tick(row) && row.ready
    }

    /// The invite row shows: [`Self::can_invite`], while membership is
    /// unlocked.
    pub fn shows_invite(&self) -> bool {
        self.formation() && self.can_invite && !self.locked
    }
}

/// The window title's key.
pub fn title(view: &PartyView) -> StringKey {
    if !view.formation() {
        return StringKey::Id(observe::NO_PARTY_TITLE);
    }
    StringKey::numbered(TITLE, &[view.count(), view.max]).unwrap_or(StringKey::Id(TITLE))
}
