//! The first launcher run when an earlier Eden left files behind
//! : the table as data, a plan that only looks, and an import
//! that only copies.
//!
//! - [`LEGACY_FILES`] is the table, one [`LegacyEntry`] per row.
//! - [`plan`] checks which entries exist in the legacy folder and what each
//!   would do. It reads **nothing but existence** ("Not now" reads
//!   nothing beyond the existence check).
//! - [`apply`] carries out the ticked rows: copies, the `eden-prefs.txt`
//!   conversion into `[prefs]`, the container used in place. **Sources are
//!   never deleted or changed**, and a target that exists is kept.
//! - [`decline`] is "Not now": it records `[import] offered = true` in the
//!   settings and does nothing else.
//!
//! Every operation takes explicit paths; nothing here resolves the real
//! local data folder (that is [`super::profile::legacy_dir`]).

use std::path::{Path, PathBuf};

use super::settings::{PREFS_FILE, PathKey, SETTINGS_FILE, Settings};

/// The folder under the account root that seeds each new account folder on
/// its first sign-in.
pub const IMPORTED_DIR: &str = "_imported";
/// The profile's cache folder.
pub const CACHE_DIR: &str = "cache";

/// What one legacy entry is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryKind {
    /// A file.
    File,
    /// A folder (copied recursively).
    Folder,
}

/// The default action for a row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Convert to TOML into `eden.toml [prefs]`.
    ConvertPrefs,
    /// Copy into the profile root.
    CopyToProfile,
    /// Copy into `<account root>/_imported/`.
    SeedAccounts,
    /// Copy into `<profile>/cache/`.
    CopyToCache,
    /// Copy into the first profile only; later profiles regenerate it.
    FirstProfileOnly,
    /// Point `[paths] container` at it; nothing is copied.
    UseInPlace,
    /// Left where it is (unticked).
    Leave,
}

/// One row of the table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LegacyEntry {
    /// Today's name in the legacy folder.
    pub name: &'static str,
    /// File or folder.
    pub kind: EntryKind,
    /// The default action.
    pub action: Action,
}

impl LegacyEntry {
    /// Whether the row is ticked by default: every row except a `Leave`.
    pub fn ticked_by_default(&self) -> bool {
        self.action != Action::Leave
    }
}

/// The import table, in its order.
pub const LEGACY_FILES: [LegacyEntry; 11] = [
    entry(PREFS_FILE, EntryKind::File, Action::ConvertPrefs),
    entry("eden-dev.txt", EntryKind::File, Action::CopyToProfile),
    entry(
        "eden-ui-pregame-layout.txt",
        EntryKind::File,
        Action::CopyToProfile,
    ),
    entry("eden-keybinds.txt", EntryKind::File, Action::SeedAccounts),
    entry("Templates", EntryKind::Folder, Action::SeedAccounts),
    entry("eden-ui-layout.txt", EntryKind::File, Action::SeedAccounts),
    entry("party-sort.txt", EntryKind::File, Action::SeedAccounts),
    entry("Chat", EntryKind::Folder, Action::Leave),
    entry("system-guid.dat", EntryKind::File, Action::FirstProfileOnly),
    entry("pipeline-cache.bin", EntryKind::File, Action::CopyToCache),
    entry("eden.container", EntryKind::Folder, Action::UseInPlace),
];

const fn entry(name: &'static str, kind: EntryKind, action: Action) -> LegacyEntry {
    LegacyEntry { name, kind, action }
}

/// Where an import lands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportTarget {
    /// The profile root.
    pub profile_root: PathBuf,
    /// The account-data root (default `<profile>/Accounts`).
    pub account_root: PathBuf,
    /// Whether this is the first profile, which alone takes the legacy
    /// `system-guid.dat`.
    pub first_profile: bool,
    /// Whether the profile already names a container (`[paths] container`).
    pub container_configured: bool,
}

/// What a planned row will do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Copy, convert or point at the source.
    Import,
    /// The target exists and is kept ("already present, kept").
    AlreadyPresent,
    /// A later profile: the entry is regenerated, not copied.
    Regenerate,
    /// Not imported (the unticked row).
    Leave,
}

/// One legacy entry found, and what it will do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedRow {
    /// The table row.
    pub entry: LegacyEntry,
    /// The entry in the legacy folder.
    pub source: PathBuf,
    /// Where it goes (`None` for `Leave`, `Regenerate` and `UseInPlace`).
    pub target: Option<PathBuf>,
    /// What it will do.
    pub outcome: Outcome,
    /// The dialog's tick; [`apply`] skips an unticked row.
    pub ticked: bool,
}

/// The rows the import screen shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    /// The legacy folder.
    pub legacy: PathBuf,
    /// One row per legacy entry found, in the table's order.
    pub rows: Vec<PlannedRow>,
}

/// What [`apply`] did.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Imported {
    /// The entries imported, by name.
    pub names: Vec<&'static str>,
    /// The prefs lines skipped by the conversion.
    pub skipped_prefs: Vec<String>,
}

/// Why an import failed part-way. Entries before the failing one stay
/// imported; no source was changed.
#[derive(Debug, thiserror::Error)]
#[error("{} -> {}: {source}", from.display(), to.display())]
pub struct ImportError {
    /// The source.
    pub from: PathBuf,
    /// The target.
    pub to: PathBuf,
    /// The error.
    pub source: std::io::Error,
}

/// The import screen shows when the profile has no `eden.toml` and the legacy folder
/// holds at least one entry of the table.
pub fn should_offer(legacy: &Path, profile_root: &Path) -> bool {
    !profile_root.join(SETTINGS_FILE).exists()
        && LEGACY_FILES
            .iter()
            .any(|e| exists_as(&legacy.join(e.name), e.kind))
}

/// The plan for `legacy` into `target`. Reads only existence.
pub fn plan(legacy: &Path, target: &ImportTarget) -> Plan {
    let rows = LEGACY_FILES
        .iter()
        .filter_map(|entry| {
            let source = legacy.join(entry.name);
            exists_as(&source, entry.kind).then(|| planned(*entry, source, target))
        })
        .collect();
    Plan {
        legacy: legacy.to_path_buf(),
        rows,
    }
}

fn planned(entry: LegacyEntry, source: PathBuf, target: &ImportTarget) -> PlannedRow {
    let profile = &target.profile_root;
    let destination = match entry.action {
        Action::ConvertPrefs => Some(profile.join(SETTINGS_FILE)),
        Action::CopyToProfile | Action::FirstProfileOnly => Some(profile.join(entry.name)),
        Action::SeedAccounts => Some(target.account_root.join(IMPORTED_DIR).join(entry.name)),
        Action::CopyToCache => Some(profile.join(CACHE_DIR).join(entry.name)),
        Action::UseInPlace | Action::Leave => None,
    };
    let outcome = match entry.action {
        Action::Leave => Outcome::Leave,
        Action::FirstProfileOnly if !target.first_profile => Outcome::Regenerate,
        Action::UseInPlace if target.container_configured => Outcome::AlreadyPresent,
        _ if destination.as_ref().is_some_and(|d| d.exists()) => Outcome::AlreadyPresent,
        _ => Outcome::Import,
    };
    let target = (outcome == Outcome::Import)
        .then_some(destination)
        .flatten();
    PlannedRow {
        entry,
        source,
        target,
        outcome,
        ticked: entry.ticked_by_default(),
    }
}

/// "Import": carries out every ticked row whose outcome is
/// [`Outcome::Import`], into `settings` and the target folders, and records
/// `[import]`. The caller saves `settings` to `<profile>/eden.toml`.
///
/// # Errors
///
/// [`ImportError`] for the first copy that fails.
pub fn apply(plan: &Plan, settings: &mut Settings) -> Result<Imported, ImportError> {
    let mut imported = Imported::default();
    for row in plan
        .rows
        .iter()
        .filter(|r| r.ticked && r.outcome == Outcome::Import)
    {
        match row.entry.action {
            Action::ConvertPrefs => {
                let text = read_text(&row.source).map_err(|source| ImportError {
                    from: row.source.clone(),
                    to: row.target.clone().unwrap_or_default(),
                    source,
                })?;
                imported.skipped_prefs = settings.migrate_prefs(&text).skipped;
            }
            Action::UseInPlace => {
                // A non-UTF-8 legacy path cannot be stored; the row is not
                // imported and the game-files screen/the port screen then ask, as after "Not now".
                if settings
                    .set_path(PathKey::Container, Some(&row.source))
                    .is_err()
                {
                    continue;
                }
            }
            Action::Leave => continue,
            Action::CopyToProfile
            | Action::SeedAccounts
            | Action::CopyToCache
            | Action::FirstProfileOnly => {
                let Some(to) = &row.target else { continue };
                copy_entry(&row.source, to, row.entry.kind)?;
            }
        }
        imported.names.push(row.entry.name);
    }
    settings.record_import(&imported.names);
    Ok(imported)
}

/// "Not now": `[import] offered = true` in `settings`, nothing else. The
/// caller saves `settings` to `<profile>/eden.toml`.
pub fn decline(settings: &mut Settings) {
    settings.record_import(&[]);
}

/// Copies a file or a folder, never over an existing file and never
/// following a symbolic link.
fn copy_entry(from: &Path, to: &Path, kind: EntryKind) -> Result<(), ImportError> {
    let fail = |from: &Path, to: &Path| {
        let (from, to) = (from.to_path_buf(), to.to_path_buf());
        move |source| ImportError { from, to, source }
    };
    match kind {
        EntryKind::File => copy_file(from, to).map_err(fail(from, to)),
        EntryKind::Folder => {
            std::fs::create_dir_all(to).map_err(fail(from, to))?;
            let entries = std::fs::read_dir(from).map_err(fail(from, to))?;
            for entry in entries {
                let entry = entry.map_err(fail(from, to))?;
                let file_type = entry.file_type().map_err(fail(from, to))?;
                let (src, dst) = (entry.path(), to.join(entry.file_name()));
                if file_type.is_dir() {
                    copy_entry(&src, &dst, EntryKind::Folder)?;
                } else if file_type.is_file() {
                    copy_file(&src, &dst).map_err(fail(&src, &dst))?;
                }
            }
            Ok(())
        }
    }
}

/// One file, kept when the target exists.
fn copy_file(from: &Path, to: &Path) -> std::io::Result<()> {
    if to.exists() {
        return Ok(());
    }
    if let Some(parent) = to.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::copy(from, to).map(|_| ())
}

/// A legacy text file, capped as `eden.toml` is.
fn read_text(path: &Path) -> std::io::Result<String> {
    let bytes = super::settings::read_capped(path)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e.to_string()))?
        .ok_or_else(|| std::io::Error::from(std::io::ErrorKind::NotFound))?;
    String::from_utf8(bytes).map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))
}

/// Whether `path` exists as a `kind` (a symbolic link is not followed).
fn exists_as(path: &Path, kind: EntryKind) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|m| match kind {
        EntryKind::File => m.is_file(),
        EntryKind::Folder => m.is_dir(),
    })
}

#[cfg(test)]
mod tests;
