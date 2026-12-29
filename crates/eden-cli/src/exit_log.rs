//! `eden-exit.log` is `eden_base::exit_log`; here, the line `main`'s return
//! leaves.

pub(crate) use eden_base::exit_log::{install, last_record, mark, path, record, recorded_since};

/// `main`'s return, recorded when dropped: every return path of `main`
/// leaves a line without each one naming it. An orderly return (not a
/// panic unwinding through `main`) also removes the run marker.
#[derive(Debug)]
pub(crate) struct OnExit;

impl Drop for OnExit {
    fn drop(&mut self) {
        if std::thread::panicking() {
            record(&format_args!("exit (main unwound from a panic)"));
            return;
        }
        record(&format_args!("exit (main returned)"));
        crate::launcher::crash::orderly_exit();
    }
}
