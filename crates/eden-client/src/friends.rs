//! The friend table:
//! the account link's friend feed (`AtoC 10`/`11`/`32`) kept as the client
//! keeps it, and what the friends window derives from it — the five groups,
//! their order, each row's texts and colours, the menu.
//!
//! - [`FriendTable::apply`]: a roster record or an add's answer, a location, a status push.
//! - [`FriendTable::add`]: a duplicate name goes first, an empty character name mirrors the
//!   friend name, the `friendId` is recycled.
//! - [`FriendEvent`]: the friend data, status and location messages (a data record's one name
//!   is the FRIEND name, the character name empty).
//! - [`group_of`]: the group an entry is listed in.
//! - [`row_name`], [`status_tag`], [`name_colour`]: what a row shows.
//! - [`compare`]: a case-insensitive compare of the friend name.
//! - [`menu_actions`]: the row menu, one entry per set bit of the group's flag word's low six
//!   bits, its text the encoding `([bit], 7 name)`.
//! - [`FriendTable::player_status`]: the player's own status (`CtoA 14`).
//! - [`FriendTable::request`]: add, remove, move and rename: a local entry changes here, a
//!   server one becomes a [`FriendSend`].
//! - [`FriendNotice`]: what a change announces.
//! - [`error_text`]: the text of an error.
//!
//! Eden keeps no transaction for the login's friend stream and applies every record (assumed:
//! the login's). The Player and Trade groups (categories 3 and 4, the friend adds from the
//! party and trade windows) are never filled: neither window adds to them yet. A
//! server-backed entry is never removed locally: the send's answer (`AtoC 3`,
//! `eden_client::session`) comes back as [`FriendEvent::Answer`]. Eden refuses an add with an
//! empty name.
//!
//! The names are third parties': `Debug` prints counts and ids, never a name or
//! a `Guid`.
//!
//! Source: GWCA names, as labels only.

use crate::guild_window::{Arg, coded, strip_final};

/// The number of friend statuses; also the "unknown"
/// sentinel a new entry carries until a status arrives.
pub const FRIEND_STATUSES: u8 = 4;
/// The friends group's add box takes a name while there are fewer.
pub const FRIEND_LIMIT: usize = 100;
/// … and the ignore group's (`0x14`).
pub const IGNORE_LIMIT: usize = 20;
/// The bound action that toggles the window (`OpenFriends`, `N`).
pub const TOGGLE_ACTION: u16 = 0xb9;

/// The friend category: which list an entry is in. Names are GWCA's (assumed).
pub mod category {
    /// `FRIEND_CATEGORY_NONE`: on the wire, a removal.
    pub const NONE: u8 = 0;
    /// The friends list (server-backed).
    pub const FRIEND: u8 = 1;
    /// The ignore list (server-backed).
    pub const IGNORE: u8 = 2;
    /// Recent party members (client-local).
    pub const PLAYER: u8 = 3;
    /// Recent trade partners (client-local).
    pub const TRADE: u8 = 4;
}

/// The friend status. Names are assumed.
pub mod status {
    /// Offline.
    pub const OFFLINE: u8 = 0;
    /// Online.
    pub const ONLINE: u8 = 1;
    /// Do not disturb.
    pub const DND: u8 = 2;
    /// Away.
    pub const AWAY: u8 = 3;
    /// No status yet (`FRIEND_STATUSES` as a sentinel).
    pub const UNKNOWN: u8 = super::FRIEND_STATUSES;
}

/// The status selector's rows (row → friend status).
pub const STATUS_BY_ROW: [u8; 4] = [1, 3, 2, 0];
/// The rows' texts.
pub const STATUS_TEXT: [u32; 4] = [0x1ee, 0x1eb, 0x1ec, 0x1ed];

/// The row a status shows on.
#[must_use]
pub fn status_row(status: u8) -> Option<usize> {
    STATUS_BY_ROW.iter().position(|&s| s == status)
}

/// The five groups' header texts.
pub const GROUP_HEADER: [u32; 5] = [0x1e6, 0x1e7, 0x1e8, 0xe97b, 0xe97c];
/// The five groups' flag words: bit `0x40` the friends add
/// box, `0x80` the ignore add box, the low six bits the row menu's actions,
/// bit 0 also the double-click whisper.
pub const GROUP_FLAGS: [u32; 5] = [0x6d, 0x2c, 0xb2, 0x0b, 0x0b];
/// The add boxes' prompt texts: the friends box,
/// the ignore box.
pub const ADD_PROMPT: [u32; 2] = [0x1f1, 0x1f2];
/// The collapse state at start (`0x1f`): every group open.
pub const GROUPS_OPEN: u32 = 0x1f;
/// The menu's action texts, each the encoding `(id, 7 name)`:
/// whisper, to friends, remove, to ignore, remove (ignore), rename.
pub const ACTION_TEXT: [u32; 6] = [0x1bb, 0x1b7, 0x1b8, 0x1b9, 0x1ba, 0x1bd];
/// The status label's text.
pub const STATUS_LABEL: u32 = 0x1ea;
/// The window title.
pub const TITLE: u32 = 0x53f;

/// The menu actions.
pub mod action {
    /// Open a whisper.
    pub const WHISPER: u32 = 0;
    /// Move to friends.
    pub const TO_FRIENDS: u32 = 1;
    /// Remove.
    pub const REMOVE: u32 = 2;
    /// Move to ignore.
    pub const TO_IGNORE: u32 = 3;
    /// Remove (the ignore list's wording).
    pub const REMOVE_IGNORED: u32 = 4;
    /// Rename.
    pub const RENAME: u32 = 5;
}

/// Name colours by group: 0 `0xffffeab8`, 1 `0xffa0a0a0`, else `0xfff0f0f0`;
/// under the pointer `0xfffff5df`.
pub mod colour {
    /// Present friends.
    pub const PRESENT: u32 = 0xffff_eab8;
    /// Offline friends.
    pub const OFFLINE: u32 = 0xffa0_a0a0;
    /// The other groups, and the status tag.
    pub const OTHER: u32 = 0xfff0_f0f0;
    /// A row's name under the pointer.
    pub const HOVER: u32 = 0xffff_f5df;
}

/// One friend-table record.
#[derive(Clone, PartialEq, Eq)]
pub struct Friend {
    /// The table slot, recycled.
    pub id: u32,
    /// The friend category.
    pub category: u8,
    /// The friend status, [`status::UNKNOWN`] until a push.
    pub status: u8,
    /// The account `Guid`, zero until known.
    pub guid: [u8; 16],
    /// The friend (account) name.
    pub friend_name: Vec<u16>,
    /// The current character's name.
    pub character_name: Vec<u16>,
    /// The map, 0 when unknown.
    pub mission: u32,
}

impl std::fmt::Debug for Friend {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Friend")
            .field("id", &self.id)
            .field("category", &self.category)
            .field("status", &self.status)
            .finish_non_exhaustive()
    }
}

/// One friend event off the account link.
#[derive(Clone, PartialEq, Eq)]
pub enum FriendEvent {
    /// `AtoC 10 FriendListData`: player state, the
    /// `Guid`, the friend's name.
    Data {
        /// The player state (0 a removal, 1 friend, 2 ignore).
        state: u32,
        /// The `Guid`.
        guid: [u8; 16],
        /// The friend name.
        friend_name: Vec<u16>,
    },
    /// `AtoC 11 FriendNotify`.
    Notify {
        /// The player status.
        status: u32,
        /// The `Guid`.
        guid: [u8; 16],
        /// The friend name.
        friend_name: Vec<u16>,
        /// The current character.
        character_name: Vec<u16>,
    },
    /// `AtoC 32 FriendLocationUpdated`: only the map survives.
    Location {
        /// The friend name.
        friend_name: Vec<u16>,
        /// The map.
        mission: u32,
    },
    /// An add's, remove's or move's answer, with the request's fields.
    Answer {
        /// The net error (`AtoC 3`); 0 = done.
        error: u32,
        /// The player state the request carried.
        state: u32,
        /// The `Guid` the request carried (zero for an add).
        guid: [u8; 16],
        /// The character name the request carried (empty for an update).
        character_name: Vec<u16>,
        /// The friend name: the request's, or the `AtoC 4` alias.
        friend_name: Vec<u16>,
    },
    /// A rename's answer, `{error, Guid, name}`.
    Renamed {
        /// The net error; 0 = done.
        error: u32,
        /// The friend's `Guid`.
        guid: [u8; 16],
        /// The new name (an `AtoC 4` replaces it).
        name: Vec<u16>,
    },
}

impl std::fmt::Debug for FriendEvent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Data { state, .. } => f.debug_struct("Data").field("state", state).finish(),
            Self::Notify { status, .. } => {
                f.debug_struct("Notify").field("status", status).finish()
            }
            Self::Location { .. } => f.write_str("Location"),
            Self::Answer { error, state, .. } => f
                .debug_struct("Answer")
                .field("error", error)
                .field("state", state)
                .finish_non_exhaustive(),
            Self::Renamed { error, .. } => f
                .debug_struct("Renamed")
                .field("error", error)
                .finish_non_exhaustive(),
        }
    }
}

/// What a table change announces, for the friends window and the rename dialog.
#[derive(Clone, PartialEq, Eq)]
pub enum FriendNotice {
    /// An entry was added.
    Added(u32),
    /// An add, remove or move was refused; the client also
    /// queues the encoding `(error_text(error), 7 friendName)` on chat channel 7.
    AddFailed {
        /// The net error.
        error: u32,
        /// The friend name the request carried.
        friend_name: Vec<u16>,
    },
    /// An entry was removed.
    Removed(u32),
    /// A rename's answer `{name, net error}`, refused or not.
    Renamed {
        /// The name the rename carried.
        name: Vec<u16>,
        /// The net error; 0 = done.
        error: u32,
    },
    /// An entry changed `{friend, oldCategory, oldStatus}`.
    Updated {
        /// The `friendId`.
        id: u32,
        /// The category before.
        old_category: u8,
        /// The status before.
        old_status: u8,
    },
}

impl std::fmt::Debug for FriendNotice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Added(id) => write!(f, "Added({id})"),
            Self::AddFailed { error, .. } => write!(f, "AddFailed({error:#x})"),
            Self::Removed(id) => write!(f, "Removed({id})"),
            Self::Renamed { error, .. } => write!(f, "Renamed({error:#x})"),
            Self::Updated { id, .. } => write!(f, "Updated({id})"),
        }
    }
}

/// One account-link send of the friend API.
#[derive(Clone, PartialEq, Eq)]
pub enum FriendSend {
    /// Add (`CtoA 26`).
    Add {
        /// The character name.
        character_name: Vec<u16>,
        /// The friend name.
        friend_name: Vec<u16>,
        /// The player state ([`wire_state`]).
        state: u32,
    },
    /// Update (`CtoA 12`).
    Update {
        /// The friend's `Guid`.
        guid: [u8; 16],
        /// The friend name (kept on the transaction, not sent).
        friend_name: Vec<u16>,
        /// The player state; 0 removes.
        state: u32,
    },
    /// Set the friend name (`CtoA 27`).
    SetName {
        /// The friend's `Guid`.
        guid: [u8; 16],
        /// The new friend name.
        name: Vec<u16>,
    },
}

impl std::fmt::Debug for FriendSend {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Add { state, .. } => write!(f, "Add(state {state})"),
            Self::Update { state, .. } => write!(f, "Update(state {state})"),
            Self::SetName { .. } => f.write_str("SetName"),
        }
    }
}

/// A friends-window action on the table.
#[derive(Clone, PartialEq, Eq)]
pub enum FriendRequest {
    /// Add an entry.
    Add {
        /// The character name.
        character_name: Vec<u16>,
        /// The friend name.
        friend_name: Vec<u16>,
        /// The friend category.
        category: u8,
    },
    /// Remove an entry.
    Remove(u32),
    /// Move an entry to another category.
    Move {
        /// The `friendId`.
        id: u32,
        /// The new friend category.
        category: u8,
    },
    /// Rename an entry.
    Rename {
        /// The `friendId`.
        id: u32,
        /// The new friend name.
        name: Vec<u16>,
    },
}

impl std::fmt::Debug for FriendRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Add { category, .. } => write!(f, "Add(category {category})"),
            Self::Remove(id) => write!(f, "Remove({id})"),
            Self::Move { id, category } => write!(f, "Move({id} -> {category})"),
            Self::Rename { id, .. } => write!(f, "Rename({id})"),
        }
    }
}

/// The player state a category goes on the wire as (above 3: 3).
#[must_use]
pub fn wire_state(category: u8) -> u32 {
    u32::from(category.min(category::PLAYER))
}

/// The text of a net error:
/// the one a refused friend request queues.
#[must_use]
pub const fn error_text(error: u32) -> u32 {
    match error {
        2 | 0x76 => 0x66e,
        0x15 | 0x17 => 0x1f5,
        0x1c => 0x2cb,
        0x1f => 0x4fb,
        0x24 => 0x1f3,
        0x25 => 0x1f4,
        0x2c => 0x4f4,
        0x34 => 0x782,
        0x35 => 0x780,
        0x36 => 0x781,
        0x37 => 0x77e,
        0x41 => 0x784,
        0x5b => 0x1f6,
        0x75 => 0x77f,
        0x7b => 0x50e,
        0xe7 => 0x14676,
        _ => ERROR_TEXT_DEFAULT,
    }
}

/// [`error_text`]'s fallback.
pub const ERROR_TEXT_DEFAULT: u32 = 0x4f8;

/// The refused request's chat line: the encoding
/// `(error_text(error), 7, {friendName})`, queued on chat channel 7.
#[must_use]
pub fn error_line(error: u32, friend_name: &[u16]) -> Option<Vec<u16>> {
    coded(error_text(error), &[(7, Arg::Literal(friend_name))])
}

/// The friend-name compare: assumed unit-exact.
fn same(a: &[u16], b: &[u16]) -> bool {
    trim(a) == trim(b)
}

/// The units before any terminator.
fn trim(u: &[u16]) -> &[u16] {
    u.split(|&c| c == 0).next().unwrap_or(u)
}

/// A name's first 19 units (the client holds 20 with the terminator).
fn bounded(u: &[u16]) -> Vec<u16> {
    trim(u).iter().copied().take(19).collect()
}

/// The friend table.
#[derive(Clone, Default)]
pub struct FriendTable {
    slots: Vec<Option<Friend>>,
    free: Vec<u32>,
    /// The player status.
    player_status: u8,
    /// Moves on every change (the window's re-read cue).
    generation: u64,
    /// The broadcasts since the last [`Self::take_notices`].
    notices: Vec<FriendNotice>,
}

/// Broadcasts kept between two takes (Eden's bound: a full roster's adds
/// with room); the oldest goes first.
const MAX_NOTICES: usize = 1024;

impl std::fmt::Debug for FriendTable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FriendTable")
            .field("entries", &self.entries().count())
            .field("player_status", &self.player_status)
            .finish_non_exhaustive()
    }
}

impl FriendTable {
    /// An empty table.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            slots: Vec::new(),
            free: Vec::new(),
            player_status: status::OFFLINE,
            generation: 0,
            notices: Vec::new(),
        }
    }

    /// Forgets every entry and waiting broadcast (a login starts: the next
    /// roster may be another account's). The player's own status stays.
    pub fn clear(&mut self) {
        self.slots.clear();
        self.free.clear();
        self.notices.clear();
        self.bump();
    }

    /// The broadcasts since the last call, in order.
    pub fn take_notices(&mut self) -> Vec<FriendNotice> {
        std::mem::take(&mut self.notices)
    }

    fn notice(&mut self, n: FriendNotice) {
        if self.notices.len() >= MAX_NOTICES {
            self.notices.remove(0);
        }
        self.notices.push(n);
    }

    /// An entry's update notice, taken before the change.
    fn updated(&self, id: u32) -> Option<FriendNotice> {
        let f = self.get(id)?;
        Some(FriendNotice::Updated {
            id,
            old_category: f.category,
            old_status: f.status,
        })
    }

    /// The entry with this character name.
    #[must_use]
    pub fn find_by_character(&self, name: &[u16]) -> Option<&Friend> {
        self.entries().find(|f| same(&f.character_name, name))
    }

    /// The entry with this `Guid`.
    #[must_use]
    pub fn find_by_guid(&self, guid: &[u8; 16]) -> Option<&Friend> {
        self.entries().find(|f| f.guid == *guid)
    }

    /// The change counter.
    #[must_use]
    pub const fn generation(&self) -> u64 {
        self.generation
    }

    /// Every entry, in slot order.
    pub fn entries(&self) -> impl Iterator<Item = &Friend> {
        self.slots.iter().flatten()
    }

    /// The entry with this `friendId`.
    #[must_use]
    pub fn get(&self, id: u32) -> Option<&Friend> {
        self.slots.get(usize::try_from(id).ok()?)?.as_ref()
    }

    /// The number of entries of a category.
    #[must_use]
    pub fn count(&self, category: u8) -> usize {
        self.entries().filter(|f| f.category == category).count()
    }

    /// The player's own status.
    #[must_use]
    pub const fn player_status(&self) -> u8 {
        self.player_status
    }

    /// Sets the player's status here; the caller sends `CtoA 14`. `false`
    /// for a status out of range.
    pub fn set_player_status(&mut self, status: u8) -> bool {
        if status >= FRIEND_STATUSES {
            return false;
        }
        self.player_status = status;
        self.bump();
        true
    }

    /// The entry with this friend name.
    #[must_use]
    pub fn find_friend(&self, name: &[u16]) -> Option<&Friend> {
        self.entries().find(|f| same(&f.friend_name, name))
    }

    /// Whether the character is ignored: its entry is in category 2.
    #[must_use]
    pub fn is_ignored(&self, character_name: &[u16]) -> bool {
        self.entries()
            .find(|f| same(&f.character_name, character_name))
            .is_some_and(|f| f.category == category::IGNORE)
    }

    fn bump(&mut self) {
        self.generation = self.generation.wrapping_add(1);
    }

    fn get_mut(&mut self, id: u32) -> Option<&mut Friend> {
        self.slots.get_mut(usize::try_from(id).ok()?)?.as_mut()
    }

    /// Adds an entry: one with the same friend name goes
    /// first; an empty character name mirrors the friend name. The new
    /// `friendId`.
    pub fn add(
        &mut self,
        category: u8,
        status: u8,
        guid: [u8; 16],
        friend_name: &[u16],
        character_name: &[u16],
    ) -> u32 {
        if let Some(old) = self.find_friend(friend_name).map(|f| f.id) {
            self.remove(old);
        }
        let character = if trim(character_name).is_empty() {
            friend_name
        } else {
            character_name
        };
        let id = self.free.pop().unwrap_or_else(|| {
            let id = u32::try_from(self.slots.len()).unwrap_or(u32::MAX);
            self.slots.push(None);
            id
        });
        if let Some(slot) = usize::try_from(id).ok().and_then(|i| self.slots.get_mut(i)) {
            *slot = Some(Friend {
                id,
                category,
                status,
                guid,
                friend_name: bounded(friend_name),
                character_name: bounded(character),
                mission: 0,
            });
        }
        self.bump();
        id
    }

    /// Removes `friendId`: the slot is freed for reuse.
    pub fn remove(&mut self, id: u32) {
        if let Some(slot) = usize::try_from(id).ok().and_then(|i| self.slots.get_mut(i))
            && slot.take().is_some()
        {
            self.free.push(id);
            self.bump();
        }
    }

    /// Applies one event. Returns the `friendId` an add
    /// created or an update touched (the window re-files it); what
    /// it announces waits in [`Self::take_notices`].
    pub fn apply(&mut self, event: &FriendEvent) -> Option<u32> {
        match event {
            // A roster record carries no error and no character name.
            FriendEvent::Data {
                state,
                guid,
                friend_name,
            } => self.on_record(0, *state, guid, &[], friend_name),
            FriendEvent::Answer {
                error,
                state,
                guid,
                character_name,
                friend_name,
            } => self.on_record(*error, *state, guid, character_name, friend_name),
            FriendEvent::Notify {
                status: wire,
                guid,
                friend_name,
                character_name,
            } => {
                let id = self.find_friend(friend_name)?.id;
                let st = u8::try_from(*wire)
                    .ok()
                    .filter(|&s| s < FRIEND_STATUSES)
                    .unwrap_or(status::UNKNOWN);
                let before = self.updated(id)?;
                let f = self.get_mut(id)?;
                f.status = st;
                // An empty character name changes nothing.
                if !trim(character_name).is_empty() {
                    f.character_name = bounded(character_name);
                }
                if *guid != [0; 16] {
                    f.guid = *guid;
                }
                self.bump();
                self.notice(before);
                Some(id)
            }
            FriendEvent::Location {
                friend_name,
                mission,
            } => {
                let id = self.find_friend(friend_name)?.id;
                let before = self.updated(id)?;
                self.get_mut(id)?.mission = *mission;
                self.bump();
                self.notice(before);
                Some(id)
            }
            // The result is announced refused or not; a done rename
            // whose `Guid` resolves sets the name and updates.
            FriendEvent::Renamed { error, guid, name } => {
                self.notice(FriendNotice::Renamed {
                    name: bounded(name),
                    error: *error,
                });
                if *error != 0 {
                    return None;
                }
                let id = self.find_by_guid(guid)?.id;
                let before = self.updated(id)?;
                self.get_mut(id)?.friend_name = bounded(name);
                self.bump();
                self.notice(before);
                Some(id)
            }
        }
    }

    /// A record or answer: a refusal changes nothing and
    /// is announced; else the entry is added, removed or re-filed.
    fn on_record(
        &mut self,
        error: u32,
        state: u32,
        guid: &[u8; 16],
        character_name: &[u16],
        friend_name: &[u16],
    ) -> Option<u32> {
        if error != 0 {
            self.notice(FriendNotice::AddFailed {
                error,
                friend_name: bounded(friend_name),
            });
            return None;
        }
        // Eden refuses a state out of range.
        let cat = u8::try_from(state)
            .ok()
            .filter(|&c| c <= category::IGNORE)?;
        let Some(id) = self.find_friend(friend_name).map(|f| f.id) else {
            if cat == category::NONE {
                return None;
            }
            // An empty character name: `add` mirrors the friend name.
            let id = self.add(cat, status::UNKNOWN, *guid, friend_name, character_name);
            self.notice(FriendNotice::Added(id));
            return Some(id);
        };
        let before = self.updated(id)?;
        if let Some(f) = self.get_mut(id) {
            // An empty character name changes nothing.
            if !trim(character_name).is_empty() {
                f.character_name = bounded(character_name);
            }
            if *guid != [0; 16] {
                f.guid = *guid;
            }
        }
        if cat == category::NONE {
            self.remove(id);
            self.notice(FriendNotice::Removed(id));
            return None;
        }
        if let Some(f) = self.get_mut(id) {
            f.category = cat;
        }
        self.bump();
        self.notice(before);
        Some(id)
    }

    /// Acts on a request: a local entry (categories 3 and 4)
    /// changes here and is announced; a server one is the returned send,
    /// and nothing local changes until its answer ([`FriendEvent::Answer`],
    /// [`FriendEvent::Renamed`]).
    pub fn request(&mut self, request: &FriendRequest) -> Option<FriendSend> {
        let local = |c: u8| matches!(c, category::PLAYER | category::TRADE);
        match request {
            // Add: a local category inserts (status 1, no `Guid`)
            // unless the name is there; else it is sent.
            FriendRequest::Add {
                character_name,
                friend_name,
                category,
            } => {
                if trim(character_name).is_empty() || trim(friend_name).is_empty() {
                    return None;
                }
                if local(*category) {
                    if self.find_friend(friend_name).is_none() {
                        let id = self.add(
                            *category,
                            status::ONLINE,
                            [0; 16],
                            friend_name,
                            character_name,
                        );
                        self.notice(FriendNotice::Added(id));
                    }
                    return None;
                }
                Some(FriendSend::Add {
                    character_name: bounded(character_name),
                    friend_name: bounded(friend_name),
                    state: wire_state(*category),
                })
            }
            // Remove: a local entry goes now; else state 0 is sent.
            FriendRequest::Remove(id) => {
                let f = self.get(*id)?;
                if local(f.category) {
                    self.remove(*id);
                    self.notice(FriendNotice::Removed(*id));
                    return None;
                }
                Some(FriendSend::Update {
                    guid: f.guid,
                    friend_name: f.friend_name.clone(),
                    state: 0,
                })
            }
            // Move: the ignore list clears the map; a local entry is re-added on
            // the server and removed now; a server one is updated.
            FriendRequest::Move { id, category } => {
                if *category == category::IGNORE
                    && let Some(f) = self.get_mut(*id)
                {
                    f.mission = 0;
                }
                let f = self.get(*id)?;
                let state = wire_state(*category);
                if local(f.category) {
                    let send = FriendSend::Add {
                        character_name: f.character_name.clone(),
                        friend_name: f.friend_name.clone(),
                        state,
                    };
                    self.remove(*id);
                    self.notice(FriendNotice::Removed(*id));
                    return Some(send);
                }
                Some(FriendSend::Update {
                    guid: f.guid,
                    friend_name: f.friend_name.clone(),
                    state,
                })
            }
            // Rename: categories 1 and 2 only.
            FriendRequest::Rename { id, name } => {
                let f = self.get(*id)?;
                matches!(f.category, category::FRIEND | category::IGNORE).then(|| {
                    FriendSend::SetName {
                        guid: f.guid,
                        name: bounded(name),
                    }
                })
            }
        }
    }
}

/// The group an entry is listed in: 0 present friends, 1 offline (or unknown)
/// friends, 2 ignored, 3 players, 4 traders; `None` for category 0.
#[must_use]
pub fn group_of(f: &Friend) -> Option<usize> {
    match f.category {
        category::FRIEND if matches!(f.status, status::OFFLINE | status::UNKNOWN) => Some(1),
        category::FRIEND => Some(0),
        category::IGNORE => Some(2),
        category::PLAYER => Some(3),
        category::TRADE => Some(4),
        _ => None,
    }
}

/// The order within a group: case-insensitive on the friend name
/// (assumed ASCII-folding).
#[must_use]
pub fn compare(a: &Friend, b: &Friend) -> std::cmp::Ordering {
    let fold = |u: &u16| {
        if (u16::from(b'A')..=u16::from(b'Z')).contains(u) {
            u | 0x20
        } else {
            *u
        }
    };
    trim(&a.friend_name)
        .iter()
        .map(fold)
        .cmp(trim(&b.friend_name).iter().map(fold))
}

/// The row's name: `encode(0x1e9, 7 friendName, 8 characterName)` when the two
/// differ and the group is not 1 or 2, else the encoding `(8, 7 friendName)`;
/// with a known map and the same group test, followed by `(.., 0x813, 7 "", 11
/// map name)`. `map_name` is the map's name string id.
#[must_use]
pub fn row_name(f: &Friend, group: usize, map_name: Option<u32>) -> Option<Vec<u16>> {
    let shown_plain = group == 1 || group == 2;
    let differ =
        !trim(&f.character_name).is_empty() && trim(&f.friend_name) != trim(&f.character_name);
    let mut units = if !shown_plain && differ {
        coded(
            0x1e9,
            &[
                (7, Arg::Literal(&f.friend_name)),
                (8, Arg::Literal(&f.character_name)),
            ],
        )?
    } else {
        coded(8, &[(7, Arg::Literal(&f.friend_name))])?
    };
    if f.mission != 0
        && !shown_plain
        && let Some(map) = map_name
    {
        let more = coded(0x813, &[(7, Arg::Literal(&[])), (11, Arg::Table(map))])?;
        units = cat(&units, &more);
    }
    Some(units)
}

/// Joins two coded strings: the first without its final terminator,
/// `CONCAT_CODED` (`0x0002`), the second.
#[must_use]
pub fn cat(first: &[u16], second: &[u16]) -> Vec<u16> {
    let mut out = strip_final(first).to_vec();
    out.push(0x0002);
    out.extend_from_slice(second);
    out
}

/// The status tag: `0x1f0` for DND, `0x1ef` for away.
#[must_use]
pub const fn status_tag(status: u8) -> Option<u32> {
    match status {
        status::DND => Some(0x1f0),
        status::AWAY => Some(0x1ef),
        _ => None,
    }
}

/// The name's colour by group.
#[must_use]
pub const fn name_colour(group: usize) -> u32 {
    match group {
        0 => colour::PRESENT,
        1 => colour::OFFLINE,
        _ => colour::OTHER,
    }
}

/// The menu's actions for a row of `group`, in bit order.
#[must_use]
pub fn menu_actions(group: usize) -> Vec<u32> {
    let flags = GROUP_FLAGS.get(group).copied().unwrap_or(0) & 0x3f;
    (0..6u32).filter(|bit| flags >> bit & 1 == 1).collect()
}

/// An action's text for `name`.
#[must_use]
pub fn action_text(action: u32, name: &[u16]) -> Option<Vec<u16>> {
    let id = ACTION_TEXT.get(usize::try_from(action).ok()?)?;
    coded(*id, &[(7, Arg::Literal(name))])
}

/// Whether the group's add box takes a name:
/// the friends box below [`FRIEND_LIMIT`], the ignore box below
/// [`IGNORE_LIMIT`]; `None` for a group without one.
#[must_use]
pub fn add_allowed(table: &FriendTable, group: usize) -> Option<bool> {
    let flags = *GROUP_FLAGS.get(group)?;
    if flags & 0x40 != 0 {
        Some(table.count(category::FRIEND) < FRIEND_LIMIT)
    } else if flags & 0x80 != 0 {
        Some(table.count(category::IGNORE) < IGNORE_LIMIT)
    } else {
        None
    }
}

/// The add box's prompt for `group`.
#[must_use]
pub fn add_prompt(group: usize) -> Option<u32> {
    let flags = *GROUP_FLAGS.get(group)?;
    if flags & 0x40 != 0 {
        Some(ADD_PROMPT[0])
    } else if flags & 0x80 != 0 {
        Some(ADD_PROMPT[1])
    } else {
        None
    }
}

/// The category a typed name joins from `group`'s box (groups 0/1 → 1, 2 → 2,
/// 3/4 themselves).
#[must_use]
pub const fn add_category(group: usize) -> u8 {
    match group {
        0 | 1 => category::FRIEND,
        2 => category::IGNORE,
        3 => category::PLAYER,
        _ => category::TRADE,
    }
}

/// A whisper from a player elsewhere (`AtoC 12 PlayerWhisper`, event `0x2d`)
/// and the receive filter of pref `0x55` (`WHISPERS_FRIENDS_ONLY`), which
/// consults the friend table.
pub mod whisper {
    use super::{Arg, FriendTable, category, coded};

    /// The whisper line: the encoding `(0x66d, 7 sender, 8 text)` on chat
    /// channel 14 (`{<a=1>%str1%</a>} <quote>%str2%`).
    pub const LINE_TEXT: u32 = 0x66d;

    /// An incoming whisper. Another player's name and words: `Debug` prints
    /// lengths.
    #[derive(Clone, PartialEq, Eq)]
    pub struct IncomingWhisper {
        /// The sender's character name.
        pub sender: Vec<u16>,
        /// The text.
        pub text: Vec<u16>,
    }

    impl std::fmt::Debug for IncomingWhisper {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            write!(
                f,
                "IncomingWhisper([{} units], [{} units])",
                self.sender.len(),
                self.text.len()
            )
        }
    }

    /// What the filter needs besides the table, each an assumed stand-in the
    /// caller resolves.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct Context {
        /// Pref flag `0x55`.
        pub friends_only: bool,
        /// The sender is a player in this instance and in the party.
        pub in_party: bool,
        /// The sender is the active trade partner.
        pub trading: bool,
    }

    /// Whether a whisper is shown: with the flag off, every whisper; with it
    /// on, a party member's, else one from a friend-table entry by
    /// character name of category 1 (friend) or 3
    /// (player), or 4 (trade) while trading; never an ignored one (2) or a
    /// stranger's.
    #[must_use]
    pub fn allowed(table: &FriendTable, sender: &[u16], cx: Context) -> bool {
        if !cx.friends_only || cx.in_party {
            return true;
        }
        match table.find_by_character(sender).map(|f| f.category) {
            Some(category::FRIEND | category::PLAYER) => true,
            Some(category::TRADE) => cx.trading,
            _ => false,
        }
    }

    /// The line queued on chat channel 14.
    #[must_use]
    pub fn line(w: &IncomingWhisper) -> Option<Vec<u16>> {
        coded(
            LINE_TEXT,
            &[(7, Arg::Literal(&w.sender)), (8, Arg::Literal(&w.text))],
        )
    }
}

/// The rename dialog: its constants and its text check.
pub mod rename {
    use core::ops::RangeInclusive;

    /// The OK button: the encoding of `0x1bd`.
    pub const OK_TEXT: u32 = 0x1bd;
    /// Cancel: the encoding of `0x1bc`.
    pub const CANCEL_TEXT: u32 = 0x1bc;
    /// The label over the current name.
    pub const CURRENT_LABEL: u32 = 0x1_55eb;
    /// The label over the new name.
    pub const NEW_LABEL: u32 = 0x1_55ec;
    /// The error text for a marked character: the encoding `(0x2cb, 7 typed)`.
    pub const INVALID_TEXT: u32 = 0x2cb;
    /// The error text's colour, `0xfffc423b`.
    pub const ERROR_COLOUR: u32 = 0xfffc_423b;
    /// The name box's max char count (`0x14`) and the read length.
    pub const MAX_CHARS: u32 = 0x14;

    /// The character types: inclusive UTF-16 unit ranges, ascending and
    /// disjoint. A unit's type is the index of the range holding it; a unit
    /// in no range has no type.
    pub(super) const CHAR_TYPES: [RangeInclusive<u16>; 17] = [
        0x0000..=0x001f, // 0: controls
        0x0020..=0x007e, // 1
        0x00a1..=0x017f, // 2
        0x0391..=0x045f, // 3
        0x2010..=0x20b5, // 4
        0x2100..=0x266a, // 5
        0x3000..=0x301f, // 6
        0x3041..=0x3094, // 7
        0x30a1..=0x30fe, // 8
        0x3105..=0x3129, // 9
        0x3131..=0x318e, // 10
        0x4e00..=0x9fa5, // 11
        0xac00..=0xd7a3, // 12
        0xf900..=0xfa6a, // 13
        0xff01..=0xff64, // 14
        0xff65..=0xff9f, // 15
        0xffe0..=0xffe6, // 16
    ];

    /// The character type of `unit`; `None` when no range holds it.
    #[must_use]
    pub fn char_type(unit: u16) -> Option<usize> {
        CHAR_TYPES.iter().position(|r| r.contains(&unit))
    }

    /// The dialog's pass on the typed name: every unit whose character type is
    /// `0` or none is marked (shown as `#`).
    ///
    /// Not reproduced: the client also marks some CJK ideographs (by a class
    /// table) and words its profanity filter catches (text `0x4fb`). Eden
    /// accepts both.
    #[must_use]
    pub fn invalid_units(typed: &[u16]) -> Vec<bool> {
        typed
            .iter()
            .map(|&u| char_type(u).is_none_or(|t| t == 0))
            .collect()
    }

    /// The error line for a marked name: the encoding `(0x2cb, 7 typed)`. A
    /// refused rename's text is [`super::error_line`] with the result's name.
    #[must_use]
    pub fn invalid_line(typed: &[u16]) -> Option<Vec<u16>> {
        super::coded(INVALID_TEXT, &[(7, super::Arg::Literal(typed))])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn u(s: &str) -> Vec<u16> {
        s.encode_utf16().collect()
    }

    #[test]
    fn roster_then_status_files_and_mirrors() {
        let mut t = FriendTable::default();
        let id = t
            .apply(&FriendEvent::Data {
                state: 1,
                guid: [1; 16],
                friend_name: u("Alpha"),
            })
            .unwrap();
        let f = t.get(id).unwrap();
        assert_eq!(f.character_name, u("Alpha"));
        assert_eq!(group_of(f), Some(1));
        t.apply(&FriendEvent::Notify {
            status: 1,
            guid: [1; 16],
            friend_name: u("Alpha"),
            character_name: u("Beta"),
        });
        assert_eq!(group_of(t.get(id).unwrap()), Some(0));
        t.apply(&FriendEvent::Data {
            state: 0,
            guid: [0; 16],
            friend_name: u("Alpha"),
        });
        assert!(t.get(id).is_none());
    }

    fn roster(t: &mut FriendTable, name: &str, state: u32, guid: u8) -> u32 {
        t.apply(&FriendEvent::Data {
            state,
            guid: [guid; 16],
            friend_name: u(name),
        })
        .unwrap()
    }

    /// A remove, move or rename of a server
    /// entry: a send and nothing local;
    /// its answer removes or re-files.
    #[test]
    fn a_server_entry_changes_only_on_its_answer() {
        let mut t = FriendTable::default();
        let id = roster(&mut t, "Alpha", 1, 7);
        assert_eq!(t.take_notices(), vec![FriendNotice::Added(id)]);
        let send = t.request(&FriendRequest::Remove(id));
        assert_eq!(
            send,
            Some(FriendSend::Update {
                guid: [7; 16],
                friend_name: u("Alpha"),
                state: 0,
            })
        );
        assert!(t.get(id).is_some(), "a request, not a local edit");
        assert_eq!(t.take_notices(), Vec::<FriendNotice>::new());
        assert_eq!(
            t.request(&FriendRequest::Move {
                id,
                category: category::IGNORE,
            }),
            Some(FriendSend::Update {
                guid: [7; 16],
                friend_name: u("Alpha"),
                state: 2,
            })
        );
        assert_eq!(
            t.request(&FriendRequest::Rename { id, name: u("Al") }),
            Some(FriendSend::SetName {
                guid: [7; 16],
                name: u("Al"),
            })
        );
        // The remove's answer: done, state 0.
        t.apply(&FriendEvent::Answer {
            error: 0,
            state: 0,
            guid: [7; 16],
            character_name: Vec::new(),
            friend_name: u("Alpha"),
        });
        assert!(t.get(id).is_none());
        assert_eq!(t.take_notices(), vec![FriendNotice::Removed(id)]);
    }

    /// A refused add changes nothing; it is announced, with the chat line the
    /// error's text names.
    #[test]
    fn a_refused_add_changes_nothing() {
        let mut t = FriendTable::default();
        let send = t.request(&FriendRequest::Add {
            character_name: u("Gamma"),
            friend_name: u("Gamma"),
            category: category::FRIEND,
        });
        assert_eq!(
            send,
            Some(FriendSend::Add {
                character_name: u("Gamma"),
                friend_name: u("Gamma"),
                state: 1,
            })
        );
        assert_eq!(t.entries().count(), 0, "no local insert for a server list");
        t.apply(&FriendEvent::Answer {
            error: 0x24,
            state: 1,
            guid: [0; 16],
            character_name: u("Gamma"),
            friend_name: u("Gamma"),
        });
        assert_eq!(t.entries().count(), 0);
        assert_eq!(
            t.take_notices(),
            vec![FriendNotice::AddFailed {
                error: 0x24,
                friend_name: u("Gamma"),
            }]
        );
        assert_eq!(error_text(0x24), 0x1f3);
        assert_eq!(error_text(0x1234), ERROR_TEXT_DEFAULT);
        // A done add files the alias with the typed character name, status
        // unknown (offline group).
        let id = t
            .apply(&FriendEvent::Answer {
                error: 0,
                state: 1,
                guid: [0; 16],
                character_name: u("Gamma"),
                friend_name: u("Gamma Acct"),
            })
            .unwrap();
        let f = t.get(id).unwrap();
        assert_eq!(f.character_name, u("Gamma"));
        assert_eq!(group_of(f), Some(1));
        // An empty name is refused before any send (the client refuses it).
        assert_eq!(
            t.request(&FriendRequest::Add {
                character_name: Vec::new(),
                friend_name: u("x"),
                category: category::FRIEND,
            }),
            None
        );
    }

    /// A rename's answer is always announced; a done rename renames by `Guid`.
    #[test]
    fn a_rename_answer_broadcasts_then_renames() {
        let mut t = FriendTable::default();
        let id = roster(&mut t, "Delta", 1, 3);
        t.take_notices();
        t.apply(&FriendEvent::Renamed {
            error: 0x25,
            guid: [3; 16],
            name: u("Dee"),
        });
        assert_eq!(t.get(id).unwrap().friend_name, u("Delta"));
        assert_eq!(
            t.take_notices(),
            vec![FriendNotice::Renamed {
                name: u("Dee"),
                error: 0x25,
            }]
        );
        t.apply(&FriendEvent::Renamed {
            error: 0,
            guid: [3; 16],
            name: u("Dee"),
        });
        assert_eq!(t.get(id).unwrap().friend_name, u("Dee"));
        assert_eq!(t.take_notices().len(), 2, "the result, then the update");
    }

    /// A local entry: an add inserts online with no send, a remove
    /// removes now, a move to a server list re-adds there and removes now.
    #[test]
    fn local_entries_change_at_once() {
        let mut t = FriendTable::default();
        let add = FriendRequest::Add {
            character_name: u("Eps"),
            friend_name: u("Eps"),
            category: category::PLAYER,
        };
        assert_eq!(t.request(&add), None);
        let id = t.find_friend(&u("Eps")).unwrap().id;
        assert_eq!(t.get(id).unwrap().status, status::ONLINE);
        assert_eq!(t.request(&add), None, "a duplicate does nothing");
        assert_eq!(t.entries().count(), 1);
        assert_eq!(
            t.request(&FriendRequest::Move {
                id,
                category: category::FRIEND,
            }),
            Some(FriendSend::Add {
                character_name: u("Eps"),
                friend_name: u("Eps"),
                state: 1,
            })
        );
        assert!(t.get(id).is_none());
        assert_eq!(
            t.take_notices(),
            vec![FriendNotice::Added(id), FriendNotice::Removed(id)]
        );
        assert_eq!(wire_state(category::TRADE), 3);
    }

    /// The whisper filter: the flag off lets
    /// all through; on, a party member, a friend or player entry, and a
    /// trade entry while trading; never an ignored sender or a stranger.
    #[test]
    fn pref_0x55_lets_only_the_friend_tables_senders_whisper() {
        let mut t = FriendTable::default();
        roster(&mut t, "Qz Friend", 1, 1);
        roster(&mut t, "Qz Foe", 2, 2);
        t.request(&FriendRequest::Add {
            character_name: u("Qz Trader"),
            friend_name: u("Qz Trader"),
            category: category::TRADE,
        });
        let on = whisper::Context {
            friends_only: true,
            ..whisper::Context::default()
        };
        let ok = |name: &str, cx| whisper::allowed(&t, &u(name), cx);
        assert!(ok("Qz Stranger", whisper::Context::default()), "flag off");
        assert!(ok("Qz Friend", on));
        assert!(!ok("Qz Foe", on), "ignored");
        assert!(!ok("Qz Stranger", on));
        assert!(
            ok(
                "Qz Stranger",
                whisper::Context {
                    in_party: true,
                    ..on
                }
            ),
            "a party member"
        );
        assert!(!ok("Qz Trader", on));
        assert!(ok(
            "Qz Trader",
            whisper::Context {
                trading: true,
                ..on
            }
        ));
        let line = whisper::line(&whisper::IncomingWhisper {
            sender: u("Qz Friend"),
            text: u("hi"),
        });
        assert!(line.is_some());
    }

    /// The rename check: a unit outside every
    /// character type range, or in range 0 (controls), is marked; Latin,
    /// Greek / Cyrillic, kana, Hangul and ideographs are not.
    #[test]
    fn the_rename_check_marks_what_the_char_type_table_refuses() {
        assert_eq!(rename::char_type(u16::from(b'A')), Some(1));
        assert_eq!(rename::char_type(0x7), Some(0));
        assert_eq!(rename::char_type(0x5d0), None);
        let typed = [0x41, 0x7, 0x3b1, 0x5d0, 0x3042, 0xac00, 0x4e00, 0x7f];
        assert_eq!(
            rename::invalid_units(&typed),
            vec![false, true, false, true, false, false, false, true]
        );
        assert!(rename::invalid_line(&u("Qz")).is_some());
    }

    /// The character type ranges are ascending and disjoint, each with
    /// `lo <= hi`.
    #[test]
    fn the_character_type_ranges_are_ascending_and_disjoint() {
        for r in &rename::CHAR_TYPES {
            assert!(r.start() <= r.end(), "{r:x?}");
        }
        for pair in rename::CHAR_TYPES.windows(2) {
            if let [a, b] = pair {
                assert!(a.end() < b.start(), "{a:x?} then {b:x?}");
            }
        }
        assert_eq!(rename::char_type(0xffe6), Some(16));
        assert_eq!(rename::char_type(0xffe7), None);
    }

    #[test]
    fn menu_bits_follow_the_flag_words() {
        assert_eq!(menu_actions(0), vec![0, 2, 3, 5]);
        assert_eq!(menu_actions(2), vec![1, 4, 5]);
        assert_eq!(menu_actions(3), vec![0, 1, 3]);
    }
}
