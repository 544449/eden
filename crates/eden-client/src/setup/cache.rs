//! `<profile>/cache/`: its size and clearing it.
//!
//! The folder holds derived, discardable files (the table cache,
//! the pipeline cache, the map-list cache). Every file in it is treated
//! alike: clearing removes them all and their writers regenerate them.
//!
//! # Links are never followed
//!
//! A symbolic link, or on Windows a junction (both report
//! `FileType::is_symlink`), is neither walked nor counted; clearing
//! removes the link itself, never what it points at. A `cache` that is
//! itself a link is not walked and not cleared. A folder swapped for a link
//! between the type check and the descent is followed once; only a process that
//! can already write the profile can do that.
//!
//! # Bounds
//!
//! - The size walk visits at most [`MAX_ENTRIES`] entries; past that, or
//!   when an entry cannot be read, or when the sum saturates, the size is a
//!   lower bound ([`CacheSize::complete`] is `false`, "at least").
//! - Clearing descends at most [`MAX_DEPTH`] folders; deeper ones are
//!   skipped and reported.
//! - A file that cannot be removed (in use, read-only, denied) is skipped
//!   and reported in [`Cleared::skipped`]; nothing panics, and the rest is
//!   still removed.

use std::io;
use std::path::{Path, PathBuf};

/// The cache folder's name in the profile root.
pub const CACHE_DIR: &str = "cache";
/// The most entries the size walk visits.
pub const MAX_ENTRIES: usize = 100_000;
/// The deepest folder nesting clearing descends.
pub const MAX_DEPTH: usize = 64;

/// `<profile>/cache/`.
pub fn cache_dir(profile_root: &Path) -> PathBuf {
    profile_root.join(CACHE_DIR)
}

/// The size of the cache folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CacheSize {
    /// The bytes of the regular files counted.
    pub bytes: u64,
    /// `false` when [`CacheSize::bytes`] is a lower bound ("at least").
    pub complete: bool,
}

/// One entry clearing left in place.
#[derive(Debug)]
pub struct Skipped {
    /// The entry.
    pub path: PathBuf,
    /// Why it was not removed.
    pub error: io::Error,
}

/// What [`clear`] did.
#[derive(Debug, Default)]
pub struct Cleared {
    /// Regular files removed.
    pub files_removed: u64,
    /// Their bytes (saturating).
    pub bytes_freed: u64,
    /// Every entry left in place, with why.
    pub skipped: Vec<Skipped>,
}

impl Cleared {
    fn skip(&mut self, path: &Path, error: io::Error) {
        self.skipped.push(Skipped {
            path: path.to_path_buf(),
            error,
        });
    }
}

/// The size of `dir` ([`MAX_ENTRIES`] at most): a missing folder, or one
/// that is a link or a file, is `0`, complete.
pub fn size(dir: &Path) -> CacheSize {
    size_capped(dir, MAX_ENTRIES)
}

fn size_capped(dir: &Path, max_entries: usize) -> CacheSize {
    let mut size = CacheSize {
        bytes: 0,
        complete: true,
    };
    if !is_real_dir(dir) {
        return size;
    }
    let mut pending = vec![dir.to_path_buf()];
    let mut walked: usize = 0;
    while let Some(current) = pending.pop() {
        let Ok(entries) = std::fs::read_dir(&current) else {
            size.complete = false;
            continue;
        };
        for entry in entries {
            if walked >= max_entries {
                size.complete = false;
                return size;
            }
            walked = walked.saturating_add(1);
            let Ok(entry) = entry else {
                size.complete = false;
                continue;
            };
            let Ok(kind) = entry.file_type() else {
                size.complete = false;
                continue;
            };
            if kind.is_symlink() {
                continue;
            }
            if kind.is_dir() {
                pending.push(entry.path());
                continue;
            }
            match entry.metadata() {
                Ok(meta) => {
                    if let Some(sum) = size.bytes.checked_add(meta.len()) {
                        size.bytes = sum;
                    } else {
                        size.bytes = u64::MAX;
                        size.complete = false;
                    }
                }
                Err(_) => size.complete = false,
            }
        }
    }
    size
}

/// Removes everything inside `dir`, not `dir` itself. A missing folder is
/// nothing to do; a `dir` that is a link or a file is reported and left.
pub fn clear(dir: &Path) -> Cleared {
    let mut out = Cleared::default();
    match std::fs::symlink_metadata(dir) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => out.skip(dir, e),
        Ok(meta) if !meta.is_dir() => out.skip(
            dir,
            io::Error::other("not a folder (a link or a file); not followed"),
        ),
        Ok(_) => {
            clear_contents(dir, 0, &mut out);
        }
    }
    out
}

/// Removes `dir`'s entries; `true` when it is now empty.
fn clear_contents(dir: &Path, depth: usize, out: &mut Cleared) -> bool {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) => {
            out.skip(dir, e);
            return false;
        }
    };
    let mut empty = true;
    for entry in entries {
        let entry = match entry {
            Ok(entry) => entry,
            Err(e) => {
                out.skip(dir, e);
                empty = false;
                continue;
            }
        };
        let path = entry.path();
        let removed = match entry.file_type() {
            Err(e) => Err(e),
            Ok(kind) if kind.is_symlink() => remove_link(&path),
            Ok(kind) if kind.is_dir() => {
                if depth >= MAX_DEPTH {
                    Err(io::Error::other("folders nested too deep; not descended"))
                } else if clear_contents(&path, depth.saturating_add(1), out) {
                    std::fs::remove_dir(&path)
                } else {
                    // What is left inside is already reported.
                    empty = false;
                    continue;
                }
            }
            Ok(_) => {
                let len = entry.metadata().map_or(0, |m| m.len());
                std::fs::remove_file(&path).map(|()| {
                    out.files_removed = out.files_removed.saturating_add(1);
                    out.bytes_freed = out.bytes_freed.saturating_add(len);
                })
            }
        };
        if let Err(e) = removed {
            out.skip(&path, e);
            empty = false;
        }
    }
    empty
}

/// Removes a link itself: a file link (and every unix link) by
/// `remove_file`, a Windows directory link or junction by `remove_dir`.
/// Neither follows the link.
fn remove_link(path: &Path) -> io::Result<()> {
    std::fs::remove_file(path).or_else(|e| std::fs::remove_dir(path).map_err(|_| e))
}

/// A folder that is not a link.
fn is_real_dir(dir: &Path) -> bool {
    std::fs::symlink_metadata(dir).is_ok_and(|m| m.is_dir())
}

/// Settings' button text: `Clear cache (12.3 MB)`, or `Clear cache
/// (at least 12.3 MB)` when the walk stopped early. The amount is
/// [`human_bytes`](super::machine::human_bytes)'s, which truncates, so a
/// lower bound is never rounded up.
pub fn clear_cache_label(size: CacheSize) -> String {
    let amount = super::machine::human_bytes(size.bytes);
    if size.complete {
        format!("Clear cache ({amount})")
    } else {
        format!("Clear cache (at least {amount})")
    }
}

#[cfg(test)]
mod tests;
