//! The chat window's `ChatState` preference: read when the window opens, written
//! when its state button changes it — the one value the client writes there. The
//! Options window's prefs share the store (`eden-cli`'s `options`); a write keeps
//! the other keys. Offline, Eden keeps it in the store below; a live session's
//! pref store is not wired. Only the state is kept: no text, no name.
//!
//! # The store
//!
//! **`[prefs]` in the profile's `eden.toml`** (`eden_client::setup::settings`),
//! or [`STORE_ENV`]'s path. Every reader and writer of the old
//! `eden-prefs.txt` lines (the Options model, the chat state, the hero
//! panels' places, the sound and focus prefs) goes through [`read_text`],
//! [`write_text`] and [`write_key`] here, and keeps the line codec it had:
//! [`read_text`] gives `[prefs]` as that text, the writes put it back.
//!
//! - **`eden-prefs.txt` is migrated once** ([`migrate`], at start): no
//!   `eden.toml` in the profile but an `eden-prefs.txt` → its lines become
//!   `[prefs]` and `eden.toml` is written; the old file is left as it was
//!   and never read again (`setup::settings::load_or_migrate`).
//! - **`EDEN_PREFS`**: a `.toml` path is read and written as TOML; any other
//!   path is the old format, **read only**, with a warning (nothing is ever
//!   written back to an old-format file).
//! - A TOML store that does not parse is reported and **not overwritten**.
//!
//! Eden-original; no reference-project provenance.

use std::path::{Path, PathBuf};
use std::sync::Once;

use eden_client::setup::settings::{
    Loaded, PREFS_FILE, PrefValue, SETTINGS_FILE, Settings, load_or_migrate,
};
use eden_ui::game::chat::ChatState;

/// The store's variable (a path), else [`SETTINGS_FILE`] in Eden's profile
/// (`crate::profile`).
pub const STORE_ENV: &str = "EDEN_PREFS";
/// The file's first line.
const HEADER: &str = eden_client::options::HEADER;
/// The pref's key: the client's own name for it.
const CHAT_STATE_KEY: &str = "ChatState";

/// Where the window's pref lives: the store, or none in a test build (a
/// test never reads or writes the user's file).
pub fn store() -> Option<PathBuf> {
    if cfg!(any(test, feature = "test-support")) {
        None
    } else {
        resolved_store()
    }
}

/// The store this process uses: [`STORE_ENV`]'s path, else the profile's
/// `eden.toml`; `None` without either (reported).
pub fn resolved_store() -> Option<PathBuf> {
    crate::profile::local_file(STORE_ENV, SETTINGS_FILE)
}

/// The one-time migration of the profile's `eden-prefs.txt`; call once at
/// start, after the profile is installed and before anything reads the
/// store. Reported; a failure leaves both files as they were.
pub fn migrate(profile_root: &Path) {
    match load_or_migrate(profile_root) {
        Ok((_, Loaded::Migrated(migration))) => crate::report(&format_args!(
            "prefs: {PREFS_FILE} migrated into {SETTINGS_FILE} ({} lines, {} skipped); \
             the old file is left as it was",
            migration.migrated,
            migration.skipped.len()
        )),
        Ok(_) => {}
        Err(error) => crate::report(&format_args!("prefs: {error}")),
    }
}

/// Whether `path` is a TOML store (its extension, any case).
fn is_toml(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("toml"))
}

/// The store at `path` as `eden-prefs.txt`'s lines: a TOML store's
/// `[prefs]`, an old-format file's own text. `None` when there is no file,
/// or a TOML one does not read (reported).
pub fn read_text(path: &Path) -> Option<String> {
    if !is_toml(path) {
        warn_old_format(path);
        return std::fs::read_to_string(path).ok();
    }
    match Settings::load(path) {
        Ok(settings) => settings.map(|s| s.prefs_text()),
        Err(error) => {
            crate::report(&format_args!("prefs: {error}; the defaults"));
            None
        }
    }
}

/// Makes the store's `[prefs]` hold exactly `text`'s lines (the Options
/// model's whole write); a failure is reported and changes nothing else.
pub fn write_text(path: &Path, text: &str) {
    edit(path, |settings| settings.set_prefs_text(text));
}

/// Sets `key` to `value` in the store at `path`, keeping its other keys (an
/// integer value stays an integer); a failure is reported and changes
/// nothing else.
pub fn write_key(path: &Path, key: &str, value: &str) {
    let value = value
        .parse::<i64>()
        .map_or_else(|_| PrefValue::Text(value.to_owned()), PrefValue::Int);
    edit(path, |settings| settings.set_pref(key, value));
}

/// Loads the TOML store (empty when missing), applies `change`, saves it
/// atomically. An old-format path, or a store that does not read, is not
/// written.
fn edit(path: &Path, change: impl FnOnce(&mut Settings)) {
    if !is_toml(path) {
        warn_old_format(path);
        return;
    }
    let mut settings = match Settings::load(path) {
        Ok(settings) => settings.unwrap_or_default(),
        Err(error) => {
            crate::report(&format_args!("prefs: {error}; not written"));
            return;
        }
    };
    change(&mut settings);
    if let Err(error) = settings.save(path) {
        crate::report(&format_args!("prefs: {error}"));
    }
}

/// An old-format `EDEN_PREFS` is read only; said once per process.
fn warn_old_format(path: &Path) {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        tracing::warn!(
            "prefs: EDEN_PREFS is not a .toml store; read as {PREFS_FILE}, never written"
        );
        tracing::debug!(path = %path.display(), "prefs: the old-format EDEN_PREFS store");
    });
}

/// The saved state at `path`; `None` when there is no file, no such line or
/// a value past the client's range (reported, never fatal).
pub fn load(path: &Path) -> Option<ChatState> {
    let text = read_text(path)?;
    match decode(&text) {
        Ok(state) => state,
        Err(why) => {
            crate::report(&format_args!("{}: {why}; the chat opens", path.display()));
            None
        }
    }
}

/// Writes `state` at `path`; a failure is reported and changes nothing else.
pub fn save(path: &Path, state: ChatState) {
    write_key(path, CHAT_STATE_KEY, &state.pref().to_string());
}

/// The file's state: the header first; unknown keys skipped (a later
/// Eden's); a bad `ChatState` value refuses the file.
fn decode(text: &str) -> Result<Option<ChatState>, String> {
    let mut lines = text.lines();
    if lines.next().map(str::trim) != Some(HEADER) {
        return Err(format!("not an `{HEADER}` file"));
    }
    let mut state = None;
    for line in lines.map(str::trim).filter(|l| !l.is_empty()) {
        let (key, value) = line.split_once(' ').unwrap_or((line, ""));
        if key == CHAT_STATE_KEY {
            let pref = value.trim().parse::<u32>().ok();
            state = Some(
                pref.and_then(ChatState::from_pref)
                    .ok_or_else(|| format!("{CHAT_STATE_KEY} {value:?}"))?,
            );
        }
    }
    Ok(state)
}

#[cfg(test)]
mod tests {
    use eden_ui::game::chat::ChatState;

    use super::{decode, load, read_text, save, write_key, write_text};

    /// Every state survives the store; a missing file or line is no state; a
    /// value past 4 or another file is refused.
    #[test]
    fn the_state_round_trips_through_the_file() {
        let dir = std::env::temp_dir().join(format!("eden-chat-prefs-{}", std::process::id()));
        let path = dir.join("prefs.toml");
        assert_eq!(load(&path), None, "no file");
        for state in [
            ChatState::Closed,
            ChatState::Open,
            ChatState::Quick,
            ChatState::OpenStyled,
            ChatState::Rage,
        ] {
            save(&path, state);
            assert_eq!(load(&path), Some(state));
        }
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(decode("eden-prefs 1\n"), Ok(None));
        assert_eq!(
            decode("eden-prefs 1\nLater 3\nChatState 0\n"),
            Ok(Some(ChatState::Closed))
        );
        assert!(decode("eden-prefs 1\nChatState 5\n").is_err());
        assert!(decode("eden-dev 1\nChatState 1\n").is_err());
    }

    /// The `EDEN_PREFS` rule: a `.toml` store is written as TOML (`[prefs]`,
    /// an integer staying an integer) and read back as the old lines; any
    /// other path is read as the old format and never written. A TOML store
    /// that does not parse is not overwritten.
    ///
    /// Fixture: an old-format file with a header and a line, a `.toml`
    /// store, a broken `.toml` store, in one temp folder.
    /// Fails when `edit` writes an old-format file as TOML, or saves defaults
    /// over a store that did not load.
    #[test]
    fn a_toml_store_is_written_and_an_old_one_only_read() {
        let dir = std::env::temp_dir().join(format!("eden-prefs-store-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("dir");

        let toml = dir.join("eden.toml");
        write_key(&toml, "ChatState", "2");
        write_key(&toml, "Email", "a@b.c");
        let text = std::fs::read_to_string(&toml).expect("written");
        assert!(text.contains("ChatState = 2"), "{text}");
        assert!(text.contains("Email = \"a@b.c\""), "{text}");
        assert_eq!(
            read_text(&toml).as_deref(),
            Some("eden-prefs 1\nChatState 2\nEmail a@b.c\n")
        );
        write_text(&toml, "eden-prefs 1\nChatState 3\n");
        assert_eq!(
            read_text(&toml).as_deref(),
            Some("eden-prefs 1\nChatState 3\n")
        );

        let old = dir.join("eden-prefs.txt");
        let before = "eden-prefs 1\nChatState 1\n";
        std::fs::write(&old, before).expect("write");
        assert_eq!(read_text(&old).as_deref(), Some(before));
        write_key(&old, "ChatState", "4");
        write_text(&old, "eden-prefs 1\n");
        assert_eq!(std::fs::read_to_string(&old).expect("read"), before);

        let broken = dir.join("broken.toml");
        std::fs::write(&broken, "[prefs\n").expect("write");
        write_key(&broken, "ChatState", "4");
        assert_eq!(std::fs::read_to_string(&broken).expect("read"), "[prefs\n");
        assert_eq!(read_text(&broken), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
