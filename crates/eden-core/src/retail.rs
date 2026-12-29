//! Where the retail archive is on this machine.
//!
//! There is no default path. Every test, example and tool that needs the
//! archive asks this module, and a test skips with one visible line when it
//! answers `None`; `EDEN_REQUIRE_GAME_DAT=1` is what turns that skip into a
//! failure.

use std::path::PathBuf;

/// The environment variable naming the retail archive (the
/// archive file in the game install).
pub const GAME_DAT_ENV: &str = "EDEN_GAME_DAT";

/// The archive named by `EDEN_GAME_DAT`, or `None` when it is not set.
#[must_use]
pub fn game_dat_path() -> Option<PathBuf> {
    std::env::var_os(GAME_DAT_ENV).map(PathBuf::from)
}
