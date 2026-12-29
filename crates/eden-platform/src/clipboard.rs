//! The OS clipboard, text only, for the game edit controls.
//!
//! Eden-original; no reference-project provenance.
//!
//! This is the one clipboard in Eden's UI path. `egui-winit`'s is compiled out
//! (`default-features = false`), so typed text never passes through egui.
//! What goes through here is the user's own
//! explicit copy, cut or paste, and nothing else: no function here logs,
//! formats or keeps the text, and a failure is reported without it.
//!
//! The composition root owns a [`SystemClipboard`] and speaks to it through
//! [`Clipboard`], so a test can hand the same code a fake.

/// The native Wayland window's clipboard (`wl_data_device`, through
/// `smithay-clipboard`), over the event loop's own display connection.
/// `None` off Wayland: X11 and Xwayland keep `arboard`.
#[cfg(target_os = "linux")]
static WAYLAND: std::sync::Mutex<Option<smithay_clipboard::Clipboard>> =
    std::sync::Mutex::new(None);

/// Opens the Wayland clipboard when `display` is a Wayland display. Called
/// before `run_app`; [`release`] in `exiting` ends it while the
/// display is still alive.
#[cfg(target_os = "linux")]
pub(crate) fn attach_wayland(display: &impl raw_window_handle::HasDisplayHandle) {
    let Ok(handle) = display.display_handle() else {
        return;
    };
    let raw_window_handle::RawDisplayHandle::Wayland(wayland) = handle.as_raw() else {
        return;
    };
    // SAFETY: `wayland.display` is the event loop's live `wl_display`. The
    // clipboard (and its worker thread) is dropped by `release` in
    // the loop's `exiting`, before the event loop and its connection are.
    let clipboard = unsafe { smithay_clipboard::Clipboard::new(wayland.display.as_ptr()) };
    if let Ok(mut slot) = WAYLAND.lock() {
        *slot = Some(clipboard);
        tracing::info!("clipboard: native Wayland (wl_data_device)");
    }
}

/// Ends the Wayland clipboard (its worker stops); `arboard` serves after.
#[cfg(target_os = "linux")]
fn detach_wayland() {
    let taken = WAYLAND.lock().ok().and_then(|mut slot| slot.take());
    drop(taken);
}

/// Off Linux there is no Wayland clipboard to end.
#[cfg(not(target_os = "linux"))]
const fn detach_wayland() {}

std::thread_local! {
    /// The one `arboard` clipboard of the UI thread, shared by every
    /// [`SystemClipboard`]. On X11 the clipboard's owner must stay alive to
    /// serve a copy: `arboard` stops serving (handing the text to a
    /// clipboard manager, if one runs) when its last instance drops, so a
    /// copy through a short-lived [`SystemClipboard`] was lost. Kept until
    /// [`release`].
    static ARBOARD: std::cell::RefCell<Option<arboard::Clipboard>> =
        const { std::cell::RefCell::new(None) };
}

/// Ends both clipboards before the event loop's display closes (`exiting`):
/// `arboard`'s last instance hands a copy to the clipboard manager, if one
/// runs; the Wayland worker stops.
pub(crate) fn release() {
    let taken = ARBOARD.with(|slot| slot.borrow_mut().take());
    drop(taken);
    detach_wayland();
}

/// The Wayland clipboard's text when it is open; `None` otherwise.
#[cfg(target_os = "linux")]
fn wayland_load() -> Option<std::io::Result<String>> {
    WAYLAND
        .lock()
        .ok()?
        .as_ref()
        .map(smithay_clipboard::Clipboard::load)
}

/// Off Linux: never open.
#[cfg(not(target_os = "linux"))]
const fn wayland_load() -> Option<Result<String, std::convert::Infallible>> {
    None
}

/// `text` stored on the Wayland clipboard when it is open (`None`), else
/// handed back for `arboard`.
#[cfg(target_os = "linux")]
fn wayland_store(text: String) -> Option<String> {
    let Ok(slot) = WAYLAND.lock() else {
        return Some(text);
    };
    match slot.as_ref() {
        Some(wayland) => {
            wayland.store(text);
            None
        }
        None => Some(text),
    }
}

/// A text clipboard.
pub trait Clipboard {
    /// The clipboard's text; `None` when it holds none or cannot be read.
    fn read(&mut self) -> Option<String>;

    /// Replaces the clipboard's text. A failure is dropped: the copy did not
    /// happen, which the user sees on their next paste.
    fn write(&mut self, text: String);
}

/// The OS clipboard: the Wayland clipboard on a native Wayland window, else
/// `arboard` (Windows, macOS, X11).
///
/// A handle: every one speaks to the UI thread's one `arboard` clipboard
/// (`ARBOARD`), opened on first use and kept, so one made for a single
/// copy and dropped after still leaves the copy served. A failed open is
/// retried on the next use, because a clipboard another process holds open
/// is a transient state.
#[derive(Default)]
pub struct SystemClipboard;

impl SystemClipboard {
    /// A clipboard that opens on first use.
    pub const fn new() -> Self {
        Self
    }

    /// `f` over the shared `arboard` clipboard, opened if needed; `None`
    /// when it would not open.
    fn with_open<R>(f: impl FnOnce(&mut arboard::Clipboard) -> R) -> Option<R> {
        ARBOARD.with(|slot| {
            let mut slot = slot.try_borrow_mut().ok()?;
            if slot.is_none() {
                match arboard::Clipboard::new() {
                    Ok(clipboard) => {
                        tracing::info!("clipboard: arboard (X11, Windows or macOS)");
                        *slot = Some(clipboard);
                    }
                    Err(error) => {
                        // `arboard::Error` carries no clipboard content.
                        tracing::warn!(%error, "clipboard: the OS clipboard would not open");
                    }
                }
            }
            slot.as_mut().map(f)
        })
    }
}

impl Clipboard for SystemClipboard {
    fn read(&mut self) -> Option<String> {
        if let Some(loaded) = wayland_load() {
            return loaded
                .inspect_err(|error| tracing::debug!(%error, "clipboard: no text to paste"))
                .ok();
        }
        match Self::with_open(arboard::Clipboard::get_text)? {
            Ok(text) => Some(text),
            Err(error) => {
                tracing::debug!(%error, "clipboard: no text to paste");
                None
            }
        }
    }

    fn write(&mut self, text: String) {
        #[cfg(target_os = "linux")]
        let Some(text) = wayland_store(text) else {
            return;
        };
        if let Some(Err(error)) = Self::with_open(|c| c.set_text(text)) {
            tracing::warn!(%error, "clipboard: the copy was not written");
        }
    }
}

impl std::fmt::Debug for SystemClipboard {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let open = ARBOARD.with(|slot| slot.try_borrow().is_ok_and(|s| s.is_some()));
        f.debug_struct("SystemClipboard")
            .field("open", &open)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::{Clipboard, SystemClipboard};

    /// The composition root holds it as a trait object, so a test's fake and
    /// the OS clipboard are interchangeable. No test touches the OS clipboard.
    #[test]
    fn the_system_clipboard_is_a_clipboard_and_opens_lazily() {
        let clipboard = SystemClipboard::new();
        assert_eq!(format!("{clipboard:?}"), "SystemClipboard { open: false }");
        let _: Box<dyn Clipboard> = Box::new(clipboard);
    }
}

/// Android stub: no system clipboard.
#[cfg(target_os = "android")]
#[allow(clippy::unused_self, reason = "the stub keeps arboard's API shape")]
mod arboard {
    #[derive(Debug)]
    pub(crate) struct Clipboard;
    impl Clipboard {
        pub(crate) fn new() -> Result<Self, &'static str> {
            Err("no clipboard on Android yet")
        }
        pub(crate) fn get_text(&mut self) -> Result<String, &'static str> {
            Err("unsupported")
        }
        pub(crate) fn set_text(&mut self, _: String) -> Result<(), &'static str> {
            Err("unsupported")
        }
    }
}
