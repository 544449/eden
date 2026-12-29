//! The merchant's per-item list file (`eden_client::qol::merchant::HiddenItems`):
//! the list is read once from its file and written on each change.
//!
//! Source: GWToolbox++ `GameSettings.cpp` (`origin/dev` `090f4ef59`).

use eden_client::qol::merchant::HiddenItems;

use super::super::WorldUi;
use eden_base::saved_file::Held;

use eden_base::saved_file::Saved;

use eden_base::saved_file::lenient;

use eden_base::saved_file::write;

/// The merchant list's file (OURS: GWToolbox keeps it in its settings
/// file).
const MERCHANT_FILE: &str = "merchant_hidden.txt";
/// The most bytes read of it (`MAX_HIDDEN` ids are under 48 KiB).
const MAX_FILE_BYTES: u64 = 1 << 20;

/// The list's file; in a test build only in the test's own directory.
fn store() -> Option<std::path::PathBuf> {
    if cfg!(any(test, feature = "test-support")) {
        eden_base::account_store::test_root().map(|r| r.join(MERCHANT_FILE))
    } else {
        eden_base::profile::data_file(MERCHANT_FILE)
    }
}

/// The list file's state.
#[derive(Debug, Default)]
pub(super) struct MerchantHidden {
    /// The merchant list was read from its file.
    loaded: bool,
    /// Whether the file did not read: then not saved over.
    held: Held,
}

impl WorldUi {
    /// Each frame before the merchant's filters: the list read once
    /// from its file, written after a change; whether it changed.
    pub(in crate::world_ui) fn qol_merchant_list(&mut self) -> bool {
        let list = &mut self.hud.merchant_hidden;
        if !list.loaded {
            list.loaded = true;
            let saved = store().and_then(|p| {
                list.held
                    .load(&p, MAX_FILE_BYTES, lenient(HiddenItems::parse))
            });
            if let Some(saved) = saved {
                self.inventory_host.set_merchant_hidden(saved);
            }
        }
        if !self.inventory_host.take_merchant_hidden_changed() {
            return false;
        }
        if let Some(path) = store() {
            let mut text = self.inventory_host.merchant_hidden().to_text();
            // Once a held file reads, its items come in beside this
            // session's.
            let both = |on_disk: &str| HiddenItems::parse(&format!("{on_disk}\n{text}"));
            match list.held.before_save(&path, MAX_FILE_BYTES, lenient(both)) {
                Saved::Unreadable(_) => return true,
                Saved::Loaded(hidden) => {
                    text = hidden.to_text();
                    self.inventory_host.set_merchant_hidden(hidden);
                }
                Saved::Absent => {}
            }
            write(&path, &text);
        }
        true
    }
}

#[cfg(test)]
mod tests;
