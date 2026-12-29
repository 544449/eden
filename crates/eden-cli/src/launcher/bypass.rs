//! Which starts show the launcher window. **Only a bare
//! start does**; any developer switch skips it, so every script, headless
//! shot and test of today behaves exactly as it did.
//!
//! A switch is either of:
//! - **any variable named `EDEN_*`** (ASCII case folded: Windows names are
//!   case-insensitive, and `std::env::var_os("EDEN_MAP")` finds `eden_map`
//!   there). Not a list of the mode-selecting ones: a list would miss the
//!   next variable a script sets, and a path variable alone (`EDEN_GAME_DAT`)
//!   is how today's scripts start the pregame.
//! - **any argument** left after Eden's own (`--profile`, `--container`,
//!   `--console`, stripped first): the client's grammar (`-image`,
//!   `-character`, …) and the retired live-dial flag all select today's
//!   dispatch.
//!
//! Read by `main` **before** the container order and the Options window's
//! switches are handed over. Neither writes the environment any more (the
//! container goes through `setup::profile::set_process_container`, the
//! switches through `eden_render::switches::set`), so only what the caller
//! set counts either way.
//!
//! Eden-original; no reference-project provenance.

use std::ffi::{OsStr, OsString};

/// The prefix of every Eden variable.
const PREFIX: &str = "EDEN_";

/// The switch this start was given (the smallest name, so the answer does
/// not depend on the environment's order), or `None` for a bare start.
pub(crate) fn developer_switch(
    env_names: impl IntoIterator<Item = OsString>,
    args: &[OsString],
) -> Option<String> {
    if let Some(arg) = args.first() {
        return Some(arg.to_string_lossy().into_owned());
    }
    env_names
        .into_iter()
        .filter(|name| is_eden_variable(name))
        .map(|name| name.to_string_lossy().into_owned())
        .min()
}

/// `EDEN_*`, ASCII case folded.
pub(crate) fn is_eden_variable(name: &OsStr) -> bool {
    name.to_str().is_some_and(|name| {
        name.get(..PREFIX.len())
            .is_some_and(|head| head.eq_ignore_ascii_case(PREFIX))
    })
}

#[cfg(test)]
mod tests;
