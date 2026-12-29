//! GWToolbox's social switches (`Modules/GameSettings.cpp`,
//! `GameSettings.h` defaults): what each decides, apart from any window.
//!
//! | here | GWToolbox `origin/dev` `090f4ef59` |
//! |---|---|
//! | [`accepts_invitation`] | `OnPartyInviteReceived` 2191–2211 (`StoC 453`, Eden's `InvitationReceived`), settings 1828–1829, both **off** (h 108–109) |
//! | [`InvitePrefs::friends`] … [`InvitePrefs::alliance`] | **Eden extension**: accept from that group whatever the tick rule |
//! | [`AwayClock`] | `Update` 2094–2097, `WndProc` 2128–2145, settings 1846–1855: `auto_set_away` **off**, `auto_set_away_delay` 10, `auto_set_online` **off** (h 111–113) |
//! | [`StatusMemory`] | `kMapLoaded` 1227, `Initialize` 1625, `kGetPreGameContext_Value0` 1180–1182 → `OverrideDefaultOnlineStatus` 671–676, setting 1916 |
//!
//! Every send these decide is the client's own: the join panel's Accept
//! (the party's invitation accept, Eden's `PartyCommand::InviteAccept`) and the
//! friends window's status selector (the player status set, `CtoA 14`);
//! nothing is decided while a switch is off (each
//! automatic send its own switch, default off).
//!
//! **Divergences.** GWToolbox reads `remember_online_status` in no rule
//! (`OverrideDefaultOnlineStatus` always runs): Eden's switch gates it, default
//! off (GWToolbox's default is on, h 73). GWToolbox's activity is every window
//! message but `WM_KEYUP`; Eden's is the window's input events but a key
//! release (`eden-cli`).
//!
//! Source: behaviour transcribed from GWToolbox++ `GameSettings.cpp` /
//! `GameSettings.h`. GWToolbox reads the leader and the tick through GWCA's
//! `PartyMgr` (`GetIsLeader`, `GetIsPlayerTicked`); Eden reads the client's
//! own (the party's leader test, the party table's signal
//! bit), so GWCA names are labels only.

use std::time::{Duration, Instant};

use crate::friends::{self, status};

/// The invitation switches.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent switches, as GWToolbox's settings keep them"
)]
pub struct InvitePrefs {
    /// `auto_accept_invites`: while ticked, an invitation from a party at
    /// least as big as mine.
    pub invites: bool,
    /// `auto_accept_join_requests`: while ticked, a request from a smaller
    /// party.
    pub join_requests: bool,
    /// Eden's: from a party led by a friend.
    pub friends: bool,
    /// Eden's: from a party led by a guildmate.
    pub guild: bool,
    /// Eden's: from a party led by a member of my alliance.
    pub alliance: bool,
}

impl InvitePrefs {
    /// Whether any switch is on (else nothing is even looked at).
    #[must_use]
    pub const fn any(&self) -> bool {
        self.invites || self.join_requests || self.friends || self.guild || self.alliance
    }
}

/// What `OnPartyInviteReceived` reads when an invitation arrives.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent facts of the session"
)]
pub struct InviteFacts {
    /// `GetInstanceType == Outpost`.
    pub outpost: bool,
    /// `PartyMgr::GetIsLeader` (Eden: the client's party leader test,
    /// the join panel's own gate).
    pub leader: bool,
    /// `PartyMgr::GetIsPlayerTicked`.
    pub ticked: bool,
    /// `GetPartyInfo->GetPartySize`: players + heroes + henchmen.
    pub mine: Option<usize>,
    /// The inviting party's size (`GetPartyInfo(target_party_id)`).
    pub theirs: Option<usize>,
    /// The inviting party's leader is a friend (the friend list's lookup by
    /// character, category 1).
    pub friend: bool,
    /// … is in my guild.
    pub guildmate: bool,
    /// … is in a guild of my alliance.
    pub ally: bool,
}

/// `OnPartyInviteReceived`: whether to answer the invitation with Accept.
/// Only in an outpost and only as the leader (GWToolbox's early return);
/// then Eden's groups accept whatever the tick, and the tick rule
/// accepts a bigger-or-equal party's invitation or a smaller party's
/// request (both party records known).
#[must_use]
pub fn accepts_invitation(prefs: InvitePrefs, facts: InviteFacts) -> bool {
    if !facts.outpost || !facts.leader {
        return false;
    }
    if (prefs.friends && facts.friend)
        || (prefs.guild && facts.guildmate)
        || (prefs.alliance && facts.ally)
    {
        return true;
    }
    if !facts.ticked {
        return false;
    }
    let (Some(mine), Some(theirs)) = (facts.mine, facts.theirs) else {
        return false;
    };
    (prefs.invites && mine <= theirs) || (prefs.join_requests && mine > theirs)
}

/// `auto_set_away_delay`'s default, minutes (`GameSettings.h` 112).
pub const AWAY_DELAY_DEFAULT_MINUTES: u32 = 10;
/// The delay's range in Eden's Options, minutes. **OURS**: GWToolbox's
/// `InputInt` takes any number.
pub const AWAY_DELAY_MINUTES: (u32, u32) = (1, 600);
/// `WndProc`'s guard between two "Online" sets, "to avoid spamming in case
/// of failure" (2137: `TIMER_DIFF(set_online_timer) > 5000`).
pub const ONLINE_GUARD: Duration = Duration::from_secs(5);
/// Seconds in a minute (the delay's unit: `* 60000` ms).
const SECONDS_PER_MINUTE: u64 = 60;

/// The away / online switches.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AwayPrefs {
    /// `auto_set_away`.
    pub away: bool,
    /// `auto_set_away_delay`, minutes.
    pub delay_minutes: u32,
    /// `auto_set_online`.
    pub online: bool,
}

impl Default for AwayPrefs {
    fn default() -> Self {
        Self {
            away: false,
            delay_minutes: AWAY_DELAY_DEFAULT_MINUTES,
            online: false,
        }
    }
}

/// `activity_timer` and `set_online_timer`.
#[derive(Clone, Copy, Debug)]
pub struct AwayClock {
    /// The last input (`activity_timer = TIMER_INIT`), or the last Away
    /// set.
    activity: Instant,
    /// The last Online set; GWToolbox's static starts at the first message.
    online_set: Instant,
}

impl AwayClock {
    /// A clock started at `now`.
    #[must_use]
    pub const fn new(now: Instant) -> Self {
        Self {
            activity: now,
            online_set: now,
        }
    }

    /// `WndProc` on an input at `now` with my status `mine`: the activity
    /// timer restarts; `Some(Online)` when the switch is on, I am Away and
    /// the last Online set is [`ONLINE_GUARD`] old.
    pub fn input(&mut self, prefs: AwayPrefs, now: Instant, mine: u8) -> Option<u8> {
        self.activity = now;
        if prefs.online
            && now.saturating_duration_since(self.online_set) > ONLINE_GUARD
            && mine == status::AWAY
        {
            self.online_set = now;
            return Some(status::ONLINE);
        }
        None
    }

    /// `Update` at `now` with my status `mine`: `Some(Away)` when the switch
    /// is on, no input came for the delay and I am Online; the timer then
    /// restarts.
    pub fn tick(&mut self, prefs: AwayPrefs, now: Instant, mine: u8) -> Option<u8> {
        let delay = Duration::from_secs(u64::from(prefs.delay_minutes) * SECONDS_PER_MINUTE);
        if prefs.away
            && now.saturating_duration_since(self.activity) > delay
            && mine == status::ONLINE
        {
            self.activity = now;
            return Some(status::AWAY);
        }
        None
    }
}

/// `settings.last_online_status` across character select.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StatusMemory {
    /// My status at the last map load (`kMapLoaded` 1227).
    last: Option<u8>,
}

impl StatusMemory {
    /// `kMapLoaded`: my status now.
    pub fn map_loaded(&mut self, mine: u8) {
        if mine < friends::FRIEND_STATUSES {
            self.last = Some(mine);
        }
    }

    /// The status a character select built now pre-selects in its
    /// `StatusOverride` list (`OverrideDefaultOnlineStatus`:
    /// `SelectDropdownOption(StatusOverride, last_online_status)`), while
    /// `remember` is on; `None` leaves the client's own pick (item 0).
    #[must_use]
    pub const fn preselect(&self, remember: bool) -> Option<u8> {
        if remember { self.last } else { None }
    }
}

#[cfg(test)]
mod tests;
