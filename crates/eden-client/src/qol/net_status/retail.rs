//! The tip's strings against the retail archive: each says what its
//! placeholders take. `#[ignore]`: needs the game executable beside `EDEN_GAME_DAT`.

use super::text;
use crate::retail_dat::one;
use crate::ui_art::RunContent;
use crate::ui_strings::{Language, StringKey, StringService, UiText};

fn plain(t: &UiText) -> String {
    t.rich()
        .runs
        .iter()
        .map(|r| {
            let text = match &r.content {
                RunContent::Text(c) => c.iter().collect::<String>(),
                RunContent::Slot(n) => format!("{{{n}}}"),
            };
            if matches!(r.break_before, crate::ui_art::Break::None) {
                text
            } else {
                format!("<br>{text}")
            }
        })
        .collect()
}

#[test]
#[ignore = "requires a real Gw.exe + Gw.dat (EDEN_GAME_DAT); set EDEN_REQUIRE_GAME_DAT=1 to make a skip a failure"]
fn the_tip_strings_take_what_update_tip_passes() {
    let Some(dat) = crate::retail_dat::game_dat() else {
        return;
    };
    let exe = dat.with_file_name("Gw.exe");
    let mut s = StringService::open(&dat, &exe, Language::ENGLISH).expect("string service");
    let keys = [
        ("separator", StringKey::Id(text::SEPARATOR)),
        (
            "frame rate",
            StringKey::numbered(text::FRAME_RATE, &[60]).expect("a key"),
        ),
        (
            "ping",
            StringKey::numbered(text::PING, &[123, 145]).expect("a key"),
        ),
        ("address", StringKey::Id(text::ADDRESS)),
        (
            "kilobytes",
            StringKey::numbered(text::KILOBYTES, &[512]).expect("a key"),
        ),
        (
            "megabytes",
            StringKey::numbered(text::MEGABYTES, &[3, 7]).expect("a key"),
        ),
    ];
    let mut got = Vec::new();
    for (what, key) in keys {
        let t = one(&mut s, key).map_or_else(|e| format!("<{e}>"), |t| plain(&t));
        println!("{what}: {t:?}");
        got.push(t);
    }
    // English: "\n", "FPS: 60", "Last Ping: 123ms\nAverage
    // Ping: 145ms", "Server IP: {0}", "Background Download: 512KB", "…: 3.7MB".
    assert_eq!(got[0], "\n", "id 2 is a line break: {got:?}");
    assert!(got[1].contains("60"), "frame rate: {got:?}");
    assert!(
        got[2].contains("123") && got[2].contains("145"),
        "ping: {got:?}"
    );
    assert!(got[3].contains("{0}"), "the address is a slot: {got:?}");
    assert!(got[4].contains("512"), "kilobytes: {got:?}");
    assert!(
        got[5].contains('3') && got[5].contains('7'),
        "megabytes: {got:?}"
    );
}
