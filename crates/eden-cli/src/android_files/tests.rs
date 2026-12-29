use super::*;

/// A fresh temp folder for one test.
fn temp(name: &str) -> PathBuf {
    let dir =
        std::env::temp_dir().join(format!("eden-android-files-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("dir");
    dir
}

/// An earlier version's shared folder: a profile with settings, lists, a log,
/// a container and a capture, and the stdout copy.
fn earlier(root: &Path) -> (PathBuf, PathBuf) {
    let shared_dir = root.join("external");
    let shared = shared_dir.join("profile");
    std::fs::create_dir_all(shared.join("logs")).expect("logs");
    std::fs::create_dir_all(shared.join(CONTAINER_DIR)).expect("container");
    std::fs::create_dir_all(shared.join(crate::map_view::SHOTS_DIR)).expect("captures");
    std::fs::write(shared.join(SETTINGS_FILE), "[prefs]\nVolMaster = 80\n").expect("toml");
    std::fs::write(
        shared.join("eden-lists.txt"),
        "[tts_key_openai]\ninventedkey\n",
    )
    .expect("lists");
    std::fs::write(shared.join("logs").join("eden-1.log"), "a log line\n").expect("log");
    std::fs::write(shared.join(CONTAINER_DIR).join("SUPERBLOCK"), "sb").expect("sb");
    std::fs::write(
        shared
            .join(crate::map_view::SHOTS_DIR)
            .join("eden-bug-1.zip"),
        "zip",
    )
    .expect("zip");
    std::fs::write(shared_dir.join(STDOUT_FILES[0]), "stdout\n").expect("stdout");
    (shared_dir, shared)
}

/// The profile and the stdout copy move to the private folder; the container
/// and the captures stay shared and the moved settings name the container;
/// nothing private is left shared and no marker remains. Catches a key file
/// left in the shared folder, a container copied, or a lost container.
#[test]
fn an_earlier_profile_moves_to_the_private_folder_once() {
    let root = temp("once");
    let (shared_dir, shared) = earlier(&root);
    let private_dir = root.join("internal");
    let private = private_dir.join("profile");
    std::fs::create_dir_all(&private_dir).expect("internal");

    let lines = move_private((&shared, &private), (&shared_dir, &private_dir));
    assert!(lines.iter().all(|l| !l.contains("not moved")), "{lines:?}");
    assert_eq!(
        std::fs::read_to_string(private.join("eden-lists.txt")).expect("lists"),
        "[tts_key_openai]\ninventedkey\n"
    );
    assert!(private.join("logs").join("eden-1.log").is_file());
    assert!(
        !private.join(CONTAINER_DIR).exists(),
        "the container is not copied"
    );
    assert!(!private.join(MOVED_MARKER).exists());
    let settings = Settings::load(&private.join(SETTINGS_FILE))
        .expect("loads")
        .expect("there");
    assert_eq!(
        settings.path(PathKey::Container),
        Some(shared.join(CONTAINER_DIR))
    );
    assert!(
        settings.pref("VolMaster").is_some(),
        "the settings themselves kept"
    );
    let mut left: Vec<String> = std::fs::read_dir(&shared)
        .expect("shared")
        .map(|e| e.expect("entry").file_name().to_string_lossy().into_owned())
        .collect();
    left.sort();
    assert_eq!(left, [crate::map_view::SHOTS_DIR, CONTAINER_DIR]);
    assert!(!shared_dir.join(STDOUT_FILES[0]).exists());
    assert_eq!(
        std::fs::read_to_string(private_dir.join(STDOUT_FILES[0])).expect("stdout"),
        "stdout\n"
    );
    // A second start changes nothing.
    assert_eq!(
        move_private((&shared, &private), (&shared_dir, &private_dir)),
        Vec::<String>::new()
    );
    let _ = std::fs::remove_dir_all(&root);
}

/// The first start deletes the stdout copies and the run logs of the private
/// folder by their exact names and nothing beside them; a later start leaves
/// that version's own logs alone, and a failed one is tried again. Catches
/// another file deleted, an old log kept, or a log deleted at each start.
#[test]
fn the_logs_of_earlier_versions_go_once_and_nothing_else() {
    let root = temp("old-logs");
    let private_dir = root.join("internal");
    let private = private_dir.join("profile");
    let logs = private.join("logs");
    std::fs::create_dir_all(logs.join("eden-20261214-120000-3.log")).expect("a folder");
    let captures = private.join(crate::map_view::SHOTS_DIR);
    std::fs::create_dir_all(&captures).expect("captures");
    let old = [
        private_dir.join("eden-stdout.txt"),
        private_dir.join("eden-stdout.old.txt"),
        logs.join("eden-20261214-120000-1.log"),
        logs.join("eden-20261220-235959-31245.log"),
    ];
    let kept = [
        private_dir.join("eden-stdout.txt.bak"),
        private_dir.join("eden-20261214-120000-1.log"),
        private.join(SETTINGS_FILE),
        private.join("eden-lists.txt"),
        logs.join("eden-exit.log"),
        logs.join("eden-20261214-120000-1.log.bak"),
        logs.join("eden-mine.log"),
        captures.join("eden-bug-1.zip"),
        captures.join("eden-20261214-120000-1.log"),
    ];
    for path in old.iter().chain(&kept) {
        std::fs::write(path, "x").expect("file");
    }

    let line = remove_old_logs(&private_dir, &private).expect("a line");
    assert!(line.starts_with("4 "), "{line}");
    for path in &old {
        assert!(!path.exists(), "{}", path.display());
    }
    for path in &kept {
        assert!(path.is_file(), "{}", path.display());
    }
    assert!(logs.join("eden-20261214-120000-3.log").is_dir());

    std::fs::write(&old[0], "new").expect("stdout");
    std::fs::write(&old[2], "new").expect("log");
    assert_eq!(remove_old_logs(&private_dir, &private), None);
    assert!(old[0].is_file() && old[2].is_file());

    // No private folder: nothing is marked, the next start tries again.
    let absent = root.join("absent");
    assert!(remove_old_logs(&absent, &absent.join("profile")).is_some());
    assert!(remove_old_logs(&absent, &absent.join("profile")).is_some());
    let _ = std::fs::remove_dir_all(&root);
}

/// Interrupted: a half-made copy is redone from the untouched shared one, and
/// a finished copy still marked has its shared copy removed. Catches a partial
/// copy kept as the profile, or the shared copy left behind.
#[test]
fn an_interrupted_move_is_finished_without_loss() {
    let root = temp("interrupted");
    let (shared_dir, shared) = earlier(&root);
    let private_dir = root.join("internal");
    let private = private_dir.join("profile");
    // Stopped mid-copy: only a staging folder with part of the files.
    let staging = staging_of(&private);
    std::fs::create_dir_all(&staging).expect("staging");
    std::fs::write(staging.join(SETTINGS_FILE), "half").expect("half");
    move_private((&shared, &private), (&shared_dir, &private_dir));
    assert!(!staging.exists());
    assert!(private.join("eden-lists.txt").is_file());
    assert!(
        Settings::load(&private.join(SETTINGS_FILE)).is_ok(),
        "a whole copy"
    );

    // Stopped after the rename: the marker is there and the shared copy too.
    std::fs::write(shared.join("eden-lists.txt"), "stale").expect("stale");
    std::fs::write(private.join(MOVED_MARKER), b"").expect("marker");
    move_private((&shared, &private), (&shared_dir, &private_dir));
    assert!(!shared.join("eden-lists.txt").exists());
    assert!(!private.join(MOVED_MARKER).exists());
    assert!(private.join("eden-lists.txt").is_file());
    let _ = std::fs::remove_dir_all(&root);
}
