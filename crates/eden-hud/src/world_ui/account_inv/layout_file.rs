//! The live game's window placements: the client's windows from the
//! account, Eden's own in a local layout file
//! (`eden_ui::game::layout::LayoutFile`), one file per account beside the
//! profile's `eden.toml` (`<root>/<key>.txt`, `<root>` = [`LAYOUT_DIR`] in
//! the local data folder, `<key>` the account digest as
//! the account inventory's files).
//!
//! | Here | Client |
//! |---|---|
//! | [`LayoutHost::set_account_layout`] | the login resets every window, then the login's account blob (`AtoC 22`)'s `'w'` records set them (`eden_client::prefs::windows`): the account is the only store of the client's windows, applied at every login over whatever the tree holds |
//! | [`LayoutHost::frame`]'s account arm | a placement that changes an account window's row is handed out ([`LayoutHost::take_account_change`]) for the account save (`Flow::save_account_windows`, 30 s) and kept for the session's next maps |
//! | [`LayoutHost::frame`]'s file arm | Eden's own windows (`0xE0xx` keys) and the character's window keep the file: written the first frame its rows differ, adopted once when read (`Tree::apply_placements`) |
//!
//! The LOCAL window (window preference 0x4a) is kept nowhere, as the client
//! keeps it nowhere. Without an account layout (offline, before the
//! login's blob) every row stays in the file, as before.
//!
//! A row's visible bit is the pref's: an upload carries the login blob's bit
//! for each window (visible when the blob has no entry), except a remembered
//! dialog's (`eden_ui::game::layout::REMEMBERED_DIALOGS`), whose open and
//! close set it, as the client's dialog show does.

use std::collections::BTreeMap;
use std::path::PathBuf;

use eden_client::session::flow::AccountId;
use eden_ui::game::layout::{
    is_account_window, is_local_window, is_remembered_dialog, layout_from_wire, wire_from_layout,
};
use eden_ui::game::{LayoutFile, Tree, WindowKey};

use super::{account_file, root};
use eden_base::saved_file::Held;

use eden_base::saved_file::Saved;

use eden_base::saved_file::write;
use eden_feeds::world_request::AccountWindows;

/// The layout folder in Eden's local data.
pub const LAYOUT_DIR: &str = "UiLayout";
/// The effect monitor's serial in the blob's `'w'` record (window
/// preference `0x0c`), named in the log lines.
const EFFECTS_SERIAL: u32 = 5;
/// The most bytes read of a layout file (65 536 rows of under 64 bytes).
pub const MAX_LAYOUT_BYTES: u64 = 4 << 20;

/// The account's windows for this session.
#[derive(Debug)]
struct AccountLayout {
    /// The account windows' rows as they now stand.
    rows: LayoutFile,
    /// The login blob's visible bit per account window.
    visible: BTreeMap<WindowKey, bool>,
    /// To lay over the tree at the next frame.
    apply: bool,
}

/// The account's layout file and what the tree last matched.
#[derive(Debug, Default)]
pub struct LayoutHost {
    /// The account's file (`None`: no account yet, or no data folder).
    path: Option<PathBuf>,
    /// Whether the file did not read: then not saved over.
    held: Held,
    /// The file read for the account, to adopt at the next frame.
    pending: Option<LayoutFile>,
    /// The file's rows last read or written (`None`: nothing yet).
    saved: Option<LayoutFile>,
    /// The account's windows (`None`: no login blob yet).
    account: Option<AccountLayout>,
    /// A change for the account save, not yet taken.
    change: Option<AccountWindows>,
}

/// The rows the file keeps: all without an account layout, else Eden's
/// own and the character's window.
fn file_part(file: &LayoutFile, with_account: bool) -> LayoutFile {
    let mut out = file.clone();
    if with_account {
        out.rows
            .retain(|&k, _| !is_account_window(k) && !is_local_window(k));
    }
    out
}

/// The account windows' rows of `file`.
fn account_part(file: &LayoutFile) -> LayoutFile {
    LayoutFile {
        rows: file
            .rows
            .iter()
            .filter(|(k, _)| is_account_window(**k))
            .map(|(&k, &r)| (k, r))
            .collect(),
        ..LayoutFile::default()
    }
}

impl LayoutHost {
    /// The logged-in account: its file, read now and adopted next frame.
    pub fn set_account(&mut self, account: AccountId) {
        let path = root(LAYOUT_DIR).map(|r| account_file(&r, account));
        self.set_path(path);
    }

    /// The file at `path` (tests: a scratch file): read it, a malformed one
    /// reported and left alone (the windows then open at their defaults).
    pub fn set_path(&mut self, path: Option<PathBuf>) {
        self.held = Held::default();
        self.pending = path
            .as_deref()
            .and_then(|p| self.held.load(p, MAX_LAYOUT_BYTES, LayoutFile::decode));
        self.saved = None;
        self.path = path;
    }

    /// The login's account blob (`blob`, for its `'w'` records and their
    /// visible bits) and the session's rows when an earlier map already
    /// changed them (`session`; `None`: the blob's): laid over the tree at
    /// the next frame, whatever the file held.
    pub fn set_account_layout(&mut self, blob: &[u8], session: Option<&LayoutFile>) {
        use eden_client::prefs::{PrefLocation, windows};
        let (load, wire) = windows::read_windows(PrefLocation::Account, blob);
        // The effect monitor's entry (serial 5), for the log.
        let effects = wire.iter().find(|w| w.serial == EFFECTS_SERIAL);
        tracing::info!(
            ?load,
            entries = wire.len(),
            ?effects,
            session = session.is_some(),
            "account layout: the login blob's window entries"
        );
        let from_blob = layout_from_wire(wire.iter().map(|w| (w.serial, w.flags, w.edges)));
        let visible = from_blob
            .rows
            .iter()
            .map(|(&k, r)| (k, r.visible))
            .collect();
        let rows = session.map_or(from_blob, account_part);
        self.account = Some(AccountLayout {
            rows,
            visible,
            apply: true,
        });
    }

    /// Whether the tree holds the account's rows: the login blob's laid
    /// over it, or no account layout at all (offline).
    pub fn settled(&self) -> bool {
        self.account.as_ref().is_none_or(|a| !a.apply)
    }

    /// The account windows' change since the last call, for the save.
    pub fn take_account_change(&mut self) -> Option<AccountWindows> {
        self.change.take()
    }

    /// Each frame: a read file, then the account's rows, are laid over the
    /// tree; afterwards a change to the file's rows is written and a change
    /// to the account's is handed out.
    pub fn frame(&mut self, tree: &mut Tree) {
        let with_account = self.account.is_some();
        let pending = self.pending.take();
        let apply = self.account.as_ref().is_some_and(|a| a.apply);
        if pending.is_some() || apply {
            let local = pending.as_ref().map_or_else(
                || file_part(tree.placements(), with_account),
                |f| file_part(f, with_account),
            );
            let mut merged = local.clone();
            if let Some(a) = self.account.as_mut() {
                merged
                    .rows
                    .extend(a.rows.rows.iter().map(|(&k, &r)| (k, r)));
                a.apply = false;
            }
            tree.apply_placements(&merged);
            if pending.is_some() {
                self.saved = Some(local);
            }
            return;
        }
        let now = tree.placements().clone();
        if let Some(a) = self.account.as_mut() {
            let rows = account_part(&now);
            if rows.rows != a.rows.rows {
                let wire = wire_from_layout(&rows, |k| {
                    rows.rows
                        .get(&k)
                        .filter(|_| is_remembered_dialog(k))
                        .map_or_else(|| a.visible.get(&k).copied().unwrap_or(true), |r| r.visible)
                });
                let effects = wire.iter().find(|w| w.0 == EFFECTS_SERIAL);
                // The windows whose rows differ: `(key, before, now)`.
                let moved: Vec<_> = rows
                    .rows
                    .iter()
                    .filter(|(k, r)| a.rows.rows.get(k) != Some(r))
                    .map(|(k, r)| (k.0, a.rows.rows.get(k).copied(), Some(*r)))
                    .chain(
                        a.rows
                            .rows
                            .iter()
                            .filter(|(k, _)| !rows.rows.contains_key(k))
                            .map(|(k, r)| (k.0, Some(*r), None)),
                    )
                    .collect();
                tracing::info!(
                    entries = wire.len(),
                    ?effects,
                    ?moved,
                    "account layout: a window moved; handed to the account save"
                );
                a.rows = rows.clone();
                self.change = Some(AccountWindows { rows, wire });
            }
        }
        let Some(path) = self.path.as_deref() else {
            return;
        };
        let local = file_part(&now, with_account);
        let unchanged = self.saved.as_ref().map_or_else(
            || local.rows.is_empty() && local == LayoutFile::default(),
            |s| *s == local,
        );
        if unchanged {
            return;
        }
        match self
            .held
            .before_save(path, MAX_LAYOUT_BYTES, LayoutFile::decode)
        {
            Saved::Unreadable(_) => {}
            // The file reads again: its rows, this session's over them.
            Saved::Loaded(mut file) => {
                file.rows.extend(&local.rows);
                file.columns.extend(&local.columns);
                file.resize_mode = local.resize_mode;
                write(path, &file.encode());
            }
            Saved::Absent => write(path, &local.encode()),
        }
        self.saved = Some(local);
    }
}

#[cfg(test)]
mod tests;
