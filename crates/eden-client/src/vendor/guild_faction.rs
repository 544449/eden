//! The faction donation page
//! (service 6, with its letter frame) and GWToolbox's
//! `skip_entering_name_for_faction_donate` (`GameSettings.cpp` 1089–1111,
//! 1230–1235; `.h` 152, off).
//!
//! | here | the client |
//! |---|---|
//! | [`SERVICE`], [`text::CAPTION`] | `201 ServiceGuildAdjustFaction {transaction, faction}` |
//! | [`FactionTexts`] | per faction (0, 1): the stats it reads and its strings (cost, the greetings, the letter's title and body) |
//! | [`Standing::can_transfer`] | `(alliance_only)`: a guild, the dominant Cantha faction 4 (none) or this one, the alliance's faction this one, and — unless `alliance_only` — the player's stat > 4999 |
//! | [`Standing::greeting`] | the greeting, a multi-line text (arguments: 1 alliance amount, 2 stat, 3 5000, 7 player name, 8 alliance leader's guild name or "") |
//! | the cost | the cost line (argument 1 = 5000), shown iff the alliance-only transfer check passes |
//! | [`Letter`] | the letter: a title, the body (7 name, 8 guild) and a name edit of 20 units (prompt `0x3f1`); shown iff the full transfer check passes, enabled while no pledge is pending; typing compares the edit with the player's plain name (20 units), a match sets `matched`; Enter while matched clicks the pledge button |
//! | [`Letter::pledge_enabled`] | the pledge button (`0x3f2`): transfer allowed `&& matched && !pending`, shown iff transfer is allowed; the close button (`0x3c7`) closes |
//! | [`Letter::pledge`] | pending, the letter off, the adjust-faction order `(0, faction, 5000)` (`CtoS 53`) |
//! | [`Letter::on_answer`] | service success / error (service 6 while pending): pending cleared; an error shows the service-6 error text |
//! | the updates | a change of the faction's stat or the other's, or a guild message → refresh (cost, greeting, letter, the button) |
//!
//! **GWToolbox** (`SkipCharacterNameEntryForFactionDonation`): on the page's
//! open and 500 ms after a transaction completes, when the sign button is
//! shown and off, the name edit gets the player's name and is hidden, and
//! the button is enabled → [`Letter::skip_name`].
//!
//! Source: GWToolbox's behaviour.

use crate::guild_window::{Arg, coded_wire};
use crate::ui_strings::{StringKey, WireText};

/// The donation page's transaction id.
pub const SERVICE: u8 = 6;
/// The faction a pledge moves, and the stat it needs.
pub const PLEDGE: u32 = 5000;
/// The greeting's lower band.
pub const LOW: u32 = 2500;
/// The dominant-Cantha-faction "neither".
pub const NO_DOMINANT: u8 = 4;
/// The name edit's units (`0x14`).
pub const NAME_UNITS: usize = 20;

/// The page's own strings.
pub mod text {
    /// The tab's caption.
    pub const CAPTION: u32 = 0x3f0;
    /// The name edit's prompt.
    pub const PROMPT: u32 = 0x3f1;
    /// The pledge button.
    pub const PLEDGE: u32 = 0x3f2;
    /// The close button.
    pub const CLOSE: u32 = 0x3c7;
}

/// One faction's stats and strings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FactionTexts {
    /// The player's stat the transfer check reads (a character stat).
    pub stat: u32,
    /// The stat whose change also updates the page.
    pub other_stat: u32,
    /// The cost line, 5000 as argument 1.
    pub cost: u32,
    /// The greetings: ≥ 5000, another dominant faction, < 2500, another
    /// alliance faction, 2500–4999, no guild.
    pub greet: [u32; 6],
    /// The letter's title.
    pub letter_title: u32,
    /// The letter's body.
    pub letter_body: u32,
}

/// The two rows (Kurzick 0, Luxon 1).
pub const FACTIONS: [FactionTexts; 2] = [
    FactionTexts {
        stat: 1,
        other_stat: 3,
        cost: 0x3f4,
        greet: [0x3f3, 0x3f5, 0x3f6, 0x3f7, 0x3f8, 0x3f9],
        letter_title: 0x3fd,
        letter_body: 0x3fc,
    },
    FactionTexts {
        stat: 3,
        other_stat: 1,
        cost: 0x3fa,
        greet: [0x79d6, 0x79d7, 0x79d8, 0x79d9, 0x79da, 0x79db],
        letter_title: 0x3fe,
        letter_body: 0x3fb,
    },
];

/// The row of `faction`; `None` past the two.
#[must_use]
pub fn texts(faction: u8) -> Option<&'static FactionTexts> {
    FACTIONS.get(usize::from(faction))
}

/// What the page reads of the player and the guild.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Standing {
    /// The player is in a guild.
    pub guild: bool,
    /// The dominant Cantha faction (`NO_DOMINANT`: neither).
    pub dominant: u8,
    /// The alliance's faction and amount.
    pub alliance: Option<(u8, u32)>,
    /// The faction's stat (the player's points).
    pub points: u32,
}

impl Standing {
    /// The transfer check, `(alliance_only)`.
    #[must_use]
    pub fn can_transfer(&self, faction: u8, alliance_only: bool) -> bool {
        self.guild
            && (self.dominant == NO_DOMINANT || self.dominant == faction)
            && self.alliance.is_some_and(|(f, _)| f == faction)
            && (alliance_only || self.points >= PLEDGE)
    }

    /// The greeting's template.
    #[must_use]
    pub fn greeting(&self, faction: u8) -> Option<u32> {
        let t = texts(faction)?;
        let [enough, dominant, low, alliance, middle, no_guild] = t.greet;
        Some(
            if self.dominant != NO_DOMINANT && self.dominant != faction {
                dominant
            } else if !self.guild {
                no_guild
            } else if self.alliance.is_none_or(|(f, _)| f != faction) {
                alliance
            } else if self.points < LOW {
                low
            } else if self.points < PLEDGE {
                middle
            } else {
                enough
            },
        )
    }

    /// The greeting as the client encodes it: `1` the alliance's amount, `2`
    /// the points, `3` 5000, `7` the player's plain name, `8` the alliance
    /// leader's guild name (empty when unknown).
    #[must_use]
    pub fn greeting_text(&self, faction: u8, name: &[u16], guild: &[u16]) -> Option<WireText> {
        let amount = self.alliance.map_or(0, |(_, a)| a);
        coded_wire(
            self.greeting(faction)?,
            &[
                (1, Arg::Num(amount)),
                (2, Arg::Num(self.points)),
                (3, Arg::Num(PLEDGE)),
                (7, Arg::Literal(name)),
                (8, Arg::Literal(guild)),
            ],
        )
    }
}

/// The player's dominant Cantha faction: the player's
/// stats 1 (Kurzick) and 3 (Luxon): equal → none, else Luxon (1) when Kurzick ≤
/// Luxon, Kurzick (0) otherwise.
#[must_use]
pub const fn dominant(kurzick: u32, luxon: u32) -> u8 {
    if kurzick == luxon {
        NO_DOMINANT
    } else if kurzick <= luxon {
        1
    } else {
        0
    }
}

/// One guild of the player's alliance for [`alliance_faction`]: its record's
/// faction, faction points and alliance rank.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AllyGuild {
    /// The faction id.
    pub faction: u32,
    /// Its faction points.
    pub points: u32,
    /// The alliance rank.
    pub rank: u8,
}

/// The alliance's faction: with an alliance
/// list, the first guild's faction and the points of every member past rank
/// 1 of that faction summed; without one, `own`'s faction and points
/// (assumed: the player's guild); neither → none. A faction past `u8` is none.
#[must_use]
pub fn alliance_faction(allies: &[AllyGuild], own: Option<(u32, u32)>) -> Option<(u8, u32)> {
    let (faction, points) = match allies.first() {
        Some(first) => (
            first.faction,
            allies
                .iter()
                .filter(|a| a.rank > 1 && a.faction == first.faction)
                .fold(0_u32, |sum, a| sum.saturating_add(a.points)),
        ),
        None => own?,
    };
    u8::try_from(faction).ok().map(|f| (f, points))
}

/// The guild half of the page's inputs, as the guild table gives it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GuildSide {
    /// The player has a guild (id not 0).
    pub in_guild: bool,
    /// [`alliance_faction`].
    pub alliance: Option<(u8, u32)>,
    /// The alliance leader's guild name, plain
    /// (empty when unknown).
    pub leader_name: Vec<u16>,
}

impl GuildSide {
    /// The [`Standing`] with the player's stats 1 (Kurzick) and 3 (Luxon)
    /// for `faction`.
    #[must_use]
    pub fn standing(&self, faction: u8, kurzick: u32, luxon: u32) -> Standing {
        Standing {
            guild: self.in_guild,
            dominant: dominant(kurzick, luxon),
            alliance: self.alliance,
            points: if faction == 0 { kurzick } else { luxon },
        }
    }
}

/// The alliance leader's guild: the list's first guild
/// when its rank is 3, else the own guild.
#[must_use]
pub fn leader_is_first(first_rank: Option<u8>) -> bool {
    first_rank == Some(3)
}

/// The cost line (argument 1 = 5000).
#[must_use]
pub fn cost(faction: u8) -> Option<StringKey> {
    StringKey::numbered(texts(faction)?.cost, &[PLEDGE])
}

/// The letter's body (arguments 7 name, 8 guild).
#[must_use]
pub fn letter_body(faction: u8, name: &[u16], guild: &[u16]) -> Option<WireText> {
    coded_wire(
        texts(faction)?.letter_body,
        &[(7, Arg::Literal(name)), (8, Arg::Literal(guild))],
    )
}

/// A player's plain name from its coded name (`0xaa9 0x107 <name> 0x1 0`,
/// `crate::agent_text::names::player_name`), without its coded wrapper; `None`
/// for any other shape.
#[must_use]
pub fn plain_player_name(name: &WireText) -> Option<Vec<u16>> {
    let rest = name
        .units()
        .strip_prefix(&eden_text::encode_u32(crate::agent_text::names::PLAYER_NAME_TEMPLATE)[..])?;
    let rest = rest.strip_prefix(&[0x107])?;
    let end = rest
        .iter()
        .position(|&u| u == eden_text::TERM_INTERMEDIATE)?;
    rest.get(..end).map(<[u16]>::to_vec)
}

/// The typed name equals the player's name in the first 20 units.
#[must_use]
pub fn name_matches(typed: &[u16], name: &[u16]) -> bool {
    let cut = |s: &[u16]| -> Vec<u16> { s.iter().copied().take(NAME_UNITS).collect() };
    cut(typed) == cut(name)
}

/// The page's state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Letter {
    /// The faction (`201`'s).
    pub faction: u8,
    /// The edit holds the player's name.
    pub matched: bool,
    /// A pledge was sent and not answered.
    pub pending: bool,
    /// GWToolbox's switch filled and hid the edit.
    pub skipped: bool,
}

/// `CtoS 53 {0, faction, 5000}`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PledgeOrder {
    /// The first word (`0`).
    pub value: u32,
    /// The faction.
    pub faction: u8,
    /// [`PLEDGE`].
    pub amount: u32,
}

impl Letter {
    /// A new page for `faction`.
    #[must_use]
    pub const fn new(faction: u8) -> Self {
        Self {
            faction,
            matched: false,
            pending: false,
            skipped: false,
        }
    }

    /// The edit changed: whether it holds the player's name.
    pub fn typed(&mut self, typed: &[u16], name: &[u16]) {
        self.matched = name_matches(typed, name);
    }

    /// The letter is shown (the full transfer check).
    #[must_use]
    pub fn shown(&self, standing: &Standing) -> bool {
        standing.can_transfer(self.faction, false)
    }

    /// The letter takes input.
    #[must_use]
    pub fn enabled(&self, standing: &Standing) -> bool {
        self.shown(standing) && !self.pending
    }

    /// The pledge button is enabled.
    #[must_use]
    pub fn pledge_enabled(&self, standing: &Standing) -> bool {
        self.shown(standing) && self.matched && !self.pending
    }

    /// The pledge button (or Enter while matched): the order, now pending;
    /// `None` while it is off.
    pub fn pledge(&mut self, standing: &Standing) -> Option<PledgeOrder> {
        if !self.pledge_enabled(standing) {
            return None;
        }
        self.pending = true;
        Some(PledgeOrder {
            value: 0,
            faction: self.faction,
            amount: PLEDGE,
        })
    }

    /// `204` / `198` for `service`: `true` when it answered this page's
    /// pledge (pending cleared).
    pub fn on_answer(&mut self, service: u8) -> bool {
        if service != SERVICE || !self.pending {
            return false;
        }
        self.pending = false;
        true
    }

    /// GWToolbox's switch: with the button shown and off (and no pledge
    /// pending), the edit takes the player's name and hides; `true` when it
    /// applied.
    pub fn skip_name(&mut self, standing: &Standing) -> bool {
        if !self.shown(standing) || self.pledge_enabled(standing) || self.pending {
            return false;
        }
        self.matched = true;
        self.skipped = true;
        true
    }
}

#[cfg(test)]
mod retail;
#[cfg(test)]
mod tests;
