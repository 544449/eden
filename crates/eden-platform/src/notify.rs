//! Desktop notifications: one small API over a
//! backend per OS, so GWToolbox's `ToastNotifications` rules
//! (`eden_client::qol::toast`) can show a toast without knowing the OS.
//!
//! | OS | Backend | Why |
//! |---|---|---|
//! | Windows | the notification area's balloon (`Shell_NotifyIconW`, `NIF_INFO`), which Windows 10/11 shows as a toast | `windows-sys` 0.101 is in the tree; a `WinRT` toast (GWToolbox's `WinToast`) needs COM activation and an AUMID shortcut, unreachable without the `windows` crate |
//! | Linux | `org.freedesktop.Notifications.Notify` on the session bus (`zbus`, `dbus.rs`); `notify-send` without a bus | a distrobox has no libnotify tool, but shares the desktop's session bus |
//! | BSD | `notify-send` (libnotify) spawned when it is on `PATH`, which speaks `org.freedesktop.Notifications` | no bus code there yet |
//! | Android | a system notification per toast through JNI (`android.rs`); a tap brings the game back | the activity's `NotificationManager`, as the session service's |
//! | macOS, other | none: [`Capability::Unsupported`] | later |
//!
//! A backend is a [`NotifyBackend`]; tests use a recording one, never the OS.
//! A title and body are cut to the balloon's own limits (63 and 255 units)
//! on every OS, so every backend shows the same text.
//!
//! Eden-original; no reference-project provenance (the Win32 call is the
//! documented API).

#[cfg(any(target_os = "android", test))]
mod android;
#[cfg(target_os = "linux")]
mod dbus;
#[cfg(all(unix, not(target_os = "android")))]
mod unix;
#[cfg(windows)]
mod windows;

#[cfg(test)]
mod tests;

/// Why a backend cannot show notifications.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unsupported {
    /// No backend for this OS yet.
    NoBackend,
    /// No window to anchor the balloon to (Windows).
    NoWindow,
    /// `notify-send` is not on `PATH` (Linux).
    NoNotifySend,
}

/// Whether notifications can be shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Capability {
    /// They can.
    Supported,
    /// They cannot, and why.
    Unsupported(Unsupported),
}

/// A notification that did not go out.
#[derive(Debug, thiserror::Error)]
pub enum NotifyError {
    /// The backend cannot show notifications.
    #[error("desktop notifications are not supported here ({0:?})")]
    Unsupported(Unsupported),
    /// The OS call or the helper process failed.
    #[error("the desktop notification failed: {0}")]
    Failed(String),
}

/// One OS's way to show a notification.
pub trait NotifyBackend: std::fmt::Debug + Send {
    /// Whether it can show one.
    fn capability(&self) -> Capability;
    /// Shows `title` over `body`.
    ///
    /// # Errors
    ///
    /// [`NotifyError::Failed`] when the OS refuses it.
    fn show(&mut self, title: &str, body: &str) -> Result<(), NotifyError>;
    /// Shows a private one (a whisper): where the OS has a lock screen, it
    /// shows there that one came, not its title or body. Elsewhere as
    /// [`Self::show`].
    ///
    /// # Errors
    ///
    /// As [`Self::show`].
    fn show_private(&mut self, title: &str, body: &str) -> Result<(), NotifyError> {
        self.show(title, body)
    }
}

/// The title's limit, in UTF-16 units (`szInfoTitle[64]`, its terminator
/// excluded).
pub const TITLE_UNITS: usize = 63;
/// The body's limit (`szInfo[256]`).
pub const BODY_UNITS: usize = 255;

/// `text` cut to at most `units` UTF-16 units, never inside a character.
#[must_use]
pub fn fit(text: &str, units: usize) -> &str {
    let mut used = 0usize;
    for (at, ch) in text.char_indices() {
        used = used.saturating_add(ch.len_utf16());
        if used > units {
            return text.get(..at).unwrap_or_default();
        }
    }
    text
}

/// `body` as plain text for a freedesktop notification daemon, which reads
/// the body (not the title) as markup: another player's whisper must not
/// become a link.
#[cfg(any(all(unix, not(target_os = "android")), test))]
fn escape_markup(body: &str) -> String {
    body.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// `name` as a file in one of `path`'s directories (a `PATH` search).
#[must_use]
pub fn find_in_path(name: &str, path: &std::ffi::OsStr) -> Option<std::path::PathBuf> {
    std::env::split_paths(path)
        .map(|dir| dir.join(name))
        .find(|p| p.is_file())
}

/// Shows desktop notifications through this OS's backend.
#[derive(Debug)]
pub struct Notifier {
    backend: Box<dyn NotifyBackend>,
}

impl Notifier {
    /// Over `backend` (a test's recording one, or [`Self::for_window`]'s).
    #[must_use]
    pub fn new(backend: Box<dyn NotifyBackend>) -> Self {
        Self { backend }
    }

    /// This OS's backend, anchored to `window` where the OS needs one.
    #[must_use]
    pub fn for_window(window: &crate::WindowTarget) -> Self {
        #[cfg(windows)]
        let backend: Box<dyn NotifyBackend> = Box::new(windows::Balloon::for_window(window));
        #[cfg(target_os = "linux")]
        let backend: Box<dyn NotifyBackend> = {
            let _ = window;
            Box::new(dbus::Desktop::connect())
        };
        #[cfg(target_os = "android")]
        let backend: Box<dyn NotifyBackend> = {
            let _ = window;
            Box::new(android::SystemNotices::new(android::Jni::default()))
        };
        #[cfg(all(unix, not(any(target_os = "linux", target_os = "android"))))]
        let backend: Box<dyn NotifyBackend> = {
            let _ = window;
            Box::new(unix::NotifySend::from_path())
        };
        #[cfg(not(any(windows, unix)))]
        let backend: Box<dyn NotifyBackend> = {
            let _ = window;
            Box::new(Unavailable)
        };
        Self::new(backend)
    }

    /// Whether notifications can be shown.
    #[must_use]
    pub fn capability(&self) -> Capability {
        self.backend.capability()
    }

    /// Shows `title` over `body`, each cut to [`TITLE_UNITS`] /
    /// [`BODY_UNITS`], as a private one when `private` is set
    /// ([`NotifyBackend::show_private`]); nothing is asked of an unsupported
    /// backend.
    ///
    /// # Errors
    ///
    /// [`NotifyError::Unsupported`] without a backend, or the backend's.
    pub fn show(&mut self, title: &str, body: &str, private: bool) -> Result<(), NotifyError> {
        if let Capability::Unsupported(why) = self.capability() {
            return Err(NotifyError::Unsupported(why));
        }
        let (title, body) = (fit(title, TITLE_UNITS), fit(body, BODY_UNITS));
        if private {
            self.backend.show_private(title, body)
        } else {
            self.backend.show(title, body)
        }
    }
}

/// The backend of an OS without one.
#[derive(Debug, Default)]
pub struct Unavailable;

impl NotifyBackend for Unavailable {
    fn capability(&self) -> Capability {
        Capability::Unsupported(Unsupported::NoBackend)
    }

    fn show(&mut self, _title: &str, _body: &str) -> Result<(), NotifyError> {
        Err(NotifyError::Unsupported(Unsupported::NoBackend))
    }
}
