//! Windows: the notification area's balloon on Eden's window
//! (`Shell_NotifyIconW`; Windows 10 and 11 show it as a toast). The icon is
//! added with the first notification (again when an Explorer restart lost it)
//! and removed when the backend drops.
//!
//! Through winsafe's safe `Shell_NotifyIcon` and `LoadIcon`; the
//! one `unsafe` left is the window's `HWND` from winit's raw handle.

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winsafe::{self as w, co, prelude::*};

use super::{Capability, NotifyBackend, NotifyError, Unsupported};

/// The icon's id on Eden's window.
const ICON_ID: u32 = 1;
/// The icon's tip.
const TIP: &str = "Eden";

/// The balloon backend.
#[derive(Debug)]
pub(super) struct Balloon {
    /// The window, as an address (`HWND`); `None` without one.
    hwnd: Option<isize>,
    /// The icon is in the notification area.
    added: bool,
}

impl Balloon {
    /// On `window`'s `HWND`.
    pub(super) fn for_window(window: &crate::WindowTarget) -> Self {
        let hwnd = window.window_handle().ok().and_then(|h| match h.as_raw() {
            RawWindowHandle::Win32(w) => Some(w.hwnd.get()),
            _ => None,
        });
        Self { hwnd, added: false }
    }
}

/// The icon data for Eden's window `hwnd` (an address winit reported).
fn icon_data(hwnd: isize) -> w::NOTIFYICONDATA {
    let mut data = w::NOTIFYICONDATA::default();
    #[allow(
        clippy::as_conversions,
        reason = "an HWND is the window's address as winit reports it"
    )]
    let ptr = hwnd as *mut std::ffi::c_void;
    // SAFETY: `ptr` is the live window winit created for this process and
    // keeps for the backend's life (`for_window`); the HWND is only passed to
    // `Shell_NotifyIcon`, which neither owns nor closes it.
    data.hWnd = unsafe { w::HWND::from_ptr(ptr) };
    data.uID = ICON_ID;
    data
}

impl NotifyBackend for Balloon {
    fn capability(&self) -> Capability {
        if self.hwnd.is_some() {
            Capability::Supported
        } else {
            Capability::Unsupported(Unsupported::NoWindow)
        }
    }

    fn show(&mut self, title: &str, body: &str) -> Result<(), NotifyError> {
        let Some(hwnd) = self.hwnd else {
            return Err(NotifyError::Unsupported(Unsupported::NoWindow));
        };
        let mut data = icon_data(hwnd);
        data.uFlags = co::NIF::INFO | co::NIF::ICON | co::NIF::TIP;
        data.dwInfoFlags = co::NIIF::INFO;
        // The system's shared application icon; a shared icon is never
        // destroyed, so the guard is released, not dropped.
        if let Ok(mut icon) = w::HINSTANCE::NULL.LoadIcon(w::IdIdiStr::Idi(co::IDI::APPLICATION)) {
            data.hIcon = icon.leak();
        }
        data.set_szTip(TIP);
        data.set_szInfoTitle(title);
        data.set_szInfo(body);
        if !put(self.added, |m| w::Shell_NotifyIcon(m, &data).is_ok()) {
            return Err(NotifyError::Failed("Shell_NotifyIconW refused".to_owned()));
        }
        self.added = true;
        Ok(())
    }
}

/// Changes the icon when it was `added`, else adds it. A change is refused
/// after an Explorer restart, which empties the notification area: then the
/// icon is added again.
fn put(added: bool, mut send: impl FnMut(co::NIM) -> bool) -> bool {
    (added && send(co::NIM::MODIFY)) || send(co::NIM::ADD)
}

impl Drop for Balloon {
    fn drop(&mut self) {
        let (Some(hwnd), true) = (self.hwnd, self.added) else {
            return;
        };
        // The icon this backend added is removed.
        let _ = w::Shell_NotifyIcon(co::NIM::DELETE, &icon_data(hwnd));
    }
}

#[cfg(test)]
mod tests {
    use super::{co, put};

    /// A notification area that lost the icon refuses the change and takes
    /// it as new; one that has it is not asked twice. Catches toasts ending
    /// with an Explorer restart.
    #[test]
    fn a_lost_icon_is_added_again() {
        let mut asked = Vec::new();
        assert!(put(true, |m| {
            asked.push(m);
            m == co::NIM::ADD
        }));
        assert_eq!(asked, [co::NIM::MODIFY, co::NIM::ADD]);
        let mut asked = Vec::new();
        assert!(put(true, |m| {
            asked.push(m);
            true
        }));
        assert_eq!(asked, [co::NIM::MODIFY]);
        assert!(put(false, |m| m == co::NIM::ADD));
        assert!(!put(true, |_| false));
    }
}
