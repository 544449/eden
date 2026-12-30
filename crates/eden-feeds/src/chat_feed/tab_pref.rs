//! The chat's `ChatTab` preference, beside `ChatState` in the same store
//! ([`super::prefs`]): the last tab the player chose.

use std::path::Path;

use eden_client::chat::ChatTab;

use super::prefs;

/// The pref's key: the client's own name for it.
const KEY: &str = "ChatTab";

/// The kept tab; `None` without one, or when its value is no tab.
pub(super) fn load(path: &Path) -> Option<ChatTab> {
    let text = prefs::read_text(path)?;
    let value = text.lines().find_map(|line| {
        let (key, value) = line.trim().split_once(' ')?;
        (key == KEY).then_some(value)
    })?;
    ChatTab::from_index(value.trim().parse().ok()?)
}

/// Keeps `tab`; a failure is reported and changes nothing else.
pub(super) fn save(path: &Path, tab: ChatTab) {
    prefs::write_key(path, KEY, &tab.index().to_string());
}
