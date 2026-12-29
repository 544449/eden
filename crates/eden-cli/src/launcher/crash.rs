//! What replaces a parent's crash relay: the run marker
//! this process holds, and the panic hook. Both are process-globals, so the
//! binary installs them, never a library;
//! the marker's logic is `eden_client::setup::marker`.
//!
//! - **At start** ([`start`]): the marker the last start left is read. Left
//!   behind and not held → `EDEN-5108` (or `5112` when its step was a
//!   graphics one), with the last record of `eden-exit.log` as "how it
//!   ended"; held by another process → `EDEN-5115` (a warning: another Eden
//!   uses this profile). Then this run's marker is taken and held.
//! - **An orderly exit** ([`orderly_exit`], from `exit_log::OnExit`) lets go
//!   of the marker and removes it; a panic unwinding through `main`, an
//!   abort or a kill leaves it for the next start.
//! - **The panic hook** ([`install_hook`]) records the panic through
//!   `exit_log::record`, with the user's home folder and name taken out of
//!   it ([`redact`]: the user-name component is
//!   redacted), and then runs the hook it replaced.
//!
//! Until the launcher window exists, the start's verdict is
//! reported on stderr and in the run log, and recorded in `eden-exit.log`;
//! the problem screen will show it. The marker's step is not yet rewritten before device
//! creation (no GPU probe exists yet; the device is made inside each window's run):
//! `Step::Start` only, so `5112` cannot arise yet.
//!
//! Eden-original; no reference-project provenance.

use std::sync::Mutex;

pub(crate) use crate::launcher::redact::{HOME_MARK, redact};

use eden_client::setup::marker::{
    AcquireError, Held, MARKER_FILE, MarkerText, Previous, Step, previous,
};

/// This run's marker, while held. A global on purpose: the marker
/// is the process's, taken once in `main` and released at its exit.
static HELD: Mutex<Option<Held>> = Mutex::new(None);

fn held() -> std::sync::MutexGuard<'static, Option<Held>> {
    HELD.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Reads what the last start left, reports it, and takes this run's marker
/// (module docs). Call once in `main`, after the profile and the exit log.
pub(crate) fn start() -> Previous {
    let Some(dir) = crate::launcher::profile::logs_dir() else {
        return Previous::Clean;
    };
    let path = dir.join(MARKER_FILE);
    let before = previous(&path).unwrap_or_else(|error| {
        crate::report(&format_args!("run marker {}: {error}", path.display()));
        Previous::Clean
    });
    match before {
        Previous::Clean => {}
        Previous::Ended(found) => {
            let log = crate::exit_log::path().and_then(|p| std::fs::read_to_string(p).ok());
            let last = log
                .as_deref()
                .and_then(|text| crate::exit_log::last_record(text, std::process::id()))
                .unwrap_or("no ending was recorded");
            let step = found.step.map_or("unknown", Step::as_str);
            let code = before.code().unwrap_or(5108);
            crate::report(&format_args!(
                "EDEN-{code}: Eden closed unexpectedly last time (step {step}); \
                 its last record: {last}"
            ));
            crate::exit_log::record(&format_args!(
                "EDEN-{code}: the last run ended out of order (step {step})"
            ));
        }
        Previous::Live(found) => report_live(found.pid),
    }
    if !matches!(before, Previous::Live(_)) {
        let started = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let text = MarkerText {
            pid: std::process::id(),
            started,
            step: Step::Start,
        };
        match Held::acquire(&path, text) {
            Ok(marker) => *held() = Some(marker),
            Err(AcquireError::Live { .. }) => report_live(None),
            Err(error) => crate::report(&format_args!("run marker: {error}")),
        }
    }
    before
}

/// `EDEN-5115`'s warning.
fn report_live(pid: Option<u32>) {
    let pid = pid.map_or_else(String::new, |p| format!(" (pid {p})"));
    crate::report(&format_args!(
        "EDEN-5115: another Eden{pid} is using this profile; settings changed in one \
         may be overwritten by the other (--profile chooses another)"
    ));
}

/// The app went to the background (`true`, Android: the window is gone) or
/// came back: the marker's step says so, as the system may end the process
/// while it is away (`Step::Away`: the next start is clean).
pub(crate) fn away(away: bool) {
    let step = if away { Step::Away } else { Step::Start };
    if let Some(marker) = held().as_mut()
        && let Err(error) = marker.set_step(step)
    {
        crate::report(&format_args!("run marker: {error}"));
    }
}

/// An orderly exit: the marker is let go and removed.
pub(crate) fn orderly_exit() {
    if let Some(marker) = held().take()
        && let Err(error) = marker.release()
    {
        crate::report(&format_args!("run marker: {error}"));
    }
}

/// Installs the panic hook: the panic, redacted, into `eden-exit.log`, then
/// the hook it replaced (which still prints). The marker stays.
pub(crate) fn install_hook() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let backtrace = std::backtrace::Backtrace::force_capture();
        let thread = std::thread::current();
        let text = format!(
            "PANIC on thread '{}': {info}\n{backtrace}",
            thread.name().unwrap_or("unnamed")
        );
        let text = redact(&text, crate::launcher::profile::process_env);
        crate::exit_log::record(&format_args!("{text}"));
        previous(info);
    }));
}
