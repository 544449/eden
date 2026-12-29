//! GWToolbox's `AcceptFirstAvailableBounty`'s data against the retail archive: the
//! two priests' coded names GWToolbox compares the speaker with, and the
//! two blessings' skill names. `#[ignore]`: needs the game executable beside
//! `EDEN_GAME_DAT`.

use super::bounty::{
    BLESSING_OF_THE_KURZICKS, BLESSING_OF_THE_LUXONS, KURZICK_PRIEST, LUXON_PRIEST,
};
use crate::retail_dat::one;
use crate::skill::{SkillData, SkillId};
use crate::ui_strings::{Language, StringKey, StringService, UiText, WireText};

fn plain(t: &UiText) -> String {
    crate::retail_dat::with_slots(t, |_| "#".to_owned())
}

#[test]
#[ignore = "requires a real Gw.exe + Gw.dat (EDEN_GAME_DAT); set EDEN_REQUIRE_GAME_DAT=1 to make a skip a failure"]
fn the_bounty_names_and_blessings_say_what_gwtoolbox_reads() {
    let Some(dat) = crate::retail_dat::game_dat() else {
        return;
    };
    let exe = dat.with_file_name("Gw.exe");
    let skills = SkillData::from_exe(&exe).expect("skill tables");
    let mut s = StringService::open(&dat, &exe, Language::ENGLISH).expect("string service");
    s.set_skills(skills.clone());
    let mut wrong = Vec::new();
    for (units, want) in [(LUXON_PRIEST, "Luxon"), (KURZICK_PRIEST, "Kurzick")] {
        let mut wire = units.to_vec();
        wire.push(0);
        let handle = s.submit_wire(WireText::from_wire(wire));
        let t =
            one(&mut s, StringKey::Wire(handle)).map_or_else(|e| format!("<{e}>"), |t| plain(&t));
        println!("priest {units:04x?}: {t}");
        if !t.contains(want) {
            wrong.push(t);
        }
    }
    for (skill, want) in [
        (BLESSING_OF_THE_LUXONS, "Blessing of the Luxons"),
        (BLESSING_OF_THE_KURZICKS, "Blessing of the Kurzicks"),
    ] {
        let name = skills.get(SkillId(skill)).map(|r| r.name_id).map(|id| {
            one(&mut s, StringKey::Id(id)).map_or_else(|e| format!("<{e}>"), |t| plain(&t))
        });
        println!("skill {skill}: {name:?}");
        if name.as_deref() != Some(want) {
            wrong.push(format!("{skill}: {name:?}"));
        }
    }
    assert!(wrong.is_empty(), "differs: {wrong:?}");
}
