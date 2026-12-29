use std::io::Read as _;

use super::*;

/// A 2 x 2 frame of one colour.
fn shot(v: u8) -> eden_render::Screenshot {
    eden_render::Screenshot {
        extent: [2, 2],
        rgba: vec![v; 16],
    }
}

/// An invented user's variables.
fn alice(var: &str) -> Option<String> {
    match var {
        "USERPROFILE" => Some("C:\\Users\\alice".to_owned()),
        "USERNAME" => Some("alice".to_owned()),
        _ => None,
    }
}

/// The archive's entries in a fresh folder, by name, with their bytes.
fn saved(
    captured: &Captured,
    note: &str,
    folder: &str,
    extras: &[Extra],
) -> Vec<(String, Vec<u8>)> {
    let dir = std::env::temp_dir().join(format!("eden-bug-{folder}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let path = save(&dir, note, captured, extras).expect("saved");
    assert_eq!(
        path.file_name().and_then(|n| n.to_str()),
        Some("eden-bug-20261214_120000_000.zip")
    );
    let mut zip = zip::ZipArchive::new(std::fs::File::open(&path).expect("open")).expect("a zip");
    let mut out = Vec::new();
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).expect("entry");
        let mut bytes = Vec::new();
        entry.read_to_end(&mut bytes).expect("read");
        out.push((entry.name().expect("a name").into_owned(), bytes));
    }
    let _ = std::fs::remove_dir_all(&dir);
    out
}

/// One `.zip`: the report (the note at its top, then the triage text), the
/// frame with its interface and the 3D view; a shot that could not be read
/// is left out and named in the report. Catches a missing or renamed entry, the
/// note under the triage text, or a silently missing shot.
#[test]
fn the_archive_holds_the_note_then_the_report_and_both_shots() {
    let captured = Captured {
        stamp: "20261214_120000_000".to_owned(),
        text: "=== eden map viewer -- triage capture ===\nmap      248\n".to_owned(),
        ui: Ok(shot(10)),
        scene: Ok(shot(20)),
        mark: Some(Mark::Point([12, 34])),
        login: false,
    };
    let entries = saved(&captured, "the gate flickers\n", "full", &[]);
    let names: Vec<&str> = entries.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names, [REPORT_TXT, SCREENSHOT_PNG, SCENE_PNG]);
    let report = String::from_utf8(entries[0].1.clone()).expect("utf-8");
    let lines: Vec<&str> = report.lines().collect();
    assert_eq!(
        lines[..7],
        [
            NOTE_HEADING,
            "the gate flickers",
            "",
            MARK_HEADING,
            "point (12, 34) px of screenshot.png; the triage below is read through it",
            "",
            machine::MACHINE_HEADING
        ]
    );
    assert!(
        report.contains("\n\n=== eden map viewer -- triage capture ===\nmap      248\n"),
        "{report}"
    );
    assert!(entries[1].1.starts_with(b"\x89PNG"), "a PNG");

    let no_scene = Captured {
        scene: Err("the frame was not presented".to_owned()),
        ..captured
    };
    let entries = saved(&no_scene, "", "partial", &[]);
    let names: Vec<&str> = entries.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names, [REPORT_TXT, SCREENSHOT_PNG]);
    let report = String::from_utf8(entries[0].1.clone()).expect("utf-8");
    assert!(
        report.starts_with(&format!("{NOTE_HEADING}\n(no note)\n")),
        "{report}"
    );
    assert!(
        report.contains("no scene.png: the frame was not presented"),
        "{report}"
    );
}

/// The note's line breaks stay in report.txt, as typed.
#[test]
fn the_report_keeps_the_notes_line_breaks() {
    let report = report_text(("first line\nsecond line\n", None), "triage", |_| None);
    assert!(
        report.starts_with(&format!("{NOTE_HEADING}\nfirst line\nsecond line\n\n")),
        "{report}"
    );
}

/// No e-mail address is in report.txt: not the note's, not the triage
/// text's, with a mark or on the login screen. Catches either left unmasked.
#[test]
fn the_report_hides_mail_addresses() {
    for login in [false, true] {
        let captured = Captured {
            stamp: "20261214_120000_000".to_owned(),
            text: "log in as some.one@mail.example.org failed\n".to_owned(),
            ui: Err("none".to_owned()),
            scene: Err("none".to_owned()),
            mark: None,
            login,
        };
        let out = entries("write to me+eden@example.co.uk\n", &captured, &[], |_| None);
        let report = String::from_utf8(out[0].1.clone()).expect("utf-8");
        assert!(report.contains("write to <email>\n"), "{report}");
        assert!(report.contains("log in as <email> failed"), "{report}");
        assert!(!report.contains('@'), "{report}");
    }
}

/// A rectangle is read through at most 8 x 8 pixels, each inside it and at
/// its cell's centre, none twice; a thin one gives one per column or row.
/// Catches rays outside the rectangle, a grid past 64, or repeats on a small
/// rectangle.
#[test]
fn the_ray_grid_is_bounded_inside_and_without_repeats() {
    let big = ray_grid([100, 200, 900, 600], GRID_SIDE);
    assert_eq!(big.len(), 64);
    assert_eq!(big[0], [150, 225], "the first cell's centre");
    assert!(
        big.iter()
            .all(|&[x, y]| (100..900).contains(&x) && (200..600).contains(&y))
    );
    let small = ray_grid([10, 10, 13, 30], GRID_SIDE);
    assert_eq!(small.len(), 3 * 8, "three columns, eight rows");
    let mut unique = small.clone();
    unique.sort_unstable();
    unique.dedup();
    assert_eq!(unique.len(), small.len());
    assert_eq!(ray_grid([5, 5, 6, 6], GRID_SIDE), [[5, 5]]);
    assert_eq!(rect_centre([100, 200, 900, 600]), [500, 400]);
    assert_eq!(
        mark_line(Some(Mark::Rect([100, 200, 900, 600]))),
        "rectangle (100, 200)-(900, 600) px of screenshot.png (800x400); the triage below is read \
         at its centre, then over a grid of 64 rays inside it"
    );
}

/// The log opt-in adds the log's last lines, the settings opt-in each file
/// under `settings/`; both with the home folder, the user's name and any
/// e-mail address hidden, and nothing past the tail. Catches the whole log
/// added, a path or an address left in, or an opt-in file missing from the
/// archive.
#[test]
fn the_opt_ins_add_the_log_tail_and_settings_with_home_and_email_hidden() {
    let dir = std::env::temp_dir().join(format!("eden-bug-optin-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("dir");
    let log = dir.join("eden-20261214-120000-1.log");
    let mut text = String::from("line 0 first\n");
    for i in 1..=LOG_TAIL_LINES {
        let _ = writeln!(text, "line {i}");
    }
    text.push_str("login as someone.else+gw@example.co.uk from C:\\Users\\alice\\eden\n");
    std::fs::write(&log, &text).expect("log");
    let toml = dir.join("eden.toml");
    std::fs::write(
        &toml,
        "[paths]\ncontainer = \"C:\\\\Users\\\\alice\\\\gw\"\n",
    )
    .expect("toml");

    let extras = extras(Some(&log), &[toml], None, alice);
    let names: Vec<&str> = extras.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names, [LOG_TXT, "settings/eden.toml"]);
    let tail = &extras[0].1;
    assert_eq!(tail.lines().count(), LOG_TAIL_LINES, "the tail only");
    assert!(!tail.contains("line 0 first"));

    let captured = Captured {
        stamp: "20261214_120000_000".to_owned(),
        text: "triage\n".to_owned(),
        ui: Err("none".to_owned()),
        scene: Err("none".to_owned()),
        mark: None,
        login: false,
    };
    let out = entries("", &captured, &extras, alice);
    let names: Vec<&str> = out.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names, [REPORT_TXT, LOG_TXT, "settings/eden.toml"]);
    let log_out = String::from_utf8(out[1].1.clone()).expect("utf-8");
    let last = log_out.lines().last().expect("a line");
    assert_eq!(last, "login as <email> from <home>\\eden");
    let toml_out = String::from_utf8(out[2].1.clone()).expect("utf-8");
    assert!(!toml_out.contains("alice"), "{toml_out}");
    assert!(toml_out.contains("<home>"), "{toml_out}");
    assert_eq!(mask_emails("a@b, x.y@mail.example.org!"), "a@b, <email>!");
    let _ = std::fs::remove_dir_all(&dir);
}

/// `eden.toml` in the archive names no character: each per-character key's
/// character becomes `@character<n>`, the same one for the same character,
/// and the preference stays readable; other lines are unchanged. Catches a
/// character left in, or two characters merged.
#[test]
fn the_settings_file_goes_into_the_archive_without_its_characters() {
    let text = "[prefs]\nVolMaster = 80\n\"@Ida Inventa QuickChat\" = 1\n  \
                '@0a1b2c3d4e5f6a7b ShowSpentAttributes' = 0\n\"@Ida Inventa Other\" = 2\n\
                Note = \"@ not a key\"\n";
    let dir = std::env::temp_dir().join(format!("eden-bug-toml-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("dir");
    let path = dir.join("eden.toml");
    std::fs::write(&path, text).expect("toml");
    let extras = extras(None, std::slice::from_ref(&path), None, alice);
    assert_eq!(
        extras[0].1,
        "[prefs]\nVolMaster = 80\n\"@character1 QuickChat\" = 1\n  \
         '@character2 ShowSpentAttributes' = 0\n\"@character1 Other\" = 2\n\
         Note = \"@ not a key\"\n"
    );
    assert_eq!(std::fs::read_to_string(&path).expect("read"), text);
    let _ = std::fs::remove_dir_all(&dir);
}

/// `eden.toml` in the archive holds no login account, whatever its shape, no
/// server and no folder outside the home folder: each is dropped by its key,
/// a commented-out line and a file that does not parse with them. Catches a
/// value the e-mail pattern does not know.
#[test]
fn the_settings_file_goes_into_the_archive_without_account_servers_and_folders() {
    let dir = std::env::temp_dir().join(format!("eden-bug-private-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("dir");
    let path = dir.join("eden.toml");
    let added = |text: &str| {
        std::fs::write(&path, text).expect("toml");
        let mut all = extras(None, std::slice::from_ref(&path), None, alice);
        all.remove(0).1
    };
    for account in ["o'name@example.org", "plainname"] {
        let shown = added(&format!(
            "# auth = \"old.example\"\n[paths]\ncontainer = 'D:\\Ida\\gw'\n\
             logs = \"logs\"\ncaptures = \"/srv/ida/shots\"\n\
             [prefs]\nEmail = \"{account}\"\nVolMaster = 80\n\
             [import]\nimported = ['E:\\Ida\\old', \"prefs\"]\n\
             [servers]\nauth = \"private.example:1\"\nfile = [\"files.example\"]\n\
             key = \"00ff\"\nkey_file = \"ida.key\"\n"
        ));
        for private in [account, "name", "example", "Ida", "ida", "00ff"] {
            assert!(!shown.contains(private), "{private} in\n{shown}");
        }
        for kept in ["VolMaster = 80", "logs = \"logs\"", "\"prefs\"", "auth = "] {
            assert!(shown.contains(kept), "{kept} not in\n{shown}");
        }
    }
    let broken = added("[prefs]\nEmail = \"plainname\n");
    assert!(!broken.contains("plainname"), "{broken}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The settings opt-in adds the lists file with every key, token and name
/// list emptied; the other lists stay, and the file on disk is not changed.
/// Catches a private list copied into the archive.
#[test]
fn the_lists_file_goes_into_the_archive_without_its_keys_and_tokens() {
    use eden_client::qol::lists::{ListId, Lists, encode};
    let dir = std::env::temp_dir().join(format!("eden-bug-listsfile-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("dir");
    let mut lists = Lists::default();
    let mut secrets = Vec::new();
    for id in ListId::ALL.into_iter().filter(|id| id.private()) {
        let row: Vec<String> = (0..id.spec().columns.len())
            .map(|c| format!("invented{}x{c}", id.index()))
            .collect();
        lists.set(id, vec![row]);
        // A cell its kind refuses (a profession) is stored as its default.
        let stored: Vec<String> = lists.get(id).iter().flatten().cloned().collect();
        let kept: Vec<String> = stored
            .into_iter()
            .filter(|c| c.contains("invented"))
            .collect();
        assert!(!kept.is_empty(), "{id:?} holds an invented value");
        secrets.extend(kept);
    }
    let channel = "inventedword";
    lists.set(ListId::ChatWords, vec![vec![channel.to_owned()]]);
    let path = dir.join("eden-lists.txt");
    let on_disk = encode(&lists);
    std::fs::write(&path, &on_disk).expect("lists");

    let extras = extras(None, &[], Some(&path), alice);
    let captured = Captured {
        stamp: "20261214_120000_000".to_owned(),
        text: "triage\n".to_owned(),
        ui: Err("none".to_owned()),
        scene: Err("none".to_owned()),
        mark: None,
        login: false,
    };
    let entries = saved(&captured, "", "lists", &extras);
    let names: Vec<&str> = entries.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names, [REPORT_TXT, "settings/eden-lists.txt"]);
    for (name, bytes) in &entries {
        let text = String::from_utf8_lossy(bytes);
        for secret in &secrets {
            assert!(!text.contains(secret.as_str()), "{secret} in {name}");
        }
    }
    let added = String::from_utf8_lossy(&entries[1].1);
    assert!(added.contains(channel), "{added}");
    assert_eq!(std::fs::read_to_string(&path).expect("read"), on_disk);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Open folder after a save: on Windows Explorer with the archive selected,
/// the path whole in one argument (no shell, nothing split at its spaces);
/// elsewhere the file manager over its folder. Catches the folder opened
/// without the selection, or the path split or quoted.
#[test]
fn open_folder_shows_the_saved_archive() {
    let zip = std::path::Path::new("C:/Users/A B/Eden/captures/eden-bug-20261215_000000_000.zip");
    let (program, arg) = reveal_command(zip).expect("a folder");
    assert_eq!(program, crate::launcher::FILE_MANAGER);
    if cfg!(windows) {
        let mut want = std::ffi::OsString::from("/select,");
        want.push(zip.as_os_str());
        assert_eq!(arg, want);
    } else {
        assert_eq!(arg, zip.parent().expect("a folder").as_os_str());
    }
}
