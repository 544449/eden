use super::*;

/// A map player alone is no row, one in a party of
/// three a Local row of size 3; a local party of two players and a hero
/// replaces that player's row (size 3, one hero); a district listing of the
/// same leader wins over both; the Local filter hides them.
/// Fails when the map player's `>= 2` test is dropped.
#[test]
fn local_parties_and_map_players_are_local_rows() {
    let players = [
        MapPlayer {
            name: u("Solo Example"),
            professions: [1, 0],
            party_size: 1,
        },
        MapPlayer {
            name: u("Lead Example"),
            professions: [2, 3],
            party_size: 3,
        },
        MapPlayer {
            name: u("Bo Example"),
            professions: [4, 0],
            party_size: 4,
        },
    ];
    let parties = [LocalParty {
        leader: u("Bo Example"),
        professions: [4, 0],
        players: 2,
        heroes: 1,
    }];
    let mut search = PartySearch::default();
    assert!(search.set_local(local_listings(&players, &parties, HERE)));
    assert!(!search.set_local(local_listings(&players, &parties, HERE)));
    let all = [true; 6];
    let rows = search.rows(&all, HERE);
    let leaders: Vec<Vec<u16>> = rows.iter().map(|r| r.leader.clone()).collect();
    assert_eq!(leaders, [u("Bo Example"), u("Lead Example")]);
    assert_eq!(rows[0].size, "3/8");
    assert_eq!(rows[0].search_type, SearchType::Local);
    assert!(rows[0].district_here);
    let _ = search.apply(SearchUpdate::Add(listing(9, "Lead Example", 1)));
    let rows = search.rows(&all, HERE);
    assert_eq!(
        rows[1].search_type,
        SearchType::Mission,
        "the district listing wins"
    );
    let mut no_local = all;
    no_local[SearchType::Local.index()] = false;
    assert_eq!(search.rows(&no_local, HERE).len(), 1);
}

fn u(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

/// A listing: invented leader and text (no player's).
fn listing(id: u16, leader: &str, search_type: u8) -> Listing {
    Listing {
        id,
        leader: u(leader),
        message: u("text"),
        party_size: 3,
        hero_count: 1,
        search_type,
        hard_mode: false,
        district: 2,
        language: 3,
        professions: [1, 7],
        level: 20,
        timestamp: 0,
    }
}

/// Europe German district 2 of an 8-player map.
const HERE: Here = Here {
    region: 2,
    language: 3,
    district: 2,
    max_party_size: 8,
};

/// `display_party_types`: every type but Trade by default; a type past the
/// six is never drawn.
///
/// Fails when Trade is shown by default.
#[test]
fn trade_is_hidden_by_default() {
    let mut s = PartySearch::default();
    for (i, t) in [0_u8, 1, 2, 3, 4, 5, 6].into_iter().enumerate() {
        let id = u16::try_from(i).unwrap();
        s.apply(SearchUpdate::Add(listing(id, &format!("L{i}"), t)));
    }
    let shown: Vec<_> = s
        .rows(&DEFAULT_SHOWN, HERE)
        .into_iter()
        .map(|r| r.search_type)
        .collect();
    assert_eq!(
        shown,
        [
            SearchType::Hunting,
            SearchType::Mission,
            SearchType::Quest,
            SearchType::Guild,
            SearchType::Local
        ]
    );
}

/// `OnRegionPartyUpdated`: `478` adds (a new leader on the same index
/// replaces the old), `481` / `482` edit, `480` drops; an unknown index
/// changes nothing.
///
/// Fails when `480` keeps the listing.
#[test]
fn listings_follow_the_search_table() {
    let mut s = PartySearch::default();
    assert!(s.apply(SearchUpdate::Add(listing(4, "Alpha", 0))));
    assert!(s.apply(SearchUpdate::Count {
        id: 4,
        party_size: 6,
        hero_count: 2,
    }));
    assert!(s.apply(SearchUpdate::Mode {
        id: 4,
        search_type: 1,
        hard_mode: true,
    }));
    let rows = s.rows(&DEFAULT_SHOWN, HERE);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].size, "6/8");
    assert_eq!(rows[0].search_type, SearchType::Mission);
    assert!(rows[0].hard_mode);
    assert!(s.apply(SearchUpdate::Add(listing(4, "Beta", 0))));
    let rows = s.rows(&DEFAULT_SHOWN, HERE);
    assert_eq!(rows.len(), 1, "one index, one listing");
    assert_eq!(rows[0].leader, u("Beta"));
    assert!(!s.apply(SearchUpdate::Remove { id: 9 }));
    assert!(!s.apply(SearchUpdate::Own { id: 4 }), "no row changes");
    assert!(!s.apply(SearchUpdate::Invitation {
        from: 4,
        to: 5,
        added: true,
    }));
    assert!(s.apply(SearchUpdate::Remove { id: 4 }));
    assert!(s.is_empty());
}

/// `Draw`'s size and district columns: white below the cap and in the
/// player's own district, yellow otherwise; `DistrictAbbr` by region, else
/// by language.
///
/// Fails when the district number is not compared.
#[test]
fn size_and_district_columns() {
    let mut s = PartySearch::default();
    let mut full = listing(1, "Full", 0);
    full.party_size = 8;
    full.district = 5;
    s.apply(SearchUpdate::Add(full));
    s.apply(SearchUpdate::Add(listing(2, "Open", 0)));
    let rows = s.rows(&DEFAULT_SHOWN, HERE);
    let full = rows.iter().find(|r| r.leader == u("Full")).unwrap();
    let open = rows.iter().find(|r| r.leader == u("Open")).unwrap();
    assert_eq!((full.size.as_str(), full.size_open), ("8/8", false));
    assert_eq!((open.size.as_str(), open.size_open), ("3/8", true));
    assert_eq!(
        (full.district.as_str(), full.district_here),
        ("DE - 5", false)
    );
    assert_eq!(
        (open.district.as_str(), open.district_here),
        ("DE - 2", true)
    );
    assert_eq!(district_abbr(-2, 3), "INT");
    assert_eq!(district_abbr(0, 3), "AE");
    assert_eq!(district_abbr(2, 0), "EN");
    assert_eq!(district_abbr(2, 10), "RU");
}

/// The leader button: "W/A Name" as one coded string (two abbreviation
/// ids, the slash and the name as literals); "W Name" with no second
/// profession; the description with or without hard mode.
///
/// Fails when the second profession is dropped.
#[test]
fn leader_label_and_description() {
    let two = leader_label(0x802, Some(0x808), &u("Name")).expect("valid");
    let one = leader_label(0x802, None, &u("Name")).expect("valid");
    let units = two.units();
    assert!(
        units
            .windows(3)
            .any(|w| w == [0x108, 0x107, u16::from(b'/')])
    );
    assert!(units.contains(&eden_text::CONCAT_CODED));
    assert!(units.len() > one.units().len());
    assert!(!one.units().contains(&u16::from(b'/')));
    assert_eq!(
        description(Some("Hard Mode"), "Quest", &u("go")),
        "[Hard Mode] [Quest] go"
    );
    assert_eq!(description(None, "Quest", &u("go")), "[Quest] go");
}

/// `display_party_types` as the saved mask
/// round-trips, its default GWToolbox's (Trade hidden). Catches a bit order
/// mix-up.
#[test]
fn the_shown_types_round_trip_as_a_mask() {
    use super::{SHOWN_ALL, SHOWN_DEFAULT, mask_of, shown_of};
    assert_eq!(shown_of(SHOWN_DEFAULT), DEFAULT_SHOWN);
    assert_eq!(mask_of(&DEFAULT_SHOWN), SHOWN_DEFAULT);
    assert_eq!(shown_of(SHOWN_ALL), [true; 6]);
    let one = [false, false, false, true, false, false];
    assert_eq!(shown_of(mask_of(&one)), one);
}
