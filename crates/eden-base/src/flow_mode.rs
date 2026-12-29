//! Which session flow this run asked for.

/// Selects the session flow for the pregame window.
pub const FLOW_ENV: &str = "EDEN_FLOW";
/// `EDEN_FLOW=mock-accounts`'s game accounts.
pub const MOCK_GAME_ACCOUNTS: u32 = 2;

/// What `EDEN_FLOW` asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlowMode {
    /// The offline transports; `otp`: the portal asks for a code.
    Mock {
        /// The portal asks for a one-time code.
        otp: bool,
        /// The login's game accounts; more than one offers the
        /// chooser.
        accounts: u32,
    },
    /// The real adapters (eden-cli's `ui_flow::live`); refused while an input is missing.
    Live,
}

/// Why `EDEN_FLOW` selects nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlowRefusal {
    /// A value that means nothing.
    Unknown,
}

/// Reads `EDEN_FLOW`'s value: `None` when unset.
pub fn requested(value: Option<&std::ffi::OsStr>) -> Option<Result<FlowMode, FlowRefusal>> {
    let value = value?;
    Some(match value.to_str() {
        Some("mock") => Ok(FlowMode::Mock {
            otp: false,
            accounts: 1,
        }),
        Some("mock-otp") => Ok(FlowMode::Mock {
            otp: true,
            accounts: 1,
        }),
        Some("mock-accounts") => Ok(FlowMode::Mock {
            otp: false,
            accounts: MOCK_GAME_ACCOUNTS,
        }),
        Some("live") => Ok(FlowMode::Live),
        _ => Err(FlowRefusal::Unknown),
    })
}

/// The flow the launcher window started, set once; `EDEN_FLOW`
/// is never set by the launcher (`set_var` is unsound once threads run).
static LAUNCHED: std::sync::OnceLock<FlowMode> = std::sync::OnceLock::new();

/// Records the flow the launcher window started, for [`this_run`].
pub fn launched(mode: FlowMode) {
    let _ = LAUNCHED.set(mode);
}

/// This run's flow: `EDEN_FLOW`'s (`value`, as [`requested`] reads it), else
/// the one the launcher window started, else `None`.
pub fn this_run(value: Option<&std::ffi::OsStr>) -> Option<Result<FlowMode, FlowRefusal>> {
    requested(value).or_else(|| LAUNCHED.get().copied().map(Ok))
}

/// Whether `EDEN_FLOW` selects the offline session (`mock`, `mock-otp`).
pub fn mock_flow() -> bool {
    matches!(
        requested(std::env::var_os(FLOW_ENV).as_deref()),
        Some(Ok(FlowMode::Mock { .. }))
    )
}
