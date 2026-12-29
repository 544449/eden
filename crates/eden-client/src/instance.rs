//! The instance type: the session's mission map,
//! which every map surface and many HUD gates read: 0 an outpost (town, guild
//! hall, the party-forming instance), 1 an explorable instance (an explorable
//! area or a mission once it started).
//!
//! - The map type is the session's mission map.
//! - A game-link redirect (`StoC 421`) joins with mission map = `Redirect::words[3]`, the mission
//!   id being `words[2]`.
//! - The account link's join (`AtoC 9`, result 0) carries no mission map: the client derives it
//!   from the zone's type, 1 for types 2, 14 and 18, else 0.
//! - A join keeps the mission and mission map as pending; a join to the same mission from mission
//!   map 0 with mission map 1 counts as leaving the outpost for the explorable instance. Assumed:
//!   the pending pair becomes current at the load.
//! - 0 = outpost, 1 = explorable. Assumed; other values never seen.

/// Mission map 0: an outpost.
pub const OUTPOST: u32 = 0;
/// Mission map 1: an explorable instance.
pub const EXPLORABLE: u32 = 1;
/// `Redirect::words`' index of the mission map byte.
pub const REDIRECT_MISSION_MAP_WORD: usize = 3;

/// The zone types the account join enters as explorable.
const EXPLORABLE_JOIN_KINDS: [u32; 3] = [2, 14, 18];

/// Every mission's zone kind, by mission id: what the account link needs from the
/// game executable to pick a Play's game type
/// (`crate::maps::world_map::district::counts::play_game_type`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ZoneKinds {
    kinds: std::sync::Arc<[u32]>,
    /// The flags, for `crate::session::own_summary`.
    flags: std::sync::Arc<[u32]>,
}

impl ZoneKinds {
    /// `kinds[m]` is mission `m`'s kind.
    #[must_use]
    pub fn new(kinds: Vec<u32>) -> Self {
        Self {
            kinds: kinds.into(),
            flags: std::sync::Arc::default(),
        }
    }

    /// `flags[m]` is mission `m`'s flag word.
    #[must_use]
    pub fn with_flags(mut self, flags: Vec<u32>) -> Self {
        self.flags = flags.into();
        self
    }

    /// Mission `mission`'s flag word; `None` past the table or without one.
    #[must_use]
    pub fn flags(&self, mission: u32) -> Option<u32> {
        self.flags.get(usize::try_from(mission).ok()?).copied()
    }

    /// Mission `mission`'s kind; `None` past the table.
    #[must_use]
    pub fn kind(&self, mission: u32) -> Option<u32> {
        self.kinds.get(usize::try_from(mission).ok()?).copied()
    }
}

/// The session's instance (the mission and the map type).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Instance {
    /// The mission id.
    pub mission: u32,
    /// The mission map.
    pub map: u32,
}

impl Instance {
    /// An outpost (mission map 0).
    #[must_use]
    pub const fn is_outpost(self) -> bool {
        self.map == OUTPOST
    }

    /// The name filters' form (`crate::agent_text::filter::MissionMap`,
    /// which also names a `2`, loading); a value past 2 is explorable.
    #[must_use]
    pub const fn filter_map(self) -> crate::agent_text::filter::MissionMap {
        use crate::agent_text::filter::MissionMap;
        match self.map {
            OUTPOST => MissionMap::Outpost,
            LOADING => MissionMap::Loading,
            _ => MissionMap::Explorable,
        }
    }
}

/// Mission map 2 (`crate::agent_text::filter::MissionMap::Loading`).
const LOADING: u32 = 2;

/// The account join's mission map for a zone of type `kind`.
#[must_use]
pub fn account_join_map(kind: u32) -> u32 {
    if EXPLORABLE_JOIN_KINDS.contains(&kind) {
        EXPLORABLE
    } else {
        OUTPOST
    }
}

/// A join's mission map: the redirect's, or for the account join
/// (`None`) the zone type's rule.
#[must_use]
pub fn join_map(redirect_map: Option<u32>, kind: u32) -> u32 {
    redirect_map.unwrap_or_else(|| account_join_map(kind))
}
