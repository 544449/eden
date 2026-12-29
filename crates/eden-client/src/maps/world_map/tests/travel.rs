//! **Travel**. Offline: the
//! request is a returned value; nothing here can send.

use super::super::TravelRequest;
use super::{Fixture, HERE_RECT, zone};

fn travel_fixture() -> Fixture {
    let mut fx = Fixture::new();
    fx.add(200, zone(HERE_RECT, [1100, 1100]));
    let mut landmark = zone(HERE_RECT, [1100, 1100]);
    landmark.flags = 0x1_0000;
    fx.add(201, landmark);
    let mut gh = zone(HERE_RECT, [1100, 1100]);
    gh.kind = 4;
    fx.add(202, gh);
    let mut alias = zone(HERE_RECT, [1100, 1100]);
    alias.flags = 0x0800_0000;
    alias.alias = 200;
    fx.add(203, alias);
    let mut alias_to_landmark = alias;
    alias_to_landmark.alias = 201;
    fx.add(204, alias_to_landmark);
    let mut no_click = zone(HERE_RECT, [1100, 1100]);
    no_click.kind = 17;
    fx.add(205, no_click);
    fx
}

/// A double click travels with district `0` after the alias step, and the
/// map closes 0.5 s later.
#[test]
fn a_double_click_travels_with_district_zero_and_closes_later() {
    let fx = travel_fixture();
    let mut view = fx.open();
    let request = view.location_double_click(&fx.inputs(), 203, 7, 9);
    assert_eq!(
        request,
        Some(TravelRequest::Mission {
            mission: 200,
            territory: 7,
            language: 9,
            district: 0,
        })
    );
    assert!(!view.advance(0.25, &fx.inputs()).close_map);
    assert!(view.advance(0.25, &fx.inputs()).close_map);
    assert!(!view.advance(0.25, &fx.inputs()).close_map, "one-shot");
}

/// `flags & 0x10000` refuses travel, directly or through an alias, and
/// arms no close. Fails without the refusal.
#[test]
fn a_landmark_refuses_travel() {
    let fx = travel_fixture();
    let mut view = fx.open();
    assert_eq!(view.travel(&fx.zones, 201, 1, 1, 5), None);
    assert_eq!(view.location_double_click(&fx.inputs(), 201, 1, 1), None);
    assert_eq!(view.travel(&fx.zones, 204, 1, 1, 5), None);
    assert!(!view.advance(1.0, &fx.inputs()).close_map);
}

/// Type 4 is the separate guild-hall request; the panel's own district is
/// passed through; bit 0 gates the double click; an alias of the table's row
/// count ("no mission") and an unknown mission are refused.
#[test]
fn guild_halls_districts_and_refusals() {
    let mut fx = travel_fixture();
    let mut view = fx.open();
    assert_eq!(
        view.travel(&fx.zones, 202, 1, 1, 3),
        Some(TravelRequest::GuildHall)
    );
    assert_eq!(
        view.travel(&fx.zones, 200, 1, 2, 3),
        Some(TravelRequest::Mission {
            mission: 200,
            territory: 1,
            language: 2,
            district: 3,
        })
    );
    assert_eq!(
        view.location_double_click(&fx.inputs(), 205, 1, 1),
        None,
        "no bit 0"
    );
    fx.zones[203].alias = u32::try_from(fx.zones.len()).unwrap();
    assert_eq!(view.travel(&fx.zones, 203, 1, 1, 0), None);
    assert_eq!(view.travel(&fx.zones, 5000, 1, 1, 0), None);
}
