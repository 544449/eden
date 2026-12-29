//! The derived slot view: the recharge pair and sweep, effect precedence,
//! the border, failed requirements.

use super::super::press::{BarKind, style};
use super::super::state::{RECHARGE_PERMANENT, Slot};
use super::super::view::{
    EffectInputs, Effects, MissionFacts, NO_COMBO, NO_RECHARGE, NO_WEAPON, RechargeClock,
    RechargePair, StipulationInputs, adrenaline_charge, border_cell, choose_effects, ready_gate,
    recharge_pair, required_weapon, skill_is_accessible, stipulations,
};
use super::super::{MapKind, SkillId, SkillRow};

fn slot(until: u32) -> Slot {
    Slot {
        skill: SkillId(5),
        recharge_until_ms: until,
        ..Slot::default()
    }
}

fn row(recharge: u32) -> SkillRow {
    SkillRow {
        recharge,
        adrenaline: 100,
        ..SkillRow::default()
    }
}

#[test]
fn the_pair_uses_the_tables_recharge_as_the_denominator() {
    let p = recharge_pair(&slot(10_000), 4000, Some(&row(20)));
    assert_eq!(
        p,
        RechargePair {
            remaining: 6.0,
            total: 20.0
        }
    );
    // A server-extended recharge: total = remaining.
    let p = recharge_pair(&slot(40_000), 0, Some(&row(20)));
    assert_eq!(
        p,
        RechargePair {
            remaining: 40.0,
            total: 40.0
        }
    );
    let p = recharge_pair(&slot(RECHARGE_PERMANENT), 0, Some(&row(20)));
    assert!(p.remaining.is_infinite() && p.total.is_infinite());
    assert_eq!(
        recharge_pair(&slot(0), 0, Some(&row(20))),
        RechargePair::default()
    );
    assert_eq!(
        recharge_pair(&Slot::default(), 0, None),
        RechargePair::default()
    );
    // A row with no recharge (`NO_RECHARGE`) is not a total:
    // the pair is the remaining time over itself, as with no row.
    assert_eq!(
        recharge_pair(&slot(10_000), 4000, Some(&row(NO_RECHARGE))),
        RechargePair {
            remaining: 6.0,
            total: 6.0
        }
    );
}

#[test]
fn the_sweep_is_seeded_without_nan_and_ends_on_its_own() {
    assert!(RechargeClock::start(RechargePair::default()).is_none());
    let perm = RechargeClock::start(RechargePair {
        remaining: f32::INFINITY,
        total: f32::INFINITY,
    })
    .expect("perm");
    assert_eq!(perm.fraction().to_bits(), 0.0_f32.to_bits());
    let mut c = RechargeClock::start(RechargePair {
        remaining: 6.0,
        total: 20.0,
    })
    .expect("clock");
    assert!((c.fraction() - 0.7).abs() < 1e-6);
    assert!(c.advance(5.0));
    assert!(!c.advance(1.5), "clamped to the total and done");
    assert_eq!(c.fraction().to_bits(), 1.0_f32.to_bits());
}

fn eff(i: EffectInputs) -> Effects {
    choose_effects(i)
}

#[test]
fn inaccessible_hides_recharge_pending_and_ready() {
    let e = eff(EffectInputs {
        inaccessible: true,
        recharging: true,
        pending: true,
        charging: true,
        ready_gate: true,
        ..EffectInputs::default()
    });
    assert_eq!(
        e,
        Effects {
            inaccessible: true,
            ..Effects::default()
        }
    );
}

#[test]
fn recharge_hides_pending_but_not_the_charge() {
    let e = eff(EffectInputs {
        recharging: true,
        pending: true,
        charging: true,
        ready_gate: true,
        ..EffectInputs::default()
    });
    assert!(e.recharge && !e.pending && e.charge && !e.ready);
}

#[test]
fn pending_hides_the_charge() {
    let e = eff(EffectInputs {
        pending: true,
        charging: true,
        ..EffectInputs::default()
    });
    assert!(e.pending && !e.charge);
}

#[test]
fn ready_needs_the_gate_and_nothing_else_including_failed_requirements() {
    assert!(
        eff(EffectInputs {
            ready_gate: true,
            ..EffectInputs::default()
        })
        .ready
    );
    assert!(!eff(EffectInputs::default()).ready);
    let failed = eff(EffectInputs {
        ready_gate: true,
        requirements_failed: true,
        ..EffectInputs::default()
    });
    assert!(!failed.ready);
}

#[test]
fn the_ready_gate_and_the_charge_need_an_explorable_area() {
    let s = slot(0);
    let hud = BarKind::Hud.slot_style(MapKind::Explorable);
    assert!(ready_gate(hud, &s, MapKind::Explorable));
    assert!(!ready_gate(hud, &s, MapKind::Outpost));
    assert!(!ready_gate(style::TIP_OVERRIDE, &s, MapKind::Explorable));
    let charged = Slot {
        adrenaline_displayed: 50,
        ..s
    };
    assert_eq!(
        adrenaline_charge(&charged, MapKind::Explorable, Some(&row(0))),
        Some((50, 100))
    );
    assert_eq!(
        adrenaline_charge(&charged, MapKind::Outpost, Some(&row(0))),
        None
    );
    let full = Slot {
        adrenaline_displayed: 100,
        ..s
    };
    assert_eq!(
        adrenaline_charge(&full, MapKind::Explorable, Some(&row(0))),
        None
    );
}

#[test]
fn the_border_is_the_elite_bit_alone() {
    let elite = SkillRow {
        flags: 4,
        ..SkillRow::default()
    };
    assert_eq!(border_cell(Some(&elite)), 1);
    assert_eq!(border_cell(Some(&SkillRow::default())), 0);
    assert_eq!(border_cell(None), 0);
}

/// Where a skill is locked, one mission rule after the other: a `PvE`-only
/// skill on a `PvP` map, an elite in a low arena, a campaign the account
/// lacks; in a sealed mission the day's pool alone (by the original of a
/// `PvP` version, and another profession's elite never), but the learned
/// rules until the server has sent its number.
#[test]
fn a_skill_is_locked_by_its_map_its_campaign_or_the_pool() {
    use crate::skill::SkillFlags;
    use crate::skillbar::data::flag;
    let open = MissionFacts::default();
    let allowed = |id: u32, row: SkillRow, facts: &MissionFacts| {
        skill_is_accessible(SkillId(id), Some(&row), facts)
    };
    let of = |profession: u8, flags: u32| SkillRow {
        flags,
        profession,
        ..SkillRow::default()
    };
    assert!(allowed(5, of(1, flag::PVE_ONLY | flag::ELITE), &open));
    let pvp = MissionFacts {
        pvp_map: true,
        ..open.clone()
    };
    assert!(!allowed(5, of(1, flag::PVE_ONLY), &pvp));
    assert!(allowed(5, of(1, 0), &pvp));
    let low_arena = MissionFacts {
        elite_banned: true,
        ..open.clone()
    };
    assert!(!allowed(5, of(1, flag::ELITE), &low_arena));
    let campaign = |campaign| SkillRow {
        campaign,
        ..SkillRow::default()
    };
    let one = MissionFacts {
        chapter_mask: 1 << 1,
        ..open.clone()
    };
    assert!(allowed(5, campaign(1), &one) && allowed(5, campaign(0), &one));
    assert!(!allowed(5, campaign(2), &one));

    let mut sealed = MissionFacts {
        sealed: true,
        primary: 3,
        ..one
    };
    assert!(
        !allowed(5, campaign(2), &sealed),
        "no pool yet: as elsewhere"
    );
    sealed.deck = Some(std::sync::Arc::new(
        [5, 6].into_iter().map(SkillId).collect(),
    ));
    assert!(allowed(5, campaign(2), &sealed), "the pool alone counts");
    assert!(!allowed(7, campaign(1), &sealed), "not in the pool");
    assert!(allowed(5, of(3, flag::ELITE), &sealed));
    assert!(!allowed(5, of(7, flag::ELITE), &sealed), "another's elite");
    let version = SkillRow {
        flags: SkillFlags::PVP_ALIASED,
        alias: 6,
        ..SkillRow::default()
    };
    assert!(
        allowed(900, version, &sealed),
        "its original is in the pool"
    );
}

#[test]
fn weapon_badges_follow_the_mask() {
    assert_eq!(required_weapon(0), NO_WEAPON);
    assert_eq!(required_weapon(0xB9), 4);
    assert_eq!(required_weapon(0x46), 5);
    assert_eq!(required_weapon(8), 2);
    assert_eq!(
        required_weapon(4),
        NO_WEAPON,
        "staff alone is never checked"
    );
}

#[test]
fn a_badge_shows_only_for_the_failing_requirement() {
    let dagger_offhand = SkillRow {
        weapon_req: 8,
        combo_req: 2,
        ..SkillRow::default()
    };
    let mut i = StipulationInputs {
        controlled: true,
        foe_target: true,
        target_combo: 1,
        weapon_bit: Some(8),
        ..StipulationInputs::default()
    };
    let ok = stipulations(&dagger_offhand, i);
    assert!(!ok.failed && ok.link == NO_COMBO && ok.weapon == NO_WEAPON);
    i.weapon_bit = Some(0);
    i.target_combo = 0;
    let bad = stipulations(&dagger_offhand, i);
    assert!(bad.failed && bad.link == 1 && bad.weapon == 2);
    i.weapon_bit = None;
    i.controlled = false;
    assert!(
        !stipulations(&dagger_offhand, i).failed,
        "observer, not controlled"
    );
}

/// A mission's facts come from its row and its number: the `PvP` bit, an
/// arena below the last level, the Bonus Mission Pack's campaign, the
/// missions with a given character and the sealed ones.
#[test]
fn a_missions_row_says_what_it_allows() {
    use crate::maps::world_map::ZoneMapData;
    use crate::maps::world_map::tables::MapTables;
    let zone = |kind, flags| ZoneMapData {
        kind,
        flags,
        ..ZoneMapData::default()
    };
    let tables = MapTables {
        zones: vec![zone(2, 0), zone(1, 0x4_0000), zone(1, 0), zone(2, 0)],
        level_caps: vec![20, 10, 20, 20],
        outposts: vec![[1, 8, 0], [0, 4, 0], [0, 4, 0], [5, 1, 0]],
        ..MapTables::default()
    };
    let facts = |mission| {
        let f = MissionFacts::of(&tables, Some(mission));
        [f.pvp_map, f.elite_banned, f.costume, f.template, f.sealed]
    };
    assert_eq!(facts(0), [false; 5]);
    assert_eq!(facts(1), [true, true, false, false, false]);
    assert_eq!(facts(2), [false; 5]);
    assert_eq!(facts(3), [false, false, true, false, false]);
    for (mission, template, sealed) in [
        (0x2d0, false, false),
        (0x2d1, true, false),
        (0x2d5, true, false),
        (0x31c, false, true),
        (0x336, false, false),
        (0x337, false, true),
        (0x344, false, true),
        (0x345, false, false),
    ] {
        let want = [false, false, false, template, sealed];
        assert_eq!(facts(mission), want, "{mission:#x}");
    }
}
