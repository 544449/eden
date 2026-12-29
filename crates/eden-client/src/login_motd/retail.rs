//! The MOTD's strings and fileId 10 against the retail archive.
//! `#[ignore]`: needs the game executable beside `EDEN_GAME_DAT`.

use super::{EVENTS, YEARLY, text};
use crate::ui_strings::{Language, StringKey, StringService};

/// The ids decode (none is missing), and the ones checked by hand read as
/// below. Prints every string for the record: each weekly body ends "Weekly
/// bonuses last until 3 PM GMT on Monday", the week turn the client's
/// 222660-minute origin gives. Fails when `CHECKED`'s Wintersday row reads
/// "Winterday".
#[test]
#[ignore = "requires a real Gw.exe + Gw.dat (EDEN_GAME_DAT); set EDEN_REQUIRE_GAME_DAT=1 to make a skip a failure"]
fn the_motd_strings_decode() {
    let Some(dat) = crate::retail_dat::game_dat() else {
        return;
    };
    let exe = dat.with_file_name("Gw.exe");
    let mut s = StringService::open(&dat, &exe, Language::ENGLISH).expect("string service");
    let mut ids = vec![text::ANNOUNCE];
    ids.extend(YEARLY.iter().flat_map(|w| [w.item.header, w.item.text]));
    ids.extend(EVENTS.iter().flat_map(|&(_, h, t)| [h, t]));
    let mut failed = Vec::new();
    let mut shown = std::collections::BTreeMap::new();
    for id in ids {
        let text = crate::retail_dat::one(&mut s, StringKey::Id(id))
            .map(|t| crate::retail_dat::slotted(&t));
        match text {
            Ok(t) => {
                println!("{id:#x}: {t:?}");
                shown.insert(id, t);
            }
            Err(e) => failed.push(format!("{id:#x}: {e}")),
        }
    }
    assert!(failed.is_empty(), "{failed:?}");
    for (id, want) in CHECKED {
        assert_eq!(shown.get(&id).map(String::as_str), Some(want), "{id:#x}");
    }
}

/// The ids read by hand.
const CHECKED: [(u32, &str); 5] = [
    (text::ANNOUNCE, "Announcements:"),
    (0x185fb, "Canthan New Year"),
    (0x18613, "Wintersday"),
    (0x186e9, "Extra Luck Bonus"),
    (0x186d9, "Guild Versus Guild Bonus"),
];
