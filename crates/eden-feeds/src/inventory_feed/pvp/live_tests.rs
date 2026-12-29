//! The window's names from the LIVE source: the game executable and the archive
//! beside `EDEN_GAME_DAT`, the same catalogue and tables the host reads in
//! game, decoded through the string service.

use std::time::{Duration, Instant};

use eden_client::ui_art::RunContent;
use eden_client::ui_strings::{Language, StringKey, StringService, UiText};
use eden_ui::game::{FaceHeights, ScaleInputs, Tree, UiScale, UiScaleLevel};

use super::PvpHost;

fn plain(t: &UiText) -> String {
    t.rich()
        .runs
        .iter()
        .filter_map(|r| match &r.content {
            RunContent::Text(c) => Some(c.iter().collect::<String>()),
            RunContent::Slot(_) => None,
        })
        .collect()
}

fn decode(s: &mut StringService, key: StringKey) -> String {
    s.request(key);
    let start = Instant::now();
    loop {
        if let Some(l) = s.poll().into_iter().find(|l| l.key == key) {
            return l.result.map_or_default(|t| plain(&t));
        }
        assert!(start.elapsed() < Duration::from_secs(10), "nothing landed");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Opened in game, the window's rows carry the client's composed names: the
/// base items decode ("`PvP` …", a few named items such as Devona's
/// Foehammer), the inscriptions each "Inscription: …". Every row also carries
/// the client's stat lines (the same `Compose` call's description) and, with a
/// staff picked, the upgrade lists take their captions ("Staff Heads", …,
/// "Inscriptions").
///
/// Fails if the host shows the def's base name (`StringKey::Id`) or the rows'
/// `desc` is left `None` (no description composed).
#[test]
#[ignore = "requires a real Gw.exe + Gw.dat (EDEN_GAME_DAT)"]
fn the_live_window_shows_composed_names_stat_lines_and_captions() {
    use eden_ui::game::pvp_item::PvpNotify;
    let Some(dat) = std::env::var_os("EDEN_GAME_DAT").map(std::path::PathBuf::from) else {
        // `EDEN_REQUIRE_GAME_DAT=1` turns the skip into a failure.
        assert!(
            std::env::var_os("EDEN_REQUIRE_GAME_DAT").is_none_or(|v| v != "1"),
            "EDEN_REQUIRE_GAME_DAT=1 and the retail archive is not reachable"
        );
        println!("SKIPPED -- NOT A PASS: EDEN_GAME_DAT unset");
        return;
    };
    let exe = dat.with_file_name("Gw.exe");
    let mut s = StringService::open(&dat, &exe, Language::ENGLISH).expect("string service");
    let heights = FaceHeights {
        per_step: vec![12, 14, 16, 22, 26],
        base: 12,
    };
    let mut tree = Tree::new(UiScale::new(
        ScaleInputs::desktop(UiScaleLevel::Normal),
        &heights,
        [1280, 800],
    ));
    let mut host = PvpHost {
        chapter_mask: 0xff,
        profession: 6, // an Elementalist: the staves list
        ..PvpHost::default()
    };
    host.toggle(&mut tree, None);
    host.compose_names(&mut tree, &mut s);
    let view = host.view();
    let bases: Vec<String> = view
        .base
        .rows
        .iter()
        .skip(1)
        .map(|r| decode(&mut s, r.name))
        .collect();
    println!(
        "{} base rows, e.g. {:?}",
        bases.len(),
        bases.iter().take(3).collect::<Vec<_>>()
    );
    let pvp = bases.iter().filter(|n| n.starts_with("PvP")).count();
    assert!(
        bases.iter().all(|n| !n.is_empty()),
        "every name decodes: {bases:?}"
    );
    assert!(pvp * 10 >= bases.len() * 8, "{bases:?}");
    let inscriptions: Vec<String> = view
        .unlocks
        .iter()
        .flat_map(|l| l.rows.iter().skip(1))
        .map(|r| decode(&mut s, r.name))
        .filter(|n| n.contains("Inscription"))
        .collect();
    println!(
        "{} inscription rows, e.g. {:?}",
        inscriptions.len(),
        inscriptions.iter().take(3).collect::<Vec<_>>()
    );
    let own = inscriptions
        .iter()
        .filter(|n| n.starts_with("Inscription:"))
        .count();
    assert!(own > 0 && own * 2 > inscriptions.len(), "{inscriptions:?}");

    let staff = view
        .base
        .rows
        .iter()
        .position(|r| decode(&mut s, r.name).contains("Water Staff"))
        .expect("a water staff row");
    let row = view.base.rows[staff];
    let desc = decode(&mut s, row.desc.expect("its stat lines"));
    println!("{:?}: {desc:?}", decode(&mut s, row.name));
    assert!(desc.contains("Energy +"), "{desc:?}");
    let _ = host.apply(&mut tree, PvpNotify::Base(staff), &[None; 9]);
    host.compose_names(&mut tree, &mut s);
    let view = host.view();
    let headers: Vec<String> = view
        .unlocks
        .iter()
        .map(|l| l.header.map_or_default(|k| decode(&mut s, k)))
        .collect();
    let counts = view.unlocks.each_ref().map(|l| l.rows.len() - 1);
    assert!(
        counts.iter().all(|&c| c > 0),
        "a staff lists heads, wrappings and inscriptions: {counts:?}"
    );
    assert_eq!(headers, ["Staff Heads", "Staff Wrappings", "Inscriptions"]);
    let insc = view.unlocks[2]
        .rows
        .iter()
        .skip(1)
        .filter_map(|r| r.desc)
        .map(|k| decode(&mut s, k))
        .collect::<Vec<_>>();
    println!(
        "{} inscription stat lines, e.g. {:?}",
        insc.len(),
        insc.iter().take(3).collect::<Vec<_>>()
    );
    assert!(!insc.is_empty() && insc.iter().all(|d| !d.is_empty()));
}
