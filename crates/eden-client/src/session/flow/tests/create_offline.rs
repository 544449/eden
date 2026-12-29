//! `Flow::create_offline`: the mock server's create puts the
//! card in the session's roster, so Play of the new slot runs like any other
//! character's; off character select, or with a name that is not UTF-16, it
//! is refused and nothing changes.

use super::{FlowError, FlowStage, FlowUpdate, Rig, at_char_select, pump_until};
use crate::{CharacterCard, CharacterName};

/// An invented character: a level-1 Ranger at Ascalon City.
fn card() -> CharacterCard {
    CharacterCard {
        name: CharacterName::new("Test Gamma".to_owned()),
        error: 0,
        last_outpost: 148,
        campaign: 1,
        level: 1,
        is_pvp: false,
        helm_shown: true,
        has_guild: false,
        primary_profession: 2,
        secondary_profession: 0,
        appearance_word: 0x0102_0304,
        worn: Vec::new(),
        dye: Vec::new(),
        beta_modes: crate::qol::beta_modes::BetaModes::NONE,
    }
}

fn units(name: &str) -> Vec<u16> {
    name.encode_utf16().collect()
}

/// The mock server creates offline: the type pick and the preview send
/// nothing, the roster grows by the card, a roster update follows, and Play of
/// the new slot (not the account's current character: `CtoA 10`, then
/// `{14, 41}`) loads the map.
#[test]
fn a_created_character_joins_the_roster_and_plays() {
    let mut flow = at_char_select();
    let before = flow.roster().map_or(0, |r| r.characters().len());
    let _ = flow.take_updates();
    let flushes = flow.auth.flushes.len();
    flow.begin_create(false).expect("a no-op");
    assert_eq!(flow.stage(), FlowStage::CharSelect);
    // An invented male Warrior of Prophecies in a starter dye.
    flow.send_creation_preview(0x0010_0000, 1, 9)
        .expect("a no-op");
    flow.create(&units("Test Gamma"), &card(), 0)
        .expect("the mock server creates");
    assert_eq!(flow.auth.flushes.len(), flushes, "nothing on the wire");
    let roster = flow.roster().expect("a roster");
    assert_eq!(roster.characters().len(), before + 1);
    assert_eq!(
        roster.characters().last().map(|c| c.level),
        Some(1),
        "the card's own summary"
    );
    assert!(
        flow.take_updates()
            .iter()
            .any(|u| matches!(u, FlowUpdate::Roster(_))),
        "the new roster follows"
    );
    flow.play(before).expect("the new slot plays");
    let stage = pump_until(&mut flow, |s| matches!(s, FlowStage::InWorld(_)));
    assert!(matches!(stage, FlowStage::InWorld(_)), "{stage:?}");
    assert!(flow.auth.seen.contains(&10), "{:?}", flow.auth.flushes);
    assert_eq!(
        flow.auth.flushes.last().map(Vec::as_slice),
        Some(&[14, 41][..])
    );
    assert!(
        flow.auth.violations.is_empty(),
        "{:?}",
        flow.auth.violations
    );
}

/// Off character select (the login screen) and for unpaired surrogates the
/// create is refused and the roster is untouched.
#[test]
fn a_create_out_of_place_or_with_a_bad_name_is_refused() {
    let (mut flow, _) = Rig::new().build();
    let refused = Err(FlowError::OutOfOrder {
        what: "an offline create",
    });
    assert_eq!(flow.create_offline(&units("Test Gamma"), &card()), refused);
    let mut flow = at_char_select();
    let before = flow.roster().map_or(0, |r| r.characters().len());
    assert_eq!(flow.create_offline(&[0xD800, 0x41], &card()), refused);
    assert_eq!(flow.roster().map_or(0, |r| r.characters().len()), before);
}
