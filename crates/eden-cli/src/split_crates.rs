//! The crates the program is split into, for the tests that read its sources.

use std::path::{Path, PathBuf};

/// Every crate of the program, bottom first.
const PROGRAM_CRATES: [&str; 9] = [
    "eden-base",
    "eden-mapdraw",
    "eden-session",
    "eden-figures",
    "eden-feeds",
    "eden-maps",
    "eden-world",
    "eden-hud",
    "eden-cli",
];

/// The workspace's `crates` folder.
fn crates() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

/// Each program crate's name and source folder.
pub(crate) fn sources() -> impl Iterator<Item = (&'static str, PathBuf)> {
    PROGRAM_CRATES
        .into_iter()
        .map(|name| (name, crates().join(name).join("src")))
}

/// A crate that builds on `eden-base` is part of the program: the walks over
/// its sources read it. Fails when a name is off the list.
#[test]
fn every_crate_on_eden_base_is_listed() {
    let mut unlisted = Vec::new();
    for entry in std::fs::read_dir(crates()).expect("crates").flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Ok(manifest) = std::fs::read_to_string(entry.path().join("Cargo.toml")) else {
            continue;
        };
        let mut table = "";
        let mut on_base = false;
        for line in manifest.lines() {
            if line.starts_with('[') {
                table = line.trim_end();
            } else if table.ends_with("dependencies]")
                && !table.ends_with("dev-dependencies]")
                && line.starts_with("eden-base")
            {
                on_base = true;
            }
        }
        if on_base && !PROGRAM_CRATES.contains(&name.as_str()) {
            unlisted.push(name);
        }
    }
    assert!(unlisted.is_empty(), "not in PROGRAM_CRATES: {unlisted:?}");
    for (name, src) in sources() {
        assert!(src.join("lib.rs").is_file(), "{name} has no src/lib.rs");
    }
}
