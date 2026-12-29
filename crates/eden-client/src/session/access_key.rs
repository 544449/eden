//! The account-create screen's key check, `CtoA 28
//! AccessKeyGetType`, on an auth link opened without an account login.
//!
//! The client copies the key (at most 26 units) into a transaction, which opens
//! the auth link when none is up and sends `(trans, key)`. The answer is `AtoC
//! 21 AccessKeyType` on the request's transaction for a known key, or `AtoC 3
//! {trans, net error}` (102 for a malformed one).
//!
//! Here: [`Session::begin_access_key_check`] opens the link as a login does
//! (edges 7-11), and the first `AtoC 1` releases `CtoA 28` where a login's
//! `CtoA 56` would go (`retail::on_register`). Assumed: the client's connect
//! for a transaction without a login is this same link. The key is account
//! data: never logged.
//!
//! **Edit Account's Add Key** sends both on the *logged-in* link at
//! character select: [`Session::check_key`] sends `CtoA 28` at once, its
//! answer as above, and [`Session::add_key`] sends `CtoA 30 AccountAddCdKey
//! {trans, force, key}` (`force` 1 only after the player confirmed the overlap
//! box), answered by `AtoC 6` (added) or `AtoC 3 {trans, net error}`. One send
//! per call; the machine's state does not move. A key is spent for good: never
//! sent by a test except to the mock.

use std::fmt;

use eden_account::msg::CtoA;
use eden_account::msg::atoc::AccessKeyType;
use eden_account::msg::ctoa::{AccessKey, AccessKeyGetType, AccountAddCdKey};

use super::{Directive, NET_SUCCESS, Session, SessionError, SessionState};

/// The key check's state on a [`Session`].
#[derive(Default)]
pub(super) struct AccessKeyCheck {
    /// The key, until `CtoA 28` takes it.
    key: Option<String>,
    /// `CtoA 28`'s transaction.
    trans: Option<u32>,
    /// The answer, until taken.
    outcome: Option<AccessKeyOutcome>,
    /// The check runs on the logged-in link (Edit Account): its answer
    /// leaves the machine's state alone.
    logged_in: bool,
    /// `CtoA 30`'s transaction.
    add_trans: Option<u32>,
    /// Its answer, until taken.
    add_outcome: Option<AddKeyOutcome>,
}

/// `CtoA 30`'s answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AddKeyOutcome {
    /// `AtoC 6`, or `AtoC 3` with success: the key is on the account.
    Added,
    /// `AtoC 3` with this net error (`0x68`: it overlaps owned content).
    Refused {
        /// The net error.
        error: u32,
    },
    /// The link went while the add was out: whether the key was added is
    /// not known (the flow's, `FlowUpdate::KeyAdded`).
    Unknown,
}

impl fmt::Debug for AccessKeyCheck {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AccessKeyCheck")
            .field("key", &self.key.as_ref().map(String::len))
            .field("trans", &self.trans)
            .field("outcome", &self.outcome)
            .field("logged_in", &self.logged_in)
            .field("add_trans", &self.add_trans)
            .field("add_outcome", &self.add_outcome)
            .finish()
    }
}

/// The key check's answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccessKeyOutcome {
    /// `AtoC 21 AccessKeyType`: the key is known (the account-create
    /// screen's takes the next page).
    Known(AccessKeyType),
    /// `AtoC 3` with this net error (102: a malformed key).
    Refused {
        /// The net error.
        error: u32,
    },
}

impl Session {
    /// Opens the auth link to check `key`: edge 7's [`Directive::Connect`];
    /// the first `AtoC 1` then sends `CtoA 28`
    /// ([`Self::take_access_key_outcome`] reports the answer).
    ///
    /// # Errors
    ///
    /// [`SessionError::OutOfOrder`] unless the machine is fresh
    /// ([`SessionState::PortalSignIn`]).
    pub fn begin_access_key_check(&mut self, key: &str) -> Result<Vec<Directive>, SessionError> {
        Self::admit(
            self.state == SessionState::PortalSignIn,
            "an access key check",
        )?;
        self.access_key.key = Some(key.to_owned());
        self.state = SessionState::LinkConnecting;
        Ok(vec![Directive::Connect])
    }

    /// Edit Account's key check on the logged-in link: `CtoA 28` now
    /// (the answer through [`Self::take_access_key_outcome`]).
    ///
    /// # Errors
    ///
    /// [`SessionError::OutOfOrder`] off character select (not logged in,
    /// or in a game); the encode's error.
    pub fn check_key(&mut self, key: &str) -> Result<Vec<Directive>, SessionError> {
        self.logged_in_key_op("a key check")?;
        let trans = self.next_trans;
        let flush = self.flush(&[CtoA::AccessKeyGetType(AccessKeyGetType {
            trans,
            key: AccessKey(key),
        })])?;
        self.next_trans = Self::after(self.next_trans);
        self.access_key.trans = Some(trans);
        self.access_key.logged_in = true;
        Ok(vec![flush])
    }

    /// Edit Account's Add Key: `CtoA 30 {trans, force, key}` now (the answer
    /// through [`Self::take_add_key_outcome`]). `force`: the player said
    /// yes to the overlap box.
    ///
    /// # Errors
    ///
    /// As [`Self::check_key`], and while an add is out.
    pub fn add_key(&mut self, key: &str, force: bool) -> Result<Vec<Directive>, SessionError> {
        self.logged_in_key_op("an add key")?;
        // One add at a time: a second would orphan the first's answer.
        Self::admit(
            self.access_key.add_trans.is_none(),
            "an add key while one is out",
        )?;
        let trans = self.next_trans;
        let flush = self.flush(&[CtoA::AccountAddCdKey(AccountAddCdKey {
            trans,
            unnamed_08: u32::from(force),
            key: AccessKey(key),
        })])?;
        self.next_trans = Self::after(self.next_trans);
        self.access_key.add_trans = Some(trans);
        Ok(vec![flush])
    }

    /// The logged-in key sends' precondition: an encrypted link at character
    /// select.
    fn logged_in_key_op(&self, what: &'static str) -> Result<(), SessionError> {
        Self::admit(
            self.ciphers.is_some() && self.state == SessionState::Pregame,
            what,
        )?;
        Ok(())
    }

    /// Whether an add is out (sent, no answer yet).
    #[must_use]
    pub const fn add_key_out(&self) -> bool {
        self.access_key.add_trans.is_some()
    }

    /// `CtoA 30`'s answer, once it arrived; taken once.
    pub const fn take_add_key_outcome(&mut self) -> Option<AddKeyOutcome> {
        self.access_key.add_outcome.take()
    }

    /// `AtoC 6` for the pending add: the key is on the account. `false` for
    /// any other transaction.
    pub(super) fn on_key_added(&mut self, trans: u32) -> bool {
        if self.access_key.add_trans != Some(trans) {
            return false;
        }
        self.access_key.add_trans = None;
        self.access_key.add_outcome = Some(AddKeyOutcome::Added);
        true
    }

    /// `AtoC 3` for the pending add: success (when `AtoC 6` did not come
    /// first) or the refusal. `false` for any other transaction.
    fn on_add_key_complete(&mut self, trans: u32, error: u32) -> bool {
        if self.access_key.add_trans != Some(trans) {
            return false;
        }
        self.access_key.add_trans = None;
        self.access_key.add_outcome = Some(if error == NET_SUCCESS {
            AddKeyOutcome::Added
        } else {
            AddKeyOutcome::Refused { error }
        });
        true
    }

    /// The key check's answer, once it arrived; `None` before and after it
    /// was taken.
    pub const fn take_access_key_outcome(&mut self) -> Option<AccessKeyOutcome> {
        self.access_key.outcome.take()
    }

    /// `CtoA 28`, plaintext, when a key check is pending: it takes the next
    /// transaction.
    pub(super) fn access_key_message(&mut self) -> Result<Option<Vec<u8>>, SessionError> {
        let Some(key) = self.access_key.key.take() else {
            return Ok(None);
        };
        let trans = self.next_trans;
        self.next_trans = Self::after(self.next_trans);
        self.access_key.trans = Some(trans);
        let msg = CtoA::AccessKeyGetType(AccessKeyGetType {
            trans,
            key: AccessKey(&key),
        });
        self.encoded(&msg).map(Some)
    }

    /// `AtoC 21` for the pending check: the key is known. `false` for any
    /// other transaction.
    pub(super) fn on_access_key_type(&mut self, answer: &AccessKeyType) -> bool {
        if self.access_key.trans != Some(answer.trans) {
            return false;
        }
        self.access_key.trans = None;
        self.access_key.outcome = Some(AccessKeyOutcome::Known(*answer));
        if !std::mem::take(&mut self.access_key.logged_in) {
            self.state = SessionState::AccessKeyChecked;
        }
        true
    }

    /// `AtoC 3` for the pending check: a refusal ends it; success without an
    /// `AtoC 21` is dropped. `false` for any other transaction.
    pub(super) fn on_access_key_complete(&mut self, trans: u32, error: u32) -> bool {
        if self.on_add_key_complete(trans, error) {
            return true;
        }
        if self.access_key.trans != Some(trans) {
            return false;
        }
        self.access_key.trans = None;
        if error != NET_SUCCESS {
            self.access_key.outcome = Some(AccessKeyOutcome::Refused { error });
        }
        if !std::mem::take(&mut self.access_key.logged_in) {
            self.state = SessionState::AccessKeyChecked;
        }
        true
    }
}
