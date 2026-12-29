//! GWToolbox's friend list "Temporarily add
//! offline players you whisper as friends" (`add_offline_players_to_friends`,
//! `FriendListWindow.cpp` 1238, `e5189c58c`) and the whisper redirect it
//! rides on. The rules are here and pure; the world UI feeds them
//! (`eden-cli world_ui/offline_whisper.rs`).
//!
//! | here | GWToolbox (`FriendListWindow.cpp`) |
//! |---|---|
//! | [`OfflineWhisper::sent`] | `kSendChatMessage` 450–475: a whisper not sent by this module becomes the pending one |
//! | [`OfflineWhisper::echoed`] | `OnOutgoingWhisperSuccess` 275–278: the server sent it, nothing pending |
//! | [`OfflineWhisper::not_online`] | `OnPlayerNotOnline` 280–307: a friend playing another character gets the whisper there; else, with the switch, the recipient is added as a friend (the error line held back) |
//! | [`OfflineWhisper::add_failed`] | `OnAddFriendError` 265–273 / `OnFriendAlreadyAdded` 309–320: the "not online" line instead |
//! | [`OfflineWhisper::update`] | `UpdatePendingWhisper` 236–263: within 5 s of the add, once the friend has its account, the whisper goes to its character (or the "not online" line), and the friend is removed |
//!
//! "Not online" is the system text `0x36` (the comm error text of `0x36` =
//! `0x781`, GWToolbox's `PLAYER_X_NOT_ONLINE` `0x881`), its `str1` the name
//! (assumed, as the other name-carrying reasons).
//!
//! Source: behaviour transcribed from GWToolbox++
//! `FriendListWindow.cpp`.

use crate::friends::{Friend, FriendTable, status};

/// The system text reason "Player %str1% is not online".
pub const NOT_ONLINE: u32 = 0x36;
/// `UpdatePendingWhisper`'s wait for the added friend, ms.
pub const ADD_TIMEOUT_MS: u64 = 5000;

/// What the host does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// Add `name` as a friend (`GW::FriendListMgr::AddFriend`).
    AddFriend(Vec<u16>),
    /// Send the whisper `text` to character `to` (`GW::Chat::SendChat`,
    /// not tracked again).
    Resend {
        /// The character.
        to: Vec<u16>,
        /// The message.
        text: Vec<u16>,
    },
    /// Remove the temporary friend `id` (`RemoveGWFriend`).
    RemoveFriend(u32),
    /// The "Player `name` is not online" line (`WriteError`).
    NotOnline(Vec<u16>),
}

#[derive(Clone, Debug, Default)]
struct Pending {
    name: Vec<u16>,
    text: Vec<u16>,
    added_at: Option<u64>,
}

/// `pending_whisper`.
#[derive(Clone, Debug, Default)]
pub struct OfflineWhisper {
    pending: Option<Pending>,
}

fn online(f: &Friend) -> bool {
    !matches!(f.status, status::OFFLINE | status::UNKNOWN)
}

/// Whether two character names are the same, ASCII case aside (a typed
/// whisper target and the server's reply may differ in case).
fn same_name(a: &[u16], b: &[u16]) -> bool {
    let lower = |u: u16| u8::try_from(u).map_or(u, |c| u16::from(c.to_ascii_lowercase()));
    a.len() == b.len() && a.iter().zip(b).all(|(&x, &y)| lower(x) == lower(y))
}

/// `GetFriend(name)`: by character, else by friend name.
fn friend<'a>(table: &'a FriendTable, name: &[u16]) -> Option<&'a Friend> {
    table
        .find_by_character(name)
        .or_else(|| table.find_friend(name))
}

impl OfflineWhisper {
    /// A whisper to `name` with `text` was sent by the player.
    pub fn sent(&mut self, name: &[u16], text: &[u16]) {
        self.pending = Some(Pending {
            name: name.to_vec(),
            text: text.to_vec(),
            added_at: None,
        });
    }

    /// The recipient whose friend add is in flight, if any.
    #[must_use]
    pub fn pending_name(&self) -> Option<&[u16]> {
        self.pending
            .as_ref()
            .filter(|p| p.added_at.is_some())
            .map(|p| p.name.as_slice())
    }

    /// The server's whisper echo.
    pub fn echoed(&mut self) {
        self.pending = None;
    }

    /// "Player `name` is not online" arrived; `on` the switch, `now` ms.
    /// `true` when its line is held back.
    pub fn not_online(
        &mut self,
        name: &[u16],
        on: bool,
        table: &FriendTable,
        now: u64,
        out: &mut Vec<Action>,
    ) -> bool {
        // Only the whisper this reply answers (a later whisper's text, or an
        // empty one, must not go to the friend's other character).
        let pending_here = self
            .pending
            .as_ref()
            .is_some_and(|p| same_name(&p.name, name));
        if let Some(f) = friend(table, name) {
            if pending_here && online(f) && !f.character_name.is_empty() && f.character_name != name
            {
                let text = self
                    .pending
                    .take()
                    .map_or_else(Default::default, |p| p.text);
                out.push(Action::Resend {
                    to: f.character_name.clone(),
                    text,
                });
                return true;
            }
            return false;
        }
        if !on || !pending_here {
            return false;
        }
        let Some(p) = self.pending.as_mut() else {
            return false;
        };
        if p.added_at.is_some() {
            return false;
        }
        p.added_at = Some(now);
        out.push(Action::AddFriend(p.name.clone()));
        true
    }

    /// An add was refused (or the player is a friend already): the "not
    /// online" line; `true` when one was pending.
    pub fn add_failed(&mut self, out: &mut Vec<Action>) -> bool {
        let Some(p) = self.pending.take() else {
            return false;
        };
        out.push(Action::NotOnline(p.name));
        true
    }

    /// Each frame: the added friend's answer, or the timeout.
    pub fn update(&mut self, table: &FriendTable, now: u64, out: &mut Vec<Action>) {
        let Some(p) = self.pending.as_ref() else {
            return;
        };
        let Some(at) = p.added_at else {
            return;
        };
        if now.saturating_sub(at) > ADD_TIMEOUT_MS {
            self.pending = None;
            return;
        }
        // `ValidUuid`; and, assumed, its first status push (Eden's record is
        // `UNKNOWN` until then, GWToolbox's `Offline`).
        let Some(f) =
            friend(table, &p.name).filter(|f| f.guid != [0; 16] && f.status != status::UNKNOWN)
        else {
            return;
        };
        if online(f) && !f.character_name.is_empty() {
            out.push(Action::Resend {
                to: f.character_name.clone(),
                text: p.text.clone(),
            });
        } else {
            out.push(Action::NotOnline(p.name.clone()));
        }
        out.push(Action::RemoveFriend(f.id));
        self.pending = None;
    }
}

#[cfg(test)]
mod tests;
