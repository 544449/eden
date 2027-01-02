//! The launcher's pure logic: where the profile and the
//! container are, the settings file, the import of an earlier Eden's
//! files, the run marker ([`marker`]), the launcher's state machine
//! ([`machine`]), the failure catalogue and the local pre-flight (
//! [`catalogue`], [`preflight`]) and Settings' reset and cache clearing
//! ([`reset`], [`cache`]). `eden-cli` resolves its profile, settings and marker
//! through these; no window, no socket.

pub mod art;
pub mod cache;
pub mod catalogue;
// Check / repair's check on worker threads.
pub mod check;
// The download screen "Download game data" on a worker thread.
pub mod download;
pub mod gaps;
pub mod import;
// The launcher's one-line field (Win32 EDIT behaviour).
pub mod line_edit;
pub mod machine;
pub mod marker;
// The port screen's Port on a worker thread.
pub mod port;
pub mod preflight;
pub mod profile;
// An older container's download-form maps stored again bloated.
pub mod rebloat;
pub mod reset;
pub mod settings;

#[cfg(test)]
mod test_dir;
