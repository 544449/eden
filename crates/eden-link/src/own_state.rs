//! What the server has told of the player's own character in the instance the
//! link is in: the state a character summary is written from
//! (`eden_account::msg::summary::SummaryRecord`).
//!
//! Only the server's messages reach it: nothing Eden previews or draws
//! differently on its own (an Armory try-on, a hidden costume) can get into
//! an account's data. One [`OwnState`] lasts as long as its link: one
//! instance.
//!
//! Its `Debug` tells only what has arrived, never a value: a character's look
//! and guild are an account's fingerprint.
//!
//! Eden-original.

use std::collections::BTreeMap;
use std::fmt;

use eden_account::msg::Guid;
use eden_network::game::typed::{
    AgentId, CharacterMisc, GameMessage, ItemDetailLow, ItemMessage, MiscMessage,
};

use crate::guild::{GuildTable, HALL_LEVEL_FLOOR, record_flag};

/// The equipment slots of a player.
pub const OWN_SLOTS: usize = 9;

/// Items remembered at most; one past it is not taken in, and a slot that
/// holds it stays unknown.
const MAX_ITEMS: usize = 16_384;

/// The agent notifies of a level and of a level gained.
const LEVEL_NOTIFIES: [u32; 2] = [0x24, 0x25];

/// The bits of an item's file word that are the file id.
const FILE_ID_MASK: u32 = 0x7fff_ffff;

/// An item as a character wears it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OwnItem {
    /// Its file id: the composite id of an armor piece.
    pub file_id: u32,
    /// Its dye material.
    pub material: u8,
    /// Its dye colour word.
    pub color: u16,
    /// Its flags.
    pub flags: u32,
}

/// The instance the character is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OwnInstance {
    /// The mission id.
    pub mission: u16,
    /// Its map kind: 0 an outpost.
    pub map: u8,
    /// The player only watches.
    pub observer: bool,
}

/// See the module docs.
#[derive(Clone, Default)]
pub struct OwnState {
    player: Option<u32>,
    instance: Option<OwnInstance>,
    start_token: Option<u32>,
    agent: Option<u32>,
    appearance: Option<u32>,
    /// By agent: the equipment may come before the player's row.
    equipment: BTreeMap<u32, [u32; OWN_SLOTS]>,
    levels: BTreeMap<u32, u32>,
    professions: BTreeMap<u32, (u8, u8)>,
    items: BTreeMap<u32, OwnItem>,
    badges: BTreeMap<u32, u32>,
    stat_vis: Option<u32>,
    guild: GuildTable,
}

impl fmt::Debug for OwnState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OwnState")
            .field("player", &self.player.is_some())
            .field("instance", &self.instance.is_some())
            .field("start_token", &self.start_token.is_some())
            .field("agent", &self.agent.is_some())
            .field("items", &self.items.len())
            .finish_non_exhaustive()
    }
}

impl OwnState {
    /// Takes in one message of this instance; most tell nothing of this.
    pub fn observe(&mut self, message: &GameMessage) {
        match message {
            GameMessage::MapData {
                agent,
                map_id,
                bytes: [map, _, observer],
                ..
            }
            | GameMessage::Reconnect {
                agent,
                map_id,
                bytes: [map, _, observer],
                ..
            } => {
                // The field is the player's number, not an agent.
                let AgentId(player) = *agent;
                self.player = Some(player);
                self.instance = Some(OwnInstance {
                    mission: *map_id,
                    map: *map,
                    observer: *observer != 0,
                });
            }
            GameMessage::StartLocation { value } => self.start_token = Some(*value),
            GameMessage::PlayerClass(row) if self.player == Some(row.player) => {
                self.agent = Some(row.agent.0);
                self.appearance = Some(row.appearance);
            }
            GameMessage::EquipInitPlayer { agent, slots } => {
                self.equipment.insert(agent.0, *slots);
            }
            GameMessage::EquipUpdate {
                agent,
                words: [slot, item],
            } => {
                if let Some(held) = self.equipment.get_mut(&agent.0)
                    && let Some(place) = usize::try_from(*slot)
                        .ok()
                        .and_then(|slot| held.get_mut(slot))
                {
                    *place = *item;
                }
            }
            GameMessage::Professions {
                agent,
                primary,
                secondary,
            } => {
                self.professions.insert(agent.0, (*primary, *secondary));
            }
            GameMessage::Item(item) => self.observe_item(item),
            GameMessage::Misc(MiscMessage::Character(CharacterMisc::BadgeUpdate {
                a,
                values: [set, clear],
            })) => {
                let word = self.badges.entry(u32::from(*a)).or_default();
                *word = (*word & !clear) | set;
            }
            GameMessage::Misc(MiscMessage::Guild(guild)) => self.guild.apply(guild),
            _ => {}
        }
    }

    fn observe_item(&mut self, message: &ItemMessage) {
        match message {
            ItemMessage::DetailLow(low)
            | ItemMessage::DetailLowReset(low)
            | ItemMessage::DetailAll(low, _)
            | ItemMessage::DetailAllReset(low, _) => self.item(low),
            ItemMessage::StatVis { value, mask } => {
                self.stat_vis = Some((self.stat_vis.unwrap_or(0) & !mask) | value);
            }
            ItemMessage::AgentNotify {
                id,
                agent,
                value,
                float: false,
                ..
            } if LEVEL_NOTIFIES.contains(id) => {
                self.levels.insert(*agent, *value);
            }
            _ => {}
        }
    }

    fn item(&mut self, low: &ItemDetailLow) {
        if self.items.len() >= MAX_ITEMS && !self.items.contains_key(&low.item) {
            return;
        }
        let item = OwnItem {
            file_id: low.file_id & FILE_ID_MASK,
            material: low.material,
            color: low.field_22,
            flags: low.flags,
        };
        self.items.insert(low.item, item);
    }

    /// The instance.
    #[must_use]
    pub const fn instance(&self) -> Option<OwnInstance> {
        self.instance
    }

    /// The start token.
    #[must_use]
    pub const fn start_token(&self) -> Option<u32> {
        self.start_token
    }

    /// The packed appearance word.
    #[must_use]
    pub const fn appearance(&self) -> Option<u32> {
        self.appearance
    }

    /// The level.
    #[must_use]
    pub fn level(&self) -> Option<u32> {
        self.levels.get(&self.agent?).copied()
    }

    /// The primary and the secondary profession.
    #[must_use]
    pub fn professions(&self) -> Option<(u8, u8)> {
        self.professions.get(&self.agent?).copied()
    }

    /// The equipment visibility bits.
    #[must_use]
    pub const fn stat_vis(&self) -> Option<u32> {
        self.stat_vis
    }

    /// The badge word of the three modes; 0 until told of one.
    #[must_use]
    pub fn badges(&self) -> u32 {
        self.player
            .and_then(|player| self.badges.get(&player))
            .copied()
            .unwrap_or(0)
    }

    /// The character's guild, when the hall the player is in is one it is no
    /// guest in and its guild may have a hall.
    #[must_use]
    pub fn own_hall(&self) -> Option<Guid> {
        let hall = self.guild.hall_guild().filter(|&guild| guild != 0)?;
        let guest = self
            .guild
            .record(hall)
            .is_some_and(|hall| hall.flags & record_flag::GUEST != 0);
        let own = self.guild.own().filter(|_| !guest)?;
        (own.level > HALL_LEVEL_FLOOR).then_some(own.guid)
    }

    /// What each equipment slot holds, in the message's slot order; `None`
    /// inside for one the server told empty. `None` as a whole while the
    /// equipment, or any item in it, has not been told: then nothing can be
    /// said of what is worn.
    #[must_use]
    pub fn worn(&self) -> Option<[Option<OwnItem>; OWN_SLOTS]> {
        let held = self.equipment.get(&self.agent?)?;
        let mut worn = [None; OWN_SLOTS];
        for (slot, id) in worn.iter_mut().zip(held).filter(|(_, id)| **id != 0) {
            *slot = Some(*self.items.get(id)?);
        }
        Some(worn)
    }
}

#[cfg(test)]
mod tests;
