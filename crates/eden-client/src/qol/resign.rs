//! GWToolbox's last-to-resign warning (`Modules/ResignLogModule.cpp`): each
//! party player's resign state from the chat's "`<name>` has resigned"
//! message, and the warning when every other connected player has resigned
//! and you have not (`CheckAndWarnIfNotResigned`, 87–108).
//!
//! The message is recognised by its first five wire units (GWToolbox's chat
//! handler, 110–132: the string's four id units and the literal's `0x107`), the name
//! the literal up to `0x1`, matched against each party player's sanitized
//! name. A player is connected while its party flag `0x1` is set (GWCA
//! `PlayerPartyMember::connected`, `state & 1`; Eden's
//! `party::FLAG_LOW`, set by `462 MemberEnterWorld`).
//!
//! Source: transcribed from GWToolbox++ `ResignLogModule.cpp`
//! (`origin/dev` `090f4ef59`, MIT). The connected flag is
//! `party::FLAG_LOW`; GWCA names are labels only.

use std::collections::BTreeMap;

use super::attention::sanitize_name;

/// "`<name>` has resigned."'s opening (`L"\x7BFF\xC9C4\xAEAA\x1B9B\x107"`).
pub const RESIGNED_PREFIX: [u16; 5] = [0x7bff, 0xc9c4, 0xaeaa, 0x1b9b, 0x107];

/// The player a resign message names, if `text` is one.
#[must_use]
pub fn resigned_name(text: &[u16]) -> Option<Vec<u16>> {
    let rest = text.strip_prefix(&RESIGNED_PREFIX[..])?;
    let end = rest
        .iter()
        .position(|&u| u == eden_text::TERM_INTERMEDIATE)?;
    let name = rest.get(..end)?;
    (!name.is_empty()).then(|| name.to_vec())
}

/// `ResignLogModule`'s `Status`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Status {
    /// Not seen yet.
    #[default]
    Unknown,
    /// Seen disconnected.
    NotInParty,
    /// Seen connected.
    Connected,
    /// Resigned in this map.
    Resigned,
}

/// One party player as the watch reads it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PartyPlayer {
    /// The player number.
    pub player: u32,
    /// Connected (party flag `0x1`).
    pub connected: bool,
    /// The name (empty when unknown). Personal data: never logged.
    pub name: Vec<u16>,
}

/// `party_member_statuses`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ResignWatch {
    statuses: BTreeMap<u32, Status>,
}

impl ResignWatch {
    /// `player`'s status.
    #[must_use]
    pub fn status(&self, player: u32) -> Status {
        self.statuses.get(&player).copied().unwrap_or_default()
    }

    /// `kMapLoaded`: a resign is forgotten, the players are looked at.
    pub fn map_loaded(&mut self, players: &[PartyPlayer]) {
        for s in self.statuses.values_mut() {
            if *s == Status::Resigned {
                *s = Status::Unknown;
            }
        }
        self.update(players);
    }

    /// `UpdatePlayerStates`: a disconnected player is not in the party, a
    /// connected one not seen (or seen gone) is connected.
    pub fn update(&mut self, players: &[PartyPlayer]) {
        for p in players {
            let s = self.statuses.entry(p.player).or_default();
            if !p.connected {
                *s = Status::NotInParty;
            } else if matches!(*s, Status::NotInParty | Status::Unknown) {
                *s = Status::Connected;
            }
        }
    }

    /// The chat handler: `name` resigned. `true` when it named a party player.
    pub fn resigned(&mut self, name: &[u16], players: &[PartyPlayer]) -> bool {
        let Some(p) = players.iter().find(|p| sanitize_name(&p.name) == name) else {
            return false;
        };
        self.statuses.insert(p.player, Status::Resigned);
        true
    }

    /// `CheckAndWarnIfNotResigned`: I (`me`) have not resigned, the party
    /// has more than one player, and at most one connected player (me) has
    /// not.
    #[must_use]
    pub fn last_to_resign(&self, me: u32, players: &[PartyPlayer]) -> bool {
        if self.status(me) == Status::Resigned || players.len() <= 1 {
            return false;
        }
        let pending = players
            .iter()
            .filter(|p| p.connected && self.status(p.player) != Status::Resigned)
            .count();
        pending <= 1
    }
}
