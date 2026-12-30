//! The chat on disk, per account (an opt-in local
//! chat log): Eden pref `EdenSaveChat`, **off by default**. With it on, the
//! keep ([`super::KeptChat`]: rows, sent log, fragment) is written to
//! `<chat dir>/<account key>/chat.txt` when the world goes (character select,
//! exit) and on every map change, and read back for the account's first
//! world. Turning it off stops the writing; nothing here ever deletes a file
//! (the player removes them).
//!
//! - **The chat dir** is [`CHAT_DIR`] in Eden's profile
//!   (`eden_base::profile`: `<profile>/Chat`).
//! - **The account key** is the SHA-256 of the account's `AtoC 7` `Guid`, its
//!   first 16 hex digits (`options::save::character_key`'s digest): no
//!   e-mail, name or `Guid` in a path; another account's files are another
//!   directory.
//! - **The file** is `eden_client::chat::disk`'s format; reading it is
//!   untrusted (bounded, invalid lines skipped). Reports name the path and
//!   the error only, never a unit of chat.

use std::path::{Path, PathBuf};

use eden_client::chat::disk;
use eden_client::session::flow::AccountId;

use super::KeptChat;
use eden_base::saved_file;

use eden_base::saved_file::Held;

use eden_base::saved_file::Saved;

/// The chat dir's name in Eden's local data directory.
pub const CHAT_DIR: &str = "Chat";
/// The file in an account's directory.
pub const CHAT_FILE: &str = "chat.txt";
/// The most bytes read of it: the most the format takes.
const MAX_FILE_BYTES: u64 = disk::MAX_FILE_BYTES as u64;

/// The chat dir; `None` in a test build (a test never touches the user's
/// files) or when the local data directory does not resolve (reported).
pub fn root() -> Option<PathBuf> {
    if cfg!(any(test, feature = "test-support")) {
        None
    } else {
        resolved_root()
    }
}

/// The chat dir this process uses: [`CHAT_DIR`] in the profile; `None`
/// without one (reported).
pub fn resolved_root() -> Option<PathBuf> {
    eden_base::profile::data_file(CHAT_DIR)
}

/// A keep holding one sent line, for the portable-profile test
/// (`eden_base::profile`'s tests).
#[cfg(any(test, feature = "test-support"))]
pub fn one_line_keep() -> KeptChat {
    KeptChat {
        sent: eden_client::chat::sent::SentLog::from_entries([vec![0x61]]),
        ..KeptChat::default()
    }
}

/// `account`'s file under the chat dir `root`.
pub fn account_file(root: &Path, account: AccountId) -> PathBuf {
    let digest = eden_link::game::sha256(&account.0);
    root.join(eden_client::options::save::character_key(&digest))
        .join(CHAT_FILE)
}

/// The keep in `path`; `None` when there is no file, or it does not read
/// (reported, and `held`).
pub fn load(path: &Path, held: &mut Held) -> Option<KeptChat> {
    let d = held.load(path, MAX_FILE_BYTES, disk::decode)?;
    if d.skipped > 0 {
        eden_base::report(&format_args!(
            "{}: {} chat lines did not read",
            path.display(),
            d.skipped
        ));
    }
    Some(KeptChat {
        lines: d.lines,
        sent: d.sent,
        // Whisper senders are third parties' names: memory only.
        whispers: eden_client::chat::sent::RecentWhispers::default(),
        draft: d.draft,
        whisper_name: Vec::new(),
        queued: Vec::new(),
    })
}

/// Writes `kept` to `path` (its directory made), whole or not at all; a
/// failure is reported. Not over a file that does not read: a `held` one, or
/// one this session never read (the option came on later).
pub fn save(path: &Path, kept: &KeptChat, held: &mut Held) {
    if !held.may_write(path) {
        return;
    }
    if let Saved::Unreadable(_) = saved_file::load(path, MAX_FILE_BYTES, disk::decode) {
        saved_file::name_held(path);
        return;
    }
    saved_file::write(path, &disk::encode(&kept.lines, &kept.sent, &kept.draft));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two accounts are two directories; neither path holds the `Guid`.
    #[test]
    fn accounts_have_their_own_hashed_directory() {
        let root = Path::new("chat");
        let a = account_file(root, AccountId([0xA1; 16]));
        let b = account_file(root, AccountId([0xB2; 16]));
        assert_ne!(a.parent(), b.parent());
        assert_eq!(a.file_name().and_then(|n| n.to_str()), Some(CHAT_FILE));
        let dir = a
            .parent()
            .and_then(Path::file_name)
            .and_then(|n| n.to_str());
        assert_eq!(dir.map(str::len), Some(16));
        assert!(!a.to_string_lossy().contains("a1a1a1a1a1a1a1a1a1"));
    }

    /// Saved, then loaded: the same keep; a missing file is none.
    #[test]
    fn a_saved_keep_loads_back() {
        let dir = std::env::temp_dir().join(format!("eden-chat-disk-{}", std::process::id()));
        let path = dir.join("acct").join(CHAT_FILE);
        assert!(load(&path, &mut Held::default()).is_none());
        let kept = KeptChat {
            lines: Vec::new(),
            sent: eden_client::chat::sent::SentLog::from_entries([vec![0x61]]),
            whispers: eden_client::chat::sent::RecentWhispers::default(),
            draft: vec![0x68],
            whisper_name: Vec::new(),
            queued: Vec::new(),
        };
        save(&path, &kept, &mut Held::default());
        let back = load(&path, &mut Held::default()).expect("written");
        assert_eq!(back.sent, kept.sent);
        assert_eq!(back.draft, kept.draft);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Catches the player's chat log replaced by this session's after it did
    /// not read, also once it reads again, and one that was never read because
    /// the option came on later.
    ///
    /// Fails if `save` does not ask `Held`, or does not look at the file.
    #[test]
    fn an_unreadable_chat_log_is_not_saved_over() {
        let dir = std::env::temp_dir().join(format!("eden-chat-held-{}", std::process::id()));
        let path = dir.join(CHAT_FILE);
        std::fs::create_dir_all(&dir).expect("dir");
        let bad = b"another version\n";
        std::fs::write(&path, bad).expect("write");
        save(&path, &one_line_keep(), &mut Held::default());
        assert_eq!(std::fs::read(&path).expect("read"), bad, "never read");
        let mut held = Held::default();
        assert!(load(&path, &mut held).is_none());
        save(&path, &one_line_keep(), &mut held);
        assert_eq!(std::fs::read(&path).expect("read"), bad);
        let good = disk::encode(&[], &one_line_keep().sent, &[0x62]);
        std::fs::write(&path, &good).expect("write");
        save(&path, &one_line_keep(), &mut held);
        assert_eq!(std::fs::read_to_string(&path).expect("read"), good);
        std::fs::remove_file(&path).expect("remove");
        save(&path, &one_line_keep(), &mut held);
        assert!(path.exists(), "gone: saved again");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
