//! The guild table: what the client's guild context keeps from the
//! game link's guild messages, reduced to what Eden reads — the
//! player's guild, its hall (the world map's tag cull) and the guild
//! records (keyed by index; found by `Guid`).
//!
//! | Message | The client | Here |
//! |---|---|---|
//! | `280 GuildAssign {index, Guid, rank}` | sets the player's guild index, `Guid` and rank | [`GuildTable::own`], [`GuildTable::guild_guid`] |
//! | `281 GuildAssignNone`, `305 GuildReset` | index 0, the `Guid` zeroed, hall mission `0x382`, rank 0 | cleared |
//! | `289 GuildDataFull` | a full record: index, `Guid`, name, tag, level (the first byte), territory, faction; the last word's bit 0 marks a guest, bit 1 the hall's guild | a [`GuildRecord`], [`GuildTable::hall_guild`] |
//! | `288 GuildDataAlly` | an ally record: the same less the territory; a record whose `Guid` changed gets territory 7 | a [`GuildRecord`] |
//! | `294 GuildLevel` / `290 GuildFaction` | level / faction and its points | the record's [`GuildRecord::level`] / [`GuildRecord::faction`] |
//! | `302 GuildMission` | the hall mission | [`GuildTable::hall_mission`]'s input |
//! | `285 ClientRankUpdate` | the player's rank | [`GuildTable::rank`] |
//! | `307 Sequence {v}` | `v ? max(old, v) : 0`; `305` and a fresh login zero it | [`GuildTable::sequence`] |
//! | `286`/`290`/`293`/`304` | the record's entry points / faction and points / ladder rank / rating | [`GuildRecord`]'s points, rating, ladder |
//! | the roster's messages | members, invitations, alliance, MOTD, events, `306` | [`roster`] |
//!
//! **Privacy:** the `Guid`s are stored here, in memory,
//! and never logged — [`Guid`]'s `Debug` prints `[redacted guid]`, and the
//! names and tags are [`EncodedText`] (length only).
//!
//! The client compares the level (GWCA's `features`) with `0x27`. A fresh `288`
//! record's territory is `None`. `289`'s last word is the record's flag set.
//! Assumed: `288` keeps the old record's flags for the same `Guid`, else none.
//!
//! Source: GWCA names, as labels only.

use std::collections::BTreeMap;

pub use eden_account::msg::Guid;
pub use eden_network::game::typed::{EncodedText, GuildCape};

use crate::game::{GuildKey, GuildMisc, GuildStat};

pub mod roster;

#[cfg(test)]
mod tests;

/// The hall lookup's answer when the player has no qualifying guild record:
/// `0x378`, the world map's "no mission" (`eden_client::maps::world_map`'s
/// `NO_MISSION`).
pub const NO_HALL_MISSION: u32 = 0x378;

/// The hall mission after `281`/`305` (`0x382`). Assumed: the same before any
/// `302`.
pub const CLEARED_HALL_MISSION: u32 = 0x382;

/// The hall lookup names the hall only when the guild's level is above this.
pub(crate) const HALL_LEVEL_FLOOR: u32 = 0x27;

/// The territory the ally record writes over a record whose `Guid` changed.
const ALLY_RESET_TERRITORY: u8 = 7;

/// The guild record's flags.
pub mod record_flag {
    /// In the player's alliance.
    pub const ALLIANCE: u32 = 0x1;
    /// Written by the full record.
    pub const FULL: u32 = 0x2;
    /// `289`'s flag bit 0: the player is a guest of this guild.
    pub const GUEST: u32 = 0x4;
    /// `289`'s flag bit 1: this guild's hall is the one the player is in
    /// (the full record then makes its index the table's hall guild).
    pub const HALL: u32 = 0x8;
    /// `289`'s last word, bit 0 → [`GUEST`].
    pub const WIRE_GUEST: u32 = 0x1;
    /// `289`'s last word, bit 1 → [`HALL`].
    pub const WIRE_HALL: u32 = 0x2;
}

/// GWCA `RegionType::GuildHall`: the client's guild-hall map type.
pub const MISSION_TYPE_GUILD_HALL: u32 = 4;

/// One guild record, the fields Eden reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GuildRecord {
    /// The guild's index.
    pub index: u16,
    /// The guild's `Guid`. Redacted `Debug`.
    pub guid: Guid,
    /// The coded name (`wchar[32]`).
    pub name: EncodedText,
    /// The coded tag (`wchar[6]`).
    pub tag: EncodedText,
    /// `288`/`289`'s first byte, `294`'s value.
    pub level: u32,
    /// The territory (`289` only; `None` when not given).
    pub territory: Option<u8>,
    /// The faction.
    pub faction: u32,
    /// The faction points (`289`/`288`'s first word, `290`).
    pub faction_points: u32,
    /// The entry points (`289`'s second word, `286`).
    pub entry_points: u32,
    /// The rating (`289`'s third word, `304`).
    pub rating: u32,
    /// The ladder rank (`289`'s fourth word, `293`).
    pub ladder: u32,
    /// The `GuildTabard` (`289`/`288`).
    pub cape: GuildCape,
    /// Flags ([`record_flag`]).
    pub flags: u32,
}

/// The guild context: the player's guild and the records.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GuildTable {
    /// The player's guild index (0 without one).
    own: u16,
    /// The player's guild `Guid` (zero without one).
    guid: Guid,
    /// The player's rank.
    rank: u8,
    /// The guild's hall mission (`302`).
    hall: u32,
    /// The guild sequence (`307`), the game connect header's `unknown0`.
    sequence: u32,
    /// The records by index (`guilds[index]`).
    records: BTreeMap<u16, GuildRecord>,
    /// The index of the last `289` record flagged [`record_flag::HALL`].
    hall_guild: Option<u16>,
    /// The member, invitation and alliance tables, the MOTD and the history
    /// ([`roster`]).
    roster: roster::Roster,
    /// Bumped by every message, so a reader can skip an unchanged frame.
    generation: u64,
}

impl Default for GuildTable {
    fn default() -> Self {
        Self {
            own: 0,
            guid: Guid::default(),
            rank: 0,
            hall: CLEARED_HALL_MISSION,
            sequence: 0,
            records: BTreeMap::new(),
            hall_guild: None,
            roster: roster::Roster::default(),
            generation: 0,
        }
    }
}

impl GuildTable {
    /// Applies one message as the client does; the others change
    /// nothing here.
    #[allow(clippy::too_many_lines, reason = "one arm per guild message")]
    pub fn apply(&mut self, message: &GuildMisc) {
        let own = GuildKey::new(*self.guid.as_bytes());
        self.roster.apply(message, &own);
        self.generation = self.generation.wrapping_add(1);
        match message {
            GuildMisc::Assign { guild, key, rank } => {
                self.own = *guild;
                self.guid = guid(key);
                self.rank = *rank;
            }
            // `285`: the player's rank.
            GuildMisc::ClientRank { rank } => self.rank = *rank,
            GuildMisc::AssignNone => {
                self.own = 0;
                self.guid = Guid::default();
                self.rank = 0;
                self.hall = CLEARED_HALL_MISSION;
            }
            // `305` also zeroes the rank and the sequence.
            GuildMisc::Reset => {
                self.own = 0;
                self.guid = Guid::default();
                self.rank = 0;
                self.hall = CLEARED_HALL_MISSION;
                self.sequence = 0;
            }
            // `307`: `0` resets, anything else only raises it.
            GuildMisc::Sequence { sequence } => {
                self.sequence = if *sequence == 0 {
                    0
                } else {
                    self.sequence.max(*sequence)
                };
            }
            GuildMisc::Data { data, full } => {
                let territory = if *full {
                    data.head.get(1).copied()
                } else {
                    // The ally record keeps a same-`Guid` record's territory and
                    // resets a changed one's.
                    self.records.get(&data.guild).and_then(|old| {
                        if old.guid == guid(&data.key) {
                            old.territory
                        } else {
                            Some(ALLY_RESET_TERRITORY)
                        }
                    })
                };
                // `289`'s words after the faction: faction points, entry
                // points, rating, ladder; `288` has the faction points alone.
                let word = |i: usize| data.tail.get(i).copied().unwrap_or(0);
                let (entry_points, rating, ladder) = if *full {
                    (word(2), word(3), word(4))
                } else {
                    (0, 0, 0)
                };
                // The full record's flags from the last word; the alliance bit
                // is not kept here (`ally_rank` reads the alliance itself).
                let flags = if *full {
                    let wire = word(5);
                    let mut flags = record_flag::FULL;
                    if wire & record_flag::WIRE_GUEST != 0 {
                        flags |= record_flag::GUEST;
                    }
                    if wire & record_flag::WIRE_HALL != 0 {
                        flags |= record_flag::HALL;
                        self.hall_guild = Some(data.guild);
                    }
                    flags
                } else {
                    self.records
                        .get(&data.guild)
                        .filter(|old| old.guid == guid(&data.key))
                        .map_or(0, |old| old.flags)
                };
                self.records.insert(
                    data.guild,
                    GuildRecord {
                        index: data.guild,
                        guid: guid(&data.key),
                        name: data.name.clone(),
                        tag: data.tag.clone(),
                        level: data.head.first().copied().map_or(0, u32::from),
                        territory,
                        faction: word(0),
                        faction_points: word(1),
                        entry_points,
                        rating,
                        ladder,
                        cape: data.cape,
                        flags,
                    },
                );
            }
            GuildMisc::Stat { guild, stat } => {
                if let Some(record) = self.records.get_mut(guild) {
                    match *stat {
                        GuildStat::Level(level) => record.level = u32::from(level),
                        GuildStat::Faction(faction, points) => {
                            record.faction = u32::from(faction);
                            record.faction_points = points;
                        }
                        GuildStat::EntryPoints(points) => record.entry_points = points,
                        GuildStat::Rating(rating) => record.rating = rating,
                        GuildStat::LadderRank(rank) => record.ladder = rank,
                        _ => {}
                    }
                }
            }
            GuildMisc::Mission { mission } => self.hall = u32::from(*mission),
            _ => {}
        }
    }

    /// The player's guild `Guid`, all zero without
    /// one.
    #[must_use]
    pub const fn guild_guid(&self) -> Guid {
        self.guid
    }

    /// Whether the player is in a guild (a non-zero `Guid`).
    #[must_use]
    pub fn has_guild(&self) -> bool {
        self.guid != Guid::default()
    }

    /// The alliance as the client lists it: its members, the leader first;
    /// without any, the player's own guild alone, as its own leader.
    #[must_use]
    pub fn alliance(&self) -> Vec<roster::AllianceMember> {
        let members = self.roster.alliance();
        if members.is_empty() && self.own != 0 {
            return vec![roster::AllianceMember {
                guild: self.own,
                key: GuildKey::new(*self.guid.as_bytes()),
                rank: roster::ally_rank::LEADER,
                value: 0,
            }];
        }
        members.to_vec()
    }

    /// The guild that leads the alliance: its leader, else the player's own.
    #[must_use]
    pub fn alliance_leader(&self) -> Option<u16> {
        self.roster
            .alliance()
            .first()
            .filter(|a| a.rank == roster::ally_rank::LEADER)
            .map(|a| a.guild)
            .or((self.own != 0).then_some(self.own))
    }

    /// The player's guild index, 0 without one.
    #[must_use]
    pub const fn own_index(&self) -> u16 {
        self.own
    }

    /// Whether the guild is in the player's alliance, then
    /// its alliance rank: the guild's alliance rank when it is in the player's
    /// alliance — its record's `Guid` among `278`'s, the rank of the entry for
    /// its index — else `None`.
    #[must_use]
    pub fn ally_rank(&self, index: u16) -> Option<u8> {
        let record = self.records.get(&index)?;
        let alliance = self.roster.alliance();
        alliance
            .iter()
            .any(|a| guid(&a.key) == record.guid)
            .then(|| alliance.iter().find(|a| a.guild == index).map(|a| a.rank))
            .flatten()
    }

    /// The player's guild record, once `289` sent it.
    #[must_use]
    pub fn own(&self) -> Option<&GuildRecord> {
        self.records.get(&self.own)
    }

    /// `guilds[index]`.
    #[must_use]
    pub fn record(&self, index: u16) -> Option<&GuildRecord> {
        self.records.get(&index)
    }

    /// The member, invitation and alliance tables ([`roster`]).
    #[must_use]
    pub const fn roster(&self) -> &roster::Roster {
        &self.roster
    }

    /// The same, for [`roster::Roster::take_responses`].
    pub const fn roster_mut(&mut self) -> &mut roster::Roster {
        &mut self.roster
    }

    /// The change counter (every applied message).
    #[must_use]
    pub const fn generation(&self) -> u64 {
        self.generation
    }

    /// The guild records, by index.
    pub fn records(&self) -> impl Iterator<Item = &GuildRecord> {
        self.records.values()
    }

    /// The player's rank.
    #[must_use]
    pub const fn rank(&self) -> u8 {
        self.rank
    }

    /// The guild sequence: what the next game connect header carries as
    /// `unknown0`. `0` on a fresh login.
    #[must_use]
    pub const fn sequence(&self) -> u32 {
        self.sequence
    }

    /// The record with `guid`.
    #[must_use]
    pub fn find(&self, guid: &Guid) -> Option<&GuildRecord> {
        self.records.values().find(|r| r.guid == *guid)
    }

    /// The guild whose hall the player is in (`289`'s flag bit 1), `None`
    /// before any.
    #[must_use]
    pub const fn hall_guild(&self) -> Option<u16> {
        self.hall_guild
    }

    /// Whether the player is a guest: the player's
    /// guild record carries [`record_flag::GUEST`]; `false` without the record.
    #[must_use]
    pub fn is_guest(&self) -> bool {
        self.own()
            .is_some_and(|r| r.flags & record_flag::GUEST != 0)
    }

    /// Whether the player is in their own guild hall:
    /// the map is a guild hall (map type 4) and the player
    /// is not a guest there.
    #[must_use]
    pub fn in_my_guild_hall(&self, mission_type: u32) -> bool {
        mission_type == MISSION_TYPE_GUILD_HALL && !self.is_guest()
    }

    /// The player's guild hall mission when the player's record exists and its
    /// level is above `0x27`, else [`NO_HALL_MISSION`]. The world map keeps the
    /// tag of this guild hall only.
    #[must_use]
    pub fn hall_mission(&self) -> u32 {
        match self.own() {
            Some(record) if record.level > HALL_LEVEL_FLOOR => self.hall,
            _ => NO_HALL_MISSION,
        }
    }
}

/// A wire key as the stored `Guid`.
fn guid(key: &GuildKey) -> Guid {
    Guid::new(*key.as_bytes())
}
