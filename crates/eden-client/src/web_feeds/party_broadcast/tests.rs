//! The broadcast's rules over literal snapshots: no socket.

use std::time::{Duration, Instant};

use super::*;

const HERE: District = District {
    map_id: 194,
    region: 2,
    language: 0,
    district: 1,
};

fn listing(id: u32, sender: &str, message: &str) -> Advertisement {
    Advertisement {
        party_id: id,
        party_size: 4,
        hero_count: 1,
        search_type: 1,
        hardmode: 1,
        district_number: 1,
        language: 0,
        primary: 3,
        secondary: 0,
        level: 20,
        message: message.to_owned(),
        sender: sender.to_owned(),
    }
}

fn player(name: &str, number: u16, party_size: u8) -> PartyPlayer {
    PartyPlayer {
        player: MapPlayer {
            name: name.encode_utf16().collect(),
            professions: [1, 2],
            party_size,
        },
        player_number: number,
        level: 15,
    }
}

fn snapshot(listings: Vec<Advertisement>) -> Snapshot {
    Snapshot {
        district: HERE,
        listings,
        players: Vec::new(),
    }
}

/// The first collect waits out the 250 ms debounce, then sends the whole
/// list as `client_parties` in glaze's member order with empty optionals
/// left out.
///
/// Fails without the debounce check.
#[test]
fn the_first_send_is_the_whole_list_after_the_debounce() {
    let t0 = Instant::now();
    let mut b = Broadcaster::new(t0);
    let snap = snapshot(vec![listing(7, "Lead", "fow \"hm\"")]);
    assert_eq!(
        b.poll(t0 + Duration::from_millis(100), Some(&snap)),
        Action::Idle
    );
    assert_eq!(
        b.poll(t0 + Duration::from_millis(300), Some(&snap)),
        Action::Send(
            r#"{"type":"client_parties","map_id":194,"district_region":2,"parties":[{"i":7,"t":1,"p":3,"s":"Lead","ps":4,"hc":1,"hm":1,"dn":1,"ms":"fow \"hm\""}]}"#
                .to_owned()
        )
    );
    assert_eq!(
        b.poll(t0 + Duration::from_secs(1), Some(&snap)),
        Action::Idle,
        "nothing pending"
    );
}

/// After the first send only changes go up: a changed entry, and a removed
/// one as `{"i":..,"r":1}`; an unchanged list sends nothing; a new district
/// sends the whole list again.
///
/// Fails when every entry counts as changed (GWToolbox's `memcmp` on its heap
/// strings), or removals are skipped.
#[test]
fn later_sends_carry_only_the_changes() {
    let t0 = Instant::now();
    let mut b = Broadcaster::new(t0);
    let mut t = t0;
    let mut poll = |b: &mut Broadcaster, snap: &Snapshot| {
        t += Duration::from_secs(1);
        b.changed(t);
        b.poll(t + Duration::from_secs(1), Some(snap))
    };
    let first = snapshot(vec![listing(7, "Lead", "fow"), listing(9, "Other", "uw")]);
    assert!(matches!(poll(&mut b, &first), Action::Send(s) if s.contains("client_parties")));
    assert_eq!(poll(&mut b, &first), Action::Idle, "unchanged");

    let changed = snapshot(vec![listing(7, "Lead", "fow sc")]);
    assert_eq!(
        poll(&mut b, &changed),
        Action::Send(
            r#"{"type":"updated_parties","map_id":194,"district_region":2,"parties":[{"i":7,"t":1,"p":3,"s":"Lead","ps":4,"hc":1,"hm":1,"dn":1,"ms":"fow sc"},{"i":9,"r":1}]}"#
                .to_owned()
        )
    );
    assert_eq!(
        poll(&mut b, &changed),
        Action::Idle,
        "the removal is sent once"
    );

    let moved = Snapshot {
        district: District {
            district: 2,
            ..HERE
        },
        ..changed
    };
    assert!(
        matches!(poll(&mut b, &moved), Action::Send(s) if s.starts_with(r#"{"type":"client_parties""#))
    );
}

/// No listings: close the socket; the map not loaded: hold the send; a
/// closed socket makes the next send the whole list.
#[test]
fn empty_unloaded_and_reconnected() {
    let t0 = Instant::now();
    let later = t0 + Duration::from_secs(1);
    let mut b = Broadcaster::new(t0);
    assert_eq!(
        b.poll(later, None),
        Action::Idle,
        "held while the map loads"
    );
    assert_eq!(
        b.poll(later, Some(&snapshot(Vec::new()))),
        Action::Disconnect
    );

    let snap = snapshot(vec![listing(7, "Lead", "")]);
    b.changed(later);
    assert!(matches!(
        b.poll(later + Duration::from_secs(1), Some(&snap)),
        Action::Send(_)
    ));
    b.closed(later + Duration::from_secs(2));
    assert!(matches!(
        b.poll(later + Duration::from_secs(3), Some(&snap)),
        Action::Send(s) if s.contains("client_parties")
    ));
}

/// `collect_party_searches`: party players join after the listings, as
/// `0xf00 | number` in the player's district; a party of one and a player
/// with a listing are left out.
#[test]
fn party_players_join_the_listings() {
    let snap = Snapshot {
        district: HERE,
        listings: vec![listing(7, "Lead", "fow")],
        players: vec![
            player("Lead", 3, 4),
            player("Solo", 4, 1),
            player("Group", 5, 3),
        ],
    };
    let ads = snap.collect();
    assert_eq!(ads.len(), 2);
    let group = &ads[1];
    assert_eq!(group.party_id, 0xf05);
    assert_eq!(group.sender, "Group");
    assert_eq!(
        (
            group.party_size,
            group.primary,
            group.secondary,
            group.level
        ),
        (3, 1, 2, 15)
    );
    assert_eq!(
        (group.district_number, group.language),
        (HERE.district, HERE.language)
    );
    assert_eq!(
        entry(group),
        r#"{"i":3845,"t":0,"p":1,"s":"Group","ps":3,"sc":2,"dn":1,"l":15}"#
    );
}

/// The upgrade headers: GWToolbox's key form and bot version, never the
/// account id.
///
/// Fails without the rounding to 16.
#[test]
fn the_headers_carry_gwtoolbox_s_key_form_and_no_account_id() {
    assert_eq!(
        api_key("7.12-Beta", 1_000_001),
        "gwtoolbox-7.12-beta-1000016"
    );
    assert_eq!(api_key("1.0", 32), "gwtoolbox-1.0-32");
    assert_eq!(api_key("1.0", 0), "gwtoolbox-1.0-0");
    assert_eq!(
        headers("gwtoolbox-1.0-32"),
        [
            ("X-Api-Key".to_owned(), "gwtoolbox-1.0-32".to_owned()),
            ("X-Bot-Version".to_owned(), "101".to_owned()),
        ]
    );
    const {
        assert!(
            super::super::GAMEPLAY_INFO_DEFAULT,
            "GWToolbox's default: on"
        );
    }
}
