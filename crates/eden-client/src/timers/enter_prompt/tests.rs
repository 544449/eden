//! `CheckPromptBeforeEnterMission` and `IsAreaComplete`.

use super::{
    Answer, AreaInfo, Bits, CAMPAIGN_EYE_OF_THE_NORTH, CONTINENT_BATTLE_ISLES, EnterInputs, Mode,
    Order, Prompt, TOMB_OF_THE_PRIMEVAL_KINGS, area_complete, prompt, region_type,
};

/// A Nightfall mission outpost.
const MISSION: AreaInfo = AreaInfo {
    campaign: 3,
    continent: 4,
    kind: region_type::MISSION_OUTPOST,
};

#[allow(
    clippy::fn_params_excessive_bools,
    reason = "the four bits as the fixture names them"
)]
const fn bits(completed: bool, bonus: bool, completed_hm: bool, bonus_hm: bool) -> Bits {
    Bits {
        completed,
        bonus,
        completed_hm,
        bonus_hm,
    }
}

/// A mission is complete with its mode's mission and bonus bits (the bonus
/// not needed in the Eye of the North); an elite mission, the Tomb and map
/// 0 always; an explorable on the Battle Isles always, else when
/// vanquished; no table: not.
#[test]
fn the_area_is_complete_as_gwtoolbox_reads_it() {
    let m = 500;
    let i = Some(MISSION);
    assert!(area_complete(
        m,
        i,
        bits(true, true, false, false),
        false,
        Mode::Normal
    ));
    assert!(!area_complete(
        m,
        i,
        bits(true, false, false, false),
        false,
        Mode::Normal
    ));
    assert!(!area_complete(
        m,
        i,
        bits(true, true, false, false),
        false,
        Mode::Hard
    ));
    assert!(area_complete(
        m,
        i,
        bits(false, false, true, true),
        false,
        Mode::Hard
    ));
    let eotn = Some(AreaInfo {
        campaign: CAMPAIGN_EYE_OF_THE_NORTH,
        ..MISSION
    });
    assert!(area_complete(
        m,
        eotn,
        bits(true, false, false, false),
        false,
        Mode::Normal
    ));
    let elite = Some(AreaInfo {
        kind: region_type::ELITE_MISSION,
        ..MISSION
    });
    assert!(area_complete(m, elite, Bits::default(), false, Mode::Hard));
    assert!(area_complete(
        TOMB_OF_THE_PRIMEVAL_KINGS,
        i,
        Bits::default(),
        false,
        Mode::Normal
    ));
    assert!(area_complete(0, None, Bits::default(), false, Mode::Normal));
    let explorable = AreaInfo {
        kind: region_type::EXPLORABLE_ZONE,
        ..MISSION
    };
    assert!(!area_complete(
        m,
        Some(explorable),
        Bits::default(),
        false,
        Mode::Normal
    ));
    assert!(area_complete(
        m,
        Some(explorable),
        Bits::default(),
        true,
        Mode::Normal
    ));
    let isles = AreaInfo {
        continent: CONTINENT_BATTLE_ISLES,
        ..explorable
    };
    assert!(area_complete(
        m,
        Some(isles),
        Bits::default(),
        false,
        Mode::Normal
    ));
    assert!(!area_complete(
        m,
        None,
        bits(true, true, true, true),
        false,
        Mode::Normal
    ));
}

fn inputs(hard: bool, b: Bits) -> EnterInputs {
    EnterInputs {
        on: true,
        prompted: false,
        players: 1,
        map: 500,
        info: Some(MISSION),
        bits: b,
        vanquished: false,
        hard,
        hard_unlocked: true,
    }
}

/// The prompt: hard mode over a hard-done, normal-not mission → normal;
/// normal mode over a normal-done, hard-not mission (hard mode unlocked) →
/// hard; nothing when off, answered, with another player, both done or
/// neither, or hard mode locked.
#[test]
fn the_prompt_offers_the_mode_not_yet_done() {
    let nm_done = bits(true, true, false, false);
    let hm_done = bits(false, false, true, true);
    assert_eq!(prompt(&inputs(true, hm_done)), Some(Prompt::ToNormal));
    assert_eq!(prompt(&inputs(false, nm_done)), Some(Prompt::ToHard));
    assert_eq!(prompt(&inputs(false, hm_done)), None);
    assert_eq!(prompt(&inputs(true, nm_done)), None);
    assert_eq!(prompt(&inputs(false, bits(true, true, true, true))), None);
    assert_eq!(prompt(&inputs(false, Bits::default())), None);
    let off = EnterInputs {
        on: false,
        ..inputs(false, nm_done)
    };
    assert_eq!(prompt(&off), None);
    let answered = EnterInputs {
        prompted: true,
        ..inputs(false, nm_done)
    };
    assert_eq!(prompt(&answered), None);
    let two = EnterInputs {
        players: 2,
        ..inputs(false, nm_done)
    };
    assert_eq!(prompt(&two), None);
    let locked = EnterInputs {
        hard_unlocked: false,
        ..inputs(false, nm_done)
    };
    assert_eq!(prompt(&locked), None);
}

/// Yes toggles the party's mode, then enters; no enters.
#[test]
fn the_answer_switches_then_enters() {
    assert_eq!(
        Answer::Yes.orders(false),
        [Order::HardMode(true), Order::Enter]
    );
    assert_eq!(
        Answer::Yes.orders(true),
        [Order::HardMode(false), Order::Enter]
    );
    assert_eq!(Answer::No.orders(true), [Order::Enter]);
}
