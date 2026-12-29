//! The friend transactions on the account link.
//!
//! [`Session::send_friend`] sends `CtoA 26` for an add, else `CtoA 12`, and `CtoA 27` for a
//! friend rename; [`Session::on_friend_string`] takes the transaction's string (a non-empty
//! one replaces the friend name, the rename's replaces the name);
//! [`Session::on_friend_complete`] takes `AtoC 3` and turns it into a friend event.
//!
//! The events join the friend feed ([`Session::take_friend_events`]) as
//! [`FriendEvent::Answer`] / [`FriendEvent::Renamed`]. These are
//! the friends window's user actions; nothing here dials (offline tests and
//! the mock flow only). The names and `Guid`s are third parties': no
//! `Debug` here prints one.

use std::fmt;

use eden_account::msg::Guid;
use eden_account::msg::ctoa::{CtoA, FriendAdd, FriendSetName, FriendUpdate};

use super::{Directive, Session, SessionError};
use crate::friends::{FriendEvent, FriendSend};

/// Friend transactions in flight (Eden's bound; the window sends one per
/// user action). The oldest is forgotten past it.
const MAX_FRIEND_TRANS: usize = 16;
/// The transaction's `wchar_t[20]` names (a 20-unit string copy): 19 units.
const NAME_UNITS: usize = 19;

/// UTF-16 units off the wire. `Debug` prints the length.
#[derive(Clone, Default, PartialEq, Eq)]
pub(super) struct Units(pub(super) Vec<u16>);

impl fmt::Debug for Units {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "[{} units]", self.0.len())
    }
}

/// One friend transaction: what its answer event carries.
#[derive(Clone)]
pub(super) struct FriendTrans {
    trans: u32,
    /// The request, its names as the transaction holds them.
    send: FriendSend,
}

/// A 20-unit string copy: at most 19 units, to the first terminator.
fn bounded(units: &[u16]) -> Vec<u16> {
    units
        .iter()
        .copied()
        .take_while(|&c| c != 0)
        .take(NAME_UNITS)
        .collect()
}

impl Session {
    /// One friend-API send (`crate::friends::FriendTable::request`) on a
    /// fresh transaction: `CtoA 26`, `12` or `27`. Its answer comes back
    /// through [`Self::take_friend_events`].
    ///
    /// # Errors
    ///
    /// [`SessionError::OutOfOrder`] before the link is encrypted; a name
    /// past `wstr[20]` as the encode's error.
    pub fn send_friend(&mut self, send: &FriendSend) -> Result<Vec<Directive>, SessionError> {
        Self::admit(self.ciphers.is_some(), "a friend request")?;
        let trans = self.next_trans;
        let flush = match send {
            FriendSend::Add {
                character_name,
                friend_name,
                state,
            } => {
                let character_name = String::from_utf16_lossy(character_name);
                let friend_name = String::from_utf16_lossy(friend_name);
                self.flush(&[CtoA::FriendAdd(FriendAdd {
                    trans,
                    state: *state,
                    character_name: &character_name,
                    friend_name: &friend_name,
                })])?
            }
            FriendSend::Update { guid, state, .. } => {
                self.flush(&[CtoA::FriendUpdate(FriendUpdate {
                    trans,
                    state: *state,
                    guid: Guid::new(*guid),
                })])?
            }
            FriendSend::SetName { guid, name } => {
                let name = String::from_utf16_lossy(name);
                self.flush(&[CtoA::FriendSetName(FriendSetName {
                    trans,
                    guid: Guid::new(*guid),
                    name: &name,
                })])?
            }
        };
        self.next_trans = Self::after(self.next_trans);
        if self.friend_trans.len() >= MAX_FRIEND_TRANS {
            self.friend_trans.remove(0);
        }
        self.friend_trans.push(FriendTrans {
            trans,
            send: send.clone(),
        });
        Ok(vec![flush])
    }

    /// `AtoC 4` on a friend transaction: an add's non-empty alias replaces
    /// the friend name; a rename's string replaces the name. `false` when
    /// the transaction is not a friend one.
    pub(super) fn on_friend_string(&mut self, trans: u32, text: &[u16]) -> bool {
        let Some(t) = self.friend_trans.iter_mut().find(|t| t.trans == trans) else {
            return false;
        };
        match &mut t.send {
            FriendSend::Add { friend_name, .. } | FriendSend::Update { friend_name, .. } => {
                if text.first().is_some_and(|&c| c != 0) {
                    *friend_name = bounded(text);
                }
            }
            FriendSend::SetName { name, .. } => *name = bounded(text),
        }
        true
    }

    /// `AtoC 3` on a friend transaction: its event joins the friend feed.
    /// `false` when the transaction is not a friend one.
    pub(super) fn on_friend_complete(&mut self, trans: u32, error: u32) -> bool {
        let Some(i) = self.friend_trans.iter().position(|t| t.trans == trans) else {
            return false;
        };
        let t = self.friend_trans.remove(i);
        let event = match t.send {
            FriendSend::Add {
                character_name,
                friend_name,
                state,
            } => FriendEvent::Answer {
                error,
                state,
                guid: [0; 16],
                character_name,
                friend_name,
            },
            FriendSend::Update {
                guid,
                friend_name,
                state,
            } => FriendEvent::Answer {
                error,
                state,
                guid,
                character_name: Vec::new(),
                friend_name,
            },
            FriendSend::SetName { guid, name } => FriendEvent::Renamed { error, guid, name },
        };
        self.push_friend_event(event);
        true
    }
}
