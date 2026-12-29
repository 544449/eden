//! The Hero window's name strings against the retail archive. `#[ignore]`:
//! needs the game executable beside `EDEN_GAME_DAT`.

use eden_text::encode_u32;

use super::{text, tier_name};
use crate::agent_text::names::player_name;
use crate::retail_dat::one;
use crate::ui_strings::{Language, ParamText, StringKey, StringService, UiText};

/// The text, each wire slot as `{n}`, and the slots' parameters (only `eden-ui`
/// reads a parameter's glyphs; compared here by value).
fn plain(t: &UiText) -> (String, Vec<ParamText>) {
    (crate::retail_dat::slotted(t), t.params().to_vec())
}

/// `text` with `params` expected in its slots.
fn want(text: &str, params: &[&str]) -> (String, Vec<ParamText>) {
    (
        text.to_owned(),
        params.iter().map(|p| ParamText::expected(p)).collect(),
    )
}

/// Every name the Titles rows and the header compose resolves to its text: a
/// ranked tier (the title tier's coded name `(tier, sex, 1)`, both sexes' lead
/// strings 10 / 11, a plain and a tenths rank; a tier name as one id, with a
/// key, and the server's terminated form), an unranked title (`0x78bd`), and a
/// player's name (`0xaa9`, a literal). The ids are the client's own strings
/// ("Titles", "Faction"), standing in for the server's tier names.
#[test]
#[ignore = "requires a real Gw.exe + Gw.dat (EDEN_GAME_DAT); set EDEN_REQUIRE_GAME_DAT=1 to make a skip a failure"]
fn the_title_rows_and_the_header_name_resolve() {
    /// "Titles" (the tab's label).
    const TITLES: u32 = 0x6b94;
    /// "Faction".
    const FACTION: u32 = 0x6b93;
    let Some(dat) = crate::retail_dat::game_dat() else {
        return;
    };
    let exe = dat.with_file_name("Gw.exe");
    let mut s = StringService::open(&dat, &exe, Language::ENGLISH).expect("string service");
    let mut wrong = Vec::new();
    let mut terminated = encode_u32(TITLES);
    terminated.push(eden_text::TERM_FINAL);
    let ranked = [
        (encode_u32(TITLES), 0, 3, want("Titles ({0})", &["3"])),
        (terminated, 0, 3, want("Titles ({0})", &["3"])),
        (
            encode_u32(FACTION),
            1,
            25,
            want("Faction ({0}.{1}%)", &["2", "5"]),
        ),
    ];
    for sex in [0, 1] {
        for (name, flags, rank, want) in &ranked {
            let w = tier_name(*flags, *rank, name, sex).expect("validates");
            let h = s.submit_wire(w);
            let shown = one(&mut s, StringKey::Wire(h)).map(|t| plain(&t));
            println!("sex {sex} {name:x?} rank {rank}: {shown:?}");
            if shown.as_ref() != Ok(want) {
                wrong.push(format!("{name:x?} {sex}: {shown:?}"));
            }
        }
    }
    let unranked = StringKey::nested(text::UNRANKED, &[TITLES]).expect("a key");
    let shown = one(&mut s, unranked).map(|t| plain(&t));
    if shown != Ok(want("Titles (no title earned)", &[])) {
        wrong.push(format!("unranked: {shown:?}"));
    }
    let units: Vec<u16> = "Test Alpha".encode_utf16().collect();
    let h = s.submit_wire(player_name(&units).expect("validates"));
    let shown = one(&mut s, StringKey::Wire(h)).map(|t| plain(&t));
    if shown != Ok(want("{0}", &["Test Alpha"])) {
        wrong.push(format!("header: {shown:?}"));
    }
    assert!(wrong.is_empty(), "differs: {wrong:?}");
}
