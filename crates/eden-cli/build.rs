//! Eden's commit, fixed at build time: `EDEN_COMMIT` (10
//! hex digits, or `unknown`) and `EDEN_DIRTY` (`+` when the tree had
//! uncommitted changes, else empty), through `cargo:rustc-env`, for
//! `src/version.rs`. The choice is `src/build_info.rs`'s; this file only
//! runs the two read-only `git` commands and tells cargo when to run again.
//! It also checks the crate's version and, for Windows, links the version
//! resource and the icon (`src/win_version.rs`) into the executable.
//!
//! - `git --no-optional-locks status`: a status that refreshes the index
//!   would write to the repository; this one does not.
//! - **Reruns** when `EDEN_BUILD_COMMIT` changes, or `.git`'s `HEAD`, the
//!   ref it names, or `packed-refs` (a worktree's `HEAD` in its own git dir,
//!   its refs in the common one). Only this leaf crate rebuilds on a new
//!   commit. The dirty mark is as of the last rerun: an edit alone does not
//!   rerun this script.
//!
//! Eden-original; no reference-project provenance.

use std::path::{Path, PathBuf};
use std::process::Command;

#[path = "src/build_info.rs"]
mod build_info;
#[path = "src/win_version.rs"]
mod win_version;

/// The release script's variable.
const RELEASE_VAR: &str = "EDEN_BUILD_COMMIT";

fn main() {
    println!("cargo:rerun-if-env-changed={RELEASE_VAR}");
    let manifest = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap_or_default());
    for path in git_watch_paths(&manifest) {
        println!("cargo:rerun-if-changed={}", path.display());
    }
    let release = std::env::var(RELEASE_VAR).ok();
    let rev_parse = git(&manifest, &["rev-parse", "--short=10", "HEAD"]);
    let status = rev_parse
        .as_ref()
        .and_then(|_| git(&manifest, &["--no-optional-locks", "status", "--porcelain"]));
    let (commit, dirty) =
        build_info::choose(release.as_deref(), rev_parse.as_deref(), status.as_deref());
    println!("cargo:rustc-env=EDEN_COMMIT={commit}");
    println!("cargo:rustc-env=EDEN_DIRTY={dirty}");
    windows_resources();
}

/// The icon, every size in one file.
const ICON: &str = "assets/eden.ico";

/// The version's form, and the resources the MSVC linker puts into the
/// executable.
fn windows_resources() {
    println!("cargo:rerun-if-changed={ICON}");
    let version = env!("CARGO_PKG_VERSION");
    let Some(numbers) = build_info::windows_version(version) else {
        println!("cargo::error=the version {version} is not 0.<yymmdd>.<1 to 99>");
        return;
    };
    let target = |key: &str| std::env::var(key).unwrap_or_default();
    if target("CARGO_CFG_TARGET_OS") != "windows" || target("CARGO_CFG_TARGET_ENV") != "msvc" {
        return;
    }
    let icon = match std::fs::read(ICON) {
        Ok(icon) => icon,
        Err(e) => {
            println!("cargo::error={ICON}: {e}");
            return;
        }
    };
    let Some(icons) = win_version::icons(&icon) else {
        println!("cargo::error={ICON} is not an icon file");
        return;
    };
    let resources = [win_version::resource(version, numbers), icons].concat();
    let path = PathBuf::from(target("OUT_DIR")).join("eden.res");
    match std::fs::write(&path, resources) {
        Ok(()) => println!("cargo:rustc-link-arg-bins={}", path.display()),
        Err(e) => println!("cargo::error=the resources: {e}"),
    }
}

/// `git -C <dir> <args>`'s stdout when it ran and exited 0.
fn git(dir: &Path, args: &[&str]) -> Option<String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

/// The files whose change means a new commit: `HEAD`, the ref it names and
/// `packed-refs`, each only when it exists (a missing path would make cargo
/// rerun every build).
fn git_watch_paths(manifest: &Path) -> Vec<PathBuf> {
    let Some(git_dir) = manifest.ancestors().find_map(git_dir_of) else {
        return Vec::new();
    };
    let common = std::fs::read_to_string(git_dir.join("commondir"))
        .ok()
        .map_or_else(|| git_dir.clone(), |rel| git_dir.join(rel.trim()));
    let head = git_dir.join("HEAD");
    let mut paths = vec![head.clone(), common.join("packed-refs")];
    if let Ok(text) = std::fs::read_to_string(&head)
        && let Some(name) = text.trim().strip_prefix("ref: ")
    {
        paths.push(git_dir.join(name));
        paths.push(common.join(name));
    }
    paths.retain(|p| p.is_file());
    paths
}

/// `dir/.git` as a git directory: the folder itself, or the `gitdir:` a
/// worktree's `.git` file names.
fn git_dir_of(dir: &Path) -> Option<PathBuf> {
    let dot = dir.join(".git");
    if dot.is_dir() {
        return Some(dot);
    }
    let text = std::fs::read_to_string(&dot).ok()?;
    let named = PathBuf::from(text.trim().strip_prefix("gitdir:")?.trim());
    Some(if named.is_absolute() {
        named
    } else {
        dir.join(named)
    })
}
