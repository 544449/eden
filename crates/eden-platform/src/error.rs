//! The one error type this crate returns, and its `Classify` mapping.
//!
//! Eden-original; no reference-project provenance.
//!
//! Every variant here is a failure to *have a window at all*, which is why
//! all three classify as [`Category::Environment`] —
//! *"something about my computer"*. There is no `Protocol` variant because
//! this crate parses nothing and speaks to no server.
//!
//! **The `EDEN-53xx` band is PROPOSED, not ratified.** The code registry has
//! `Environment` = `EDEN-5xxx` and that the second digit is a within-range
//! surface index; it allocates `51xx` to `Preflight` and `52xx` to the sign-in
//! surface, and `54xx` is in use. `53xx` is free — every four-digit
//! `EDEN-nnnn` literal in the tree was enumerated and the live
//! `5xxx` set is `5201`, `5202`, `5401`–`5405`. The
//! window is a distinct surface, so it takes a distinct second digit. Until
//! the registry records it, treat the three
//! codes below as reserved by this file and by nothing else.

use eden_core::{Category, Classify, Retry};

/// The window backend's own description of a failure, kept as text.
///
/// **Deliberately a `String` and not the backend's error type.** `winit` is
/// confined to this crate, so a `#[source]` typed
/// `winit::error::OsError` would put a `winit` type in a signature
/// `eden-cli` has to name in order to match on it. Reducing it here keeps the
/// confinement real rather than nominal.
///
/// The second reason is redaction: an OS error carries whatever the platform
/// chose to put in it, and a formatted message is a value a caller can decide
/// to render, where a live handle is not.
#[derive(Debug, thiserror::Error)]
#[error("{message}")]
pub struct BackendError {
    message: String,
}

impl BackendError {
    /// Reduces any backend error to its `Display` form.
    pub(crate) fn from_display(error: &dyn std::fmt::Display) -> Self {
        Self {
            message: error.to_string(),
        }
    }

    /// The backend's message, for a caller that wants to render it.
    pub fn message(&self) -> &str {
        &self.message
    }
}

/// A failure that stopped the window or the event loop.
///
/// `#[non_exhaustive]`: a fourth failure mode should not break every caller's
/// `match`.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum PlatformError {
    /// The event loop itself could not be created — no display server, or a
    /// second loop in one process (`winit` permits exactly one).
    #[error("the window system event loop could not be created")]
    EventLoopUnavailable {
        /// What the window backend said.
        #[source]
        source: BackendError,
    },

    /// The event loop exists but the window could not be opened.
    #[error("the application window could not be opened")]
    WindowUnavailable {
        /// What the window backend said.
        #[source]
        source: BackendError,
    },

    /// The loop was running and stopped with a failure rather than because
    /// the window closed.
    #[error("the window system event loop stopped with a failure")]
    EventLoopFailed {
        /// What the window backend said.
        #[source]
        source: BackendError,
    },
}

impl Classify for PlatformError {
    fn code(&self) -> &'static str {
        match self {
            Self::EventLoopUnavailable { .. } => "EDEN-5301",
            Self::WindowUnavailable { .. } => "EDEN-5302",
            Self::EventLoopFailed { .. } => "EDEN-5303",
        }
    }

    fn category(&self) -> Category {
        // All three are "something about my computer". None is the user's
        // account, none is data Eden parsed, none is a bug in Eden.
        Category::Environment
    }

    fn retry(&self) -> Retry {
        match self {
            // Both creation failures have a setup the user can change: start a
            // display server, close the other Eden, install a driver.
            Self::EventLoopUnavailable { .. } | Self::WindowUnavailable { .. } => {
                Retry::AfterUserAction
            }
            // The loop had a window and lost it to the OS. Nothing the user
            // does inside this process brings it back.
            Self::EventLoopFailed { .. } => Retry::Never,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{BackendError, PlatformError};
    use eden_core::{Category, Classify, Retry};

    fn backend() -> BackendError {
        BackendError::from_display(&"os said no")
    }

    /// Each failure has its own code, is the computer's, and the creation
    /// failures can be retried once the user has changed something.
    #[test]
    fn every_variant_has_its_code_category_and_retry() {
        for (error, code, retry) in [
            (
                PlatformError::EventLoopUnavailable { source: backend() },
                "EDEN-5301",
                Retry::AfterUserAction,
            ),
            (
                PlatformError::WindowUnavailable { source: backend() },
                "EDEN-5302",
                Retry::AfterUserAction,
            ),
            (
                PlatformError::EventLoopFailed { source: backend() },
                "EDEN-5303",
                Retry::Never,
            ),
        ] {
            assert_eq!(error.code(), code);
            assert_eq!(error.category(), Category::Environment, "{code}");
            assert_eq!(error.retry(), retry, "{code}");
        }
    }

    #[test]
    fn the_backend_message_survives_reduction_and_is_the_error_source() {
        let error = PlatformError::WindowUnavailable { source: backend() };
        let source = std::error::Error::source(&error).expect("a source is attached");
        assert_eq!(source.to_string(), "os said no");
        // The variant's own Display never repeats the backend text: the code
        // and the category are what a caller presents, the source is detail.
        assert_eq!(
            error.to_string(),
            "the application window could not be opened"
        );
    }
}
