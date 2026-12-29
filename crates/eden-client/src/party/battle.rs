//! The party client's battle list and registration: what the guild battle
//! guide shows and what the "Guild Battle" button may send.
//!
//! | Here | What it is |
//! |---|---|
//! | [`Battles::apply`] | The battle list and registration messages (`435`–`442`), the select answers (`483`–`485`), the redirect state (`473`), the party assign (`434`) |
//! | [`Battles::register`], [`Battles::unregister`], [`Battles::select`] | The sends of `152`, `153` and `164`, with their refusals |
//! | [`Battles::sorted`] | The guide's list, sorted by the kind's weight |
//! | [`party_error_text`] | The party error's text |
//!
//! `152` is answered by `437` per entry, `438`, `441`; `153` by `442`. Nothing
//! here sends: a [`Gate`] says whether the caller may.
//!
//! The server sends a tournament's registration and its withdrawal both; the
//! list has the one that can be used now ([`TournBook::takes_part`]), and
//! neither before the tournament's own record.

use std::collections::BTreeMap;

use crate::auto_tourn::TournBook;

/// The battle list's size: once it reaches this, further entries are ignored.
const LIST_SIZE: u16 = 20;
/// The guide's sort weight of each battle kind it lists.
const WEIGHTS: [u8; 8] = [2, 3, 5, 4, 7, 6, 0, 1];

/// The rated or automatic match.
pub const KIND_AUTOMATIC: u8 = 0;
/// Another guild's unrated challenge, to join.
pub const KIND_CHALLENGE: u8 = 2;
/// A new unrated challenge: the only kind that takes a recipient's name.
pub const KIND_NEW_CHALLENGE: u8 = 3;
/// A party's scrimmage, to join.
pub const KIND_SCRIMMAGE: u8 = 4;
/// A new scrimmage.
pub const KIND_NEW_SCRIMMAGE: u8 = 5;
/// An automated tournament, to register for.
pub const KIND_TOURNAMENT: u8 = 6;
/// An automated tournament the party is registered for, to withdraw from.
pub const KIND_TOURNAMENT_WITHDRAW: u8 = 7;
/// A battle of a tournament the party is registered for; the guide leaves it
/// out, the waiting clock's "Enter" picks it.
const KIND_TOURNAMENT_MATCH: u8 = 8;
/// "No tournament is open": tells, and can't be picked.
pub const KIND_NO_TOURNAMENT: u8 = 10;
/// The ticket type of a tournament no party can withdraw from.
pub const NO_WITHDRAWAL_TICKET: u32 = 1;

/// The error of a sender used by a member who does not lead.
pub const ERROR_NOT_LEADER: u8 = 0x38;
/// The error of a sender used in the wrong state.
pub const ERROR_STATE: u8 = 0x2b;
/// The error of a sender used while another request is in flight.
pub const ERROR_PENDING: u8 = 2;

/// The text of an error whose own row is "...".
const GENERIC_ERROR: u32 = 0xa27;
/// The "..." of a party error without a text.
const NO_TEXT: u32 = 0x0001_87ca;

/// The text id of each party error.
const PARTY_ERRORS: [u32; 81] = [
    0xe9f8,
    0xf68d,
    NO_TEXT,
    0xa16,
    0xa17,
    0xa18,
    NO_TEXT,
    0xf4cc,
    0xd732,
    0xd733,
    0xa19,
    0xa1b,
    0xa1c,
    0xa1d,
    0xf4ce,
    0xa1e,
    0xa1f,
    0xe9bc,
    0xe9bd,
    0xf0ec,
    0xe9f9,
    0xfa41,
    0xfa42,
    0xfa43,
    0xf0ed,
    0xe9fa,
    0xe9be,
    0xe9fb,
    0xf0ee,
    0xe9fc,
    0xfd87,
    0x0001_0bff,
    0x0001_3c3e,
    0xa20,
    NO_TEXT,
    0xa21,
    0xa22,
    0xa23,
    0xa24,
    0xa25,
    0xa26,
    NO_TEXT,
    NO_TEXT,
    0xa27,
    0xa28,
    0x0001_260a,
    0x0001_2f45,
    0xa29,
    0xa2a,
    0xa2b,
    0xa2c,
    0xa2d,
    0xa2e,
    0xa2f,
    0xa30,
    0xa31,
    0xa32,
    0xa33,
    0xa34,
    0xa35,
    0xa36,
    0xa37,
    0xe1cf,
    0xe1d0,
    0xa38,
    0xca5a,
    0xa39,
    0xca5b,
    0xa3a,
    0xe1d1,
    0xa3b,
    0x0001_43bc,
    0x0001_4677,
    0x0001_4678,
    0x0001_4fe3,
    0x0001_5822,
    0x0001_5823,
    0x0001_5c41,
    0x0001_5c42,
    0x0001_5c43,
    0x0001_5c44,
];

/// The text id of party error `code`; an unknown one has the general text.
/// Errors `0x30` and `0x45` name the mission's limits, which the caller fills.
#[must_use]
pub fn party_error_text(code: u8) -> u32 {
    PARTY_ERRORS
        .get(usize::from(code))
        .copied()
        .filter(|&id| id != NO_TEXT)
        .unwrap_or(GENERIC_ERROR)
}

/// One battle the leader may pick.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Battle {
    /// The list index, which the pick sends back.
    pub id: u8,
    /// The battle's kind.
    pub kind: u8,
    /// The other side's coded name.
    pub name: Vec<u16>,
    /// The other party's size.
    pub party_size: u8,
    /// The tournament's id; 0 when it is none.
    pub tournament: u32,
}

impl Battle {
    /// The sort weight; `None` for a kind that is not listed.
    fn weight(&self) -> Option<u8> {
        if self.kind == KIND_NO_TOURNAMENT {
            return Some(0);
        }
        WEIGHTS.get(usize::from(self.kind)).copied()
    }

    /// Whether it can be used now, by what `book` knows of its tournament.
    fn is_open(&self, book: &TournBook) -> bool {
        let open = match self.kind {
            KIND_TOURNAMENT => self.tournament != 0 && !book.takes_part(self.tournament),
            KIND_TOURNAMENT_WITHDRAW | KIND_TOURNAMENT_MATCH => book.takes_part(self.tournament),
            _ => true,
        };
        open && (self.tournament == 0 || book.tournament(self.tournament).is_some())
    }

    /// Whether the list has it.
    fn is_listed(&self, book: &TournBook) -> bool {
        self.id != 0 && self.weight().is_some() && self.is_open(book)
    }
}

/// One message to the battle state, as the host copies it from the link.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BattleUpdate {
    /// `435` (`shown`: the list is drawn again) or `437` (silent).
    Entry {
        /// The entry.
        battle: Battle,
        /// `435`, not `437`.
        shown: bool,
    },
    /// `436`.
    Clear,
    /// `438`.
    Finalize,
    /// `439`.
    Remove(u8),
    /// `440`, with the party error.
    RegisterError(u8),
    /// `441`.
    Registered,
    /// `442`.
    Unregistered,
    /// `483`, `484` or `485`: the pick was answered.
    SelectAnswered,
    /// `473`: whether the party waits to go somewhere.
    Redirect(bool),
    /// `434`: the local party assigned.
    Assigned,
}

/// What a [`BattleUpdate`] changed for the windows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BattleChange {
    /// Nothing to draw.
    None,
    /// The list.
    List,
    /// The registration was refused: the error's text goes to the chat.
    Refused(u8),
    /// Registered: the leader's guide opens.
    Registered,
    /// No longer registered: the guide closes.
    Unregistered,
    /// The wait ended with the party still registered: the guide opens again.
    Reopened,
}

/// Whether a request may be sent now; an `Err` is the party error to show.
pub type Gate = Result<(), u8>;

/// A request that waits for its answer; only one at a time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Request {
    /// `152` or `153`.
    Registration,
    /// `164`.
    Pick,
}

/// The battle list and the registration.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Battles {
    entries: BTreeMap<u8, Battle>,
    /// One past the highest index stored since the last clear.
    len: u16,
    registered: bool,
    in_flight: Option<Request>,
    /// The party waits to go somewhere.
    redirecting: bool,
}

impl Battles {
    /// The party is registered for a battle.
    #[must_use]
    pub const fn registered(&self) -> bool {
        self.registered
    }

    /// Party changes are locked: registered, or waiting to go somewhere.
    #[must_use]
    pub const fn locked(&self) -> bool {
        self.registered || self.redirecting
    }

    /// `152` or `153` waits for its answer (the button is grey).
    #[must_use]
    pub const fn registering(&self) -> bool {
        matches!(self.in_flight, Some(Request::Registration))
    }

    /// A request waits for its answer.
    #[must_use]
    pub const fn waiting(&self) -> bool {
        self.in_flight.is_some()
    }

    /// The party waits to go somewhere.
    #[must_use]
    pub const fn redirecting(&self) -> bool {
        self.redirecting
    }

    /// The entry at `id`.
    #[must_use]
    pub fn get(&self, id: u8) -> Option<&Battle> {
        self.entries.get(&id)
    }

    /// The guide's rows in its order. Equal kinds stay in index order; index 0
    /// can't be picked and has no row.
    #[must_use]
    pub fn sorted(&self, book: &TournBook) -> Vec<&Battle> {
        let mut rows: Vec<&Battle> = self
            .entries
            .values()
            .filter(|b| b.is_listed(book))
            .collect();
        rows.sort_by_key(|b| b.weight());
        rows
    }

    /// The battle that enters tournament `id`: the first of the server's list
    /// that can be used now.
    #[must_use]
    pub fn of_tournament(&self, id: u32, book: &TournBook) -> Option<&Battle> {
        let mut open = self.entries.values().filter(|b| b.is_open(book));
        open.find(|b| b.tournament == id)
    }

    /// Takes one message.
    pub fn apply(&mut self, update: BattleUpdate) -> BattleChange {
        match update {
            BattleUpdate::Entry { battle, shown } => {
                if self.len < LIST_SIZE {
                    self.len = self.len.max(u16::from(battle.id).saturating_add(1));
                    self.entries.insert(battle.id, battle);
                }
                if shown {
                    BattleChange::List
                } else {
                    BattleChange::None
                }
            }
            BattleUpdate::Clear => {
                self.empty();
                BattleChange::List
            }
            BattleUpdate::Finalize => BattleChange::List,
            BattleUpdate::Remove(id) => {
                self.entries.remove(&id);
                BattleChange::List
            }
            BattleUpdate::RegisterError(code) => {
                self.answered(Request::Registration);
                BattleChange::Refused(code)
            }
            BattleUpdate::Registered => {
                self.answered(Request::Registration);
                self.registered = true;
                BattleChange::Registered
            }
            BattleUpdate::Unregistered => {
                self.empty();
                self.answered(Request::Registration);
                self.registered = false;
                BattleChange::Unregistered
            }
            BattleUpdate::SelectAnswered => {
                self.answered(Request::Pick);
                BattleChange::None
            }
            BattleUpdate::Redirect(on) => {
                self.answered(Request::Pick);
                let ended = self.redirecting && !on;
                self.redirecting = on;
                if ended && self.registered {
                    BattleChange::Reopened
                } else {
                    BattleChange::None
                }
            }
            BattleUpdate::Assigned => {
                self.in_flight = None;
                BattleChange::None
            }
        }
    }

    /// A map load or a lost connection: everything forgotten.
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Asks to register (`152`); `Ok` marks the request as in flight.
    ///
    /// # Errors
    /// The party error to show, with nothing to send.
    pub fn register(&mut self, leader: bool) -> Gate {
        self.gate(leader, !self.registered)?;
        self.in_flight = Some(Request::Registration);
        Ok(())
    }

    /// Asks to withdraw (`153`); `Ok` marks the request as in flight.
    ///
    /// # Errors
    /// The party error to show, with nothing to send.
    pub fn unregister(&mut self, leader: bool) -> Gate {
        self.gate(leader, self.registered)?;
        self.in_flight = Some(Request::Registration);
        Ok(())
    }

    /// [`Self::unregister`], also while another request has no answer.
    /// **OURS**: the client waits for the answer; without one the party would
    /// stay registered until a map load.
    ///
    /// # Errors
    /// The party error to show, with nothing to send.
    pub fn withdraw(&mut self, leader: bool) -> Gate {
        if self.registered && leader {
            self.in_flight = None;
        }
        self.unregister(leader)
    }

    /// Asks for the battle at `id` (`164`); `Ok` marks the request as in
    /// flight.
    ///
    /// # Errors
    /// The party error to show, with nothing to send.
    pub fn select(&mut self, leader: bool, id: u8) -> Gate {
        let open =
            id != 0 && self.entries.contains_key(&id) && self.registered && !self.redirecting;
        let gate = self.gate(leader, open);
        // A refusal forgets a pick in flight too.
        self.answered(Request::Pick);
        if gate.is_ok() {
            self.in_flight = Some(Request::Pick);
        }
        gate
    }

    /// The sends' common refusals, in order.
    const fn gate(&self, leader: bool, state: bool) -> Gate {
        if self.in_flight.is_some() {
            Err(ERROR_PENDING)
        } else if !state {
            Err(ERROR_STATE)
        } else if !leader {
            Err(ERROR_NOT_LEADER)
        } else {
            Ok(())
        }
    }

    /// `request` no longer waits.
    fn answered(&mut self, request: Request) {
        if self.in_flight == Some(request) {
            self.in_flight = None;
        }
    }

    /// The list emptied.
    fn empty(&mut self) {
        self.entries.clear();
        self.len = 0;
    }
}

#[cfg(test)]
mod tests;
