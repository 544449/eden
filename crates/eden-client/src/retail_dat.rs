//! What the `#[ignore]` tests that read the retail archive share: the skip
//! when there is none, and the client's strings read back.

#![allow(
    clippy::panic,
    reason = "a test helper: a failed setup read fails the test"
)]

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::ui_art::RunContent;
use crate::ui_strings::{StringError, StringKey, StringService, UiText};

/// Says a test did not run, and why; fails it instead under
/// `EDEN_REQUIRE_GAME_DAT=1`.
pub(crate) fn skip(reason: &str) {
    let required = std::env::var_os("EDEN_REQUIRE_GAME_DAT").is_some_and(|v| v == "1");
    assert!(!required, "EDEN_REQUIRE_GAME_DAT=1 but {reason}");
    println!("SKIPPED -- NOT A PASS: {reason}");
}

/// `EDEN_GAME_DAT`; `None` after [`skip`] when it is not set.
pub(crate) fn game_dat() -> Option<PathBuf> {
    let path = eden_core::retail::game_dat_path();
    if path.is_none() {
        skip("EDEN_GAME_DAT is not set");
    }
    path
}

/// `key`'s text, or why there is none, waited for up to ten seconds.
pub(crate) fn one(s: &mut StringService, key: StringKey) -> Result<Arc<UiText>, StringError> {
    s.request(key);
    let start = Instant::now();
    loop {
        if let Some(landed) = s.poll().into_iter().find(|l| l.key == key) {
            return landed.result;
        }
        assert!(start.elapsed() < Duration::from_secs(10), "nothing landed");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// The text runs' characters; slots are left out.
pub(crate) fn plain(t: &UiText) -> String {
    with_slots(t, |_| String::new())
}

/// The text with each slot `n` as `{n}`.
pub(crate) fn slotted(t: &UiText) -> String {
    with_slots(t, |n| format!("{{{n}}}"))
}

/// The text with each slot as `slot` writes it.
pub(crate) fn with_slots(t: &UiText, slot: impl Fn(u8) -> String) -> String {
    t.rich()
        .runs
        .iter()
        .map(|r| match &r.content {
            RunContent::Text(c) => c.iter().collect::<String>(),
            RunContent::Slot(n) => slot(*n),
        })
        .collect()
}

/// Lower-case letters and digits only.
pub(crate) fn letters(s: &str) -> String {
    s.chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect()
}
