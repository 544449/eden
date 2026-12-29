//! The local pre-flight (the pre-flight screen, `Preflight`).
//! [`run`] answers `Request::RunPreflight` with the [`Finding`]s the machine
//! takes in `Event::PreflightDone`: a blocking one stops the start on the problem screen,
//! the others show on the mode screen.
//!
//! **Local and quick.** Nothing here opens a socket (this crate has no
//! `eden-link` edge). The checks read file metadata, open
//! the archive to read its header, MFT and directory (no payload), and read
//! the game executable. The only writes are the `4503` / `4504` probe's: a probe file
//! is created and deleted in a folder **that already exists**. A missing
//! folder is not created and not probed, because its writer makes it.
//!
//! | Code | Check | Reads |
//! |---|---|---|
//! | `5107` | the profile root or the container is translocated or inside a `.app` | the paths |
//! | `4503` | the profile root, account, log or captures folder, or a container folder that holds no container, fails the probe | the folders |
//! | `4504` | the container folder holds a container (its superblock) and fails the probe (a state) | the folder |
//! | `5115` | another Eden holds this profile's run marker (a warning) | the caller's [`Inputs::profile_in_use`] |
//! | `5102` | the source reads the archive and none is set, or the set path is not a file | metadata |
//! | `4501` | the archive's open fails with a sharing or lock violation (Windows error 32/33) | an open |
//! | `2501` | the archive's header, MFT or directory will not parse | `eden_store::LegacyArchiveSource::open` |
//! | `5402` | no game executable candidate, or it is not a file | metadata |
//! | `5403` | the game executable does not read, or is not a PE32 image | `ExeLinkInputs::from_exe` |
//! | `5401` | the game executable parses, but `BuildId` or the key blob does not extract | the same |
//! | `5116` | the game executable's build is above `NEWEST_KNOWN_BUILD` (a warning) | the build read |
//! | `5117` | a portable profile's container lies outside the Eden folder (a warning) | [`ProfileFacts`] |
//!
//! `4504`'s "the container opens" is read as "its folder holds a superblock"
//! (`setup::profile::holds_container`), the cheap test the launcher already
//! uses; opening the container would parse its index.
//!
//! The texts are [`catalogue`]'s. A path in a message goes
//! through [`Inputs::show`], so the caller redacts it.

use std::path::Path;

use super::catalogue::{self, Entry};
use super::machine::{Finding, ProfileFacts, SetupKind, needs_game_dat};
use super::profile::{holds_container, probe_existing, refuse_if_hostile};
use crate::session::{ExeInputsError, ExeLinkInputs};

/// What the pre-flight checks.
pub struct Inputs<'a> {
    /// The profile as the launcher has it now.
    pub profile: &'a ProfileFacts,
    /// The game executable candidate: the selected one, else the one beside
    /// the archive (the caller's rule, `EDEN_GAME_EXE` included).
    pub exe: Option<&'a Path>,
    /// `NEWEST_KNOWN_BUILD`.
    pub newest_known_build: u32,
    /// Another Eden holds this profile's run marker (`5115`).
    pub profile_in_use: bool,
    /// How a path appears in a message (the caller redacts it).
    pub show: &'a dyn Fn(&Path) -> String,
}

impl std::fmt::Debug for Inputs<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Inputs")
            .field("exe", &self.exe)
            .field("newest_known_build", &self.newest_known_build)
            .field("profile_in_use", &self.profile_in_use)
            .finish_non_exhaustive()
    }
}

/// Every check, in the table's order.
pub fn run(inputs: &Inputs<'_>) -> Vec<Finding> {
    let p = inputs.profile;
    let show = inputs.show;
    let mut out: Vec<Finding> = Vec::new();
    out.extend(hostile(p, show));
    out.extend(folders(p, show));
    if inputs.profile_in_use {
        out.push(finding(5115, None));
    }
    out.extend(game_dat(p, show));
    match exe(inputs.exe, show) {
        Ok(build) => out.extend(ceiling(build, inputs.newest_known_build)),
        Err(f) => out.push(f),
    }
    out.extend(outside_eden_folder(p));
    out
}

/// A finding of `code`, its reason followed by `detail`.
fn finding(code: u16, detail: Option<String>) -> Finding {
    let entry: Option<&Entry> = catalogue::entry(code);
    let reason = entry.map_or("", |e| e.reason);
    Finding {
        code,
        message: match detail {
            Some(detail) => format!("{reason} {detail}"),
            None => reason.to_owned(),
        },
        blocking: entry.is_some_and(Entry::blocking),
    }
}

/// `5107` for the profile root and the container.
pub fn hostile(p: &ProfileFacts, show: &dyn Fn(&Path) -> String) -> Vec<Finding> {
    [&p.root, &p.container]
        .into_iter()
        .filter(|path| refuse_if_hostile(path).is_err())
        .map(|path| finding(5107, Some(format!("({})", show(path)))))
        .collect()
}

/// `4503` for each of Eden's own folders that exists and refuses the
/// probe; for the container folder, `4504` when it holds a container.
pub fn folders(p: &ProfileFacts, show: &dyn Fn(&Path) -> String) -> Vec<Finding> {
    let mut out = Vec::new();
    for (label, dir) in [
        ("Settings folder", &p.root),
        ("Account data folder", &p.accounts),
        ("Log folder", &p.logs),
        ("Captures folder", &p.captures),
        ("Objective runs folder", &p.objective_runs),
    ] {
        if probe_existing(dir) == Some(false) {
            out.push(finding(4503, Some(format!("{label}: {}", show(dir)))));
        }
    }
    if probe_existing(&p.container) == Some(false) {
        out.push(if holds_container(&p.container) {
            finding(4504, None)
        } else {
            finding(
                4503,
                Some(format!("Game data folder: {}", show(&p.container))),
            )
        });
    }
    out
}

/// `5102`, `4501`, `2501`, when the source reads the archive.
pub fn game_dat(p: &ProfileFacts, show: &dyn Fn(&Path) -> String) -> Option<Finding> {
    if !needs_game_dat(p.source) {
        return None;
    }
    let Some(path) = p.game_dat.as_deref() else {
        return Some(finding(5102, Some("No Gw.dat is set.".to_owned())));
    };
    if !path.is_file() {
        return Some(finding(
            5102,
            Some(format!("Eden looked in: {}", show(path))),
        ));
    }
    if let Err(error) = std::fs::File::open(path)
        && is_locked(&error)
    {
        return Some(finding(4501, None));
    }
    eden_store::LegacyArchiveSource::open(path)
        .err()
        .map(|_| finding(2501, Some(format!("({})", show(path)))))
}

/// Windows' `ERROR_SHARING_VIOLATION` (32) or `ERROR_LOCK_VIOLATION` (33)
/// (the file locked). Elsewhere a lock is advisory and
/// an open does not fail on it.
fn is_locked(error: &std::io::Error) -> bool {
    cfg!(windows) && matches!(error.raw_os_error(), Some(32 | 33))
}

/// `5402`, `5403`, `5401` for the game executable candidate; its build when it
/// reads.
///
/// # Errors
///
/// The finding.
pub fn exe(path: Option<&Path>, show: &dyn Fn(&Path) -> String) -> Result<u32, Finding> {
    let Some(path) = path else {
        return Err(finding(5402, None));
    };
    if !path.is_file() {
        return Err(finding(
            5402,
            Some(format!("Eden looked in: {}", show(path))),
        ));
    }
    match ExeLinkInputs::from_exe(path) {
        Ok(inputs) => Ok(inputs.build_id()),
        Err(ExeInputsError::NoBuildId | ExeInputsError::Key(_)) => {
            Err(finding(5401, Some(format!("({})", show(path)))))
        }
        Err(_) => Err(finding(5403, Some(format!("({})", show(path))))),
    }
}

/// `5116` for a build above the ceiling; the text names both builds.
pub fn ceiling(build: u32, newest_known_build: u32) -> Option<Finding> {
    (build > newest_known_build).then(|| {
        finding(
            5116,
            Some(format!(
                "Gw.exe is build {build}; this Eden supports up to build {newest_known_build}."
            )),
        )
    })
}

/// `5117`: a portable profile whose container lies outside the Eden folder.
pub fn outside_eden_folder(p: &ProfileFacts) -> Option<Finding> {
    (p.kind == SetupKind::Portable && !p.container_inside_eden_folder).then(|| finding(5117, None))
}

#[cfg(test)]
mod tests;
