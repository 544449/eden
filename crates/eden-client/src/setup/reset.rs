//! The home screen → Settings' two actions carried out:
//! "Reset Eden settings" and "Clear cache (`<size>`)". [`carry_out`] is what
//! The launcher wiring calls for [`Request::ResetSettings`] and
//! [`Request::ClearCache`]; [`machine`](super::machine) stays pure.
//!
//! # The reset
//!
//! [`reset_settings`] reads `<profile>/eden.toml`, keeps its bytes as
//! `eden.toml.bak-<YYYYMMDD-HHMMSS>` and replaces `eden.toml` with the
//! defaults plus the old `[paths]` and `[data]` tables
//! ([`Settings::reset_keeping_locations`]), so the next start reads
//! defaults and the same folders.
//!
//! - **The stamp is UTC**, as the log file's name is.
//! - **`eden.toml` is never absent.** The backup is written first, with
//!   `create_new`, synced; then the new file replaces the old one through
//!   [`write_atomic`]. The observable result is the rename (the `.bak`
//!   holds the old bytes exactly); an interruption at any point leaves a
//!   valid `eden.toml`, so the next start can neither lose the folder
//!   choices nor re-migrate `eden-prefs.txt` (it is migrated only when
//!   `eden.toml` is missing).
//! - **An existing backup of that name is never overwritten**: the reset
//!   is refused with `AlreadyExists` (a second reset in the same second).
//! - **A file that does not read or parse is not reset** (its error is
//!   returned, nothing is written): its folder choices cannot be carried,
//!   and a file that does not parse is never overwritten.
//! - The container, the account folders, `system-guid.dat`, the logs,
//!   `eden-prefs.txt` and the portable marker are not touched: only
//!   `eden.toml` and the new backup are written.
//! - The caller replaces its in-memory settings with [`Reset::settings`];
//!   saving an older copy afterwards would undo the reset.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use super::cache::{self, Cleared};
use super::machine::Request;
use super::settings::{SETTINGS_FILE, Settings, SettingsError, read_capped, write_atomic};

/// What [`reset_settings`] did.
#[derive(Debug, Clone)]
pub struct Reset {
    /// The backup written; `None` when there was no `eden.toml` (nothing
    /// to reset, nothing written).
    pub backup: Option<PathBuf>,
    /// The settings now in `eden.toml`.
    pub settings: Settings,
}

/// What [`carry_out`] did.
#[derive(Debug)]
pub enum Outcome {
    /// [`Request::ResetSettings`].
    Reset(Result<Reset, SettingsError>),
    /// [`Request::ClearCache`]; re-measure with [`cache::size`] for the
    /// button, since a skipped file is still there.
    Cleared(Cleared),
}

/// Carries out a Settings request against `profile_root`; `None` for every
/// other request. `now` stamps the reset's backup.
pub fn carry_out(request: &Request, profile_root: &Path, now: SystemTime) -> Option<Outcome> {
    match request {
        Request::ResetSettings => {
            let unix_seconds = now
                .duration_since(SystemTime::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs());
            Some(Outcome::Reset(reset_settings(profile_root, unix_seconds)))
        }
        Request::ClearCache => Some(Outcome::Cleared(cache::clear(&cache::cache_dir(
            profile_root,
        )))),
        _ => None,
    }
}

/// The reset of `<profile_root>/eden.toml` (see the module docs).
///
/// # Errors
///
/// [`Settings::load`]'s for the current file; [`SettingsError::Io`] for the
/// backup (`AlreadyExists` when a backup of that name exists) or the
/// replacement.
pub fn reset_settings(profile_root: &Path, unix_seconds: u64) -> Result<Reset, SettingsError> {
    let path = profile_root.join(SETTINGS_FILE);
    let Some(bytes) = read_capped(&path)? else {
        return Ok(Reset {
            backup: None,
            settings: Settings::new(),
        });
    };
    let text =
        std::str::from_utf8(&bytes).map_err(|_| SettingsError::NotUtf8 { path: path.clone() })?;
    let fresh = Settings::parse(text)?.reset_keeping_locations();
    let backup = profile_root.join(backup_name(unix_seconds));
    write_new(&backup, &bytes).map_err(|source| SettingsError::Io {
        path: backup.clone(),
        source,
    })?;
    write_atomic(&path, fresh.to_text().as_bytes()).map_err(|source| SettingsError::Io {
        path: path.clone(),
        source,
    })?;
    Ok(Reset {
        backup: Some(backup),
        settings: fresh,
    })
}

/// `eden.toml.bak-<YYYYMMDD-HHMMSS>` for `unix_seconds`, in UTC.
#[allow(
    clippy::integer_division,
    clippy::arithmetic_side_effects,
    reason = "a day, an hour and a minute of seconds: whole-number splits of a u64"
)]
pub fn backup_name(unix_seconds: u64) -> String {
    let days = i64::try_from(unix_seconds / 86_400).unwrap_or(i64::MAX);
    let (year, month, day) = crate::daily_quests::civil(days);
    let rest = unix_seconds % 86_400;
    format!(
        "{SETTINGS_FILE}.bak-{year:04}{month:02}{day:02}-{:02}{:02}{:02}",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    )
}

/// Writes `bytes` to a file that must not exist yet, synced.
fn write_new(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

#[cfg(test)]
mod tests;
