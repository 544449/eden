//! Eden's own command-line arguments:
//! `--profile <dir>`, `--container <dir>` and `--console`, taken out of the argument
//! list **before** `eden_client::parse` sees it: the client's grammar refuses
//! any switch the client does not know.
//!
//! - A flag given twice, or a path flag with no value after it, is a usage
//!   error (exit 2). A value that is itself one of these flags counts as no
//!   value.
//! - **Paths are not checked here.** Whether a relative one is allowed (only
//!   under the portable marker, against the Eden folder, never the working
//!   directory) is `eden_client::setup::profile`'s rule, applied when `main`
//!   resolves the profile; its refusal is a usage error too
//!   (`launcher::profile::StartError::is_usage`).
//! - Only whole tokens match: `--profile=x` is not this grammar and reaches
//!   the client's, which refuses it.
//!
//! Eden-original; no reference-project provenance.

use std::ffi::{OsStr, OsString};
use std::path::PathBuf;

use eden_client::setup::profile::{CONTAINER_FLAG, PROFILE_FLAG};

/// The console switch: a console for a run that has none.
pub(crate) const CONSOLE_FLAG: &str = "--console";

/// The Eden-only arguments found.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct EdenArgs {
    /// `--profile <dir>`, as given.
    pub(crate) profile: Option<PathBuf>,
    /// `--container <dir>`, as given.
    pub(crate) container: Option<PathBuf>,
    /// `--console`.
    pub(crate) console: bool,
}

/// Why the Eden-only arguments were refused. Carries no value the user
/// typed, as `eden_client::ArgsError` does not.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EdenArgsError {
    /// A path flag is the last token, or is followed by another Eden flag.
    MissingValue {
        /// The flag.
        flag: &'static str,
    },
    /// A flag appears twice.
    Repeated {
        /// The flag.
        flag: &'static str,
    },
}

impl std::fmt::Display for EdenArgsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::MissingValue { flag } => write!(f, "{flag} needs a folder after it"),
            Self::Repeated { flag } => write!(f, "{flag} is given more than once"),
        }
    }
}

/// Splits `raw` (the arguments after the executable) into Eden's own and
/// the rest, in order, for `eden_client::parse`.
///
/// # Errors
///
/// [`EdenArgsError`].
pub(crate) fn strip(
    raw: impl IntoIterator<Item = OsString>,
) -> Result<(EdenArgs, Vec<OsString>), EdenArgsError> {
    let mut eden = EdenArgs::default();
    let mut rest = Vec::new();
    let mut tokens = raw.into_iter().peekable();
    while let Some(token) = tokens.next() {
        let path_slot = if token == PROFILE_FLAG {
            Some((PROFILE_FLAG, &mut eden.profile))
        } else if token == CONTAINER_FLAG {
            Some((CONTAINER_FLAG, &mut eden.container))
        } else {
            None
        };
        if let Some((flag, slot)) = path_slot {
            if slot.is_some() {
                return Err(EdenArgsError::Repeated { flag });
            }
            let value = tokens
                .next_if(|next| !is_eden_flag(next))
                .ok_or(EdenArgsError::MissingValue { flag })?;
            *slot = Some(PathBuf::from(value));
        } else if token == CONSOLE_FLAG {
            if eden.console {
                return Err(EdenArgsError::Repeated { flag: CONSOLE_FLAG });
            }
            eden.console = true;
        } else {
            rest.push(token);
        }
    }
    Ok((eden, rest))
}

/// One of the three flags.
fn is_eden_flag(token: &OsStr) -> bool {
    [PROFILE_FLAG, CONTAINER_FLAG, CONSOLE_FLAG]
        .iter()
        .any(|f| token == OsStr::new(f))
}

#[cfg(test)]
mod tests;
