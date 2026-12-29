//! GWToolbox's friend and player chat lines (`GameSettings` "Show a chat
//! message when a friend / a player ...", `GameSettings.cpp` 833–857):
//!
//! - a friend logs in or out (`FriendStatusCallback`, 780–799);
//! - a player, or a friend, enters or leaves your outpost
//!   (`OnPlayerJoinInstance` 2165–2188, `OnPlayerLeaveInstance` 2299–2320:
//!   GWCA's `PlayerJoinInstance` / `PlayerLeaveInstance` are `StoC 89` / `90`,
//!   Eden's `ClassPlayer` / `ClassPlayerBlank`);
//! - a player joins or leaves your party, in an outpost
//!   (`MessageOnPartyChange` 1637–1698, [`PartyWatch`]).
//!
//! GWToolbox writes each as a literal on `CHANNEL_GLOBAL` with the name in a
//! `<a=1>` link; Eden composes its own [`EdenText`] template (12 languages)
//! as a literal on chat channel 10 ([`Line::compose`]), the name plain (Eden
//! parses no markup in a literal).
//!
//! Source: transcribed from GWToolbox++ `GameSettings.cpp` (`origin/dev`
//! `090f4ef59`, MIT). GWCA names are labels only.

use crate::eden_text::{EdenText, template};
use crate::friends::{Friend, status};
use crate::ui_strings::Language;

/// `GameSettings::Settings`' eight line switches.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent switches, as GWToolbox's settings keep them"
)]
pub struct LinePrefs {
    /// `notify_when_friends_online`.
    pub friend_login: bool,
    /// `notify_when_friends_offline`.
    pub friend_logout: bool,
    /// `notify_when_friends_join_outpost`.
    pub friend_join_outpost: bool,
    /// `notify_when_friends_leave_outpost`.
    pub friend_leave_outpost: bool,
    /// `notify_when_party_member_joins`.
    pub player_join_party: bool,
    /// `notify_when_party_member_leaves`.
    pub player_leave_party: bool,
    /// `notify_when_players_join_outpost`.
    pub player_join_outpost: bool,
    /// `notify_when_players_leave_outpost`.
    pub player_leave_outpost: bool,
}

/// One line to write. The names are personal data: `Debug` prints none.
#[derive(Clone, PartialEq, Eq)]
pub enum Line {
    /// "`<character>` (`<friend>`) has just logged in."
    FriendLoggedIn(FriendNames),
    /// "… has just logged out."
    FriendLoggedOut(FriendNames),
    /// "… entered the outpost."
    FriendEntered(FriendNames),
    /// "… left the outpost."
    FriendLeft(FriendNames),
    /// "`<player>` entered the outpost."
    PlayerEntered(Vec<u16>),
    /// "… left the outpost."
    PlayerLeft(Vec<u16>),
    /// "… joined the party."
    JoinedParty(Vec<u16>),
    /// "… left the party."
    LeftParty(Vec<u16>),
    /// `ResignLogModule`'s "You're the only player left to resign…"
    /// (`crate::qol::resign`; GWToolbox's `Log::Warning`).
    LastToResign,
}

impl std::fmt::Debug for Line {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::FriendLoggedIn(_) => "FriendLoggedIn",
            Self::FriendLoggedOut(_) => "FriendLoggedOut",
            Self::FriendEntered(_) => "FriendEntered",
            Self::FriendLeft(_) => "FriendLeft",
            Self::PlayerEntered(_) => "PlayerEntered",
            Self::PlayerLeft(_) => "PlayerLeft",
            Self::JoinedParty(_) => "JoinedParty",
            Self::LeftParty(_) => "LeftParty",
            Self::LastToResign => "LastToResign",
        })
    }
}

/// A friend's two names: the character (`charname`) and the friend name
/// (GWToolbox's `alias`).
#[derive(Clone, PartialEq, Eq)]
pub struct FriendNames {
    /// The character.
    pub character: Vec<u16>,
    /// The friend (account) name.
    pub friend: Vec<u16>,
}

impl std::fmt::Debug for FriendNames {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("FriendNames")
    }
}

impl FriendNames {
    /// `f`'s names.
    #[must_use]
    pub fn of(f: &Friend) -> Self {
        Self {
            character: f.character_name.clone(),
            friend: f.friend_name.clone(),
        }
    }
}

/// `%str1%`, the first name in a template.
const STR1: &str = "%str1%";
/// `%str2%`, the second.
const STR2: &str = "%str2%";

/// String `8` with `7` the text, its units without the final terminator, as a
/// chat body arrives (`0x108 0x107 <text> 0x1`).
const LITERAL_OPEN: [u16; 2] = [0x108, 0x107];

impl Line {
    /// The template.
    #[must_use]
    pub const fn text(&self) -> EdenText {
        match self {
            Self::FriendLoggedIn(_) => EdenText::ChatFriendLoggedIn,
            Self::FriendLoggedOut(_) => EdenText::ChatFriendLoggedOut,
            Self::FriendEntered(_) => EdenText::ChatFriendEntered,
            Self::FriendLeft(_) => EdenText::ChatFriendLeft,
            Self::PlayerEntered(_) => EdenText::ChatPlayerEntered,
            Self::PlayerLeft(_) => EdenText::ChatPlayerLeft,
            Self::JoinedParty(_) => EdenText::ChatJoinedParty,
            Self::LeftParty(_) => EdenText::ChatLeftParty,
            Self::LastToResign => EdenText::QolResignWarning,
        }
    }

    /// The line in `language` as a chat body (a literal); `None` when a
    /// name holds a unit the literal refuses (the coded-text validation).
    #[must_use]
    pub fn compose(&self, language: Language) -> Option<Vec<u16>> {
        let none = Vec::new();
        let (first, second) = match self {
            Self::LastToResign => (&none, None),
            Self::FriendLoggedIn(n)
            | Self::FriendLoggedOut(n)
            | Self::FriendEntered(n)
            | Self::FriendLeft(n) => (&n.character, Some(&n.friend)),
            Self::PlayerEntered(n)
            | Self::PlayerLeft(n)
            | Self::JoinedParty(n)
            | Self::LeftParty(n) => (n, None),
        };
        let text = template(self.text(), language)
            .replace(STR1, &String::from_utf16_lossy(first))
            .replace(
                STR2,
                &second.map_or_default(|s| String::from_utf16_lossy(s)),
            );
        literal_body(&text)
    }
}

/// `text` as a literal chat body (`0x108 0x107 <text> 0x1`); `None` when
/// it holds a unit the literal refuses (the coded-text validation).
#[must_use]
pub fn literal_body(text: &str) -> Option<Vec<u16>> {
    let mut units = LITERAL_OPEN.to_vec();
    units.extend(text.encode_utf16());
    units.push(eden_text::TERM_INTERMEDIATE);
    let mut terminated = units.clone();
    terminated.push(eden_text::TERM_FINAL);
    crate::chat::line::valid(&terminated).then_some(units)
}

/// GWToolbox's `IsOnline`: online, away or busy.
#[must_use]
pub const fn is_online(st: u8) -> bool {
    matches!(st, status::ONLINE | status::AWAY | status::DND)
}

/// `FriendStatusCallback`: a friend's status moved from `old_status` to
/// `now`'s. Nothing for the first status (`Unknown`), nor when it stays on
/// the same side of online.
#[must_use]
pub fn friend_status(prefs: &LinePrefs, old_status: u8, now: &Friend) -> Option<Line> {
    if old_status == status::UNKNOWN {
        return None;
    }
    let (was, is) = (is_online(old_status), is_online(now.status));
    if was == is {
        return None;
    }
    let names = FriendNames::of(now);
    if is {
        prefs.friend_login.then_some(Line::FriendLoggedIn(names))
    } else {
        prefs.friend_logout.then_some(Line::FriendLoggedOut(names))
    }
}

/// What the outpost lines read of the instance.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Instance {
    /// `GetInstanceType == Outpost`.
    pub outpost: bool,
    /// More than 2 s in this map and the controlled character loaded
    /// (`OnPlayerJoinInstance`'s guard against the map load's burst).
    pub settled: bool,
}

/// `TIMER_DIFF(instance_entered_at) > 2000`, ms.
pub const SETTLE_MS: u64 = 2000;

/// `OnPlayerJoinInstance`: player `name` joined (`89`); `present` when its
/// agent was already known (no line), `friend` its online friend entry.
#[must_use]
pub fn player_joined(
    prefs: &LinePrefs,
    at: Instance,
    name: &[u16],
    present: bool,
    friend: Option<FriendNames>,
) -> Option<Line> {
    if !(prefs.player_join_outpost || prefs.friend_join_outpost) {
        return None;
    }
    if name.is_empty() || !at.outpost || !at.settled || present {
        return None;
    }
    if prefs.friend_join_outpost
        && let Some(names) = friend
    {
        return Some(Line::FriendEntered(names));
    }
    prefs
        .player_join_outpost
        .then(|| Line::PlayerEntered(name.to_vec()))
}

/// `OnPlayerLeaveInstance`: player `name` left (`90`; `None` when its name
/// is not known), `friend` its online friend entry. No time guard.
#[must_use]
pub fn player_left(
    prefs: &LinePrefs,
    outpost: bool,
    name: Option<&[u16]>,
    friend: Option<FriendNames>,
) -> Option<Line> {
    if !(prefs.player_leave_outpost || prefs.friend_leave_outpost) || !outpost {
        return None;
    }
    let name = name.filter(|n| !n.is_empty())?;
    if prefs.friend_leave_outpost
        && let Some(names) = friend
    {
        return Some(Line::FriendLeft(names));
    }
    prefs
        .player_leave_outpost
        .then(|| Line::PlayerLeft(name.to_vec()))
}

/// The online friend whose character is `name` (`GetFriend(nullptr, name,
/// FriendType::Friend, FriendStatus::Online)`).
pub fn online_friend<'a>(
    friends: impl IntoIterator<Item = &'a Friend>,
    name: &[u16],
) -> Option<FriendNames> {
    friends
        .into_iter()
        .find(|f| {
            f.category == crate::friends::category::FRIEND
                && f.status == status::ONLINE
                && f.character_name == name
        })
        .map(FriendNames::of)
}

/// `MessageOnPartyChange`'s memory: the client party's players at the last
/// look and whether I led it. Reset on a map change.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PartyWatch {
    previous: Option<Vec<u32>>,
    was_leading: bool,
}

impl PartyWatch {
    /// A map change: the next look only records (`previous_party_names.clear`).
    pub fn reset(&mut self) {
        self.previous = None;
    }

    /// One look at the client party's `players` (player numbers, the
    /// leader first) in an outpost, `me` my player: who joined (`true`) or
    /// left since the last look. As GWToolbox: a grown party names its new
    /// players, a shrunk one its missing ones, unless I just became the
    /// leader of a party of one after one of at least three (I left it); a
    /// same-size change names no one.
    pub fn look(&mut self, outpost: bool, players: &[u32], me: u32) -> Vec<(bool, u32)> {
        if !outpost {
            return Vec::new();
        }
        let leading = players.first() == Some(&me);
        let Some(previous) = self.previous.replace(players.to_vec()) else {
            self.was_leading = leading;
            return Vec::new();
        };
        let was_leading = std::mem::replace(&mut self.was_leading, leading);
        if players.len() > previous.len() {
            players
                .iter()
                .filter(|p| !previous.contains(p))
                .map(|&p| (true, p))
                .collect()
        } else if !was_leading && leading && players.len() == 1 && previous.len() > 2 {
            Vec::new()
        } else if players.len() < previous.len() {
            previous
                .iter()
                .filter(|p| !players.contains(p))
                .map(|&p| (false, p))
                .collect()
        } else {
            Vec::new()
        }
    }
}

/// A party change as a line, as its switch says.
#[must_use]
pub fn party_line(prefs: &LinePrefs, joined: bool, name: &[u16]) -> Option<Line> {
    if name.is_empty() {
        return None;
    }
    if joined {
        prefs
            .player_join_party
            .then(|| Line::JoinedParty(name.to_vec()))
    } else {
        prefs
            .player_leave_party
            .then(|| Line::LeftParty(name.to_vec()))
    }
}
