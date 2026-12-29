//! Linux: `org.freedesktop.Notifications.Notify` on the session bus
//! (`zbus`), which every desktop's notification daemon serves; inside a
//! distrobox the host's session bus is shared, so no libnotify tool is
//! needed. Without a bus, `notify-send` ([`super::unix::NotifySend`]) as
//! before.
//!
//! The bus is spoken from one worker thread, so a slow or missing daemon
//! never holds up the UI; a failed call is reported at the next
//! notification, as `notify-send`'s exit status is.

use std::collections::HashMap;
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::unix::NotifySend;
use super::{Capability, NotifyBackend, NotifyError};

/// The daemon's bus name, object and interface.
const DEST: &str = "org.freedesktop.Notifications";
const PATH: &str = "/org/freedesktop/Notifications";
/// The application name it reports.
const APP: &str = "Eden";
/// `expire_timeout` -1: the daemon's own default.
const DEFAULT_EXPIRY: i32 = -1;
/// How long the worker waits for the bus, and for each reply.
const BUS_WAIT: Duration = Duration::from_secs(2);

/// `Notify`'s arguments (`susssasa{sv}i`): app name, replaces id, icon,
/// summary, body, actions, hints, expiry.
type NotifyArgs<'a> = (
    &'a str,
    u32,
    &'a str,
    &'a str,
    &'a str,
    Vec<&'a str>,
    HashMap<&'a str, zbus::Variant<'a>>,
    i32,
);

/// `Notify`'s arguments for `title` over `body`: a new notification, no
/// icon, actions or hints, the daemon's expiry.
fn notify_args<'a>(title: &'a str, body: &'a str) -> NotifyArgs<'a> {
    (
        APP,
        0,
        "",
        title,
        body,
        Vec::new(),
        HashMap::new(),
        DEFAULT_EXPIRY,
    )
}

/// The session bus backend, `notify-send` behind it.
#[derive(Debug)]
pub(super) struct Desktop {
    /// The worker's queue; `None` without a session bus.
    bus: Option<Sender<(String, String)>>,
    /// A failed call, not yet reported (the error's text, no content).
    failed: Arc<Mutex<Option<String>>>,
    fallback: NotifySend,
}

impl Desktop {
    /// Connects to the session bus on a worker (waiting at most
    /// [`BUS_WAIT`]); `notify-send` from `PATH` behind it.
    pub(super) fn connect() -> Self {
        let failed = Arc::new(Mutex::new(None));
        Self {
            bus: spawn_worker(Arc::clone(&failed)),
            failed,
            fallback: NotifySend::from_path(),
        }
    }
}

/// The worker: connects, says whether it did, then sends each queued
/// notification. `None` when the bus did not answer.
fn spawn_worker(failed: Arc<Mutex<Option<String>>>) -> Option<Sender<(String, String)>> {
    let (queue, jobs) = mpsc::channel::<(String, String)>();
    let (ready_tx, ready) = mpsc::channel();
    let spawned = std::thread::Builder::new()
        .name("eden-notify".to_owned())
        .spawn(move || {
            let connection = zbus::block_on(
                zbus::connection::Builder::session()
                    .method_timeout(BUS_WAIT)
                    .build(),
            );
            let connection = match connection {
                Ok(c) => {
                    let _ = ready_tx.send(true);
                    c
                }
                Err(error) => {
                    tracing::debug!(%error, "notify: no session bus; notify-send instead");
                    let _ = ready_tx.send(false);
                    return;
                }
            };
            for (title, body) in jobs {
                let sent = zbus::block_on(connection.call_method(
                    Some(DEST),
                    PATH,
                    Some(DEST),
                    "Notify",
                    &notify_args(&title, &body),
                ));
                if let Err(error) = sent
                    && let Ok(mut slot) = failed.lock()
                {
                    *slot = Some(error.to_string());
                }
            }
        });
    if spawned.is_err() {
        return None;
    }
    ready
        .recv_timeout(BUS_WAIT)
        .is_ok_and(|up| up)
        .then_some(queue)
}

impl NotifyBackend for Desktop {
    fn capability(&self) -> Capability {
        if self.bus.is_some() {
            Capability::Supported
        } else {
            self.fallback.capability()
        }
    }

    fn show(&mut self, title: &str, body: &str) -> Result<(), NotifyError> {
        let Some(bus) = self.bus.as_ref() else {
            return self.fallback.show(title, body);
        };
        if bus
            .send((title.to_owned(), super::escape_markup(body)))
            .is_err()
        {
            // The worker is gone: `notify-send` from now on.
            self.bus = None;
            return self.fallback.show(title, body);
        }
        // An earlier call's failure.
        let failed = self.failed.lock().ok().and_then(|mut slot| slot.take());
        match failed {
            Some(error) => Err(NotifyError::Failed(format!("session bus: {error}"))),
            None => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, mpsc};

    use zbus::DynamicType;

    use super::{Desktop, NotifyBackend, NotifySend, notify_args};

    /// What goes to the bus has its body escaped, its title not. No bus: the
    /// worker's queue is read. Catches a body queued as it came.
    #[test]
    fn the_queued_body_is_escaped() {
        let (queue, jobs) = mpsc::channel();
        let mut desktop = Desktop {
            bus: Some(queue),
            failed: Arc::default(),
            fallback: NotifySend::from_path(),
        };
        assert!(desktop.show("<t>", "<b>&").is_ok());
        assert_eq!(
            jobs.try_recv().ok(),
            Some(("<t>".to_owned(), "&lt;b&gt;&amp;".to_owned()))
        );
    }

    /// The arguments are the specification's `Notify` signature, with a
    /// new id, the daemon's expiry and the text in place. No bus. Catches a
    /// wrong or reordered argument, which a daemon rejects.
    #[test]
    fn the_notify_arguments_match_the_specification() {
        let args = notify_args("title", "body");
        assert_eq!(args.signature().to_string(), "(susssasa{sv}i)");
        assert_eq!(
            (args.0, args.1, args.3, args.4, args.7),
            ("Eden", 0, "title", "body", -1)
        );
    }
}
