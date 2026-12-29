//! The console. `eden-cli` is a GUI-subsystem binary in
//! release and debug alike (`main.rs`'s `windows_subsystem`), as the game executable
//! is: a double-click opens no console. Every run writes its own log file
//! (`crate::log_file`), so a run with no console loses nothing.
//!
//! - **Started from a terminal** (cmd, PowerShell): [`attach`] attaches to
//!   the parent's console (`AttachConsole(ATTACH_PARENT_PROCESS)`), and the
//!   output goes to that terminal as before.
//! - **`--console`** (an Eden-only switch, `crate::launcher::args`): when
//!   there is no parent console, `AllocConsole` makes one.
//! - **Redirected streams** (a file, a script's pipe): the inherited
//!   handles are kept; only a std handle that is absent is pointed at the
//!   console (`CONOUT$`). Assumed: PowerShell gives a GUI-subsystem child its
//!   pipeline's pipes and reads them until they close, so a script's tee keeps
//!   working.
//! - Linux and macOS: nothing changes; a GUI binary keeps its terminal's
//!   streams.
//!
//! Eden-original; no reference-project provenance.

/// Attaches to the parent's console, or with `want` makes one when there is
/// none (module docs). Call before anything writes a std stream; a no-op
/// off Windows.
pub(crate) fn attach(want: bool) {
    #[cfg(windows)]
    win32::attach(want);
    #[cfg(not(windows))]
    let _ = want;
}

#[cfg(windows)]
mod win32 {
    use std::os::windows::io::IntoRawHandle as _;

    use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;

    use windows_sys::Win32::System::Console::{
        ATTACH_PARENT_PROCESS, AllocConsole, AttachConsole, GetStdHandle, STD_ERROR_HANDLE,
        STD_HANDLE, STD_OUTPUT_HANDLE, SetStdHandle,
    };

    /// `AttachConsole`, else (with `want`) `AllocConsole`; then each absent
    /// output handle to `CONOUT$`.
    pub(super) fn attach(want: bool) {
        // SAFETY: a constant argument; the call reads nothing of ours.
        let attached = unsafe { AttachConsole(ATTACH_PARENT_PROCESS) } != 0;
        // SAFETY: no arguments; it fails harmlessly when a console exists.
        let console = attached || (want && unsafe { AllocConsole() } != 0);
        if !console {
            return;
        }
        for stream in [STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
            if absent(stream)
                && let Ok(out) = std::fs::OpenOptions::new().write(true).open("CONOUT$")
            {
                // The handle is handed to the process's std slot for the
                // rest of the run, so it is not closed.
                let handle = out.into_raw_handle();
                // SAFETY: `handle` is an open console output handle this
                // process owns and never closes; `SetStdHandle` stores it.
                unsafe { SetStdHandle(stream, handle) };
            }
        }
    }

    /// Whether the std handle `stream` is null or invalid (a GUI process
    /// started with no streams).
    fn absent(stream: STD_HANDLE) -> bool {
        // SAFETY: `GetStdHandle` takes a constant and returns a handle value
        // or null/INVALID_HANDLE_VALUE; it dereferences nothing of ours.
        let handle = unsafe { GetStdHandle(stream) };
        handle.is_null() || handle == INVALID_HANDLE_VALUE
    }
}
