//! One user-facing line on stderr and in the run log, with its time stamp.

/// Writes one user-facing line to stderr.
///
/// **Not `tracing`, and the distinction is the point.** A usage error is
/// addressed to the person who just typed the command, not to a diagnostic
/// record, and it has to appear whatever the subscriber is configured to do.
/// `tracing_subscriber::fmt::init()` builds an `EnvFilter` from `RUST_LOG`,
/// which defaults to `ERROR` when the variable is unset — so a `tracing::info!`
/// usage line is invisible on a default run, and a `RUST_LOG=off` run would
/// swallow the error too.
///
/// Everything passed here is already free of user-supplied values by
/// construction; see `report_usage`.
///
/// The line is also copied into this run's log file (`log_file`), so a run
/// with no console loses none of them.
///
/// **One write per line.** Stderr is unbuffered, so `eprintln!` wrote each
/// formatted piece on its own (the 10 s frame line took 1.4-5 ms of the
/// window's frame); the line is formatted first and written whole, which
/// also keeps lines from two threads apart.
pub fn report(line: &std::fmt::Arguments<'_>) {
    use std::io::Write as _;
    let text = format!("{Stamp} eden-cli: {line}\n");
    // As `eprintln!`, minus its panic: a closed stderr loses the line.
    let _lost = std::io::stderr().lock().write_all(text.as_bytes());
    crate::log_file::write_line(&text);
}

/// When `main` started; every log line carries the seconds since
/// (the map load profile reads off the stamps).
pub static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();

/// The `[   1.234s]` stamp every eden-cli line starts with: seconds since
/// [`START`].
pub struct Stamp;

impl std::fmt::Display for Stamp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let seconds = START
            .get_or_init(std::time::Instant::now)
            .elapsed()
            .as_secs_f64();
        write!(f, "[{seconds:8.3}s]")
    }
}

/// Prints an error's `source` chain, one indented line each.
pub fn report_causes(error: &dyn std::error::Error) {
    let mut cause = std::error::Error::source(error);
    while let Some(step) = cause {
        report(&format_args!("  caused by: {step}"));
        cause = std::error::Error::source(step);
    }
}

/// One line on stderr, never game text.
pub fn ui_demo_report(line: &std::fmt::Arguments<'_>) {
    // Through the crate's report, so a run with no console keeps the line in its log.
    report(&format_args!("ui demo: {line}"));
}
