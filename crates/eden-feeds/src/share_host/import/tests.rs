#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test fixtures")]

use std::path::{Path, PathBuf};

use eden_client::share::{Selection, Sources};

use super::{
    KEEP_BACKUPS, PendingKind, apply_pending, backup, newest, read_plan, undo_stores, write_pending,
};
use crate::options::OptionsHost;

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("eden-share-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).expect("dir");
    d
}

fn read(p: &Path) -> Option<Vec<u8>> {
    std::fs::read(p).ok()
}

/// A profile: prefs, lists, one settings file (slot 2); the roots.
struct Profile {
    d: PathBuf,
    stores: Vec<Option<PathBuf>>,
    backups: PathBuf,
    pending: PathBuf,
}

impl Profile {
    fn new(name: &str) -> Self {
        let d = dir(name);
        let stores = ["eden.toml", "eden-lists.txt", "builds.json"]
            .map(|n| Some(d.join(n)))
            .to_vec();
        std::fs::write(d.join("eden.toml"), b"[prefs]\nVolMaster = 50\n\xff raw").expect("p");
        std::fs::write(
            d.join("eden-lists.txt"),
            b"# lists\n[TravelAliases]\nx\ty\n",
        )
        .expect("l");
        std::fs::write(d.join("builds.json"), b"BUILDS AT IMPORT").expect("f");
        Self {
            backups: d.join("share-backup"),
            pending: d.join("share-pending"),
            d,
            stores,
        }
    }

    fn path(&self, n: &str) -> PathBuf {
        self.d.join(n)
    }

    /// An import: the backup, prefs and lists at once, the file pending.
    fn import(&self) {
        backup(&self.backups, &self.pending, &self.stores, 1).expect("backup");
        write_pending(
            &self.pending,
            PendingKind::Import,
            &[(2, Some(b"IMPORTED BUILDS".to_vec()))],
        )
        .expect("pending");
        std::fs::write(self.path("eden.toml"), b"imported prefs").expect("p");
    }
}

/// Import, then the host writes its old copy, then a start: the imported
/// file is in place, and the backup keeps what the host wrote last.
#[test]
fn an_imported_file_survives_its_host_until_the_start() {
    let p = Profile::new("start");
    p.import();
    std::fs::write(p.path("builds.json"), b"HOST WROTE THIS").expect("host");
    assert!(apply_pending(&p.pending, &p.backups, &p.stores).expect("start"));
    assert_eq!(read(&p.path("builds.json")).unwrap(), b"IMPORTED BUILDS");
    assert!(!p.pending.exists(), "pending done");
    let last = newest(&p.backups).expect("backup");
    assert_eq!(read(&last.join("2.bak")).unwrap(), b"HOST WROTE THIS");
    let _ = std::fs::remove_dir_all(&p.d);
}

/// Undo before the start: the pending file is dropped, prefs and lists are
/// back byte for byte, the file was never touched.
#[test]
fn undo_before_the_start_drops_the_pending_files() {
    let p = Profile::new("undo-before");
    let before = [read(&p.path("eden.toml")), read(&p.path("eden-lists.txt"))];
    p.import();
    assert!(undo_stores(&p.backups, &p.pending, &p.stores).expect("undo"));
    assert!(!p.pending.exists());
    assert_eq!(
        [read(&p.path("eden.toml")), read(&p.path("eden-lists.txt"))],
        before
    );
    assert_eq!(read(&p.path("builds.json")).unwrap(), b"BUILDS AT IMPORT");
    assert!(newest(&p.backups).is_none(), "the backup is used up");
    let _ = std::fs::remove_dir_all(&p.d);
}

/// Undo after the start: prefs and lists at once, the file through pending
/// at the next start, every store byte for byte as at the import's start.
#[test]
fn undo_after_the_start_puts_the_files_back_at_the_next_start() {
    let p = Profile::new("undo-after");
    let before = [read(&p.path("eden.toml")), read(&p.path("eden-lists.txt"))];
    p.import();
    apply_pending(&p.pending, &p.backups, &p.stores).expect("start");
    assert!(undo_stores(&p.backups, &p.pending, &p.stores).expect("undo"));
    assert_eq!(
        [read(&p.path("eden.toml")), read(&p.path("eden-lists.txt"))],
        before
    );
    assert_eq!(
        read(&p.path("builds.json")).unwrap(),
        b"IMPORTED BUILDS",
        "not yet"
    );
    assert!(apply_pending(&p.pending, &p.backups, &p.stores).expect("next start"));
    assert_eq!(read(&p.path("builds.json")).unwrap(), b"BUILDS AT IMPORT");
    let _ = std::fs::remove_dir_all(&p.d);
}

/// An import changes an account option that only the server held a value for.
/// Its undo sends the server that value, in the same session and in a later
/// one, whose login has already brought the imported one, and the next login
/// does not change it. **Fails if** the backup or the undo leaves it out.
#[test]
fn an_undo_gives_the_server_its_value_back() {
    use super::{backup_before, undo_import};
    use eden_client::options::{PrefId, flag, save};
    let id = PrefId::Flag(flag::INVERT_CAMERA);
    for later in [false, true] {
        let p = Profile::new(if later { "served-later" } else { "served" });
        std::fs::write(p.path("eden.toml"), b"").expect("no option set");
        let login = |brings| {
            let mut options = OptionsHost::default();
            options.set_folder(&p.d);
            options.reload_stores();
            options.serve(id, brings);
            options
        };
        let was = 1 - OptionsHost::default().pref(id);
        let mut options = login(was);
        let imported = [(id, 1 - was)];
        backup_before(&p.backups, &p.pending, &p.stores, 1, &options, &imported).expect("backup");
        options.import_prefs(&imported);
        if later {
            options = login(1 - was);
        }
        assert_eq!(options.pref(id), 1 - was);
        let _ = options.take_prefs_save();
        assert!(undo_import(&p.backups, &p.pending, &p.stores, &mut options).expect("undo"));
        assert_eq!(options.pref(id), was);
        let sent = options.take_prefs_save().expect("a change for the server");
        assert!(sent.account);
        assert_eq!(save::account_changes(&sent.prefs), [(id, was)]);
        assert_eq!(login(1 - was).pref(id), was, "the next login");
        let _ = std::fs::remove_dir_all(&p.d);
    }
}

/// A pending folder that does not read is left as it is, nothing applied.
#[test]
fn a_broken_pending_folder_is_left_alone() {
    let p = Profile::new("broken");
    p.import();
    std::fs::remove_file(p.pending.join("2.new")).expect("break it");
    assert!(apply_pending(&p.pending, &p.backups, &p.stores).is_err());
    assert!(p.pending.join("pending.txt").exists(), "left");
    assert_eq!(read(&p.path("builds.json")).unwrap(), b"BUILDS AT IMPORT");
    let _ = std::fs::remove_dir_all(&p.d);
}

/// Only the newest [`KEEP_BACKUPS`] backups stay.
#[test]
fn old_backups_are_pruned() {
    let p = Profile::new("prune");
    for stamp in 1..=u64::try_from(KEEP_BACKUPS + 2).unwrap() {
        backup(&p.backups, &p.pending, &p.stores, stamp).expect("backup");
    }
    assert_eq!(
        std::fs::read_dir(&p.backups).expect("root").count(),
        KEEP_BACKUPS
    );
    let _ = std::fs::remove_dir_all(&p.d);
}

/// A carried settings file its own parser refuses refuses the file; an
/// exported file reads back.
#[test]
fn a_carried_file_is_read_by_its_own_parser() {
    let options = OptionsHost::default();
    let bad = "version = 1\n[files]\n\"builds.json\" = \"{not json\"\n";
    assert!(read_plan(bad, &options).is_err());
    let prefs = eden_client::options::OptionsPrefs::new();
    let lists = eden_client::qol::lists::Lists::default();
    let src = Sources {
        prefs: &prefs,
        lists: &lists,
        files: &[],
    };
    let text = eden_client::share::export(&src, &Selection::everything());
    assert!(read_plan(&text, &options).is_ok(), "{text}");
}

/// A profile switches twice in a session: load A, load B, start: B's file
/// is in place; load A twice: nothing new waits the second time; a file
/// equal to the one in place never waits.
#[test]
fn a_second_load_replaces_what_waits() {
    use super::queue_files;
    let p = Profile::new("switch");
    let a = || vec![(2, Some(b"PROFILE A".to_vec()))];
    let b = || vec![(2, Some(b"PROFILE B".to_vec()))];
    assert_eq!(queue_files(&p.pending, &p.stores, a()).expect("A"), 1);
    assert_eq!(queue_files(&p.pending, &p.stores, a()).expect("A again"), 0);
    assert_eq!(queue_files(&p.pending, &p.stores, b()).expect("B"), 1);
    backup(&p.backups, &p.pending, &p.stores, 1).expect("backup");
    assert!(apply_pending(&p.pending, &p.backups, &p.stores).expect("start"));
    assert_eq!(read(&p.path("builds.json")).unwrap(), b"PROFILE B");
    let same = vec![(2, Some(b"PROFILE B".to_vec()))];
    assert_eq!(
        queue_files(&p.pending, &p.stores, same).expect("in place"),
        0
    );
    assert!(!p.pending.exists(), "nothing waits");
    let _ = std::fs::remove_dir_all(&p.d);
}

/// Two loads, then "Undo last import": the first load's file waits again,
/// whether the undo comes before the start or after it. **Fails if** the undo
/// drops everything that waits, or the backup does not hold what waited.
#[test]
fn an_undo_keeps_what_an_earlier_load_had_waiting() {
    use super::queue_files;
    for started in [false, true] {
        let p = Profile::new(if started { "two-after" } else { "two-before" });
        for (stamp, text) in [(1, b"PROFILE A"), (2, b"PROFILE B")] {
            backup(&p.backups, &p.pending, &p.stores, stamp).expect("backup");
            let file = vec![(2, Some(text.to_vec()))];
            assert_eq!(queue_files(&p.pending, &p.stores, file).expect("queue"), 1);
        }
        if started {
            assert!(apply_pending(&p.pending, &p.backups, &p.stores).expect("start"));
            assert_eq!(read(&p.path("builds.json")).unwrap(), b"PROFILE B");
        }
        assert!(undo_stores(&p.backups, &p.pending, &p.stores).expect("undo"));
        assert!(apply_pending(&p.pending, &p.backups, &p.stores).expect("next start"));
        assert_eq!(read(&p.path("builds.json")).unwrap(), b"PROFILE A");
        let _ = std::fs::remove_dir_all(&p.d);
    }
}

/// An undo that waits for the next start still waits after a later import was
/// undone. **Fails if** the later undo deletes it with the import's files.
#[test]
fn a_waiting_undo_outlives_a_later_import_and_its_undo() {
    use super::{pending_kind, queue_files};
    let p = Profile::new("undo-waits");
    p.import();
    apply_pending(&p.pending, &p.backups, &p.stores).expect("start");
    undo_stores(&p.backups, &p.pending, &p.stores).expect("first undo");
    backup(&p.backups, &p.pending, &p.stores, 2).expect("backup");
    let file = vec![(2, Some(b"PROFILE B".to_vec()))];
    assert_eq!(queue_files(&p.pending, &p.stores, file).expect("queue"), 1);
    undo_stores(&p.backups, &p.pending, &p.stores).expect("second undo");
    assert_eq!(pending_kind(&p.pending), Some(PendingKind::Undo));
    assert!(apply_pending(&p.pending, &p.backups, &p.stores).expect("next start"));
    assert_eq!(read(&p.path("builds.json")).unwrap(), b"BUILDS AT IMPORT");
    let _ = std::fs::remove_dir_all(&p.d);
}

/// A restored backup's file is in place at the next start, whatever its host
/// wrote, and replaces what waited for its slot. **Fails if** the restore's
/// file is not queued, or the one an import had waiting wins.
#[test]
fn a_restored_file_waits_for_the_start() {
    use super::{queue_restored, slot_of};
    for import in [false, true] {
        let p = Profile::new(if import { "restore-over" } else { "restore" });
        if import {
            p.import();
        }
        let slot = |name: &str| slot_of(&p.stores, &p.path(name));
        assert_eq!(
            slot("eden.toml"),
            None,
            "the options are read again at once"
        );
        assert_eq!(slot("notes.txt"), None);
        let file = vec![(slot("Builds.json").expect("a slot"), b"RESTORED".to_vec())];
        queue_restored(&p.pending, file).expect("queue");
        std::fs::write(p.path("builds.json"), b"HOST WROTE THIS").expect("host");
        assert!(apply_pending(&p.pending, &p.backups, &p.stores).expect("start"));
        assert_eq!(read(&p.path("builds.json")).unwrap(), b"RESTORED");
        let _ = std::fs::remove_dir_all(&p.d);
    }
}

/// An import's window mode is asked of the open window, as the dialog's row
/// asks it. **Fails if** the import stores its options and hands none over.
#[test]
fn an_applied_import_asks_for_its_window_mode() {
    use eden_client::options::{PrefId, value};
    use eden_client::share::{ImportPlan, Mark, Part, PrefChange};
    let mut options = OptionsHost::default();
    let id = PrefId::Value(value::SCREEN_BORDERLESS);
    let old = options.pref(id);
    let new = if old == 1 { 2 } else { 1 };
    let plan = ImportPlan {
        prefs: vec![PrefChange {
            id,
            old,
            new,
            mark: Mark::Yes,
            part: Part::Options,
        }],
        ..ImportPlan::default()
    };
    let choice = plan.everything_choice();
    let mut host = crate::share_host::ShareHost {
        plan: Some(plan),
        ..Default::default()
    };
    let _ = crate::options::take_window_mode_request();
    assert_eq!(host.apply_import(&choice, &mut options), Some(0));
    assert_eq!(options.pref(id), new);
    assert!(crate::options::take_window_mode_request().is_some());
}
