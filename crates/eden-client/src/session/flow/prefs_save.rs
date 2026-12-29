//! The preference save on the flow: an Options change marks a location
//! dirty, and each location's [`SaveSchedule`] flushes it — the account's
//! through [`crate::options::save::build_upload`] and
//! [`Session::save_account_prefs`] (`CtoA 33`/`32`), the **current
//! character's** through [`crate::options::save::build_char_upload`] and
//! [`GameTransport::send_char_prefs`] (`CtoS 0x45`).
//! A window placed ([`Flow::save_account_windows`]) dirties the account at
//! the second volatility (30 s) and re-writes the blob's `'w'` record.
//!
//! - A change that cannot go yet (not logged in, no base blob, not in the
//!   world) stays dirty; the next change flushes at once, as in the client.
//! - **The character upload goes only to the character whose `StoC 181` is
//!   the base, and only when the model's own character is that one**
//!   (`OptionsPrefs::character`): another character's entries are never
//!   sent. The key is the link's (`GameUpdate::CharPrefs::key`, a digest of
//!   the connect handoff's `Guid`); a new game link drops the old base. Assumed: the client sends
//!   it only when in the world on this link.
//! - Every withheld value is one log line naming the pref (a value out of range
//!   or with no established range is never sent).
//! - Log Out, Character Select and the program's exit send a pending save at
//!   once, before the links close (`flush_prefs_now`); the client drops it. A
//!   lost link still drops it, and the next login clears both pending saves.
//!
//! The rules are the client's.

use super::{
    AuthTransport, Clock, Flow, FlowStage, FlowUpdate, GameTransport, PortalSignIn, PrefsBlob,
};
use crate::options::OptionsPrefs;
use crate::options::save::{self, MAX_CHAR_BLOB, SaveSchedule, Upload};
use crate::prefs::windows::WireWindow;
use crate::session::Session;
use crate::session::account_prefs::PrefsUpload;

/// The save's state on the flow.
#[derive(Debug, Default)]
pub(super) struct PrefsSave {
    account: SaveSchedule,
    character: SaveSchedule,
    /// The model as of the newest change.
    pending: Option<Box<OptionsPrefs>>,
    /// The account's window placements as of the newest move (every
    /// account window Eden holds), for the `'w'` record.
    windows: Option<Vec<WireWindow>>,
    /// The playing character's key and its newest blob (`StoC 181`, or the
    /// last upload).
    char_base: Option<(String, Vec<u8>)>,
}

impl PrefsSave {
    /// Log Out, a lost link or a new login: nothing pending, no character.
    pub(super) fn clear(&mut self) {
        *self = Self::default();
    }

    /// A game link opened (Play, a reconnect, a redirect): the last link's
    /// character blob is no base for this one until its own `StoC 181`.
    pub(super) fn game_joined(&mut self) {
        self.char_base = None;
    }
}

fn log_withheld(upload: &Upload) {
    for (pref, value, why) in &upload.withheld {
        tracing::info!(?pref, value, ?why, "options save: withheld from the server");
    }
}

impl<P, A, G, C> Flow<P, A, G, C>
where
    P: PortalSignIn,
    A: AuthTransport,
    G: GameTransport,
    C: Clock,
{
    /// An account pref changed in the Options model: [`Self::save_prefs`]
    /// for the account only.
    pub fn save_account_prefs(&mut self, prefs: OptionsPrefs) {
        self.save_prefs(prefs, true, false);
    }

    /// Prefs changed in the Options model (`prefs` as it now stands): an
    /// `account` change is due [`save::FLUSH_DELAY`] after the first one, a
    /// `character` change likewise for the current character.
    pub fn save_prefs(&mut self, prefs: OptionsPrefs, account: bool, character: bool) {
        if !(account || character) {
            return;
        }
        let now = self.clock.now();
        self.prefs_save.pending = Some(Box::new(prefs));
        if account {
            self.prefs_save.account.mark_dirty(now);
        }
        if character {
            self.prefs_save.character.mark_dirty(now);
        }
    }

    /// A window placed: `windows` is every account window Eden holds; the
    /// account save is due [`save::WINDOW_FLUSH_DELAY`] after the location's
    /// first change (never later than a pending deadline).
    pub fn save_account_windows(&mut self, windows: Vec<WireWindow>) {
        let now = self.clock.now();
        self.prefs_save.windows = Some(windows);
        self.prefs_save
            .account
            .mark_dirty_after(now, save::WINDOW_FLUSH_DELAY);
    }

    /// Whether an account save is waiting.
    #[must_use]
    pub const fn account_prefs_dirty(&self) -> bool {
        self.prefs_save.account.is_dirty()
    }

    /// Whether a character save is waiting.
    #[must_use]
    pub const fn character_prefs_dirty(&self) -> bool {
        self.prefs_save.character.is_dirty()
    }

    /// `StoC 181`: the base of the playing character's uploads, keyed by the
    /// joined character's key (the link's digest of the handoff's `Guid`);
    /// handed to the screens.
    pub(super) fn on_char_prefs(&mut self, character: String, blob: PrefsBlob) {
        self.prefs_save.char_base = Some((character.clone(), blob.0.clone()));
        self.updates
            .push_back(FlowUpdate::CharPrefs { character, blob });
    }

    /// The flush timers.
    pub(super) fn pump_prefs_save(&mut self) {
        if let Some(error) = self.session.as_mut().and_then(Session::take_prefs_reply) {
            if error == 0 {
                tracing::info!("options save: the account accepted the upload");
            } else {
                tracing::info!(error, "options save: the account refused the upload");
            }
        }
        let now = self.clock.now();
        if self.prefs_save.account.take_due(now) {
            self.flush_account_prefs();
        }
        if self.prefs_save.character.take_due(now) {
            self.flush_char_prefs();
        }
        if !self.prefs_save.account.is_dirty() {
            self.prefs_save.windows = None;
        }
        if !self.prefs_save.account.is_dirty() && !self.prefs_save.character.is_dirty() {
            self.prefs_save.pending = None;
        }
    }

    /// Log Out, Character Select and the exit: a waiting account or
    /// character save goes now, not at its timer, so a change made just
    /// before is not lost with the link. Eden's own choice (the client drops
    /// it). Nothing waiting, nothing sent.
    pub(super) fn flush_prefs_now(&mut self) {
        if self.prefs_save.account.is_dirty() {
            tracing::info!("options save: leaving; the waiting account save goes now");
            self.flush_account_prefs();
        }
        if self.prefs_save.character.is_dirty() {
            tracing::info!("options save: leaving; the waiting character save goes now");
            self.flush_char_prefs();
        }
    }

    fn flush_account_prefs(&mut self) {
        let prefs = self.prefs_save.pending.as_deref();
        let windows = self.prefs_save.windows.as_deref();
        if prefs.is_none() && windows.is_none() {
            return self.prefs_save.account.flushed();
        }
        let linked = !self.account_down;
        let Some(session) = self.session.as_mut().filter(|s| linked && s.logged_in()) else {
            tracing::info!("options save: not logged in; the change waits for the next");
            return;
        };
        let Some(base) = session.account_prefs_base() else {
            tracing::info!("options save: no account blob to build on; not sent");
            return;
        };
        let (upload, windows_sent) = match save::build_account_upload(base, prefs, windows) {
            Ok((upload, windows_sent)) => {
                if windows.is_some() && !windows_sent {
                    tracing::info!(
                        "options save: the account's window record is not as the client writes \
                         it; placements not sent"
                    );
                }
                (upload, windows_sent)
            }
            Err(error) => {
                tracing::info!(%error, "options save: not sent");
                return;
            }
        };
        log_withheld(&upload);
        let directives = match session.save_account_prefs(&upload.blob) {
            Ok((PrefsUpload::Unchanged, directives)) => directives,
            Ok((PrefsUpload::Sent { trans, chunks }, directives)) => {
                tracing::info!(
                    trans,
                    chunks,
                    bytes = upload.blob.len(),
                    prefs = upload.sent.len(),
                    windows_sent,
                    "options save: account prefs uploaded"
                );
                directives
            }
            Err(error) => {
                tracing::info!(%error, "options save: not sent");
                return;
            }
        };
        self.prefs_save.account.flushed();
        self.run_or_fail(directives);
    }

    /// The character prefs save.
    fn flush_char_prefs(&mut self) {
        let Some(prefs) = self.prefs_save.pending.as_deref() else {
            return self.prefs_save.character.flushed();
        };
        if !self.game_up || !matches!(self.stage, FlowStage::InWorld(_)) {
            tracing::info!("options save: not in the world; the character change waits");
            return;
        }
        // The base is this link's own (`game_joined` drops the last link's).
        let Some((character, base)) = self.prefs_save.char_base.as_ref() else {
            tracing::info!("options save: no character blob to build on; not sent");
            return;
        };
        if prefs.character() != Some(character.as_str()) {
            tracing::info!("options save: the change is not the playing character's; not sent");
            return;
        }
        let upload = match save::build_char_upload(base, prefs) {
            Ok(upload) => upload,
            Err(error) => {
                tracing::info!(%error, "options save: character prefs not sent");
                return;
            }
        };
        log_withheld(&upload);
        if upload.blob.len() > MAX_CHAR_BLOB {
            tracing::info!(
                bytes = upload.blob.len(),
                "options save: character blob too long"
            );
            return;
        }
        // No dedup here: the CHAR path has none.
        match self.game.send_char_prefs(&upload.blob) {
            Ok(()) => {
                tracing::info!(
                    bytes = upload.blob.len(),
                    prefs = upload.sent.len(),
                    "options save: character prefs sent"
                );
                let character = character.clone();
                self.prefs_save.char_base = Some((character, upload.blob));
                self.prefs_save.character.flushed();
            }
            Err(error) => tracing::info!(%error, "options save: character prefs not sent"),
        }
    }
}
