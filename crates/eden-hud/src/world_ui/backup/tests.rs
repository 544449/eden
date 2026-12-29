use std::path::{Path, PathBuf};

use eden_client::qol::backup::{self as rules, Kinds};

use super::{
    WAITING_DIR, WAITING_DIRS, collect, create, place_restored, put_in_place, restore, write_back,
};
use crate::world_ui::test_support::plain_1280x800 as tree;

/// A fresh folder under the temp dir.
fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("eden-backup-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("scratch folder");
    dir
}

fn put(root: &Path, name: &str, data: &[u8]) {
    let path = root.join(name);
    std::fs::create_dir_all(path.parent().expect("a parent")).expect("folders");
    std::fs::write(path, data).expect("a file");
}

/// A whole restore: the worker's half, the frame's files, the next start.
fn restore_all(zip: &Path, folder: &Path) -> bool {
    let done = restore(zip, folder);
    place_restored(folder);
    done.held
        .into_iter()
        .fold(done.whole, |whole, (path, data)| {
            write_back(&path, data) && whole
        })
}

/// `collect_files`: the filter's files, `backups/` skipped, names sorted.
#[test]
fn collect_takes_the_filters_files_but_not_the_backups() {
    let root = scratch("collect");
    put(&root, "Eden.ini", b"a");
    put(&root, "notes/note.txt", b"b");
    put(&root, "icon.png", b"c");
    put(&root, "beep.wav", b"d");
    put(&root, "backups/auto_x.zip", b"e");
    put(&root, "backups/old.ini", b"f");
    let names = |kinds| {
        collect(&root, kinds)
            .expect("a folder")
            .into_iter()
            .map(|e| e.name)
            .collect::<Vec<_>>()
    };
    assert_eq!(names(Kinds::TEXT_ONLY), ["Eden.ini", "notes/note.txt"]);
    let all = Kinds {
        text: true,
        image: true,
        audio: true,
    };
    assert_eq!(
        names(all),
        ["Eden.ini", "beep.wav", "icon.png", "notes/note.txt"]
    );
    assert!(collect(&root.join("missing"), all).is_none());
    let _ = std::fs::remove_dir_all(&root);
}

/// "Create backup now..." then "Restore Now": the files come back, the
/// info entry with them; a file that is not a ZIP restores nothing.
#[test]
fn a_backup_restores_into_the_settings_folder() {
    let root = scratch("round");
    put(&root, "Eden.ini", b"[x]\ny=1\n");
    put(&root, "lists/a.json", b"{}");
    let zip = root.join("backups").join("b.zip");
    assert!(create(&root, &zip, Kinds::TEXT_ONLY));
    std::fs::write(root.join("Eden.ini"), b"changed").expect("overwrite");
    std::fs::remove_file(root.join("lists/a.json")).expect("remove");
    assert!(restore_all(&zip, &root));
    assert_eq!(
        std::fs::read(root.join("Eden.ini")).expect("ini"),
        b"[x]\ny=1\n"
    );
    assert_eq!(
        std::fs::read(root.join("lists/a.json")).expect("json"),
        b"{}"
    );
    assert!(root.join(rules::INFO_NAME).is_file());
    let not_zip = root.join("not.zip");
    std::fs::write(&not_zip, b"plain").expect("a file");
    assert!(!restore_all(&not_zip, &root));
    let _ = std::fs::remove_dir_all(&root);
}

/// The options come back from a backup, and everything else in the settings
/// file is in no archive and stays as it is now, also over an archive that
/// does hold it, whatever case that names the file in. **Fails if** `.toml` is
/// no text file, a private value is archived, or a restore changes one.
#[test]
fn a_backup_holds_the_options_and_nothing_else_of_the_settings() {
    use eden_client::setup::settings::{PREFS_FILE, PrefValue, SETTINGS_FILE, Settings};
    let root = scratch("settings");
    let file = |word: &str, clock: u8| {
        format!(
            "# {word}\n[paths]\ncontainer = \"{word}\"\n\n[servers]\nauth = \"{word}\"\n\n\
             [later]\nx = \"{word}\"\n\n[prefs]\nEmail = \"{word}@mail.invalid\"\n\
             ClockMode = {clock}\n"
        )
    };
    put(&root, SETTINGS_FILE, file("oldword", 1).as_bytes());
    put(&root, PREFS_FILE, b"eden-prefs 1\nEmail oldword\n");
    let zip = root.join("backups").join("b.zip");
    assert!(create(&root, &zip, Kinds::TEXT_ONLY));
    let bytes = std::fs::read(&zip).expect("the archive");
    assert!(!bytes.windows(7).any(|w| w == b"oldword"));
    let restored = || {
        put(&root, SETTINGS_FILE, file("nowword", 2).as_bytes());
        assert!(restore_all(&zip, &root));
        std::fs::read_to_string(root.join(SETTINGS_FILE)).expect("the settings")
    };
    assert_eq!(restored(), file("nowword", 1));
    // An archive that was not made here, or by an older Eden.
    let name = if cfg!(windows) {
        "EDEN.TOML"
    } else {
        SETTINGS_FILE
    };
    let write = |name: &str, data: Vec<u8>| {
        let name = name.to_owned();
        let zipped = rules::zip(&[rules::Entry { name, data }], (0, 0));
        std::fs::write(&zip, zipped).expect("a zip");
    };
    write(name, file("oldword", 0).into_bytes());
    assert_eq!(restored(), file("nowword", 0));
    // One that does not read changes nothing and is said.
    write(SETTINGS_FILE, b"[prefs".to_vec());
    assert!(!restore_all(&zip, &root));
    let now = Settings::load(&root.join(SETTINGS_FILE)).expect("reads");
    let clock = now.expect("there").pref("ClockMode");
    assert_eq!(clock, Some(PrefValue::Int(0)));
    let _ = std::fs::remove_dir_all(&root);
}

/// No key or token is in an archive, and a restore keeps those in use.
/// **Fails if** a token file or a secret cell is archived, or a restore
/// blanks or replaces one.
#[test]
fn no_token_leaves_in_a_backup_and_a_restore_keeps_them() {
    use eden_client::qol::lists::{self, ListId, Lists};
    let store = eden_feeds::options::lists::STORE_FILE;
    let files = super::TOKEN_FILES;
    let root = scratch("tokens");
    let secret = ListId::ALL.into_iter().filter(|id| id.secret());
    let write = |word: &str, token: &str| {
        let mut l = Lists::default();
        l.set(ListId::ChatWords, vec![vec![word.to_owned()]]);
        for id in secret.clone() {
            let cells = id.spec().columns.len();
            l.set(id, vec![vec![token.to_owned(); cells]]);
        }
        put(&root, store, lists::encode(&l).as_bytes());
        for file in files {
            put(&root, file, token.as_bytes());
        }
    };
    write("old", "OLDTOKEN");
    let zip = root.join("backups").join("b.zip");
    assert!(create(&root, &zip, Kinds::TEXT_ONLY));
    let bytes = std::fs::read(&zip).expect("the archive");
    assert!(!bytes.windows(8).any(|w| w == b"OLDTOKEN"));
    write("now", "NOWTOKEN");
    assert!(restore_all(&zip, &root));
    let read = |name: &str| std::fs::read_to_string(root.join(name)).expect("a file");
    let (back, _) = lists::decode(&read(store));
    assert_eq!(back.get(ListId::ChatWords), [["old".to_owned()]]);
    for id in secret.clone() {
        assert!(back.get(id)[0].iter().all(|c| c == "NOWTOKEN"), "{id:?}");
    }
    for file in files {
        assert_eq!(read(file), "NOWTOKEN");
    }
    let _ = std::fs::remove_dir_all(&root);
}

/// A file whose host still runs comes back at the next start, over what the
/// host wrote until then, in its own folder. **Fails if** the restore writes it
/// at once, or the start leaves the waiting folder behind.
#[test]
fn a_restored_file_waits_for_the_next_start() {
    let root = scratch("waits");
    let names = ["mods.txt", "chat/x/chat.txt"];
    let all = |data: &[u8]| {
        for name in names {
            put(&root, name, data);
        }
    };
    let read = || names.map(|name| std::fs::read(root.join(name)).expect("a file"));
    all(b"old");
    let zip = root.join("backups").join("b.zip");
    assert!(create(&root, &zip, Kinds::TEXT_ONLY));
    all(b"now");
    assert!(restore(&zip, &root).whole);
    assert_eq!(read(), [b"now"; 2], "not while the game runs");
    all(b"later");
    place_restored(&root);
    assert_eq!(read(), [b"old"; 2]);
    assert!(!root.join(WAITING_DIR).exists());
    all(b"next");
    place_restored(&root);
    assert_eq!(read(), [b"next"; 2], "once");
    let _ = std::fs::remove_dir_all(&root);
}

/// A waiting folder that does not list counts as not done. **Fails if** it is
/// taken for an empty one: the files in it would be deleted, never restored.
#[test]
fn a_waiting_folder_that_does_not_list_is_left() {
    let root = scratch("unlisted");
    let waiting = root.join(WAITING_DIR);
    put(&waiting, "chat/a.txt", b"a");
    assert!(!put_in_place(&root, &waiting.join("gone")));
    assert!(put_in_place(&root, &waiting));
    assert_eq!(std::fs::read(root.join("chat/a.txt")).expect("a"), b"a");
    let _ = std::fs::remove_dir_all(&root);
}

/// Files that wait for a start are in no archive, and an archive that does
/// hold some brings none back. **Fails if** a restore leaves a list of waiting
/// files without the files: no later import would then be queued.
#[test]
fn waiting_files_are_neither_archived_nor_restored() {
    let root = scratch("waiting");
    let names = WAITING_DIRS.map(|dir| format!("{dir}/pending.txt"));
    for name in &names {
        put(&root, name, b"import\n");
    }
    assert_eq!(collect(&root, Kinds::TEXT_ONLY).expect("a folder"), []);
    let entries = names.map(|name| rules::Entry {
        name: if cfg!(windows) {
            name.to_uppercase()
        } else {
            name
        },
        data: b"put 2\n".to_vec(),
    });
    let zip = root.join("b.zip");
    std::fs::write(&zip, rules::zip(&entries, (0, 0))).expect("a zip");
    let to = scratch("waiting-to");
    assert!(restore_all(&zip, &to));
    assert_eq!(std::fs::read_dir(&to).expect("a folder").count(), 0);
    let _ = std::fs::remove_dir_all(&root);
    let _ = std::fs::remove_dir_all(&to);
}

/// The world goes while the restore's worker runs: the options come back all
/// the same, and the line about it reaches the next world's chat. **Fails if**
/// leaving does not wait for the worker, or the chat's keep drops the line.
#[test]
fn leaving_the_world_finishes_a_running_restore() {
    use eden_client::options::{EdenPref, PrefId};
    let root = scratch("leave");
    let mut tree = tree();
    let mut ui = crate::world_ui::WorldUi::default();
    ui.options.set_folder(&root);
    let id = PrefId::Eden(EdenPref::DownloadSpeed);
    let old = 1 - ui.options.pref(id);
    ui.options.set_pref(id, old);
    let zip = root.join("backups").join("b.zip");
    assert!(create(&root, &zip, Kinds::TEXT_ONLY));
    ui.options.set_pref(id, 1 - old);
    ui.backup_restore(root.clone(), zip, false);
    ui.leaving(&mut tree);
    assert_eq!(ui.options.pref(id), old);
    assert_eq!(ui.backup.printed.len(), 2);
    let (kept, _) = ui.keep_chat(&mut tree);
    let mut next = crate::world_ui::WorldUi::default();
    next.restore_chat(&mut tree, kept);
    assert_eq!(next.chat.queued(), 2, "both lines");
    let _ = std::fs::remove_dir_all(&root);
}

/// A restore with the game running brings the options and the lists back at
/// once, and a later save keeps them; the worker writes neither file. **Fails
/// if** the running model stays as it was: its next save then writes the old
/// options over the restored ones.
#[test]
fn a_restore_reaches_the_running_options_and_lists() {
    use eden_client::eden_text::EdenText;
    use eden_client::options::{EdenPref, PrefId};
    use eden_client::qol::lists::ListId;
    use eden_client::setup::settings::SETTINGS_FILE;
    let root = scratch("live");
    let tree = tree();
    let mut ui = crate::world_ui::WorldUi::default();
    ui.options.set_folder(&root);
    let id = PrefId::Eden(EdenPref::DownloadSpeed);
    let other = PrefId::Eden(EdenPref::GamepadModule);
    let words = |word: &str| vec![vec![word.to_owned()]];
    let old = 1 - ui.options.pref(id);
    ui.options.set_pref(id, old);
    ui.options.set_list(ListId::ChatWords, words("old"));
    let zip = root.join("backups").join("b.zip");
    assert!(create(&root, &zip, Kinds::TEXT_ONLY));
    ui.options.set_pref(id, 1 - old);
    ui.options.set_list(ListId::ChatWords, words("now"));

    let now = std::fs::read(root.join(SETTINGS_FILE)).expect("the settings");
    let done = restore(&zip, &root);
    assert!(done.whole);
    assert_eq!(done.held.len(), 2, "both are the frame's to write");
    let file = std::fs::read(root.join(SETTINGS_FILE)).expect("the settings");
    assert_eq!(file, now, "the worker leaves it");
    ui.backup_put(&tree, "b.zip".to_owned(), done);
    assert_eq!(ui.options.pref(id), old);
    assert_eq!(ui.options.lists().get(ListId::ChatWords), words("old"));
    // The next save writes the whole model.
    ui.options.set_pref(other, 1 - ui.options.pref(other));
    ui.options.reload_stores();
    assert_eq!(ui.options.pref(id), old, "a save keeps the restored value");
    let lines = [
        (EdenText::BackupRestored, "b.zip".to_owned()),
        (EdenText::BackupRestoredRestart, String::new()),
    ];
    assert_eq!(ui.backup.printed, lines);
    let _ = std::fs::remove_dir_all(&root);
}
