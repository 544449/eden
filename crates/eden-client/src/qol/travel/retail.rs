//! The district-full error's text against the retail
//! archive. `#[ignore]`: needs the game executable beside `EDEN_GAME_DAT`.

use super::DISTRICT_FULL_TEXT;
use crate::retail_dat::{one, plain};
use crate::ui_strings::{Language, StringKey, StringService};

/// Party error 39's text (the party error text table)
/// decodes to the line GWToolbox's retry tests for
/// (`TravelWindow.cpp` 261: "That district is full. Please select
/// another.").
#[test]
#[ignore = "requires a real Gw.exe + Gw.dat (EDEN_GAME_DAT); set EDEN_REQUIRE_GAME_DAT=1 to make a skip a failure"]
fn the_district_full_error_is_gwtoolboxs_line() {
    let Some(dat) = crate::retail_dat::game_dat() else {
        return;
    };
    let exe = dat.with_file_name("Gw.exe");
    let mut s = StringService::open(&dat, &exe, Language::ENGLISH).expect("string service");
    let text = one(&mut s, StringKey::Id(DISTRICT_FULL_TEXT)).expect("decodes");
    assert_eq!(
        plain(&text),
        "That district is full. Please select another."
    );
}
