//! The chooser's strings against the retail archive.
//! `#[ignore]`: needs the game executable beside `EDEN_GAME_DAT`.

use std::time::{Duration, Instant};

use super::text;
use crate::ui_art::RunContent;
use crate::ui_strings::{Language, StringKey, StringService};

/// Each id decodes to its English text. The header is the placeholder
/// `"..."` (as `0x15c82`, the login page item's title) and carries **no** anchor, so there is
/// nothing to click.
#[test]
#[ignore = "requires a real Gw.exe + Gw.dat (EDEN_GAME_DAT); set EDEN_REQUIRE_GAME_DAT=1 to make a skip a failure"]
fn the_chooser_strings_decode() {
    let Some(dat) = crate::retail_dat::game_dat() else {
        return;
    };
    let exe = dat.with_file_name("Gw.exe");
    let mut s = StringService::open(&dat, &exe, Language::ENGLISH).expect("string service");
    let mut wrong = Vec::new();
    let mut header_anchors = Vec::new();
    for (id, want) in [
        (text::HEADER, HEADER_EN),
        (text::OK, "Log In"),
        (text::CANCEL, "Cancel"),
    ] {
        let key = StringKey::Id(id);
        s.request(key);
        let start = Instant::now();
        let shown = loop {
            if let Some(landed) = s.poll().into_iter().find(|l| l.key == key) {
                break landed.result.map_or_else(
                    |e| format!("<{e}>"),
                    |t| {
                        let rich = t.rich();
                        if id == text::HEADER {
                            header_anchors = rich
                                .runs
                                .iter()
                                .filter_map(|r| r.style.anchor)
                                .filter_map(|a| rich.anchors.get(usize::from(a)))
                                .map(|a| a.id)
                                .collect();
                        }
                        rich.runs
                            .iter()
                            .map(|r| match &r.content {
                                RunContent::Text(c) => c.iter().collect::<String>(),
                                RunContent::Slot(n) => format!("{{{n}}}"),
                            })
                            .collect()
                    },
                );
            }
            assert!(start.elapsed() < Duration::from_secs(10), "nothing landed");
            std::thread::sleep(Duration::from_millis(1));
        };
        println!("{id:#x}: {shown:?}");
        if shown != want {
            wrong.push(shown);
        }
    }
    assert!(wrong.is_empty(), "differs: {wrong:?}");
    assert!(header_anchors.is_empty(), "no link: {header_anchors:?}");
}

/// `0x15821` in English (this test reads the archive beside
/// the installed game executable).
const HEADER_EN: &str = "...";
