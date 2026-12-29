//! The account preference upload on this link: `CtoA 33` then `CtoA 32`
//! chunks, one write, answered by `AtoC 3`.
//! The blob is built by `crate::options::save`; this module only gates,
//! dedups and frames it, as the client does:
//!
//! - **Logged in only**: after the login transaction completed, on a live
//!   link.
//! - **Dedup**: a blob equal to the newest of the `AtoC 22` received and the
//!   last upload sends nothing — the client keeps both in one buffer.
//! - **At most `0x800` bytes** (the client's limit).
//!
//! In-range values only, enforced by the builder; the mock link is the
//! only one this module drives.

use eden_account::msg::ctoa::{AUTH_DATA_CHUNK, AccountSetAuthDataChunk, CtoA};

use super::{Directive, Session, SessionError, SessionState};
use crate::options::save::MAX_BLOB;

/// What [`Session::save_account_prefs`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrefsUpload {
    /// The blob equals the newest one on both ends: nothing sent.
    Unchanged,
    /// `CtoA 33` + `CtoA 32` × `chunks` went out on transaction `trans`.
    Sent {
        /// The upload's transaction.
        trans: u32,
        /// How many `CtoA 32`s.
        chunks: usize,
    },
}

impl Session {
    /// Whether the account login completed and the link is still up.
    #[must_use]
    pub fn logged_in(&self) -> bool {
        self.pregame.is_some()
            && self.ciphers.is_some()
            && !matches!(
                self.state,
                SessionState::LinkClosing | SessionState::Stopped
            )
    }

    /// The account blob an upload builds on and dedups against: the last
    /// one uploaded, else the login's `AtoC 22`.
    #[must_use]
    pub fn account_prefs_base(&self) -> Option<&[u8]> {
        self.prefs_last.as_deref()
    }

    /// The net error of the last upload's `AtoC 3`, once it arrived;
    /// taken once.
    pub const fn take_prefs_reply(&mut self) -> Option<u32> {
        self.prefs_reply.take()
    }

    /// Uploads `blob` as the account's preferences: `CtoA 33 {trans,
    /// total}` and `CtoA 32 {trans, chunk}` per 512 bytes (a zero-byte blob
    /// still sends one empty chunk), in one write.
    ///
    /// # Errors
    ///
    /// [`SessionError::OutOfOrder`] when not logged in (the caller keeps the
    /// change dirty, as the client keeps its dirty bit);
    /// [`SessionError::PrefsTooLong`] past `0x800` bytes.
    pub fn save_account_prefs(
        &mut self,
        blob: &[u8],
    ) -> Result<(PrefsUpload, Vec<Directive>), SessionError> {
        Self::admit(self.logged_in(), "an account prefs upload")?;
        if blob.len() > MAX_BLOB {
            return Err(SessionError::PrefsTooLong { len: blob.len() });
        }
        if self.prefs_last.as_deref() == Some(blob) {
            return Ok((PrefsUpload::Unchanged, Vec::new()));
        }
        let trans = self.next_trans;
        let total = u32::try_from(blob.len()).unwrap_or(u32::MAX);
        let mut messages = vec![CtoA::AccountSetAuthDataBegin { trans, total }];
        let mut chunks = blob.chunks(AUTH_DATA_CHUNK).peekable();
        if chunks.peek().is_none() {
            messages.push(CtoA::AccountSetAuthDataChunk(AccountSetAuthDataChunk {
                trans,
                chunk: &[],
            }));
        }
        for chunk in chunks {
            messages.push(CtoA::AccountSetAuthDataChunk(AccountSetAuthDataChunk {
                trans,
                chunk,
            }));
        }
        let count = messages.len().saturating_sub(1);
        let flush = self.flush(&messages)?;
        self.next_trans = Self::after(self.next_trans);
        self.prefs_trans = Some(trans);
        self.prefs_last = Some(blob.to_vec());
        Ok((
            PrefsUpload::Sent {
                trans,
                chunks: count,
            },
            vec![flush],
        ))
    }

    /// `AtoC 3` on the upload's transaction: kept for
    /// [`Self::take_prefs_reply`]. `true` when it was the upload's.
    pub(super) fn on_prefs_complete(&mut self, trans: u32, error: u32) -> bool {
        if self.prefs_trans.take_if(|t| *t == trans).is_some() {
            self.prefs_reply = Some(error);
            true
        } else {
            false
        }
    }
}
