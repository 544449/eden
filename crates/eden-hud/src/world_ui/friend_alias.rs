//! GWToolbox's friend aliases on whispers (`eden_client::friend_alias`) in
//! the world. Nothing is sent.
//!
//! - **The file** is under Eden's local data directory, per account:
//!   `FriendAliases/<key>.txt`, `<key>` as the account inventory's files (`super::account_inv`). A test build
//!   touches no file. Reports name the path and the error only.
//! - **Aliases**: the friend table is kept in the alias store as it
//!   changes; an incoming whisper's line gets the sender's alias by
//!   `EdenFriendAliasWhisper` (none by default).
//!
//! Eden-original glue; the rules are `eden_client::friend_alias`'s.

use eden_client::friend_alias::{self, AliasStore};
use eden_client::friends::FriendTable;
use eden_client::options::{EdenPref, PrefId};
use eden_client::session::flow::AccountId;

use super::account_inv::{account_file, root};
use eden_base::saved_file::Held;

use eden_base::saved_file::Saved;

use eden_base::saved_file::write;

/// The alias store directory's name in Eden's local data directory.
pub(crate) const ALIAS_DIR: &str = "FriendAliases";

/// The account's alias store.
#[derive(Debug, Default)]
pub(crate) struct FriendAliasHost {
    account: Option<AccountId>,
    aliases: AliasStore,
    /// The friend table's generation last kept.
    aliases_from: Option<u64>,
    /// Whether the account's file did not read: then not saved over.
    held: Held,
}

impl FriendAliasHost {
    /// GWToolbox's friend alias store, for the Obfuscator.
    pub(in crate::world_ui) const fn aliases(&self) -> &AliasStore {
        &self.aliases
    }

    /// The logged-in account: its alias store read.
    pub(crate) fn set_account(&mut self, account: AccountId) {
        if self.account == Some(account) {
            return;
        }
        self.account = Some(account);
        self.held = Held::default();
        self.aliases = root(ALIAS_DIR)
            .and_then(|r| {
                self.held.load(
                    &account_file(&r, account),
                    friend_alias::MAX_FILE_BYTES,
                    AliasStore::decode,
                )
            })
            .unwrap_or_default();
        self.aliases_from = None;
    }
}

impl super::WorldUi {
    /// The friend table into the alias store, when it changed (written when
    /// the store did).
    pub(super) fn alias_observe(&mut self, table: &FriendTable) {
        let host = &mut self.friend_alias;
        if host.aliases_from == Some(table.generation()) {
            return;
        }
        host.aliases_from = Some(table.generation());
        if host.aliases.observe(table)
            && let (Some(account), Some(r)) = (host.account, root(ALIAS_DIR))
        {
            let path = account_file(&r, account);
            // Once a held file reads, its store is taken in and the next
            // table change saves over it.
            match host
                .held
                .before_save(&path, friend_alias::MAX_FILE_BYTES, AliasStore::decode)
            {
                Saved::Unreadable(_) => return,
                Saved::Loaded(store) => {
                    host.aliases = store;
                    host.aliases_from = None;
                    return;
                }
                Saved::Absent => {}
            }
            write(&path, &host.aliases.encode());
        }
    }

    /// An incoming whisper's `line` from `sender`, with the sender's alias
    /// as `EdenFriendAliasWhisper` says (`AddFriendAliasToMessage`).
    pub(super) fn friend_alias_line(
        &mut self,
        sender: &[u16],
        table: &FriendTable,
        line: Vec<u16>,
    ) -> Vec<u16> {
        self.alias_observe(table);
        let m = self
            .options
            .prefs()
            .get(PrefId::Eden(EdenPref::FriendAliasWhisper));
        friend_alias::alias_for(table, &self.friend_alias.aliases, sender)
            .and_then(|alias| friend_alias::apply(&line, alias, m))
            .unwrap_or(line)
    }
}

#[cfg(test)]
mod tests {
    use eden_client::friend_alias::mode;
    use eden_client::friends::{FriendTable, category, status, whisper};
    use eden_client::options::{EdenPref, PrefId};

    use super::super::WorldUi;

    fn units(s: &str) -> Vec<u16> {
        s.encode_utf16().collect()
    }

    /// An incoming whisper keeps its line by default (GWToolbox's NONE);
    /// with Append the sender's alias follows the name. Catches the alias shown
    /// while off, or not shown when on.
    #[test]
    fn a_whisper_shows_the_alias_only_when_asked() {
        let mut ui = WorldUi::default();
        let mut table = FriendTable::default();
        let _ = table.add(
            category::FRIEND,
            status::ONLINE,
            [3; 16],
            &units("Mimi"),
            &units("Mia Stone"),
        );
        let w = whisper::IncomingWhisper {
            sender: units("Mia Stone"),
            text: units("hello"),
        };
        let line = whisper::line(&w).expect("a line");
        assert_eq!(ui.friend_alias_line(&w.sender, &table, line.clone()), line);
        ui.options
            .set_pref(PrefId::Eden(EdenPref::FriendAliasWhisper), mode::APPEND);
        let shown = ui.friend_alias_line(&w.sender, &table, line.clone());
        assert_ne!(shown, line);
        assert!(
            String::from_utf16_lossy(&shown).contains("Mia Stone (Mimi)"),
            "{}",
            String::from_utf16_lossy(&shown)
        );
    }

    /// A store file this build cannot decode is not saved over when the
    /// friend table changes; with no file, the change creates one. Catches an
    /// unreadable file replaced by the new store alone.
    #[test]
    fn an_undecodable_store_is_kept_and_an_absent_one_is_created() {
        use super::super::account_inv::{account_file, set_test_root};
        let account = eden_client::session::flow::AccountId([9; 16]);
        let dir = set_test_root("alias-held");
        let path = account_file(&dir, account);
        let mut table = FriendTable::default();
        let _ = table.add(
            category::FRIEND,
            status::ONLINE,
            [3; 16],
            &units("Mimi"),
            &units("Mia Stone"),
        );
        let bytes = b"not an alias store\n";
        std::fs::write(&path, bytes).expect("write");
        let mut ui = WorldUi::default();
        ui.friend_alias.set_account(account);
        ui.alias_observe(&table);
        assert_eq!(std::fs::read(&path).expect("read"), bytes);

        std::fs::remove_file(&path).expect("remove");
        let mut ui = WorldUi::default();
        ui.friend_alias.set_account(account);
        ui.alias_observe(&table);
        assert!(path.exists(), "created");
        super::super::account_inv::TEST_ROOT.set(None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
