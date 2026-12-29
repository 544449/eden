//! The per-account files under Eden's local data directory: GWToolbox's stores
//! keep one directory each, one file an account.

use std::io::Read as _;
use std::path::{Path, PathBuf};

use eden_client::session::flow::AccountId;

/// `dir`'s root; `None` in a test build or when the local data directory
/// does not resolve (reported).
pub fn root(dir: &str) -> Option<PathBuf> {
    if cfg!(any(test, feature = "test-support")) {
        test_root()
    } else {
        crate::profile::data_file(dir)
    }
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// A test's own directory for [`root`]; unset, a test build touches no
    /// file.
    pub static TEST_ROOT: std::cell::RefCell<Option<PathBuf>> =
        const { std::cell::RefCell::new(None) };
}

/// The test's directory ([`TEST_ROOT`]).
#[cfg(any(test, feature = "test-support"))]
pub fn test_root() -> Option<PathBuf> {
    TEST_ROOT.with_borrow(Clone::clone)
}

/// A fresh, empty directory as this test thread's [`root`].
#[cfg(any(test, feature = "test-support"))]
#[allow(clippy::expect_used, reason = "a test's helper")]
pub fn set_test_root(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("eden-{label}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    TEST_ROOT.set(Some(dir.clone()));
    dir
}

/// No test directory outside a test build.
#[cfg(not(any(test, feature = "test-support")))]
pub const fn test_root() -> Option<PathBuf> {
    None
}

/// `account`'s file under `root`.
pub fn account_file(root: &Path, account: AccountId) -> PathBuf {
    let digest = eden_link::game::sha256(&account.0);
    root.join(format!(
        "{}.txt",
        eden_client::options::save::character_key(&digest)
    ))
}

/// `path`'s text, at most `max` bytes; `None` without a file.
pub fn read(path: &Path, max: u64) -> Option<String> {
    let mut text = String::new();
    std::fs::File::open(path)
        .ok()?
        .take(max)
        .read_to_string(&mut text)
        .map_err(|e| crate::report(&format_args!("{}: {e}", path.display())))
        .ok()?;
    Some(text)
}
