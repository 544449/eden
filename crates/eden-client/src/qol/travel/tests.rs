use super::*;
use crate::maps::world_map::ZoneMapData;
use crate::maps::world_map::nearest::Adjacency;
use crate::maps::world_map::tables::MapTables;

const EXPLORABLE: u32 = 2;
const OUTPOST: u32 = 10;

/// Maps 0..=3: 0 an explorable next to 1, 1–3 outposts.
fn tables() -> MapTables {
    let zone = |kind, x| ZoneMapData {
        kind,
        icon: [x, 100],
        ..ZoneMapData::default()
    };
    MapTables {
        zones: vec![
            zone(EXPLORABLE, 100),
            zone(OUTPOST, 110),
            zone(OUTPOST, 200),
            zone(OUTPOST, 300),
        ],
        thumbnails: vec![1; 4],
        outposts: vec![[1, 8, 7]; 4],
        ..MapTables::default()
    }
}

/// In outpost 2, Europe German.
const HERE: Here = Here {
    mission: 2,
    outpost: true,
    district: (2, 3),
};

/// GWCA's `RegionFromDistrict` / `LanguageFromDistrict` and the window's
/// "American District 1": the tuples the list's 14 entries send.
#[test]
fn every_district_sends_gwcas_region_and_language() {
    let current = (5, 7);
    let sent: Vec<_> = DISTRICTS.iter().map(|d| d.tuple(current)).collect();
    assert_eq!(
        sent,
        [
            (5, 7, 0),
            (-2, 0, 0),
            (0, 0, 0),
            (0, 0, 1),
            (2, 0, 0),
            (2, 2, 0),
            (2, 3, 0),
            (2, 4, 0),
            (2, 5, 0),
            (2, 9, 0),
            (2, 10, 0),
            (1, 0, 0),
            (3, 0, 0),
            (4, 0, 0),
        ]
    );
    assert_eq!(District::Current.label(), None, "an Eden row");
    assert!(DISTRICTS[1..].iter().all(|d| d.label().is_some()));
}

/// `TravelWindow::Travel`: an unlocked outpost goes with the chosen
/// district; a locked one, the outpost the player is in (same region and
/// language), and no map refuse; an explorable goes to its nearest outpost.
#[test]
fn a_click_sends_the_outpost_in_the_chosen_district_or_refuses() {
    let t = tables();
    let adjacency = Adjacency::parse("0: 1\n").expect("parses");
    let not_3 = |m: u32| m != 3;
    let o = Outposts {
        tables: &t,
        unlocked: &not_3,
        adjacency: &adjacency,
    };
    assert_eq!(
        travel(Some(HERE), &o, 1, District::EuropeFrench),
        Ok(Travel {
            mission: 1,
            territory: 2,
            language: 2,
            district: 0
        })
    );
    assert_eq!(
        travel(Some(HERE), &o, 1, District::Current),
        Ok(Travel {
            mission: 1,
            territory: 2,
            language: 3,
            district: 0
        }),
        "Current: where the player is"
    );
    assert_eq!(
        travel(Some(HERE), &o, 3, District::Current),
        Err(Refusal::Locked)
    );
    assert_eq!(
        travel(Some(HERE), &o, 2, District::EuropeGerman),
        Err(Refusal::AlreadyThere)
    );
    assert_eq!(
        travel(Some(HERE), &o, 2, District::Current),
        Err(Refusal::AlreadyThere)
    );
    assert!(
        travel(Some(HERE), &o, 2, District::EuropeFrench).is_ok(),
        "another language of the same outpost travels"
    );
    assert_eq!(
        travel(Some(HERE), &o, 0, District::American1),
        Ok(Travel {
            mission: 1,
            territory: 0,
            language: 0,
            district: 1
        }),
        "an explorable: its nearest outpost"
    );
    assert_eq!(travel(None, &o, 1, District::Current), Err(Refusal::NoMap));
}

/// The search: names starting with the typed word, any case, in list
/// order, capped; nothing for an empty word.
#[test]
fn the_search_matches_the_start_of_a_name_in_any_case() {
    let chars = |s: &str| s.chars().collect::<Vec<char>>();
    let names = [
        (449, chars("Kamadan, Jewel of Istan")),
        (857, chars("Embark Beach")),
        (638, chars("Gadd's Encampment")),
        (77, chars("Kaineng Center")),
    ];
    let list = || names.iter().map(|(m, n)| (*m, n.as_slice()));
    assert_eq!(prefix_matches(list(), &chars("ka"), 8), [449, 77]);
    assert_eq!(prefix_matches(list(), &chars("KAM"), 8), [449]);
    assert_eq!(prefix_matches(list(), &chars("ka"), 1), [449]);
    let none: [u32; 0] = [];
    assert_eq!(
        prefix_matches(list(), &chars("beach"), 8),
        none,
        "the start only"
    );
    assert_eq!(prefix_matches(list(), &[], 8), none);
}

fn words(line: &str) -> Vec<String> {
    line.split_whitespace().map(str::to_owned).collect()
}

fn aliases() -> Vec<Alias> {
    aliases_of(&crate::qol::lists::defaults(
        crate::qol::lists::ListId::TravelAliases,
    ))
}

fn aliases_of(rows: &[crate::qol::lists::Row]) -> Vec<Alias> {
    super::aliases(rows)
}

fn go(map: u32, district: District, number: u32) -> TpOrder {
    TpOrder::Travel {
        map,
        district,
        number,
    }
}

/// `CmdTP` reads an alias's first word (its map, and
/// its district unless Current), a map id, a district suffix (`ae1`), a
/// district alone (the current map), `fav<n>`, the Luxon / Kurzick pick,
/// and hands on the name search.
#[test]
fn tp_reads_aliases_ids_and_districts() {
    let a = aliases();
    assert_eq!(tp(&words("toa"), 9, &a), go(138, District::Current, 0));
    assert_eq!(
        tp(&words("eee"), 9, &a),
        go(857, District::EuropeEnglish, 0)
    );
    assert_eq!(tp(&words("doa ae1"), 9, &a), go(474, District::American, 1));
    assert_eq!(tp(&words("77"), 9, &a), go(77, District::Current, 0));
    assert_eq!(tp(&words("de"), 9, &a), go(9, District::EuropeGerman, 0));
    assert_eq!(tp(&words("fav2"), 9, &a), TpOrder::Favourite(1));
    assert_eq!(tp(&words("fav"), 9, &a), TpOrder::Favourite(0));
    assert_eq!(tp(&words("fa lux"), 9, &a), go(293, District::Current, 0));
    assert_eq!(tp(&words("fa"), 9, &a), go(294, District::Current, 0));
    assert_eq!(
        tp(&words("the Kamadan, ae1"), 9, &a),
        TpOrder::Search {
            query: "kamadan".into(),
            typed: "the kamadan,".into(),
            district: District::American,
            number: 1,
            pick: Some('a'),
        }
    );
    let refused = |text| TpOrder::Refused(text);
    assert_eq!(tp(&[], 9, &a), refused(EdenText::TravelNoArgument));
    for word in ["fav0", "favx"] {
        let want = refused(EdenText::TravelNoFavourite);
        assert_eq!(tp(&words(word), 9, &a), want, "{word}");
    }
    // A user's alias, read live; one with capitals never matches (the
    // word is lowercased, the alias compared as stored).
    let mine = aliases_of(&[
        vec!["mine".into(), "449".into(), "5".into(), "3".into()],
        vec!["Big".into(), "55".into(), "0".into(), "0".into()],
    ]);
    assert_eq!(
        tp(&words("mine"), 9, &mine),
        go(449, District::EuropeGerman, 0)
    );
    assert!(matches!(
        tp(&words("big"), 9, &mine),
        TpOrder::Search { .. }
    ));
}

/// `CmdTP`'s words — `gh`, `outpost`, `nick` /
/// `nicholas`, `quest`.
#[test]
fn tp_reads_its_words() {
    use crate::daily_quests::Kind;
    let a = aliases();
    assert_eq!(tp(&words("gh"), 9, &a), TpOrder::GuildHall);
    assert_eq!(tp(&words("Outpost"), 9, &a), TpOrder::Nearest(Near::Player));
    assert_eq!(tp(&words("nick"), 9, &a), TpOrder::Nearest(Near::Nicholas));
    assert_eq!(
        tp(&words("nicholas"), 9, &a),
        TpOrder::Nearest(Near::Nicholas)
    );
    assert_eq!(tp(&words("quest"), 9, &a), TpOrder::Nearest(Near::Quest));
    // The three daily words.
    assert_eq!(
        tp(&words("zv"), 9, &a),
        TpOrder::Daily(Kind::ZaishenVanquish)
    );
    assert_eq!(
        tp(&words("ZM"), 9, &a),
        TpOrder::Daily(Kind::ZaishenMission)
    );
    assert_eq!(tp(&words("zb"), 9, &a), TpOrder::Daily(Kind::ZaishenBounty));
}

fn area(map: u32, name: &str, outpost: bool) -> SearchArea {
    SearchArea {
        map,
        name: name.into(),
        outpost,
    }
}

/// `FindMatchingMapVec`: an exact name at once; of the prefixes an outpost
/// first, then the smallest name; nothing for an empty query or no match.
/// `CheckSearchableAreasDecoded`: one name kept, the outpost over the
/// explorable.
#[test]
fn the_name_search_prefers_exact_then_outposts_then_order() {
    let areas = vec![
        area(1, "eternal grove", false),
        area(2, "eternal grove", true),
        area(3, "kamadan jewel of istan", true),
        area(4, "kaineng center", true),
        area(5, "kaineng docks", false),
        area(6, "kamadan", false),
    ];
    let areas = dedupe(areas);
    assert_eq!(areas.len(), 5, "one eternal grove");
    assert_eq!(find_matching_map("eternal grove", &areas), Some(2));
    assert_eq!(find_matching_map("kamadan", &areas), Some(6), "exact");
    assert_eq!(find_matching_map("kama", &areas), Some(3), "the outpost");
    assert_eq!(find_matching_map("kain", &areas), Some(4));
    assert_eq!(find_matching_map("kaineng d", &areas), Some(5));
    assert_eq!(find_matching_map("zzz", &areas), None);
    assert_eq!(find_matching_map("", &areas), None);
}

/// `BuildSearchableAreas`: after the Searing, the valid outposts, the
/// explorables on the world map and the dungeons with a neighbour; before,
/// its valid outposts only.
#[test]
fn the_searchable_areas_follow_the_searing() {
    let mut t = tables();
    t.zones.push(ZoneMapData {
        kind: EXPLORABLE,
        flags: FLAG_NOT_ON_WORLD_MAP,
        ..ZoneMapData::default()
    });
    t.zones.push(ZoneMapData {
        kind: KIND_DUNGEON,
        ..ZoneMapData::default()
    });
    let unlocked = |_| true;
    let o = Outposts {
        tables: &t,
        unlocked: &unlocked,
        adjacency: Adjacency::builtin(),
    };
    assert!(searchable(&o, 1, 0, false, false), "an outpost");
    assert!(searchable(&o, 0, 0, false, false), "an explorable");
    assert!(!searchable(&o, 4, 0, false, false), "off the world map");
    assert!(!searchable(&o, 5, 0, false, false), "a dungeon alone");
    assert!(
        searchable(&o, 5, 0, true, false),
        "a dungeon with a neighbour"
    );
    assert!(!searchable(&o, 1, 0, false, true), "pre: not its region");
    assert!(searchable(&o, 1, REGION_PRESEARING, false, true));
    assert!(!searchable(&o, 0, REGION_PRESEARING, false, true));
    assert!(!searchable(&o, 1, REGION_PRESEARING, false, false));
}

/// GWToolbox's `retry_map_travel`: with the switch on, a "district full"
/// error sends the last travel again; off, another error, a stop or no
/// travel sends nothing.
#[test]
fn a_full_district_retries_only_with_the_switch() {
    let t = Travel {
        mission: 449,
        territory: 2,
        language: 0,
        district: 0,
    };
    let mut r = TravelRetry::default();
    assert_eq!(r.on_party_error(DISTRICT_FULL, true), None, "nothing sent");
    r.sent(t);
    assert_eq!(r.on_party_error(DISTRICT_FULL, true), Some(t));
    assert_eq!(r.on_party_error(DISTRICT_FULL, false), None, "switch off");
    assert_eq!(r.on_party_error(DISTRICT_FULL - 1, true), None);
    r.stop();
    assert_eq!(r.on_party_error(DISTRICT_FULL, true), None);
}

/// A destination with a district other than Current
/// travels there with its number; a Current one takes the window's; a row
/// with no map is skipped.
#[test]
fn user_destinations_take_their_own_district() {
    let rows = vec![
        vec!["449".into(), "6".into(), "2".into()],
        vec!["0".into(), "0".into(), "0".into()],
        vec!["138".into(), "0".into(), "9".into()],
    ];
    let d = destinations(&rows);
    assert_eq!(d.len(), 2, "map 0 skipped");
    assert_eq!(
        d[0].effective(District::American, 1),
        (District::EuropeItalian, 2)
    );
    assert_eq!(
        d[1].effective(District::American1, 1),
        (District::American1, 1)
    );
}

/// A refusal's line is GWToolbox's error, the map's name string coded between
/// the literal pieces; a map without a name has its own words, and a travel
/// asked while loading writes none.
/// **Fails if** a refusal has another's words, or the name is not coded.
#[test]
fn a_refusal_has_its_line() {
    const NAME: u32 = 0x1234;
    let english = Language(0);
    let body = |t: &str| literal_body(t).expect("a literal");
    let line = |r: Refusal, name| r.line(name, english);
    let coded = |before: &str, after: &str| {
        let mut units = body(before);
        units.push(eden_text::CONCAT_CODED);
        units.extend(eden_text::encode_u32(NAME));
        if !after.is_empty() {
            units.push(eden_text::CONCAT_CODED);
            units.extend(body(after));
        }
        let mut whole = units.clone();
        whole.push(eden_text::TERM_FINAL);
        assert!(crate::chat::line::valid(&whole), "the chat takes it");
        Some(units)
    };
    assert_eq!(line(Refusal::NoMap, Some(NAME)), None);
    assert_eq!(
        line(Refusal::AlreadyThere, Some(NAME)),
        Some(body("[Error] You are already in the outpost"))
    );
    let near = "[Error] Failed to find an unlocked outpost near ";
    assert_eq!(line(Refusal::NoOutpost, Some(NAME)), coded(near, ""));
    assert_eq!(
        line(Refusal::NoOutpost, None),
        Some(body(&format!("{near}...")))
    );
    assert_eq!(
        line(Refusal::Locked, Some(NAME)),
        coded("[Error] Your character does not have ", " unlocked")
    );
    assert_eq!(
        line(Refusal::Locked, None),
        Some(body(
            "[Error] Your character does not have that map unlocked"
        ))
    );
}

/// The chat's suggestions: the aliases and favourites with their map's name,
/// the outposts by name; nothing locked, nothing that would go elsewhere.
#[test]
fn only_what_tp_takes_to_that_map_is_offered() {
    let names = [
        (10, "The Great Hall"),
        (11, "Great Hall West"),
        (12, "Far Post"),
        (13, "Wilds"),
    ];
    let names = names.map(|(m, n)| (m, n.to_owned()));
    let areas: Vec<SearchArea> = names
        .iter()
        .map(|(m, n)| area(*m, &sanitise_for_search(n), *m != 13))
        .collect();
    let alias = |alias: &str, map| Alias {
        alias: alias.to_owned(),
        map,
        district: District::Current,
    };
    let aliases = [alias("hall", 10), alias("far", 12), alias("shut", 14)];
    let to = |map| Destination {
        map,
        district: District::Current,
        number: 0,
    };
    let offered = values(&names, &areas, &aliases, &[to(14), to(11)], &|m| m != 14);
    let words: Vec<&str> = offered
        .iter()
        .map(crate::qol::command_list::Value::word)
        .collect();
    // "Far Post" goes to the alias's own map by the alias alone.
    assert_eq!(
        words,
        ["hall", "far", "fav2", "Great Hall West", "The Great Hall"]
    );
}
