//! The saved password: the OS store (`eden_platform::credentials`) driven
//! off the frame thread.
//!
//! A store call may block (a keyring that asks the user to unlock it), so
//! one worker thread owns the store and runs its calls in order: first the
//! question whether there is storage at all, then each read, write and delete
//! the frame sends. The frame takes the answers on later frames (the client's
//! store calls answer through posted events the same way), and can call off
//! a read that waits on the user.
//!
//! What it keeps between Log In and the sign-in's end is the typed account
//! and password, only while flag `SavePassword` asked for them; a failed
//! sign-in drops them, a completed one hands them to the store.

use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};

use eden_core::Password;
use eden_platform::credentials::{Cancel, CredentialError, CredentialStore, StoredCredential};

/// One request to the worker.
enum Request {
    /// A read, by its number.
    Read(u64),
    Write(String, Password),
    Delete,
}

/// One answer from the worker.
enum Answer {
    /// Whether this platform keeps credentials.
    Storage(bool),
    /// The read numbered so.
    Read(u64, Option<StoredCredential>),
}

/// What [`CredentialHost::poll`] hands the frame.
pub(super) enum Polled {
    /// The storage question answered.
    Storage(bool),
    /// The current read answered (`None`: nothing kept, or not read).
    Read(Option<StoredCredential>),
}

/// The store this build talks to: the OS's; a test build's has storage and
/// starts empty (it never touches the OS).
pub(super) fn system_store() -> Box<dyn CredentialStore> {
    if cfg!(test) {
        Box::new(eden_platform::credentials::MemoryStore::default())
    } else {
        eden_platform::credentials::system_store()
    }
}

/// A copy of `password` (the sign-in takes the typed one; the store keeps
/// this one until the sign-in ends).
pub(super) fn copy_password(password: &Password) -> Option<Password> {
    let text = password.opaque_on_wire().as_str_on_wire().ok()?;
    (!text.is_empty()).then(|| Password::new(text.to_owned()))
}

/// The worker: answers the storage question, then runs each request.
fn work(store: &mut dyn CredentialStore, inbox: &Receiver<Request>, outbox: &Sender<Answer>) {
    let storage = store.has_storage();
    if outbox.send(Answer::Storage(storage)).is_err() || !storage {
        return;
    }
    for request in inbox {
        match request {
            Request::Read(number) => {
                let read = match store.read() {
                    Ok(read) => read,
                    Err(CredentialError::Cancelled) => {
                        tracing::info!("saved password: the store's prompt was dismissed");
                        None
                    }
                    Err(error) => {
                        tracing::warn!(%error, "saved password: not read");
                        None
                    }
                };
                if outbox.send(Answer::Read(number, read)).is_err() {
                    return;
                }
            }
            Request::Write(account, password) => {
                if let Err(error) = store.write(&account, &password) {
                    tracing::info!(%error, "saved password: not kept");
                }
            }
            Request::Delete => {
                if let Err(error) = store.delete() {
                    tracing::info!(%error, "saved password: not forgotten");
                }
            }
        }
    }
}

/// The worker and what the pregame keeps of the saved password.
pub(super) struct CredentialHost {
    /// The storage question's answer; `None` until the worker gives it.
    storage: Option<bool>,
    requests: Option<Sender<Request>>,
    answers: Option<Receiver<Answer>>,
    /// Calls off a read that waits on the user.
    canceller: Option<Cancel>,
    /// The number of the last read sent.
    read_number: u64,
    /// The last read is unanswered and still wanted.
    reading: bool,
    /// The saved credential, fetched, standing in for a typed password.
    pub(super) stored: Option<StoredCredential>,
    /// Log In's typed account and password, kept for the store until the
    /// sign-in completes or fails.
    typed: Option<(String, Password)>,
    /// A sign-in is running (Log In pressed, no end seen yet).
    signing_in: bool,
}

impl std::fmt::Debug for CredentialHost {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CredentialHost")
            .field("storage", &self.storage)
            .field("reading", &self.reading)
            .field("stored", &self.stored.is_some())
            .field("typed", &self.typed.is_some())
            .finish_non_exhaustive()
    }
}

impl CredentialHost {
    /// The worker over `store`; it answers the storage question first.
    pub(super) fn new(mut store: Box<dyn CredentialStore>) -> Self {
        let canceller = store.canceller();
        let (requests, inbox) = channel::<Request>();
        let (outbox, answers) = channel();
        let spawned = std::thread::Builder::new()
            .name("credentials".to_owned())
            .spawn(move || work(store.as_mut(), &inbox, &outbox));
        let mut host = Self {
            storage: None,
            requests: None,
            answers: None,
            canceller,
            read_number: 0,
            reading: false,
            stored: None,
            typed: None,
            signing_in: false,
        };
        match spawned {
            Ok(_) => {
                host.requests = Some(requests);
                host.answers = Some(answers);
            }
            Err(error) => {
                tracing::info!(%error, "saved password: no worker; nothing is kept");
                host.storage = Some(false);
            }
        }
        host
    }

    /// The storage question's answer; `None` while the worker has not given
    /// it (no storage until then).
    pub(super) const fn storage(&self) -> Option<bool> {
        self.storage
    }

    fn send(&self, request: Request) -> bool {
        self.requests
            .as_ref()
            .is_some_and(|r| r.send(request).is_ok())
    }

    /// Fetches the saved credential; its answer comes to [`Self::poll`].
    pub(super) fn request_read(&mut self) {
        self.stored = None;
        self.read_number = self.read_number.wrapping_add(1);
        self.reading = self.send(Request::Read(self.read_number));
    }

    /// Whether a read is still unanswered and wanted (tests).
    #[cfg(test)]
    pub(super) const fn reading(&self) -> bool {
        self.reading
    }

    /// The read is no longer wanted: a prompt it waits on is dismissed, and
    /// its answer, when it comes, is dropped.
    pub(super) fn cancel_read(&mut self) {
        if std::mem::take(&mut self.reading)
            && let Some(cancel) = self.canceller.as_ref()
        {
            cancel.cancel();
        }
    }

    /// The next answer for the frame, if one has come.
    pub(super) fn poll(&mut self) -> Option<Polled> {
        loop {
            let answer = match self.answers.as_ref()?.try_recv() {
                Ok(answer) => answer,
                Err(TryRecvError::Empty) => return None,
                Err(TryRecvError::Disconnected) => {
                    self.answers = None;
                    if self.storage.is_none() {
                        self.storage = Some(false);
                        return Some(Polled::Storage(false));
                    }
                    return std::mem::take(&mut self.reading).then_some(Polled::Read(None));
                }
            };
            match answer {
                Answer::Storage(storage) => {
                    self.storage = Some(storage);
                    return Some(Polled::Storage(storage));
                }
                Answer::Read(number, read) if self.reading && number == self.read_number => {
                    self.reading = false;
                    return Some(Polled::Read(read));
                }
                // An answer nobody waits for any more.
                Answer::Read(..) => {}
            }
        }
    }

    /// Log In pressed: a sign-in runs; `typed` is what the store keeps if it
    /// completes (`None`: the saved password stood in, or nothing is kept).
    pub(super) fn signing_in(&mut self, typed: Option<(String, Password)>) {
        self.typed = typed;
        self.signing_in = true;
    }

    /// The sign-in failed: nothing is kept and nothing is forgotten.
    pub(super) fn sign_in_failed(&mut self) {
        self.typed = None;
        self.signing_in = false;
    }

    /// The sign-in completed: with `save`, the typed pair is kept (a sign-in
    /// on the saved password keeps nothing new); without, Eden's entry goes.
    /// Sent with the storage question unanswered too: the worker answers it
    /// first, and drops what follows when there is no storage.
    pub(super) fn signed_in(&mut self, save: bool) {
        if !std::mem::take(&mut self.signing_in) {
            return;
        }
        let typed = self.typed.take();
        if self.storage == Some(false) {
            return;
        }
        if !save {
            self.send(Request::Delete);
        } else if let Some((account, password)) = typed {
            self.send(Request::Write(account, password));
        }
    }
}
