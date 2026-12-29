//! The second-factor dialog's strings against the retail archive.
//! `#[ignore]`: needs the game executable beside `EDEN_GAME_DAT`.

use std::time::{Duration, Instant};

use super::text;
use crate::ui_art::RunContent;
use crate::ui_strings::{Language, StringKey, StringService};

/// Each id decodes to its English text (the URL line with its `%str1%`
/// slot); the URL line's slot is inside `<a=1>`, the anchor that is the clickable
/// link.
#[test]
#[ignore = "requires a real Gw.exe + Gw.dat (EDEN_GAME_DAT); set EDEN_REQUIRE_GAME_DAT=1 to make a skip a failure"]
fn the_second_factor_strings_decode() {
    let Some(dat) = crate::retail_dat::game_dat() else {
        return;
    };
    let exe = dat.with_file_name("Gw.exe");
    let mut s = StringService::open(&dat, &exe, Language::ENGLISH).expect("string service");
    let mut wrong = Vec::new();
    let mut url_anchor = None;
    for (id, want) in [
        (
            text::METHOD_EMAIL,
            "You've enabled e-mail authentication for this account. Since you're logging in \
             from a new IP address, you're required to authenticate using the e-mail that has \
             been sent to you. Please use the link provided to authenticate this log-in.",
        ),
        (
            text::METHOD_OTHER,
            "You've enabled and linked the Guild Wars Authenticator to your account. Please \
             use the app to authenticate this log-in.",
        ),
        (text::URL_LINE, "{0}"),
        (text::CODE_LABEL, "Enter the authentication code:"),
        (text::REMEMBER, "Remember this network"),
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
                        if id == text::URL_LINE {
                            let rich = t.rich();
                            url_anchor = rich
                                .runs
                                .iter()
                                .find(|r| r.content == RunContent::Slot(0))
                                .and_then(|r| r.style.anchor)
                                .and_then(|a| rich.anchors.get(usize::from(a)))
                                .map(|a| a.id);
                        }
                        t.rich()
                            .runs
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
    assert_eq!(url_anchor, Some(Some(1)), "the URL is the text of <a=1>");
}
