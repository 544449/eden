//! Android: Eden's own files live in the app's private folder; the shared
//! (external) folder keeps only what the user puts there by hand (`Gw.dat`,
//! `eden-env.txt`), the captures folder (bug reports and screenshots, for the
//! user to take off the phone) and a downloaded container.
//!
//! [`move_private`] moves what an earlier version left in the shared folder,
//! once: the profile (settings, lists, logs, system GUID, layouts) and the
//! stdout copy. The two folders are different file systems, so a move is a
//! copy, then a rename inside the private folder, then the removal of the
//! shared copy; a [`MOVED_MARKER`] in the moved profile says the removal is
//! still owed. Interrupted anywhere, the next start finishes or redoes it and
//! nothing is lost: the shared copy goes only after the private one is
//! complete.
//!
//! [`remove_old_logs`] then deletes, once, the logs earlier versions wrote:
//! they can hold what was typed on the on-screen keyboard.
//!
//! Eden-original; no reference-project provenance.

use std::path::{Path, PathBuf};

use eden_client::setup::profile::CONTAINER_DIR;
use eden_client::setup::settings::{PathKey, SETTINGS_FILE, Settings};

/// In a moved profile: the shared copy is not removed yet.
pub(crate) const MOVED_MARKER: &str = ".moved-from-shared";
/// The profile copy in progress, beside its final place.
const STAGING_SUFFIX: &str = ".moving";
/// The profile's folders that stay in the shared folder: the downloaded game
/// data (large, not private) and the captures (the user's way to the files).
const STAY_SHARED: [&str; 2] = [CONTAINER_DIR, crate::map_view::SHOTS_DIR];
/// The stdout copies `android_main` writes in the files folder.
pub(crate) const STDOUT_FILES: [&str; 2] = ["eden-stdout.txt", "eden-stdout.old.txt"];
/// In the private files folder: [`remove_old_logs`] is done.
const OLD_LOGS_MARKER: &str = ".old-logs-removed";

/// Moves the profile at `shared` to `private` (both profile roots) and each
/// of [`STDOUT_FILES`] from `shared_dir` to `private_dir`, as the module docs
/// say. Returns a line per step taken or refused, for the stdout copy.
pub(crate) fn move_private(
    (shared, private): (&Path, &Path),
    (shared_dir, private_dir): (&Path, &Path),
) -> Vec<String> {
    let mut lines = Vec::new();
    if let Err(error) = move_profile(shared, private, &mut lines) {
        lines.push(format!("profile not moved: {error}"));
    }
    for name in STDOUT_FILES {
        let (from, to) = (shared_dir.join(name), private_dir.join(name));
        if from.is_file()
            && let Err(error) = move_file(&from, &to)
        {
            lines.push(format!("{name} not moved: {error}"));
        }
    }
    lines
}

/// Deletes, once, the logs of earlier versions in the private folder: each of
/// [`STDOUT_FILES`] in `private_dir`, and in the logs folder of the profile
/// `private` the files with exactly a run log's name
/// ([`crate::log_file::is_run_log`]). Nothing else is touched. Called before
/// this run opens a log. After a failure the marker is not written, so the
/// next start tries again. Returns the line for the stdout copy.
pub(crate) fn remove_old_logs(private_dir: &Path, private: &Path) -> Option<String> {
    let marker = private_dir.join(OLD_LOGS_MARKER);
    if marker.exists() {
        return None;
    }
    let mut removed = 0_usize;
    let done = remove_logs(
        private_dir,
        &private.join(crate::launcher::profile::LOGS_DIR),
        &mut removed,
    )
    .and_then(|()| std::fs::write(&marker, b""));
    Some(match done {
        Ok(()) => format!("{removed} log files of earlier versions removed"),
        Err(error) => format!("{removed} log files of earlier versions removed, then: {error}"),
    })
}

fn remove_logs(private_dir: &Path, logs: &Path, removed: &mut usize) -> std::io::Result<()> {
    let mut old: Vec<PathBuf> = STDOUT_FILES
        .iter()
        .map(|name| private_dir.join(name))
        .filter(|path| path.is_file())
        .collect();
    if logs.is_dir() {
        for entry in std::fs::read_dir(logs)? {
            let entry = entry?;
            let named = entry
                .file_name()
                .to_str()
                .is_some_and(crate::log_file::is_run_log);
            if named && entry.file_type()?.is_file() {
                old.push(entry.path());
            }
        }
    }
    for path in old {
        std::fs::remove_file(path)?;
        *removed = removed.saturating_add(1);
    }
    Ok(())
}

fn move_profile(shared: &Path, private: &Path, lines: &mut Vec<String>) -> std::io::Result<()> {
    let marker = private.join(MOVED_MARKER);
    if private.is_dir() && !marker.is_file() {
        // Moved before, or a profile made here: the shared one is not touched.
        if has_private_files(shared)? {
            lines.push(format!(
                "{} still holds an earlier profile; {} is used",
                shared.display(),
                private.display()
            ));
        }
        return Ok(());
    }
    if !private.is_dir() {
        if !has_private_files(shared)? {
            return Ok(());
        }
        let staging = staging_of(private);
        if staging.exists() {
            std::fs::remove_dir_all(&staging)?;
        }
        copy_tree(shared, &staging, true)?;
        keep_shared_container(shared, &staging)?;
        std::fs::write(staging.join(MOVED_MARKER), b"")?;
        if let Some(parent) = private.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::rename(&staging, private)?;
        lines.push(format!(
            "moved the profile {} to {}",
            shared.display(),
            private.display()
        ));
    }
    remove_private_files(shared)?;
    std::fs::remove_file(&marker)?;
    Ok(())
}

/// `<private>.moving`.
fn staging_of(private: &Path) -> PathBuf {
    let mut name = private.as_os_str().to_owned();
    name.push(STAGING_SUFFIX);
    PathBuf::from(name)
}

/// Whether `dir` holds anything but the folders that stay shared.
fn has_private_files(dir: &Path) -> std::io::Result<bool> {
    if !dir.is_dir() {
        return Ok(false);
    }
    for entry in std::fs::read_dir(dir)? {
        if !stays_shared(&entry?.file_name()) {
            return Ok(true);
        }
    }
    Ok(false)
}

fn stays_shared(name: &std::ffi::OsStr) -> bool {
    STAY_SHARED.iter().any(|s| name == *s)
}

/// Copies `from` into `to` (made), files and folders; at the top level the
/// folders that stay shared are left out when `top` is set.
fn copy_tree(from: &Path, to: &Path, top: bool) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let name = entry.file_name();
        if top && stays_shared(&name) {
            continue;
        }
        let (src, dst) = (entry.path(), to.join(&name));
        if entry.file_type()?.is_dir() {
            copy_tree(&src, &dst, false)?;
        } else {
            std::fs::copy(&src, &dst)?;
        }
    }
    Ok(())
}

/// A container in the shared profile stays where it is: the moved settings
/// name it, unless they already name another one.
fn keep_shared_container(shared: &Path, staging: &Path) -> std::io::Result<()> {
    let container = shared.join(CONTAINER_DIR);
    if !container.is_dir() {
        return Ok(());
    }
    let path = staging.join(SETTINGS_FILE);
    let mut settings = Settings::load(&path)
        .map_err(std::io::Error::other)?
        .map_or_else(|| Settings::parse(""), Ok)
        .map_err(std::io::Error::other)?;
    let stored = settings.path(PathKey::Container);
    if stored.is_none() || stored.as_deref() == Some(container.as_path()) {
        settings
            .set_path(PathKey::Container, Some(&container))
            .map_err(std::io::Error::other)?;
        settings.save(&path).map_err(std::io::Error::other)?;
    }
    Ok(())
}

/// Removes everything in `dir` but the folders that stay shared.
fn remove_private_files(dir: &Path) -> std::io::Result<()> {
    if !dir.is_dir() {
        return Ok(());
    }
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        if stays_shared(&entry.file_name()) {
            continue;
        }
        if entry.file_type()?.is_dir() {
            std::fs::remove_dir_all(entry.path())?;
        } else {
            std::fs::remove_file(entry.path())?;
        }
    }
    Ok(())
}

/// Copies `from` to `to` through `<to>.moving` and a rename, then removes
/// `from`. A `to` already there of the same length is the earlier copy:
/// `from` only goes. One of another length is another file: both stay.
fn move_file(from: &Path, to: &Path) -> std::io::Result<()> {
    if to.exists() {
        if std::fs::metadata(to)?.len() != std::fs::metadata(from)?.len() {
            return Ok(());
        }
    } else {
        let staging = staging_of(to);
        std::fs::copy(from, &staging)?;
        std::fs::rename(&staging, to)?;
    }
    std::fs::remove_file(from)
}

#[cfg(test)]
mod tests;
