//! What retail sends on its own, and when:
//!
//! - **The `AtoC 1` gate.** The registration response on a connection's first `AtoC 1` pings at
//!   once, arms the 120 s timer, sends `CtoA 35 {MOTD crc}`, and the transaction then sends the
//!   waiting `CtoA 56` in the same queue flush: `{0, 35, 56}` in one write (the single write is
//!   assumed).
//! - **The automatic pregame sends.** `CtoA 14 {1}` after a successful
//!   login; `CtoA 53` on every character-select build when the home territory
//!   is at most 3, compared unsigned, each on the next transaction id — which
//!   is what keeps Eden's later ids equal to retail's.
//! - **One write per step.** Every ciphertext one step produces is one
//!   `Directive::Send`; RC4 is a stream, so enciphering the concatenation is
//!   retail's concatenate-then-encipher.
//!
//! Play's own order (`14` before `41`) is `play.rs`'s.

use eden_account::msg::CtoA;

use super::{Directive, Session, SessionError, SessionState};
use crate::pregame::PregameCharacters;

/// `CtoA 14`'s player status "online" (`ctoa::SetPlayerStatus`).
pub(super) const PLAYER_STATUS_ONLINE: u32 = 1;

impl Session {
    /// Starts this session's transaction ids at `first` (`0` → `1`).
    ///
    /// The transaction id: retail's id is one process-global counter,
    /// with no per-connection reset — so a second sign-in in one process
    /// continues where the first stopped, and the driver carries the counter
    /// across sessions ([`Self::next_transaction`]).
    #[must_use]
    pub const fn with_first_transaction(mut self, first: u32) -> Self {
        self.next_trans = if first == 0 { 1 } else { first };
        self
    }

    /// The id the next transaction will take.
    #[must_use]
    pub const fn next_transaction(&self) -> u32 {
        self.next_trans
    }

    /// The id after `trans`: the wrap **skips 0**, the reserved sentinel
    /// (the counter's rule).
    pub(super) const fn after(trans: u32) -> u32 {
        match trans.wrapping_add(1) {
            0 => 1,
            next => next,
        }
    }

    /// The driver's OS millisecond time at its latest read: the ping that goes out
    /// with the login (the `AtoC 1` gate) carries it. Call before feeding received bytes.
    pub const fn set_os_time(&mut self, os_time_ms: u32) {
        self.os_time_ms = os_time_ms;
    }

    /// The character-select screen was built: `CtoA 53` on the next
    /// transaction when the home territory is at most 3. Call it on
    /// every build, as the client's frame does.
    ///
    /// # Errors
    ///
    /// [`SessionError::OutOfOrder`] outside [`SessionState::Pregame`].
    pub fn char_select_built(&mut self) -> Result<Vec<Directive>, SessionError> {
        Self::admit(
            self.state == SessionState::Pregame,
            "a character-select build",
        )?;
        let territory = self
            .pregame
            .as_ref()
            .map_or(0, PregameCharacters::territory);
        // UNSIGNED: the client compares the home territory with 3 unsigned,
        // so a territory of -1 sends nothing.
        if territory > 3 {
            return Ok(Vec::new());
        }
        let trans = self.next_trans;
        let flush = self.flush(&[CtoA::ShopGetPromotionBits { trans }])?;
        self.next_trans = Self::after(self.next_trans);
        self.promo_trans = Some(trans);
        Ok(vec![flush])
    }

    /// The `AtoC 1` gate: the connection's first `AtoC 1` releases the login.
    pub(super) fn on_register(&mut self) -> Result<Vec<Directive>, SessionError> {
        if self.registered || self.state != SessionState::LinkEncrypted {
            self.dropped = self.dropped.saturating_add(1);
            return Ok(Vec::new());
        }
        self.registered = true;
        let mut plain = self.plaintext(&[
            CtoA::Ping {
                timestamp: self.os_time_ms | 1,
            },
            CtoA::MotdCrc {
                crc32: self.config.motd_crc,
            },
        ])?;
        // A key check's link sends `CtoA 28` instead
        // of the login (`access_key`).
        if let Some(check) = self.access_key_message()? {
            plain.extend(check);
            self.state = SessionState::AccessKeyCheckSent;
            return Ok(vec![self.encrypted(plain), Directive::ArmHeartbeat]);
        }
        // `CtoA 56` takes the next transaction (`login_message`).
        plain.extend(self.login_message()?);
        self.state = SessionState::AccountLoginSent;
        Ok(vec![self.encrypted(plain), Directive::ArmHeartbeat])
    }

    /// The login succeeded; `CtoA 14 {1}`.
    pub(super) fn after_login(&mut self) -> Result<Vec<Directive>, SessionError> {
        Ok(vec![self.flush(&[CtoA::SetPlayerStatus {
            status: PLAYER_STATUS_ONLINE,
        }])?])
    }

    /// Encodes `msgs` back to back, plaintext.
    pub(super) fn plaintext(&self, msgs: &[CtoA<'_>]) -> Result<Vec<u8>, SessionError> {
        let mut out = Vec::new();
        for msg in msgs {
            out.extend(self.encoded(msg)?);
        }
        Ok(out)
    }

    /// `msgs` as ONE enciphered write.
    pub(super) fn flush(&mut self, msgs: &[CtoA<'_>]) -> Result<Directive, SessionError> {
        let plain = self.plaintext(msgs)?;
        Ok(self.encrypted(plain))
    }
}
