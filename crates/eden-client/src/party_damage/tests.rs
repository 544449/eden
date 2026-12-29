//! `PartyDamage.cpp`'s rules.

use super::{Hit, PartyDamage, RECENT_MS, Target, format_value, share};
use crate::agent_text::filter::Relation;
use crate::ui_strings::WireText;

const ME: u32 = 10;
const FOE: u32 = 50;
const FRIEND: u32 = 11;

fn foe(hp: f32) -> Target {
    Target {
        relation: Some(Relation::Enemy),
        player: false,
        hp,
        max_hp: 500,
        level: 20,
        model: 7,
    }
}

fn hit(value: f32) -> Hit {
    Hit {
        cause: ME,
        target: FOE,
        value,
    }
}

fn count(d: &mut PartyDamage, h: Hit, target: Target, now: u64) -> bool {
    d.hit(h, true, Some(Relation::Ally), target, false, now)
}

#[test]
fn damage_is_the_fraction_of_the_target_maximum_capped_by_its_health() {
    let mut d = PartyDamage::default();
    assert!(count(&mut d, hit(-0.1), foe(1.0), 1));
    assert_eq!(d.entry(ME).map(|e| e.damage), Some(50));
    // Overkill counts only the health it had.
    assert!(count(&mut d, hit(-0.5), foe(0.2), 2));
    assert_eq!(d.entry(ME).map(|e| e.damage), Some(150));
    assert_eq!(d.total(), 150);
}

#[test]
fn only_a_party_ally_counts_and_only_on_a_foe_or_a_friend() {
    let mut d = PartyDamage::default();
    // Not in the party, or not an ally: nothing.
    assert!(!d.hit(hit(-0.1), false, Some(Relation::Ally), foe(1.0), false, 1));
    assert!(!d.hit(hit(-0.1), true, Some(Relation::Npc), foe(1.0), false, 1));
    // Damage on a player or an ally: nothing.
    let mut player = foe(1.0);
    player.player = true;
    assert!(!count(&mut d, hit(-0.1), player, 1));
    let mut ally = foe(1.0);
    ally.relation = Some(Relation::Minion);
    assert!(!count(&mut d, hit(-0.1), ally, 1));
    // Healing on a foe: nothing; on an ally: healing.
    assert!(!count(&mut d, hit(0.1), foe(0.5), 1));
    let friend = Target {
        relation: Some(Relation::Ally),
        ..foe(0.5)
    };
    let heal = Hit {
        target: FRIEND,
        ..hit(0.2)
    };
    assert!(count(&mut d, heal, friend, 1));
    assert_eq!(d.entry(ME).map(|e| e.healing), Some(100));
    assert_eq!(d.total(), 0);
}

#[test]
fn an_unknown_maximum_comes_from_the_cache_then_the_level() {
    let mut d = PartyDamage::default();
    let mut t = foe(1.0);
    t.max_hp = 0;
    // No cache: level 20 → 500.
    assert!(count(&mut d, hit(-0.1), t, 1));
    assert_eq!(d.total(), 50);
    // A known maximum caches by model.
    let mut known = foe(1.0);
    known.max_hp = 1000;
    assert!(count(&mut d, hit(-0.1), known, 2));
    assert!(count(&mut d, hit(-0.1), t, 3));
    assert_eq!(d.total(), 50 + 100 + 100);
}

#[test]
fn recent_damage_clears_and_combat_time_splits_at_a_gap() {
    let mut d = PartyDamage::default();
    count(&mut d, hit(-0.1), foe(1.0), 1000);
    count(&mut d, hit(-0.1), foe(1.0), 3000);
    assert_eq!(d.combat_ms(), 2000);
    // A 6 s gap starts a new segment.
    count(&mut d, hit(-0.1), foe(1.0), 9000);
    count(&mut d, hit(-0.1), foe(1.0), 10_000);
    assert_eq!(d.combat_ms(), 3000);
    d.advance(10_000 + RECENT_MS);
    assert_eq!(d.entry(ME).map(|e| e.recent_damage), Some(200));
    d.advance(10_001 + RECENT_MS);
    assert_eq!(d.entry(ME).map(|e| e.recent_damage), Some(0));
}

/// The recent bars clear after the `EdenDamageTimeout`
/// row's time (`recent_max_time`), not the default's. Fails when
/// `advance_within` ignores its timeout.
#[test]
fn the_recent_bars_clear_after_the_timeout_row() {
    let mut d = PartyDamage::default();
    count(&mut d, hit(-0.1), foe(1.0), 1000);
    d.advance_within(3000, 2000);
    assert_eq!(
        d.entry(ME).map(|e| e.recent_damage),
        Some(50),
        "2000 ms old"
    );
    d.advance_within(3001, 2000);
    assert_eq!(
        d.entry(ME).map(|e| e.recent_damage),
        Some(0),
        "past 2000 ms"
    );
}

#[test]
fn entering_an_explorable_from_an_outpost_resets() {
    let mut d = PartyDamage::default();
    d.map_loaded(Some(true));
    count(&mut d, hit(-0.1), foe(1.0), 1);
    // Explorable to explorable keeps it.
    d.map_loaded(None);
    d.map_loaded(Some(true));
    assert_eq!(d.total(), 50);
    d.map_loaded(Some(false));
    d.map_loaded(Some(true));
    assert_eq!(d.total(), 0);
}

#[test]
fn the_share_and_the_value_text() {
    assert!((share(50, 200) - 25.0).abs() < f32::EPSILON);
    assert!(share(5, 0).abs() < f32::EPSILON);
    assert_eq!(format_value(999.0), "999");
    assert_eq!(format_value(1234.0), "1.23 k");
    assert_eq!(format_value(12_345.0), "12.3 k");
    assert_eq!(format_value(2_500_000.0), "2.50 m");
}

/// A health learnt is saved as GWToolbox's `healthlog.json` and read back
/// by the next session, whose hit uses it when the target's maximum is
/// unknown. Fails when `to_json` writes the sections as `[nm, hm]`, or
/// `load_max_hp_maps` is ignored.
#[test]
fn the_health_learnt_is_kept_as_gwtoolbox_s_healthlog() {
    use super::healthlog::{parse, to_json};
    let mut d = PartyDamage::default();
    assert!(count(&mut d, hit(-0.1), foe(1.0), 1));
    let mut hard = std::collections::BTreeMap::new();
    hard.insert(12_u32, 900_u32);
    let mut maps = d.max_hp_maps().clone();
    maps[1] = hard;
    let text = to_json(&maps);
    assert_eq!(
        text,
        "{
   \"health_hm\": {
      \"12\": 900
   },
   \"health_nm\": {
      \"7\": 500
   }
}"
    );
    assert_eq!(parse(&text), Some(maps.clone()));
    assert_eq!(
        parse(r#"{"health_nm":{"x":1,"8":-2,"9":3},"other":{}}"#).map(|m| m[0].clone()),
        Some([(9, 3)].into_iter().collect()),
        "a key or value not a DWORD skipped"
    );
    assert_eq!(parse("{"), None);

    let mut next = PartyDamage::default();
    next.load_max_hp_maps(maps);
    let unknown = Target {
        max_hp: 0,
        ..foe(1.0)
    };
    assert!(count(&mut next, hit(-0.1), unknown, 1));
    assert_eq!(next.entry(ME).map(|e| e.damage), Some(50), "10% of 500");
}

/// A rate over a few milliseconds of combat averages over a second: two hits
/// 4 ms apart do not read as 125,000 a second. Longer fights are unchanged.
#[test]
fn a_rate_over_a_few_milliseconds_averages_over_a_second() {
    assert_eq!(super::dps(500, 4), 500);
    assert_eq!(super::dps(7000, 2000), 3500);
    assert_eq!(super::dps(7000, 0), 0);
}

fn named(id: u16) -> WireText {
    crate::agent_text::names::wire_name(&[id]).expect("a name")
}

/// `agent`'s damage of `of` tenths of the foe's 500.
fn strike(d: &mut PartyDamage, agent: u32, of: u8) {
    let hit = Hit {
        cause: agent,
        ..hit(-0.1 * f32::from(of))
    };
    assert!(count(d, hit, foe(1.0), 1));
}

fn damage(d: &PartyDamage, agent: u32) -> u32 {
    d.entry(agent).map_or(0, |e| e.damage)
}

/// The next instance deals the ids in another order: each member has his own
/// row again. Fails if the rows stay with the ids.
#[test]
fn a_new_instance_gives_each_name_its_row() {
    let (ann, bob) = (named(0x120), named(0x121));
    let mut d = PartyDamage::default();
    d.members(&[(10, Some(&ann)), (11, Some(&bob))]);
    strike(&mut d, 10, 1);
    strike(&mut d, 11, 4);
    d.new_instance();
    assert_eq!((damage(&d, 10), damage(&d, 11), d.total()), (0, 0, 250));
    d.members(&[(10, Some(&bob)), (11, Some(&ann))]);
    assert_eq!((damage(&d, 10), damage(&d, 11), d.total()), (200, 50, 250));
}

/// A member leaves and comes back under another id: his row waits in the
/// party's total.
#[test]
fn a_member_who_comes_back_has_his_row() {
    let (ann, bob) = (named(0x120), named(0x121));
    let mut d = PartyDamage::default();
    d.members(&[(10, Some(&ann)), (11, Some(&bob))]);
    strike(&mut d, 11, 2);
    d.members(&[(10, Some(&ann))]);
    assert_eq!((damage(&d, 11), d.total()), (0, 100));
    d.members(&[(10, Some(&ann)), (12, Some(&bob))]);
    assert_eq!((damage(&d, 10), damage(&d, 12), d.total()), (0, 100, 100));
}

/// Two members of one name (one hero in two players' parties): each takes one
/// row, none takes both.
#[test]
fn two_members_of_one_name_take_a_row_each() {
    let hero = named(0x122);
    let mut d = PartyDamage::default();
    d.members(&[(10, Some(&hero)), (11, Some(&hero))]);
    strike(&mut d, 10, 1);
    strike(&mut d, 11, 4);
    d.new_instance();
    d.members(&[(20, Some(&hero)), (21, Some(&hero))]);
    d.members(&[(20, Some(&hero)), (21, Some(&hero))]);
    assert_eq!((damage(&d, 20), damage(&d, 21), d.total()), (50, 200, 250));
}

/// The name comes after the member's first hit in the new instance: the old
/// row is added to the new one, once.
#[test]
fn a_late_name_still_brings_the_row() {
    let ann = named(0x120);
    let mut d = PartyDamage::default();
    d.members(&[(10, Some(&ann))]);
    strike(&mut d, 10, 2);
    d.new_instance();
    d.members(&[(30, None)]);
    strike(&mut d, 30, 1);
    assert_eq!((damage(&d, 30), d.total()), (50, 150));
    d.members(&[(30, Some(&ann))]);
    d.members(&[(30, Some(&ann))]);
    assert_eq!((damage(&d, 30), d.total()), (150, 150));
}
