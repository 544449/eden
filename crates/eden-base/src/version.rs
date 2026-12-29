//! Eden's version string and the lines that say which client and which
//! folders this process uses.
//!
//! - **Eden's line:** `Eden <crate version> (<commit><dirty>)`, e.g. `Eden
//!   0.261227.3 (0123456789+)`: the day and which release of that day, the same on
//!   every platform (`Cargo.toml`); the commit and the mark are `build.rs`'s.
//! - **The client's line:** the selected game executable's build id, never a remembered
//!   number, as `Game build <N>` in Eden's own text: the client's own line (text
//!   `0x542`) is not reproduced.
//! - **The folders:** `Profile: <dir>` and `Game data: <dir> (<source>;
//!   <origin>)`. The provisioning record's origin does not exist yet,
//!   nor the read-only role: `origin not recorded` stands in.
//!   The account folder is not resolved anywhere yet and has no line.
//!
//! These lines head every run log. The version line in Options is the client's
//! and Eden's line joined, with the folders in its tooltip.
//!
//! Eden-original; no reference-project provenance.

use std::path::Path;
use std::sync::OnceLock;

/// The program's crate version, commit and dirty mark ([`hand_over`]).
static VALUES: OnceLock<[&str; 3]> = OnceLock::new();

/// The program hands over what it was built as, once, at its start.
pub fn hand_over(package: &'static str, commit: &'static str, dirty: &'static str) {
    let _ = VALUES.set([package, commit, dirty]);
}

/// Eden's own version string.
pub fn eden_version() -> String {
    let [package, commit, dirty] = VALUES.get().copied().unwrap_or(["unknown", "unknown", ""]);
    format_version(package, commit, dirty)
}

/// The version line's format.
pub fn format_version(package: &str, commit: &str, dirty: &str) -> String {
    format!("Eden {package} ({commit}{dirty})")
}

/// The client's line (Eden's text, module docs).
pub fn client_line(build: Option<u32>) -> String {
    match build {
        Some(build) => format!("Game build {build}"),
        None => "Game build: no Gw.exe selected".to_owned(),
    }
}

/// The folder lines (module docs): `profile` the profile root, `game_data`
/// the container path and its `[data] source` (`None`: not chosen).
pub fn folder_lines(
    profile: Option<&Path>,
    game_data: Option<(&Path, Option<&str>)>,
) -> [String; 2] {
    let profile = profile.map_or_else(
        || "Profile: none (Eden's files are not kept)".to_owned(),
        |p| format!("Profile: {}", p.display()),
    );
    let game_data = game_data.map_or_else(
        || "Game data: none".to_owned(),
        |(path, source)| {
            format!(
                "Game data: {} ({}; origin not recorded)",
                path.display(),
                source.unwrap_or("source not chosen")
            )
        },
    );
    [profile, game_data]
}

/// The run log's first line: Eden's version and the profile. The
/// client's build is not read this early (no game executable is opened before the
/// session), so it is not on this line.
pub fn header_line(profile: Option<&Path>) -> String {
    let [profile, _] = folder_lines(profile, None);
    format!("{}; {profile}", eden_version())
}
