//! `Pcons.cpp`'s rules per pcon, and Eden's guards.

use super::{
    ALL_BITS, Completion, CompletionSettings, EXPIRING_MS, Instance, ItemMatch, Kind, Pcon,
    PconEvent, PconItem, PconSettings, PconWorld, PconsState, Player, can_use_by_effect, count,
    effect, file, item,
};

/// No events.
const NONE: [PconEvent; 0] = [];

/// Past the default delay from a state made at 0.
const LATER: u64 = 6000;
/// The test map.
const MAP: u32 = 0x1c3;

const ALIVE: Player = Player {
    dead: false,
    moving: false,
};

/// One stack of `model`, item id `id`, `uses` single-use pieces.
const fn it(id: u32, model: u32, uses: u32) -> PconItem {
    PconItem {
        item: id,
        model,
        file: 0,
        quantity: uses,
        uses,
    }
}

/// One piece of model file `file_id` with `per` uses.
const fn by_file(id: u32, file_id: u32, per: u32) -> PconItem {
    PconItem {
        item: id,
        model: 0,
        file: file_id,
        quantity: 1,
        uses: per,
    }
}

/// A healthy explorable world holding `items` with `effects`.
fn world<'a>(items: &'a [PconItem], effects: &'a [(u32, Option<u32>)]) -> PconWorld<'a> {
    PconWorld {
        map: Some(MAP),
        instance: Instance::Explorable,
        observing: false,
        cinematic: false,
        player: Some(ALIVE),
        effects,
        party_loaded: true,
        players_alive: true,
        alcohol_level: 0,
        items,
    }
}

/// The master switch on and `pcon` enabled.
fn armed(pcon: Pcon) -> PconsState {
    let mut s = PconsState::new(0, pcon.bit());
    s.set_master(true);
    s
}

fn uses(events: &[PconEvent]) -> Vec<(Pcon, u32)> {
    events
        .iter()
        .filter_map(|e| match e {
            PconEvent::Use(u) => Some((u.pcon, u.item)),
            _ => None,
        })
        .collect()
}

/// Each pcon's matching model (its first; 0 for a model-file pcon).
fn model_of(pcon: Pcon) -> u32 {
    match pcon.kind() {
        Kind::Generic | Kind::Cons => match pcon.generic() {
            Some((ItemMatch::Model(m), _)) => m,
            _ => 0,
        },
        Kind::City => item::CITY[0],
        Kind::Lunar => item::LUNARS[0],
        Kind::Scroll => item::SCROLLS[0],
        Kind::Alcohol => item::ALCOHOL_1[0],
    }
}

/// A stack of three of `pcon`'s item, id `id`.
fn item_of(pcon: Pcon, id: u32) -> PconItem {
    match pcon.generic() {
        Some((ItemMatch::File(f), _)) => PconItem {
            quantity: 3,
            uses: 3,
            ..by_file(id, f, 1)
        },
        _ => it(id, model_of(pcon), 3),
    }
}

#[test]
fn every_pcon_is_used_in_a_clean_explorable_except_the_city_one() {
    for pcon in Pcon::ALL {
        let items = [item_of(pcon, 7)];
        let mut s = armed(pcon);
        let events = s.decide(LATER, &world(&items, &[]), &PconSettings::default());
        let expected = if pcon == Pcon::City {
            Vec::new()
        } else {
            vec![(pcon, 7)]
        };
        assert_eq!(uses(&events), expected, "{pcon:?}");
    }
}

#[test]
fn the_rule_table_per_pcon() {
    let s = |level| {
        let mut w = world(&[], &[]);
        w.alcohol_level = level;
        w
    };
    // Generic and cons: every effect running (1 s or more left, or untimed:
    // GWToolbox `48c1790eb`) blocks; one under 1 s does not.
    for pcon in Pcon::ALL {
        let Some((_, fx)) = pcon.generic() else {
            continue;
        };
        let all = |ms: Option<u32>| fx.iter().map(|&f| (f, ms)).collect::<Vec<_>>();
        let (long, short, untimed) = (
            all(Some(EXPIRING_MS)),
            all(Some(EXPIRING_MS - 1)),
            all(None),
        );
        assert!(!can_use_by_effect(pcon, &world(&[], &long)), "{pcon:?}");
        assert!(can_use_by_effect(pcon, &world(&[], &short)), "{pcon:?}");
        assert!(
            !can_use_by_effect(pcon, &world(&[], &untimed)),
            "{pcon:?} untimed"
        );
        // Cons only: the party.
        let mut w = world(&[], &[]);
        w.players_alive = false;
        assert_eq!(
            can_use_by_effect(pcon, &w),
            pcon.kind() == Kind::Generic,
            "{pcon:?}"
        );
        let mut w = world(&[], &[]);
        w.party_loaded = false;
        assert_eq!(
            can_use_by_effect(pcon, &w),
            pcon.kind() == Kind::Generic,
            "{pcon:?}"
        );
    }
    // Alcohol: drunk level 1 or less.
    assert!(can_use_by_effect(Pcon::Alcohol, &s(1)));
    assert!(!can_use_by_effect(Pcon::Alcohol, &s(2)));
    // Lunars: any Lunar Blessing blocks, however short.
    let blessing = [(effect::LUNAR_BLESSING, Some(1))];
    assert!(!can_use_by_effect(Pcon::Lunars, &world(&[], &blessing)));
    assert!(can_use_by_effect(Pcon::Lunars, &world(&[], &[])));
    // Scroll: an insight with 1 s or more blocks.
    let insight = [(effect::INSIGHTS[2], Some(EXPIRING_MS))];
    assert!(!can_use_by_effect(Pcon::Scroll, &world(&[], &insight)));
    let fading = [(effect::INSIGHTS[2], Some(EXPIRING_MS - 1))];
    assert!(can_use_by_effect(Pcon::Scroll, &world(&[], &fading)));
    // City: moving, no sugar running.
    let mut w = world(&[], &[]);
    assert!(!can_use_by_effect(Pcon::City, &w));
    w.player = Some(Player {
        dead: false,
        moving: true,
    });
    assert!(can_use_by_effect(Pcon::City, &w));
    let sugar = [(effect::SUGAR[0], Some(EXPIRING_MS))];
    w.effects = &sugar;
    assert!(!can_use_by_effect(Pcon::City, &w));
    // No controlled character: nothing.
    let mut w = world(&[], &[]);
    w.player = None;
    for pcon in Pcon::ALL {
        assert!(!can_use_by_effect(pcon, &w), "{pcon:?}");
    }
}

#[test]
fn points_per_use_and_count() {
    assert_eq!(
        Pcon::Alcohol.points_per_use(&it(0, item::ALCOHOL_1[0], 1)),
        1
    );
    assert_eq!(
        Pcon::Alcohol.points_per_use(&it(0, item::ALCOHOL_5[0], 1)),
        5
    );
    // (`a30a44e11`): Juniberry Gin, Vabbian Wine, Zehtuka's Jug
    // and Battle Isle Iced Tea are one-point drinks.
    for model in [19172, 19173, 19171, 36682] {
        assert_eq!(Pcon::Alcohol.points_per_use(&it(0, model, 1)), 1, "{model}");
    }
    assert_eq!(Pcon::Alcohol.points_per_use(&it(0, item::ESSENCE, 1)), 0);
    assert_eq!(Pcon::Essence.points_per_use(&it(0, item::ESSENCE, 1)), 1);
    assert_eq!(Pcon::Essence.points_per_use(&it(0, item::GRAIL, 1)), 0);
    let items = [
        it(1, item::ALCOHOL_5[0], 2),
        it(2, item::ALCOHOL_1[1], 3),
        it(3, item::ESSENCE, 4),
    ];
    assert_eq!(count(Pcon::Alcohol, &items), 13);
    assert_eq!(count(Pcon::Essence, &items), 4);
    assert_eq!(count(Pcon::Grail, &items), 0);
}

#[test]
fn nothing_is_sent_switched_off_in_an_outpost_loading_observing_or_dead() {
    let items = [it(7, item::ESSENCE, 3), it(8, item::CITY[0], 3)];
    let settings = PconSettings::default();

    let mut off = PconsState::new(0, ALL_BITS);
    assert!(!off.master(), "off at start");
    let w = world(&items[..1], &[]);
    assert_eq!(off.decide(LATER, &w, &settings), NONE, "master off");
    off.set_master(true);
    assert_eq!(
        uses(&off.decide(LATER, &w, &settings)),
        [(Pcon::Essence, 7)]
    );

    let essence = Pcon::Essence.bit();
    let both = essence | Pcon::City.bit();
    for (label, enabled, instance, observing, dead) in [
        ("disabled", 0, Instance::Explorable, false, false),
        ("outpost", both, Instance::Outpost, false, false),
        ("loading", both, Instance::Loading, false, false),
        ("observing", both, Instance::Explorable, true, false),
        ("dead", essence, Instance::Explorable, false, true),
    ] {
        let mut s = PconsState::new(0, enabled);
        s.set_master(true);
        let mut w = world(&items, &[]);
        w.instance = instance;
        w.observing = observing;
        w.player = Some(Player {
            dead,
            moving: !dead,
        });
        assert_eq!(s.decide(LATER, &w, &settings), NONE, "{label}");
    }
}

#[test]
fn the_rate_limit_is_the_delay_after_a_use_and_after_start() {
    let items = [it(7, item::ESSENCE, 9)];
    let w = world(&items, &[]);
    let set = PconSettings::default();
    let mut s = armed(Pcon::Essence);
    // `TIMER_DIFF(timer) > delay`: not at 5000 ms from the start, at 5001.
    assert_eq!(s.decide(5000, &w, &set), NONE);
    assert_eq!(uses(&s.decide(5001, &w, &set)).len(), 1);
    // Then 5 s again from that use.
    assert_eq!(s.decide(5001 + 5000, &w, &set), NONE);
    assert_eq!(uses(&s.decide(5001 + 5001, &w, &set)).len(), 1);
}

#[test]
fn lunars_wait_the_lunar_delay() {
    let items = [it(7, item::LUNARS[3], 9)];
    let w = world(&items, &[]);
    let set = PconSettings::default();
    let mut s = armed(Pcon::Lunars);
    assert_eq!(s.decide(500, &w, &set), NONE);
    assert_eq!(uses(&s.decide(501, &w, &set)), [(Pcon::Lunars, 7)]);
}

#[test]
fn the_first_matching_item_is_used() {
    let items = [
        it(5, item::GRAIL, 1),
        it(6, item::ESSENCE, 1),
        it(7, item::ESSENCE, 4),
    ];
    let mut s = armed(Pcon::Essence);
    assert_eq!(
        uses(&s.decide(LATER, &world(&items, &[]), &PconSettings::default())),
        [(Pcon::Essence, 6)]
    );
}

#[test]
fn the_last_one_and_a_missing_one_disable_the_pcon() {
    let set = PconSettings::default();
    let items = [it(7, item::ESSENCE, 1)];
    let mut s = armed(Pcon::Essence);
    let events = s.decide(LATER, &world(&items, &[]), &set);
    assert!(events.contains(&PconEvent::Last(Pcon::Essence)));
    assert!(!s.enabled(Pcon::Essence));
    // None carried: disabled, reported once per map.
    let mut s = armed(Pcon::Grail);
    let events = s.decide(LATER, &world(&[], &[]), &set);
    assert_eq!(events, [PconEvent::Missing(Pcon::Grail)]);
    assert!(!s.enabled(Pcon::Grail));
    // With `disable_when_not_found` off it stays on, and says so once.
    let keep = PconSettings {
        disable_when_not_found: false,
        ..PconSettings::default()
    };
    let mut s = armed(Pcon::Grail);
    assert_eq!(
        s.decide(LATER, &world(&[], &[]), &keep),
        [PconEvent::Missing(Pcon::Grail)]
    );
    assert_eq!(s.decide(LATER * 2, &world(&[], &[]), &keep), NONE);
    assert!(s.enabled(Pcon::Grail));
}

#[test]
fn a_completion_turns_the_master_switch_off() {
    let all = CompletionSettings::default();
    for what in [
        Completion::Vanquish,
        Completion::Dungeon,
        Completion::Mission,
    ] {
        let mut s = armed(Pcon::Essence);
        assert!(s.complete(what, &all), "{what:?}");
        assert!(!s.master(), "{what:?}");
        let items = [it(7, item::ESSENCE, 3)];
        assert_eq!(
            s.decide(LATER, &world(&items, &[]), &PconSettings::default()),
            NONE
        );
        // Already off: nothing to do.
        assert!(!s.complete(what, &all), "{what:?}");
    }
    // Each setting off keeps its completion from switching.
    let none = CompletionSettings {
        vanquish: false,
        dungeon: false,
        mission: false,
        cinematic: false,
    };
    for what in [
        Completion::Vanquish,
        Completion::Dungeon,
        Completion::Mission,
    ] {
        let mut s = armed(Pcon::Essence);
        assert!(!s.complete(what, &none), "{what:?}");
        assert!(s.master(), "{what:?}");
    }
    // The settings' defaults are GWToolbox's: on.
    assert!(all.vanquish && all.dungeon && all.mission);
}

#[test]
fn one_use_per_pcon_per_decision() {
    let items = [
        it(1, item::ESSENCE, 3),
        it(2, item::GRAIL, 3),
        it(3, item::ARMOR, 3),
    ];
    let mut s = PconsState::new(
        0,
        Pcon::Essence.bit() | Pcon::Grail.bit() | Pcon::Armor.bit(),
    );
    s.set_master(true);
    let used = uses(&s.decide(LATER, &world(&items, &[]), &PconSettings::default()));
    assert_eq!(
        used,
        [(Pcon::Essence, 1), (Pcon::Grail, 2), (Pcon::Armor, 3)]
    );
}

/// The list's rows are the window's order and each
/// pcon's threshold; a pcon the rows lack follows at its default.
/// Fails when the thresholds are read as the defaults.
#[test]
fn the_list_orders_the_window_and_sets_the_thresholds() {
    let rows: Vec<crate::qol::lists::Row> = [["grail", "7"], ["essence", "0"]]
        .iter()
        .map(|r| r.iter().map(|&c| c.to_owned()).collect())
        .collect();
    let order = super::order_from_rows(&rows);
    assert_eq!(order.len(), super::COUNT);
    assert_eq!(order[0], (Pcon::Grail, 7));
    assert_eq!(order[1], (Pcon::Essence, 0));
    assert_eq!(order[2], (Pcon::Trifecta, Pcon::Trifecta.threshold()));
}

/// The rows' visible box: a `0` hides that pcon; `1`, or a row saved
/// before the box (two cells), keeps it shown.
#[test]
fn a_pcon_whose_visible_box_is_off_is_hidden() {
    let rows: Vec<crate::qol::lists::Row> = [
        vec!["grail", "7", "0"],
        vec!["essence", "5", "1"],
        vec!["armor", "5"],
        vec!["nope", "5", "0"],
    ]
    .iter()
    .map(|r| r.iter().map(|&c| c.to_owned()).collect())
    .collect();
    assert_eq!(super::hidden_mask(&rows), Pcon::Grail.bit());
}

/// In an outpost an enabled pcon under the master
/// switch warns once per map — none left, or under its threshold — and
/// again when its count changes; at or over the threshold, disabled, with
/// the master off, in an explorable area or observing: nothing. Fails when the
/// threshold compare is dropped (every non-zero count low).
#[test]
fn an_outpost_warns_once_when_a_pcon_runs_low() {
    use super::LowWarning;
    let model = model_of(Pcon::Grail);
    let order = [(Pcon::Grail, 5)];
    let (none, two, five) = ([], [it(1, model, 2)], [it(1, model, 5)]);
    let outpost = |items| PconWorld {
        instance: Instance::Outpost,
        ..world(items, &[])
    };
    let mut s = armed(Pcon::Grail);
    assert_eq!(
        s.low_warnings(&outpost(&none), &order),
        [LowWarning::NoMore(Pcon::Grail)]
    );
    assert_eq!(s.low_warnings(&outpost(&none), &order), [], "once");
    let low = outpost(&two);
    assert_eq!(s.low_warnings(&low, &order), [LowWarning::Low(Pcon::Grail)]);
    assert_eq!(
        s.low_warnings(&outpost(&five), &order),
        [],
        "at the threshold"
    );
    // Another map re-checks; explorable and observing never do.
    let other = PconWorld {
        map: Some(MAP + 1),
        ..low
    };
    assert_eq!(
        s.low_warnings(&other, &order),
        [LowWarning::Low(Pcon::Grail)]
    );
    let mut fresh = armed(Pcon::Grail);
    assert_eq!(fresh.low_warnings(&world(&two, &[]), &order), []);
    let watching = PconWorld {
        observing: true,
        ..low
    };
    assert_eq!(fresh.low_warnings(&watching, &order), []);
    let mut off = armed(Pcon::Grail);
    off.set_master(false);
    assert_eq!(off.low_warnings(&low, &order), [], "master off");
    let mut disabled = PconsState::new(0, 0);
    disabled.set_master(true);
    assert_eq!(disabled.low_warnings(&low, &order), [], "disabled");
}

/// GWToolbox's window order (`upstream/dev` `e49e6ad6f`): Trifecta and
/// Feast first, Stalker's Ration and Bird's Eye Compass before the XP
/// scroll; the older pcons keep their saved-mask bits. Fails when the two first
/// pcons move to the end.
#[test]
fn the_later_pcons_sit_where_gwtoolbox_puts_them() {
    assert_eq!(
        &Pcon::ALL[..3],
        [Pcon::Trifecta, Pcon::Feast, Pcon::Essence]
    );
    assert_eq!(
        &Pcon::ALL[Pcon::ALL.len() - 3..],
        [Pcon::Stalker, Pcon::BirdsEye, Pcon::Scroll]
    );
    assert_eq!(Pcon::Essence.bit(), 1);
    assert_eq!(Pcon::Scroll.bit(), 1 << 18);
    for (p, key) in [
        (Pcon::Trifecta, "trifecta"),
        (Pcon::Feast, "feast"),
        (Pcon::Stalker, "stalker"),
        (Pcon::BirdsEye, "birdseye"),
    ] {
        assert_eq!(p.key(), key);
        assert_eq!(p.threshold(), 5, "{p:?}");
    }
    assert_eq!(Pcon::Trifecta.kind(), Kind::Cons);
    assert_eq!(Pcon::Feast.kind(), Kind::Generic);
}

/// Trifecta (a cons: the party check of `a7fb38426`) and Feast are
/// used while any one of their effects is missing; all of them running
/// blocks. Fails with "every effect missing" in place of "any", or with
/// Trifecta as a generic.
#[test]
fn trifecta_and_feast_are_used_while_any_of_their_effects_is_missing() {
    let running = |fx: &[u32]| {
        fx.iter()
            .map(|&f| (f, Some(EXPIRING_MS)))
            .collect::<Vec<_>>()
    };
    for (pcon, fx) in [
        (Pcon::Trifecta, &effect::TRIFECTA[..]),
        (Pcon::Feast, &effect::FEAST[..]),
    ] {
        let all = running(fx);
        assert!(!can_use_by_effect(pcon, &world(&[], &all)), "{pcon:?}");
        let but_one = running(&fx[1..]);
        assert!(can_use_by_effect(pcon, &world(&[], &but_one)), "{pcon:?}");
    }
    let mut w = world(&[], &[]);
    w.party_loaded = false;
    assert!(!can_use_by_effect(Pcon::Trifecta, &w));
    assert!(can_use_by_effect(Pcon::Feast, &w));
}

/// (`e96b4d72c`, `1d379ecc9`): Stalker's Ration and Bird's Eye
/// Compass take any item of their model file, the lowest-use one first;
/// an Infinite one (255 uses a piece) is never used up, so it is never
/// "the last". Fails when the model id is matched or the sort is dropped.
/// (Counting the infinite item down is not observable here: 255 less one is
/// never 0.)
#[test]
fn the_model_file_pcons_use_the_plain_item_before_the_infinite_one() {
    for (pcon, f) in [
        (Pcon::Stalker, file::STALKERS_RATION),
        (Pcon::BirdsEye, file::BIRDS_EYE_COMPASS),
    ] {
        let infinite = by_file(1, f, super::INFINITE_USES);
        let plain = by_file(2, f, 1);
        let items = [infinite, plain];
        assert_eq!(count(pcon, &items), 256, "{pcon:?}");
        let mut s = armed(pcon);
        let events = s.decide(LATER, &world(&items, &[]), &PconSettings::default());
        assert_eq!(uses(&events), [(pcon, 2)], "{pcon:?}: the plain one first");
        let only = [infinite];
        let mut s = armed(pcon);
        let events = s.decide(LATER, &world(&only, &[]), &PconSettings::default());
        assert_eq!(events.len(), 1, "{pcon:?}: {events:?}");
        assert_eq!(uses(&events), [(pcon, 1)]);
        assert!(s.enabled(pcon), "{pcon:?} stays on");
        // Another item of the same model id but another file: not this pcon's.
        assert_eq!(pcon.points_per_use(&by_file(3, f + 1, 1)), 0);
    }
}

/// (`RecordEffectTrigger` / `IsEffectTriggerPending`): a use holds its
/// effects for 1 s for every pcon, so Essence does not follow Trifecta in
/// the same frame; an effect seen running clears its hold. Fails when the hold
/// is not read, or not cleared on arrival.
#[test]
fn a_use_holds_its_effects_for_a_second_for_every_pcon() {
    let set = PconSettings::default();
    let items = [it(1, item::TRIFECTA, 3), it(2, item::ESSENCE, 3)];
    let mut s = PconsState::new(0, Pcon::Trifecta.bit() | Pcon::Essence.bit());
    s.set_master(true);
    let w = world(&items, &[]);
    assert_eq!(uses(&s.decide(LATER, &w, &set)), [(Pcon::Trifecta, 1)]);
    assert_eq!(uses(&s.decide(LATER + 999, &w, &set)), []);
    assert_eq!(
        uses(&s.decide(LATER + 1000, &w, &set)),
        [(Pcon::Essence, 2)]
    );
    // Arrival clears the hold: running at +100, fading at +200 → used.
    let mut s = PconsState::new(0, Pcon::Trifecta.bit() | Pcon::Essence.bit());
    s.set_master(true);
    assert_eq!(uses(&s.decide(LATER, &w, &set)), [(Pcon::Trifecta, 1)]);
    let arrived = [(effect::ESSENCE, Some(30_000))];
    assert_eq!(
        uses(&s.decide(LATER + 100, &world(&items, &arrived), &set)),
        []
    );
    let fading = [(effect::ESSENCE, Some(EXPIRING_MS - 1))];
    assert_eq!(
        uses(&s.decide(LATER + 200, &world(&items, &fading), &set)),
        [(Pcon::Essence, 2)]
    );
}

/// Nothing is used while a cinematic plays (`47edca567`); a
/// cinematic's start turns the master switch off only with
/// `disable_cons_on_cinematic`, default off (`f45b4ccf0`). Fails when the
/// cinematic gate is dropped, or the cinematic is read as the mission setting.
#[test]
fn a_cinematic_stops_the_pcons() {
    let items = [it(7, item::ESSENCE, 3)];
    let mut w = world(&items, &[]);
    w.cinematic = true;
    let mut s = armed(Pcon::Essence);
    assert_eq!(s.decide(LATER, &w, &PconSettings::default()), NONE);
    w.cinematic = false;
    assert_eq!(
        uses(&s.decide(LATER, &w, &PconSettings::default())),
        [(Pcon::Essence, 7)]
    );
    let off = CompletionSettings::default();
    assert!(!off.cinematic, "GWToolbox's default");
    let mut s = armed(Pcon::Essence);
    assert!(!s.complete(Completion::Cinematic, &off));
    assert!(s.master());
    let on = CompletionSettings {
        cinematic: true,
        ..off
    };
    assert!(s.complete(Completion::Cinematic, &on));
    assert!(!s.master());
}

/// Shift+click's three categories (`PconGeneric::
/// OnButtonClick`); a pcon outside them has none. Fails when a category misses
/// a member.
#[test]
fn shift_click_toggles_the_three_categories() {
    use super::category;
    assert_eq!(
        category(Pcon::Grail),
        Some(&[Pcon::Essence, Pcon::Grail, Pcon::Armor][..])
    );
    assert_eq!(
        category(Pcon::GreenRock),
        Some(&[Pcon::RedRock, Pcon::BlueRock, Pcon::GreenRock][..])
    );
    assert_eq!(
        category(Pcon::Salad),
        Some(&[Pcon::Kabob, Pcon::Soup, Pcon::Salad][..])
    );
    assert_eq!(category(Pcon::Alcohol), None);
}

/// The elite areas' auto-disable. The Fissure turns the
/// pcons off once all eleven objectives are done, in any order, and only
/// with its switch; the Deep's final room within spirit range, checked once
/// a second, once per map; an outpost or the master switch off never
/// triggers. Fails when `objective_done` does not wait for every objective, or
/// the range check has no one-second gate.
#[test]
fn the_elite_areas_turn_the_pcons_off_once() {
    use super::{EliteArea, SPIRIT_RANGE};
    use crate::timers::objectives::elite::map;
    let x = Instance::Explorable;
    // The Fissure: every objective, the last one turns it off.
    let mut s = armed(Pcon::Essence);
    let mut e = EliteArea::default();
    e.enter(Some(map::THE_FISSURE_OF_WOE));
    assert!(e.has_objectives() && !e.has_final_room());
    for id in (309..=318).rev() {
        assert!(!e.objective_done(id, &mut s, x, true), "{id}");
    }
    assert!(s.master());
    assert!(e.objective_done(319, &mut s, x, true));
    assert!(!s.master());
    // Once per map: armed again, nothing more until the next map.
    s.set_master(true);
    assert!(!e.objective_done(319, &mut s, x, true));
    // The switch off: no trigger.
    let mut s = armed(Pcon::Essence);
    let mut e = EliteArea::default();
    e.enter(Some(map::URGOZS_WARREN));
    assert!(!e.objective_done(357, &mut s, x, false));
    assert!(s.master());
    // The Deep's final room.
    let room = [30428.0, -5842.0];
    let far = [room[0] + SPIRIT_RANGE + 1.0, room[1]];
    let near = [room[0] + SPIRIT_RANGE - 1.0, room[1]];
    let mut s = armed(Pcon::Essence);
    let mut e = EliteArea::default();
    e.enter(Some(map::THE_DEEP));
    assert!(e.has_final_room());
    assert!(!e.check_final_room(0, Some(far), &mut s, x, true));
    assert!(
        !e.check_final_room(500, Some(near), &mut s, x, true),
        "a second"
    );
    assert!(!e.check_final_room(1000, Some(near), &mut s, Instance::Outpost, true));
    assert!(
        !e.check_final_room(1000, Some(near), &mut s, x, false),
        "off"
    );
    assert!(e.check_final_room(1000, Some(near), &mut s, x, true));
    assert!(!s.master());
    // A map with neither.
    let mut s = armed(Pcon::Essence);
    let mut e = EliteArea::default();
    e.enter(Some(MAP));
    assert!(!e.has_objectives() && !e.has_final_room());
    assert!(!e.check_final_room(5000, Some(near), &mut s, x, true));
    assert!(s.master());
}

/// `UpdateRefill`'s take: the points short of the
/// threshold from storage (a carried model's stack first, else the first
/// stored), at most the stack; nothing at or over the threshold; alcohol
/// counts a 5-point drink as 5. Fails when the carried model's preference is
/// dropped.
#[test]
fn a_refill_takes_what_is_short_from_storage() {
    use super::refill_take;
    let essence = model_of(Pcon::Essence);
    let carried = [it(1, essence, 2)];
    let storage = [it(10, essence, 50)];
    assert_eq!(
        refill_take(Pcon::Essence, 5, &carried, &storage),
        Some((10, 3))
    );
    assert_eq!(
        refill_take(Pcon::Essence, 2, &carried, &storage),
        None,
        "enough"
    );
    assert_eq!(
        refill_take(Pcon::Essence, 5, &carried, &[]),
        None,
        "nothing stored"
    );
    assert_eq!(
        refill_take(Pcon::Essence, 100, &carried, &storage),
        Some((10, 50)),
        "the stack"
    );
    // Alcohol: a 1-point drink carried, 1- and 5-point drinks stored.
    let one = item::ALCOHOL_1[0];
    let five = item::ALCOHOL_5[0];
    let stored = [it(20, five, 10), it(21, one, 10)];
    assert_eq!(
        refill_take(Pcon::Alcohol, 4, &[it(2, one, 1)], &stored),
        Some((21, 3)),
        "the carried model first"
    );
    assert_eq!(
        refill_take(Pcon::Alcohol, 11, &[], &stored),
        Some((20, 3)),
        "11 points of 5s"
    );
}

/// Every pcon has its own icon file (GWToolbox's
/// `model_file_id`), and the two matched by file use that same file.
/// Fails when Feast is given Trifecta's file.
#[test]
fn every_pcon_has_its_own_icon_file() {
    let files: Vec<u32> = Pcon::ALL.iter().map(|p| p.model_file_id()).collect();
    let mut unique = files.clone();
    unique.sort_unstable();
    unique.dedup();
    assert_eq!(unique.len(), Pcon::ALL.len(), "{files:x?}");
    assert!(files.iter().all(|&f| f != 0));
    assert_eq!(Pcon::Stalker.model_file_id(), file::STALKERS_RATION);
    assert_eq!(Pcon::BirdsEye.model_file_id(), file::BIRDS_EYE_COMPASS);
    assert_eq!(Pcon::Grail.model_file_id(), 0x24BB);
}

/// `PconRefiller` (`PconsWindow.cpp` 380–415): 26 items in GWToolbox's
/// order, each key its own (none a pcon's), one point per item of its
/// model, thresholds 5 / 50 / 5 / 5 then 250; refilled from storage as any
/// pcon. Fails when a refiller counts every item.
#[test]
fn a_refiller_counts_its_own_item_and_refills_to_its_threshold() {
    use super::refiller::{COUNT, Refiller};
    use super::{PconSlot, refill_take};
    let keys: std::collections::BTreeSet<&str> = PconSlot::all().map(PconSlot::key).collect();
    assert_eq!(keys.len(), super::COUNT + COUNT, "every key its own");
    assert_eq!(Refiller::ALL.len(), COUNT);
    assert_eq!(
        Refiller::ALL.map(Refiller::threshold)[..5],
        [5, 50, 5, 5, 250]
    );
    assert_eq!(
        Refiller::ALL[COUNT - 1].chat_name(),
        "Zaishen Summoning Stone"
    );
    let lockpick = Refiller::Lockpick.model();
    let items = [it(1, lockpick, 12), it(2, model_of(Pcon::Grail), 3)];
    assert_eq!(count(Refiller::Lockpick, &items), 12);
    assert_eq!(count(Refiller::ResScroll, &items), 0);
    let storage = [it(10, lockpick, 100)];
    assert_eq!(
        refill_take(Refiller::Lockpick, 50, &items, &storage),
        Some((10, 38))
    );
    assert_eq!(
        PconSlot::from_key("pstone"),
        Some(Refiller::Powerstone.into())
    );
    assert_eq!(Refiller::Demonic.model_file_id(), Some(0x54991));
    // The model file a honeycomb carries.
    assert_eq!(Refiller::Honeycomb.model_file_id(), Some(0x212EC));
    assert_eq!(Refiller::ImperialGuard.model_file_id(), None);
}

/// The list's rows as the window's cells: a refiller starts hidden, a row's
/// box shows it; a pcon row saved before the box stays visible. Fails when
/// every slot is visible by default.
#[test]
fn a_refiller_is_hidden_until_its_box_is_ticked() {
    use super::refiller::Refiller;
    use super::{PconSlot, slots_from_rows};
    let rows: Vec<crate::qol::lists::Row> = [vec!["lockpick", "40", "1"], vec!["grail", "7"]]
        .iter()
        .map(|r| r.iter().map(|&c| c.to_owned()).collect())
        .collect();
    let slots = slots_from_rows(&rows);
    assert_eq!(slots.len(), super::COUNT + super::refiller::COUNT);
    assert_eq!(slots[0], (Refiller::Lockpick.into(), 40, true));
    assert_eq!(slots[1], (Pcon::Grail.into(), 7, true));
    let res = PconSlot::Refiller(Refiller::ResScroll);
    assert!(
        slots.contains(&(res, 5, false)),
        "a missing refiller hidden"
    );
}

/// The refillers' outpost lines: enabled under the master switch, once per
/// map and count: "No more …" at 0, "Low on …" under the threshold; none
/// disabled, master off or in an explorable area. Fails when the enabled bit is
/// ignored.
#[test]
fn an_enabled_refiller_warns_once_in_an_outpost() {
    use super::refiller::{Refiller, RefillerChecks};
    let r = Refiller::Lockpick;
    let order = [(r, 50), (Refiller::Honeycomb, 250)];
    let few = [it(1, r.model(), 3)];
    let outpost = |items| PconWorld {
        instance: Instance::Outpost,
        ..world(items, &[])
    };
    let mut c = RefillerChecks::default();
    let on = (true, r.bit());
    assert_eq!(c.low_warnings(&outpost(&[]), on, &order), [(r, true)]);
    assert_eq!(c.low_warnings(&outpost(&[]), on, &order), [], "once");
    assert_eq!(c.low_warnings(&outpost(&few), on, &order), [(r, false)]);
    let mut off = RefillerChecks::default();
    assert_eq!(
        off.low_warnings(&outpost(&[]), (false, r.bit()), &order),
        []
    );
    assert_eq!(off.low_warnings(&world(&few, &[]), on, &order), []);
}
