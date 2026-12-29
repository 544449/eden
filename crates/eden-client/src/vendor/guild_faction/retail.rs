//! The faction donation page's strings against the retail archive.
//! `#[ignore]`: needs the game executable beside `EDEN_GAME_DAT`.

use super::{FACTIONS, Standing, cost, letter_body, text};
use crate::retail_dat::one;
use crate::ui_strings::{Language, ParamText, StringKey, StringService, UiText};

fn plain(t: &UiText) -> String {
    let mut out = crate::retail_dat::slotted(t);
    for p in t.params() {
        use std::fmt::Write as _;
        let _ = write!(out, " [{p:?}]");
    }
    out
}

/// Each string decodes; the greetings and the letter with their values in.
#[test]
#[ignore = "requires a real Gw.exe + Gw.dat (EDEN_GAME_DAT); set EDEN_REQUIRE_GAME_DAT=1 to make a skip a failure"]
#[allow(
    clippy::too_many_lines,
    reason = "one retail pass over every faction string"
)]
fn the_faction_strings_decode() {
    let Some(dat) = crate::retail_dat::game_dat() else {
        return;
    };
    let exe = dat.with_file_name("Gw.exe");
    let mut s = StringService::open(&dat, &exe, Language::ENGLISH).expect("string service");
    let name: Vec<u16> = "Eden Example".encode_utf16().collect();
    let guild: Vec<u16> = "Eden Guild".encode_utf16().collect();
    let mut keys = vec![
        StringKey::Id(text::CAPTION),
        StringKey::Id(text::PROMPT),
        StringKey::Id(text::PLEDGE),
        StringKey::Id(text::CLOSE),
    ];
    for (faction, t) in (0_u8..).zip(FACTIONS.iter()) {
        keys.push(cost(faction).expect("cost"));
        keys.push(StringKey::Id(t.letter_title));
        let body = letter_body(faction, &name, &guild).expect("body");
        keys.push(StringKey::Wire(s.submit_wire(body)));
        for points in [6000, 1000, 3000] {
            let st = Standing {
                guild: true,
                dominant: 4,
                alliance: Some((faction, 1234)),
                points,
            };
            let g = st.greeting_text(faction, &name, &guild).expect("greeting");
            keys.push(StringKey::Wire(s.submit_wire(g)));
        }
        for st in [
            Standing {
                guild: true,
                dominant: 1 - faction,
                alliance: Some((faction, 1)),
                points: 0,
            },
            Standing {
                guild: true,
                dominant: 4,
                alliance: Some((1 - faction, 1)),
                points: 0,
            },
            Standing::default(),
        ] {
            let st = Standing {
                dominant: if st.guild { st.dominant } else { 4 },
                ..st
            };
            let g = st.greeting_text(faction, &name, &guild).expect("greeting");
            keys.push(StringKey::Wire(s.submit_wire(g)));
        }
    }
    let mut shown = Vec::new();
    for key in keys {
        let t = one(&mut s, key).map_or_else(|e| format!("<{e}>"), |t| plain(&t));
        println!("{key:?}: {t:?}");
        shown.push(t);
    }
    assert!(shown.iter().all(|t| !t.starts_with('<')), "{shown:?}");
    let named = format!(
        " [{:?}] [{:?}]",
        ParamText::expected("Eden Example"),
        ParamText::expected("Eden Guild")
    );
    // Per faction: cost, title, body, the six greetings.
    let want: [(usize, &str); 12] = [
        (0, "Pledge Faction"),
        (1, "Enter your name."),
        (2, "Sign"),
        (3, "Goodbye"),
        (
            4,
            "Total Cost: 5,000 Kurzick faction\nAlliance Benefit: + Kurzick faction",
        ),
        (5, "Proclamation of Allegiance"),
        (
            7,
            "In our official records, your alliance has {0},{1} Kurzick faction, but",
        ),
        (10, "My services are for Kurzicks and our allies only."),
        (
            13,
            "Total Cost: 5,000 Luxon faction\nAlliance Benefit: + Luxon faction",
        ),
        (14, "Declaration of Loyalty"),
        (
            16,
            "In the minds of our people, your alliance has {0},{1} Luxon faction, but",
        ),
        (
            21,
            "I am very busy and have no time to waste on someone like you.",
        ),
    ];
    for (i, w) in want {
        assert!(shown[i].starts_with(w), "{i}: {:?}", shown[i]);
    }
    for i in [6, 15] {
        assert!(shown[i].starts_with("I, {0}, ") || shown[i].contains(" I, {0}, "));
        assert!(shown[i].ends_with(&named), "{i}: {:?}", shown[i]);
    }
}
