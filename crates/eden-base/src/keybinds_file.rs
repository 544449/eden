//! Eden's local key binds file.

use std::sync::{Mutex, PoisonError};

use eden_client::keybinds::{KeyBinds, KeyBindsFile};

use crate::saved_file::{self, Held};

/// The Eden-local key binds file (the third binds source:
/// never uploaded, never a `'K'` record) in Eden's local data directory
/// (`crate::profile`).
pub const KEYBINDS_FILE: &str = "eden-keybinds.txt";

/// Where the local binds file is; `None` (reported): no local file is
/// read.
pub fn keybinds_path() -> Option<std::path::PathBuf> {
    crate::profile::data_file(KEYBINDS_FILE)
}

/// The binds offline: the client's defaults, patched by Eden's local file
/// when there is one.
pub fn key_binds() -> KeyBinds {
    let mut binds = KeyBinds::defaults();
    if let Some(file) = read_keybinds() {
        binds.apply_file(&file);
    }
    binds
}

/// Whether the local binds file did not read when it was last read, for
/// every reader of the process: the Options then do not save over it.
static KEYBINDS_HELD: Mutex<Held> = Mutex::new(Held::NONE);

/// Eden's local binds file; `None` without one, or for one that does not
/// read (reported, and held).
pub fn read_keybinds() -> Option<KeyBindsFile> {
    let path = keybinds_path()?;
    let mut held = KEYBINDS_HELD.lock().unwrap_or_else(PoisonError::into_inner);
    read_keybinds_at(&path, &mut held)
}

/// Writes the local binds file, but not over one that did not read.
pub fn save_keybinds(file: &KeyBindsFile) {
    if let Some(path) = keybinds_path() {
        let mut held = KEYBINDS_HELD.lock().unwrap_or_else(PoisonError::into_inner);
        save_keybinds_at(&path, &mut held, file);
    }
}

/// [`read_keybinds`] of the file at `path`.
pub fn read_keybinds_at(path: &std::path::Path, held: &mut Held) -> Option<KeyBindsFile> {
    /// The most bytes read (a full file is a few KiB).
    const MAX_BYTES: u64 = 1 << 20;
    held.load(path, MAX_BYTES, KeyBindsFile::decode)
}

/// [`save_keybinds`] to the file at `path`.
pub fn save_keybinds_at(path: &std::path::Path, held: &mut Held, file: &KeyBindsFile) {
    if held.may_write(path) {
        saved_file::write(path, &file.encode());
    }
}
