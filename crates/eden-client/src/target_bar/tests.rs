//! The target bar's tests and the relation read.

use super::*;

const OWN: u32 = 0x1234;

fn foe() -> TargetFacts {
    TargetFacts {
        kind: TargetKind::Character,
        relation: Some(Relation::Enemy),
        team_token: 0x99,
        player: false,
        status: Some(0),
    }
}

#[test]
fn the_relation_is_the_team_token_against_the_players() {
    assert_eq!(relation(OWN, OWN, 0x3000_0001, 0), Relation::Ally);
    assert_eq!(relation(OWN, OWN, 0x2000_0001, 0x10), Relation::Ally);
    assert_eq!(relation(OWN, OWN, 0x2000_0001, 0x200), Relation::Npc);
    assert_eq!(relation(OWN, OWN, 0x2000_0001, 0x100), Relation::Minion);
    assert_eq!(relation(OWN, OWN, 0x2000_0001, 0), Relation::SpiritPet);
    assert_eq!(
        relation(token::NEUTRAL, OWN, 0x2000_0001, 0),
        Relation::Neutral
    );
    assert_eq!(
        relation(token::NON_COMBATANT, OWN, 0x2000_0001, 0),
        Relation::Npc
    );
    assert_eq!(relation(0x99, OWN, 0x3000_0001, 0x30), Relation::Enemy);
}

#[test]
fn the_backdrop_tints_a_foe_in_an_explorable_only() {
    assert_eq!(
        backdrop(&foe(), MissionMap::Explorable, 0),
        Some(0x80FF_0000)
    );
    assert_eq!(backdrop(&foe(), MissionMap::Outpost, 0), None);
    let npc = TargetFacts {
        relation: Some(Relation::Npc),
        team_token: token::NON_COMBATANT,
        ..foe()
    };
    assert_eq!(backdrop(&npc, MissionMap::Explorable, 0), None);
    let ally = TargetFacts {
        relation: Some(Relation::Ally),
        ..foe()
    };
    assert_eq!(
        backdrop(&ally, MissionMap::Explorable, MISSION_FLAG_FOES_ONLY),
        None
    );
    assert_eq!(
        backdrop(&ally, MissionMap::Explorable, 0),
        Some(0x8000_FF00)
    );
}

#[test]
fn a_dead_foe_drops_and_a_dead_ally_stays() {
    assert!(clears_on_death(Some(Relation::Enemy)));
    assert!(clears_on_death(Some(Relation::Npc)));
    assert!(!clears_on_death(Some(Relation::Ally)));
    let dead_ally = TargetFacts {
        relation: Some(Relation::Ally),
        status: Some(status::DEAD),
        ..foe()
    };
    assert_eq!(
        backdrop(&dead_ally, MissionMap::Explorable, 0),
        Some(0x80A0_A0A0)
    );
}

#[test]
fn poison_wins_and_deep_wound_draws_at_0_8() {
    let skin = |s| match fill(Some(s), 1.0) {
        TargetFill::Stat { skin, .. } => skin,
        TargetFill::Unavailable => u8::MAX,
    };
    assert_eq!(skin(0x40 | 0x01), 7);
    assert_eq!(skin(0x01), 0);
    assert_eq!(skin(0x400), 1);
    assert_eq!(skin(0x800), 5);
    assert_eq!(
        fill(Some(status::DEEP_WOUND), 0.5),
        TargetFill::Stat {
            skin: 5,
            fraction: 0.4
        }
    );
    assert_eq!(fill(None, 0.5), TargetFill::Unavailable);
}

#[test]
fn the_dots_follow_the_status_word_and_the_combo() {
    let d = dots(0x8882, 2);
    assert_eq!(d.combo, Some(1));
    assert_eq!(d.status, [true, true, true, true]);
    assert_eq!(dots(0, 0), Dots::default());
}
