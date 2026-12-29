//! The emote action's Collector's Edition effects (`super` module docs).

use super::*;

/// An emote id that is neither dance.
const WAVE: u32 = 0x0123_4567;

#[allow(
    clippy::unnecessary_wraps,
    reason = "the fixture's argument is an Option"
)]
fn class(profession: u8, sex: u8) -> Option<EmoteClass> {
    Some(EmoteClass {
        profession,
        sex,
        overridden: false,
    })
}

fn link(kind: LinkKind, name: [u16; 2]) -> EmoteEffect {
    EmoteEffect::Link {
        kind,
        file: file_id(name),
    }
}

/// **THE NAMES ARE FILE IDS**: every name the tables hold converts as
/// the path-to-id conversion does, to the client's ids.
///
/// Fails if `file_id` drops its `- 0xff00ff` bias.
#[test]
fn the_names_are_the_file_ids_the_client_converts() {
    let all = names::HANDS
        .iter()
        .chain(&names::ASSASSIN_DANCER)
        .chain(&names::RITUALIST_DANCER)
        .chain(&[
            names::HANDS_DEFAULT,
            names::PARAGON_EFFECT,
            names::DERVISH_EFFECT,
        ]);
    for name in all {
        assert_eq!(
            Some(file_id(*name)),
            eden_assets::animation::merge::file_id_from_name(name),
            "{name:x?}"
        );
    }
    assert_eq!(file_id(names::HANDS_DEFAULT), 144_780);
    assert_eq!(file_id(names::PARAGON_EFFECT), 272_500);
    assert_eq!(file_id(names::DERVISH_EFFECT), 272_495);
    assert_eq!(file_id(names::ASSASSIN_DANCER[0]), 193_187);
    assert_eq!(file_id(names::RITUALIST_DANCER[1]), 193_194);
}

/// **FLAG 1 LINKS THE CLASS HANDS ONCE**: any emote with flag 1 links
/// the emote-hands table `[class − 1]` as type 5; while the link is on (`0x40`) a
/// second emote links nothing; a class outside 1..=10 takes the default.
///
/// Fails if the effect mark test is dropped (a second link).
#[test]
fn flag_1_links_the_class_hands_once() {
    let mut fx = EmoteEffects::default();
    let (play, effects) = fx.process(class(ASSASSIN, 0), WAVE, EMOTE_FLAG_HANDS);
    assert_eq!(play, WAVE);
    assert_eq!(effects, vec![link(LinkKind::Hands, names::HANDS[6])]);
    assert_eq!(fx.bits(), AGENT_EMOTE_LINKED);
    let (_, again) = fx.process(class(ASSASSIN, 0), WAVE, EMOTE_FLAG_HANDS);
    assert!(again.is_empty(), "one link while 0x40 holds");
    let mut other = EmoteEffects::default();
    let (_, effects) = other.process(class(0, 0), WAVE, EMOTE_FLAG_HANDS);
    assert_eq!(effects, vec![link(LinkKind::Hands, names::HANDS_DEFAULT)]);
    let (_, none) = EmoteEffects::default().process(class(ASSASSIN, 0), WAVE, 0);
    assert!(none.is_empty(), "no flag, no link");
}

/// **AN ASSASSIN'S /DANCENEW WITH FLAG 2 DANCES WITH ITS DANCER**: the
/// dancer by sex, `/dancenew` played, no hands even with flag 1; again with
/// the dancer held, no second dancer. Flag 8 clear removes the held dancer
/// first.
///
/// Fails if `create_dancers` answers false while `0x80` holds.
#[test]
fn an_assassins_dancenew_dances_with_its_dancer() {
    let mut fx = EmoteEffects::default();
    let flags = EMOTE_FLAG_DANCERS | EMOTE_FLAG_HANDS | EMOTE_FLAG_KEEP_SAME;
    let (play, effects) = fx.process(class(ASSASSIN, 1), DANCE_NEW, flags);
    assert_eq!(play, DANCE_NEW);
    assert_eq!(
        effects,
        vec![EmoteEffect::Dancer {
            file: file_id(names::ASSASSIN_DANCER[1])
        }]
    );
    assert_eq!(fx.bits(), AGENT_EMOTE_DANCER);
    let (play, again) = fx.process(class(ASSASSIN, 1), DANCE_NEW, flags);
    assert_eq!((play, again), (DANCE_NEW, vec![]), "the dancer is held");
    let (play, removed) = fx.process(class(ASSASSIN, 1), DANCE_NEW, EMOTE_FLAG_DANCERS);
    assert_eq!(play, DANCE_NEW);
    assert_eq!(
        removed,
        vec![
            EmoteEffect::RemoveDancer,
            EmoteEffect::Dancer {
                file: file_id(names::ASSASSIN_DANCER[1])
            }
        ]
    );
}

/// **A PARAGON'S AND A DERVISH'S /DANCENEW WITH FLAG 4 LINK THEIR CLASS
/// EFFECT** (type 1); flag 2 alone does nothing for them but play `/dance`.
///
/// Fails if the Paragon and Dervish names are swapped.
#[test]
fn a_paragons_and_a_dervishs_dancenew_link_their_effect() {
    for (p, name) in [
        (PARAGON, names::PARAGON_EFFECT),
        (DERVISH, names::DERVISH_EFFECT),
    ] {
        let mut fx = EmoteEffects::default();
        let (play, effects) = fx.process(class(p, 0), DANCE_NEW, 14);
        assert_eq!(play, DANCE_NEW);
        assert_eq!(effects, vec![link(LinkKind::Preferred, name)]);
        assert_eq!(fx.bits(), AGENT_EMOTE_LINKED);
        let (play, none) =
            EmoteEffects::default().process(class(p, 0), DANCE_NEW, EMOTE_FLAG_DANCERS);
        assert_eq!((play, none), (DANCE, vec![]));
    }
}

/// **/DANCENEW WITHOUT ITS EFFECT PLAYS /DANCE**: a Warrior, a Ritualist
/// without flag 2, a Dervish whose link is already on; flag 1 still links
/// the hands on the fallback.
///
/// Fails if the fallback's `play = DANCE` is dropped.
#[test]
fn dancenew_without_its_effect_plays_dance() {
    let (play, effects) = EmoteEffects::default().process(class(1, 0), DANCE_NEW, EMOTE_FLAG_HANDS);
    assert_eq!(play, DANCE);
    assert_eq!(effects, vec![link(LinkKind::Hands, names::HANDS[0])]);
    let (play, _) =
        EmoteEffects::default().process(class(RITUALIST, 0), DANCE_NEW, EMOTE_FLAG_CLASS_EFFECT);
    assert_eq!(play, DANCE);
    let mut linked = EmoteEffects::default();
    let _ = linked.process(class(DERVISH, 0), WAVE, EMOTE_FLAG_HANDS);
    let (play, none) = linked.process(class(DERVISH, 0), DANCE_NEW, 14);
    assert_eq!((play, none), (DANCE, vec![]));
}

/// **AN OVERRIDE AND AN Unknown CLASS GET NOTHING**: under an override no link
/// and no dancer (`/dancenew` falls back); an agent without a class plays what
/// it was given.
///
/// Fails if `create_dancers` ignores `overridden`.
#[test]
fn an_override_and_an_unread_class_get_nothing() {
    let over = Some(EmoteClass {
        profession: ASSASSIN,
        sex: 0,
        overridden: true,
    });
    let (play, effects) = EmoteEffects::default().process(over, DANCE_NEW, 0xf);
    assert_eq!((play, effects), (DANCE, vec![]));
    let (play, effects) = EmoteEffects::default().process(None, DANCE_NEW, 0xf);
    assert_eq!((play, effects), (DANCE_NEW, vec![]));
}

/// **THE EFFECTS GO WITH THE EMOTE STATE**: held while the state is 12 or
/// 13, removed (both, once) on any other state.
///
/// Fails if the state test reads only 12.
#[test]
fn the_effects_go_with_the_emote_state() {
    let mut fx = EmoteEffects::default();
    let _ = fx.process(class(ASSASSIN, 0), WAVE, EMOTE_FLAG_HANDS);
    let _ = fx.process(class(ASSASSIN, 0), DANCE_NEW, EMOTE_FLAG_DANCERS);
    assert_eq!(fx.bits(), AGENT_EMOTE_LINKED | AGENT_EMOTE_DANCER);
    assert_eq!(fx.advance(Some(EMOTE_STATE)), None);
    assert_eq!(fx.advance(Some(EMOTE_LOOP_STATE)), None);
    assert_eq!(
        fx.advance(Some(0)),
        Some(EmoteRemoval {
            links: true,
            dancer: true
        })
    );
    assert_eq!(fx.bits(), 0);
    assert_eq!(fx.advance(None), None, "once");
}

/// The player appearance word's profession (slot 3) and sex (slot 6).
#[test]
fn a_players_class_is_its_appearance_words() {
    let word = (u32::from(DERVISH) << 20) | 1;
    assert_eq!(
        EmoteClass::of_player(word),
        EmoteClass {
            profession: DERVISH,
            sex: 1,
            overridden: false
        }
    );
}
