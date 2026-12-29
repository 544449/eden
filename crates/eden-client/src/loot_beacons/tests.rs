#![allow(clippy::float_cmp, reason = "exact geometry")]

use super::*;

fn prefs() -> LootBeaconPrefs {
    crate::options::OptionsPrefs::new().loot_beacons()
}

fn drop(rarity: Rarity, mine: bool) -> LootDrop {
    LootDrop {
        agent: 7,
        pos: [100.0, 200.0],
        plane: 0,
        z: -50.0,
        rarity,
        mine,
        quote: None,
    }
}

fn row(on: &str, text: &str, colour: &str, rarities: &str) -> Vec<String> {
    [on, text, colour, rarities]
        .into_iter()
        .map(str::to_owned)
        .collect()
}

/// GWToolbox's defaults: the module off; by rarity purple, gold and green
/// on, white and blue off; others' drops hidden; a 225-unit beam. A rarity
/// beacon is the name's colour at alpha 170. **Fails if** a default or a
/// colour is not GWToolbox's / GWCA's.
#[test]
fn loot_beacons_defaults_are_gwtoolbox_s() {
    let p = prefs();
    assert!(!p.enabled);
    assert_eq!(p.rarities, [false, false, true, true, true]);
    assert!(!p.show_reserved);
    assert_eq!(p.beam_height, 225);
    assert_eq!(rarity_argb(Rarity::Gold), 0xAA_FF_D2_4F);
    assert_eq!(rarity_argb(Rarity::Purple), 0xAA_B3_8A_EC);
    assert_eq!(rarity_argb(Rarity::Green), 0xAA_00_FF_00);
    assert_eq!(rarity_argb(Rarity::Blue), 0xAA_A0_F5_F8);
    assert_eq!(rarity_argb(Rarity::White), 0xAA_FF_FF_FF);
}

/// `Classify`: by rarity when on; a drop reserved for another only with
/// `show_reserved`, dimmed. **Fails if** the rarity switches, the owner
/// test or the dimming are not known.
#[test]
fn loot_beacons_classify_by_rarity_and_owner() {
    let p = prefs();
    let gold = Beacon {
        argb: rarity_argb(Rarity::Gold),
        dimmed: false,
    };
    assert_eq!(
        classify(&p, &[], &drop(Rarity::Gold, true), (None, None)),
        Some(gold)
    );
    assert_eq!(
        classify(&p, &[], &drop(Rarity::White, true), (None, None)),
        None
    );
    assert_eq!(
        classify(&p, &[], &drop(Rarity::Gold, false), (None, None)),
        None
    );
    let all = LootBeaconPrefs {
        show_reserved: true,
        ..p
    };
    assert_eq!(
        classify(&all, &[], &drop(Rarity::Gold, false), (None, None)),
        Some(Beacon {
            dimmed: true,
            ..gold
        })
    );
}

/// The name rules come first, in order, over the rarities they hold: a
/// match on a white drop (white beacons off) shows in the rule's colour,
/// or in the rarity's when the rule's is transparent; a rule off, empty,
/// or without the drop's rarity is skipped; a bad expression is listed.
/// **Fails if** the rule order, the rarity bits, the colour fallback, the
/// regex form or the invalid list are wrong.
#[test]
fn loot_beacons_name_rules_come_first() {
    let all = "31";
    let rows = vec![
        row("0", "ecto", "#FF0000FF", all),
        row("1", "", "#FF0000FF", all),
        row("1", "/^glob of ectoplasm$/", "#00FF00FF", "1"),
        row("1", "ecto", "#00000000", all),
        row("1", "/(/", "#FFFFFFFF", all),
    ];
    let (rules, invalid) = name_rules(&rows);
    assert_eq!(rules.len(), 2);
    assert_eq!(invalid, [4]);
    let p = prefs();
    let white = drop(Rarity::White, true);
    assert_eq!(
        classify(&p, &rules, &white, (Some("Glob of Ectoplasm"), None)).map(|b| b.argb),
        Some(0xFF_00_FF_00)
    );
    // Gold: the first rule lacks the bit; the second, transparent, takes gold's.
    let gold = drop(Rarity::Gold, true);
    assert_eq!(
        classify(&p, &rules, &gold, (Some("Glob of Ectoplasm"), None)).map(|b| b.argb),
        Some(rarity_argb(Rarity::Gold))
    );
    // No match and white off: nothing; not yet decoded: by rarity.
    assert_eq!(classify(&p, &rules, &white, (Some("Bone"), None)), None);
    assert_eq!(classify(&p, &rules, &white, (None, None)), None);
}

/// "Beacon by gold value": GWToolbox's tiers (on, 1000 and 15000 gold,
/// orange at alpha 50 and 170); a price at a tier picks the drop whatever
/// its rarity, the higher tier's colour when both are met; below both, by
/// rarity; a name rule still comes first; a tier off or at 0 is skipped;
/// prices are wanted only with the module and a tier on. **Fails if** a
/// default, the order of the rules or the tier choice is not GWToolbox's.
#[test]
fn loot_beacons_gold_value_tiers() {
    let p = prefs();
    assert_eq!(p.values, [VALUE_LOW, VALUE_HIGH]);
    assert_eq!(VALUE_LOW.argb, 0x32_FF_8C_00);
    assert_eq!(VALUE_HIGH.argb, 0xAA_FF_8C_00);
    assert!(!p.prices_wanted(), "the module is off by default");
    let on = LootBeaconPrefs { enabled: true, ..p };
    assert!(on.prices_wanted());
    let white = drop(Rarity::White, true);
    let argb = |prefs: &LootBeaconPrefs, price| {
        let beacon = classify(prefs, &[], &white, (None, Some(price)));
        beacon.map(|b| b.argb)
    };
    assert_eq!(argb(&on, 999), None, "white off, under both tiers");
    assert_eq!(argb(&on, 1000), Some(VALUE_LOW.argb));
    assert_eq!(argb(&on, 20_000), Some(VALUE_HIGH.argb));
    let gold = drop(Rarity::Gold, true);
    assert_eq!(
        classify(&on, &[], &gold, (None, Some(5))).map(|b| b.argb),
        Some(rarity_argb(Rarity::Gold))
    );
    let rules = name_rules(&[row("1", "ecto", "#00FF00FF", "31")]).0;
    assert_eq!(
        classify(&on, &rules, &white, (Some("Ecto"), Some(20_000))).map(|b| b.argb),
        Some(0xFF_00_FF_00),
        "a name rule first"
    );
    let high_off = LootBeaconPrefs {
        values: [
            VALUE_LOW,
            ValueTier {
                enabled: false,
                ..VALUE_HIGH
            },
        ],
        ..on
    };
    assert_eq!(argb(&high_off, 20_000), Some(VALUE_LOW.argb));
    let zero = ValueTier {
        threshold: 0,
        ..VALUE_LOW
    };
    let none = LootBeaconPrefs {
        values: [zero, zero],
        ..on
    };
    assert_eq!(argb(&none, 20_000), None);
    assert!(!none.prices_wanted());
    // A tie: the first tier, as GWToolbox's strict `>`.
    let tie_high = ValueTier {
        threshold: 1000,
        ..VALUE_HIGH
    };
    let tie = LootBeaconPrefs {
        values: [VALUE_LOW, tie_high],
        ..on
    };
    assert_eq!(argb(&tie, 1000), Some(VALUE_LOW.argb));
    // Reserved for another: hidden by default.
    let theirs = drop(Rarity::White, false);
    assert_eq!(classify(&on, &[], &theirs, (None, Some(20_000))), None);
}

/// `EmitBeamQuad`: four quads, the centre column at the colour's alpha up
/// to a quarter of the height, nothing at the edges or at the top; across
/// the camera's right axis, 35 wide. **Fails if** the solid share, the
/// width, the taper or the facing change.
#[test]
fn loot_beacons_beam_fades_up_and_out() {
    let right = camera_right([0.0, 0.0, -100.0], [0.0, 100.0, 0.0]);
    assert_eq!(right, [1.0, 0.0]);
    let v = beam([10.0, 20.0], -5.0, right, (0xAA_FF_D2_4F, 1.0), 200.0);
    assert_eq!(v.len(), 24);
    for (p, c) in &v {
        let centre = p[0] == 10.0;
        assert!([-7.5, 10.0, 27.5].contains(&p[0]), "{p:?}");
        assert!([-5.0, -55.0, -205.0].contains(&p[2]), "{p:?}");
        let lit = centre && p[2] != -205.0;
        assert_eq!(c[3], if lit { 0xAA } else { 0 }, "{p:?}");
        assert_eq!(&c[..3], &[0xFF, 0xD2, 0x4F]);
    }
    let dim = beam([10.0, 20.0], -5.0, right, (0xAA_FF_D2_4F, DIMMED), 200.0);
    assert_eq!(dim.iter().map(|(_, c)| c[3]).max(), Some(68));
}

/// The rings pulse about radius 45, 41..49, in opposite phase over 3.4 s;
/// the ring is a 16x16 grid on the drape, scaled about the beacon. **Fails
/// if** the period, the spacing, the phase or the drape sampling change.
#[test]
fn loot_beacons_rings_pulse_on_the_drape() {
    assert_eq!(ring_radii(0), (49.0, 41.0));
    let (o, i) = ring_radii(1700);
    assert!(
        (o - 41.0).abs() < 1e-3 && (i - 49.0).abs() < 1e-3,
        "{o} {i}"
    );
    assert_eq!(ring_radii(3400), ring_radii(0));
    // A slope rising along +x (the game's up is -z), and no data at one corner
    // (`SurfaceZ`'s 0 is no data too).
    let d = Drape::build([0.0, 0.0], -10.0, |[x, y]| {
        (x > -40.0 || y > -40.0).then_some(-x - 100.0)
    });
    assert!((d.sample(10.0, 0.0) + 110.0).abs() < 1e-3);
    assert_eq!(d.sample(-49.0, -49.0), -10.0, "no surface: the item's z");
    let ring: Vec<_> = d.ring(TRUE_RING_RADIUS).collect();
    assert_eq!(ring.len(), RING_DIVS * RING_DIVS * 6);
    let xs = ring.iter().map(|(p, _)| p[0]);
    assert_eq!(xs.clone().fold(f32::MAX, f32::min), -45.0);
    assert_eq!(xs.fold(f32::MIN, f32::max), 45.0);
    assert!(
        ring.iter()
            .all(|(p, _)| p[0] < -38.0 || p[1] < -38.0 || (p[2] + p[0] + 100.0).abs() < 1e-3)
    );
    let big: Vec<_> = d.ring(49.0).collect();
    assert!((big[0].0[0] + 49.0).abs() < 1e-3);
    assert_eq!(ring[0].1, [0.0, 1.0]);
}
