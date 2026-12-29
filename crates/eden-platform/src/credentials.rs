//! Eden's saved sign-in: one credential in the operating system's own store.
//!
//! Eden-original; no reference-project provenance.
//!
//! The store keeps ONE entry, Eden's own ([`TARGET`]): the account as typed
//! and the password. Eden's choice: it never reads, writes or deletes the game
//! client's entry, so the two programs cannot overwrite each other's.
//!
//! A backend says whether this platform has storage at all
//! ([`CredentialStore::has_storage`]); where it has none the login screen
//! builds no "remember password" box. Every call, that question included,
//! may block (a keyring that asks the user to unlock it), so callers run them
//! on one worker thread, in order, and take the answers later; a read
//! waiting on the user can be called off ([`CredentialStore::canceller`]).
//!
//! - Windows: Credential Manager, a generic credential persisted for this
//!   user on this machine; the password is its blob as UTF-16 without a
//!   terminator, and a read accepts only a non-empty, even-sized blob.
//! - Linux: one item in the desktop keyring through the freedesktop Secret
//!   Service, found by Eden's own attributes; no keyring service on the
//!   session bus is no storage.
//! - Android: the account and password sealed by an AES-GCM key kept in the
//!   Android Keystore, in one file in the app's no-backup folder.
//! - Other platforms: no storage yet ([`NoStorage`]).
//!
//! Passwords cross this module as [`Password`] only, and no type here prints
//! one: `Debug` is redacted, and buffers made for the OS are zeroed after use.

use std::sync::{Arc, Condvar, Mutex, PoisonError};

use eden_core::Password;

#[cfg(target_os = "android")]
mod android;
#[cfg(any(target_os = "android", test))]
mod sealed_file;
#[cfg(any(target_os = "linux", test))]
mod secret_item;
#[cfg(target_os = "linux")]
mod secret_service;
#[cfg(windows)]
mod windows;

/// Eden's own entry's name in the OS store.
pub const TARGET: &str = "Eden";

/// What the store holds: the account as typed and its password.
pub struct StoredCredential {
    /// The account (an e-mail address; content: never logged).
    pub account: String,
    /// The password.
    pub password: Password,
}

impl std::fmt::Debug for StoredCredential {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("StoredCredential { .. }")
    }
}

/// Why a store call did not do what was asked.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum CredentialError {
    /// This platform keeps no credentials.
    #[error("this platform keeps no saved credentials")]
    NoStorage,
    /// The user dismissed the store's prompt, or the call was called off.
    #[error("the credential store's prompt was dismissed")]
    Cancelled,
    /// The store refused; the reason carries no account and no password.
    #[error("the credential store refused: {0}")]
    Refused(String),
}

/// Calls off a store call that waits on the user (a keyring's unlock
/// prompt): the waiting call then answers [`CredentialError::Cancelled`].
/// Taken before the store moves to its worker; safe from any thread.
#[derive(Clone)]
pub struct Cancel(Arc<dyn Fn() + Send + Sync>);

impl Cancel {
    /// A canceller that runs `call_off`.
    pub fn new(call_off: impl Fn() + Send + Sync + 'static) -> Self {
        Self(Arc::new(call_off))
    }

    /// Calls off the waiting call, if there is one.
    pub fn cancel(&self) {
        (self.0)();
    }
}

impl std::fmt::Debug for Cancel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Cancel")
    }
}

/// A place a sign-in is kept between runs.
pub trait CredentialStore: Send {
    /// Whether this platform can keep a credential at all: a locked store is
    /// storage, an absent service is not. Asked once, on the worker (it may
    /// ask the OS); callers treat "not yet answered" as no storage.
    fn has_storage(&self) -> bool;

    /// What calls off a read waiting on the user; `None` where no call waits.
    fn canceller(&self) -> Option<Cancel> {
        None
    }

    /// The kept credential, if there is one. An entry that does not decode
    /// is nothing kept, and the backend deletes it (best effort).
    ///
    /// # Errors
    ///
    /// [`CredentialError`] when the store cannot be read;
    /// [`CredentialError::Cancelled`] when its prompt was dismissed.
    fn read(&mut self) -> Result<Option<StoredCredential>, CredentialError>;

    /// Keeps `account` and `password`, replacing what was kept.
    ///
    /// # Errors
    ///
    /// [`CredentialError`] when the store refuses the write.
    fn write(&mut self, account: &str, password: &Password) -> Result<(), CredentialError>;

    /// Forgets the kept credential; nothing kept is not an error.
    ///
    /// # Errors
    ///
    /// [`CredentialError`] when the store refuses the delete.
    fn delete(&mut self) -> Result<(), CredentialError>;
}

/// A platform with no credential storage.
#[derive(Debug, Default, Clone, Copy)]
pub struct NoStorage;

impl CredentialStore for NoStorage {
    fn has_storage(&self) -> bool {
        false
    }

    fn read(&mut self) -> Result<Option<StoredCredential>, CredentialError> {
        Ok(None)
    }

    fn write(&mut self, _account: &str, _password: &Password) -> Result<(), CredentialError> {
        Err(CredentialError::NoStorage)
    }

    fn delete(&mut self) -> Result<(), CredentialError> {
        Ok(())
    }
}

/// This platform's store under Eden's own [`TARGET`].
#[must_use]
pub fn system_store() -> Box<dyn CredentialStore> {
    #[cfg(windows)]
    {
        Box::new(windows::WindowsStore::new(TARGET))
    }
    #[cfg(target_os = "linux")]
    {
        Box::new(secret_service::SecretServiceStore::new(TARGET))
    }
    #[cfg(target_os = "android")]
    {
        Box::new(android::AndroidStore::new(TARGET))
    }
    #[cfg(not(any(windows, target_os = "linux", target_os = "android")))]
    {
        Box::new(NoStorage)
    }
}

/// Whether [`MemoryStore`]'s reads wait, as on a keyring's unlock prompt.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Hold {
    /// Reads answer at once.
    #[default]
    Open,
    /// Reads wait for a release or a cancel.
    Held,
    /// The waiting read answers `Cancelled`.
    CalledOff,
}

/// A store in memory, with storage, for the tests of the code above it. Its
/// clones share one entry, so a test keeps one to look into. Its reads can
/// be held, as a prompt holds them ([`Self::hold_reads`]).
#[derive(Clone, Default)]
pub struct MemoryStore {
    entry: Arc<Mutex<Option<(String, String)>>>,
    hold: Arc<(Mutex<Hold>, Condvar)>,
}

impl std::fmt::Debug for MemoryStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("MemoryStore { .. }")
    }
}

impl MemoryStore {
    fn lock(&self) -> std::sync::MutexGuard<'_, Option<(String, String)>> {
        self.entry.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn set_hold(&self, hold: Hold) {
        let (state, wake) = &*self.hold;
        *state.lock().unwrap_or_else(PoisonError::into_inner) = hold;
        wake.notify_all();
    }

    /// Reads wait from now on, until [`Self::release_reads`] or a cancel.
    pub fn hold_reads(&self) {
        self.set_hold(Hold::Held);
    }

    /// Reads answer again; a waiting one answers.
    pub fn release_reads(&self) {
        self.set_hold(Hold::Open);
    }

    /// Whether reads are held (a cancel ends the hold).
    #[must_use]
    pub fn reads_held(&self) -> bool {
        *self.hold.0.lock().unwrap_or_else(PoisonError::into_inner) == Hold::Held
    }

    /// Waits while reads are held; `true` when the wait was called off.
    fn wait_for_release(&self) -> bool {
        let (state, wake) = &*self.hold;
        let mut hold = state.lock().unwrap_or_else(PoisonError::into_inner);
        while *hold == Hold::Held {
            hold = wake.wait(hold).unwrap_or_else(PoisonError::into_inner);
        }
        let called_off = *hold == Hold::CalledOff;
        *hold = Hold::Open;
        called_off
    }

    /// Keeps `account` and `password`, as a write would.
    pub fn put(&self, account: &str, password: &str) {
        *self.lock() = Some((account.to_owned(), password.to_owned()));
    }

    /// The kept account, if any.
    #[must_use]
    pub fn account(&self) -> Option<String> {
        self.lock().as_ref().map(|(a, _)| a.clone())
    }

    /// Whether the kept password is `password` (compared, never returned).
    #[must_use]
    pub fn password_is(&self, password: &str) -> bool {
        self.lock().as_ref().is_some_and(|(_, p)| p == password)
    }
}

impl CredentialStore for MemoryStore {
    fn has_storage(&self) -> bool {
        true
    }

    fn canceller(&self) -> Option<Cancel> {
        let hold = Arc::clone(&self.hold);
        Some(Cancel::new(move || {
            let (state, wake) = &*hold;
            let mut state = state.lock().unwrap_or_else(PoisonError::into_inner);
            if *state == Hold::Held {
                *state = Hold::CalledOff;
                wake.notify_all();
            }
        }))
    }

    fn read(&mut self) -> Result<Option<StoredCredential>, CredentialError> {
        if self.wait_for_release() {
            return Err(CredentialError::Cancelled);
        }
        Ok(self
            .lock()
            .as_ref()
            .map(|(account, password)| StoredCredential {
                account: account.clone(),
                password: Password::new(password.clone()),
            }))
    }

    fn write(&mut self, account: &str, password: &Password) -> Result<(), CredentialError> {
        let text = password
            .opaque_on_wire()
            .as_str_on_wire()
            .map_err(|_| CredentialError::Refused("not UTF-8".to_owned()))?;
        self.put(account, text);
        Ok(())
    }

    fn delete(&mut self) -> Result<(), CredentialError> {
        *self.lock() = None;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{CredentialError, CredentialStore, MemoryStore, NoStorage, StoredCredential};
    use eden_core::Password;

    #[test]
    fn the_memory_store_keeps_one_entry_and_forgets_it() {
        let mut store = MemoryStore::default();
        let view = store.clone();
        assert!(store.read().is_ok_and(|c| c.is_none()));
        store
            .write("a@example.invalid", &Password::new("pw".to_owned()))
            .expect("kept");
        assert_eq!(view.account().as_deref(), Some("a@example.invalid"));
        assert!(view.password_is("pw"));
        store.delete().expect("forgotten");
        assert_eq!(view.account(), None);
    }

    #[test]
    fn a_held_read_waits_until_called_off() {
        let store = MemoryStore::default();
        store.put("a@example.invalid", "pw");
        store.hold_reads();
        let cancel = store.canceller().expect("a memory read can be called off");
        let mut reader = store.clone();
        let read = std::thread::spawn(move || reader.read());
        cancel.cancel();
        let answer = read.join().expect("the reader ends");
        assert!(matches!(answer, Err(CredentialError::Cancelled)));
        assert!(!store.reads_held());
        let mut store = store;
        assert!(
            store.read().is_ok_and(|c| c.is_some()),
            "the next read answers"
        );
    }

    #[test]
    fn no_storage_keeps_nothing_and_prints_no_secret() {
        let mut store = NoStorage;
        assert!(!store.has_storage());
        assert!(store.write("a", &Password::new("pw".to_owned())).is_err());
        let shown = format!(
            "{:?}",
            StoredCredential {
                account: "a@example.invalid".to_owned(),
                password: Password::new("secret-text".to_owned()),
            }
        );
        assert!(
            !shown.contains("secret-text") && !shown.contains("example"),
            "{shown}"
        );
    }
}
