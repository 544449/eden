//! The shared vocabulary for classifying errors that cross a crate boundary.
//!
//! Eden-original; no reference-project provenance.
//!
//! Eden's diagnostics demand four things of every error that crosses a crate
//! boundary: a stable one-cause `code`, a `category` that drives
//! presentation, a `retry` policy, and the situational nouns (a path, a host,
//! an offset, `required` vs `available`). This module supplies the shared
//! vocabulary for the first three; the nouns are each concrete error type's
//! own fields — see [`crate::cursor::CursorError`] for the pattern: named
//! fields rather than folded into a formatted string.
//!
//! **No concrete error enum lives here.** Each variant set belongs with the crate that
//! returns it. [`Classify`] is the seam a crate's error type implements.

use std::time::Duration;

/// Which of six user-facing categories an error falls into.
///
/// Chosen so each one implies a
/// *different user action* — that is what makes the category worth deriving
/// rather than just having a string message. `#[non_exhaustive]`:
/// This list is a minimum, not a final word.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[non_exhaustive]
pub enum Category {
    /// "The internet is being flaky." The user waits; Eden retries.
    Network,
    /// "Something about my account." The user supplies something, or visits
    /// the website.
    Auth,
    /// "The data we got was bad." Nothing for the user to do; Eden re-fetches.
    Integrity,
    /// "Something about my computer." Free space, close a program, fix
    /// permissions.
    Storage,
    /// "Something about my setup." The user fixes their setup.
    Environment,
    /// "Eden is broken." Not the user's fault, and must never be presented as
    /// though it were; worth reporting.
    Protocol,
}

/// Whether, and how, a failure may be retried.
///
/// `#[non_exhaustive]`: a future retry strategy (backoff parameters, a retry
/// budget) should not have to change every existing match's shape.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[non_exhaustive]
pub enum Retry {
    /// Eden will retry on its own, roughly after this long.
    Automatic {
        /// Suggested delay before the next attempt.
        after: Duration,
    },
    /// Retrying is possible, but only once the user acts (re-enters a
    /// credential, frees disk space, fixes their connection).
    AfterUserAction,
    /// Retrying will not help; the operation must be reported or abandoned.
    Never,
}

/// Derives the stable presentation triple — `code`, `category`, `retry` —
/// from an error value, instead of storing them as independent fields.
///
/// The rationale: `code` and
/// `category` are pure functions of which variant is held. Storing them as
/// separate fields would let a constructor set `category: Network` on what
/// is really an `Integrity` failure, and nothing would catch it. An
/// exhaustive `match` in the trait impl means a new variant with no assigned
/// code is a compile error instead of a silent gap.
///
/// Implementors are expected to also implement [`std::error::Error`]: this
/// trait classifies values that already are errors, it is not a substitute
/// for being one.
pub trait Classify: std::error::Error {
    /// Stable one-cause code, e.g. `"EDEN-1204"`. One code, one cause,
    /// forever — never reused, never renumbered.
    /// It is the join key between a user's screenshot and a log line, so it must come
    /// from the variant, never be assembled at a call site.
    fn code(&self) -> &'static str;

    /// Which of the six categories this failure presents as.
    fn category(&self) -> Category;

    /// Whether, and how, this specific failure may be retried. Unlike `code`
    /// and `category`, this may depend on data the variant carries — a
    /// `RateLimited { retry_after }` variant computes
    /// `Retry::Automatic { after: retry_after }` from its own field.
    fn retry(&self) -> Retry;
}
