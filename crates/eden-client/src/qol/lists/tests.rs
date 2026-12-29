#![allow(clippy::indexing_slicing, reason = "test fixtures")]

use super::*;

fn row(cells: &[&str]) -> Row {
    cells.iter().map(|&c| c.to_owned()).collect()
}

/// An old file's retired list (the removed Lava Rivers' `[rivers]`) is
/// skipped with its rows and no note; the list after it still reads.
/// Fails without the retired key (two notes).
#[test]
fn a_retired_list_is_skipped_without_a_note() {
    let (read, notes) = decode("[rivers]\n1\t7\t200\t1,2;3,4\n[chat_words]\nwts\n");
    assert!(notes.is_empty(), "{notes:?}");
    assert_eq!(read.get(ListId::ChatWords), [row(&["wts"])]);
}

/// Census: every list has its spec at its index, a unique file key, its
/// columns' defaults clean to themselves, and defaults that fit its
/// columns. Fails when two specs are swapped.
#[test]
fn every_list_has_its_spec_and_fitting_defaults() {
    let mut keys = Vec::new();
    for (i, id) in ListId::ALL.into_iter().enumerate() {
        let spec = id.spec();
        assert_eq!(spec.id, id, "{id:?} at {i}");
        assert_eq!(id.index(), i);
        assert!(!keys.contains(&spec.key), "{} twice", spec.key);
        keys.push(spec.key);
        for c in spec.columns {
            assert_eq!(
                clean(c.kind, c.default, c.default),
                c.default,
                "{id:?} {:?}",
                c.label
            );
        }
        for r in defaults(id) {
            assert_eq!(r.len(), spec.columns.len(), "{id:?}");
        }
    }
}

/// GWToolbox's defaults: 6 destinations (the scroll two not built), 19
/// sorted aliases (`eee` in Europe English), 19 special NPCs, the three
/// command aliases sorted, 20 transmo entries at scale 100, the two
/// thresholds (off), every pcon at its threshold; the others empty.
/// Fails when the aliases are unsorted.
#[test]
fn the_defaults_are_gwtoolboxs() {
    let lists = Lists::default();
    assert_eq!(lists.get(ListId::TravelDestinations).len(), 6);
    let aliases = lists.get(ListId::TravelAliases);
    assert_eq!(aliases.len(), 19);
    assert_eq!(aliases[0], row(&["ac", "81", "0", "0"]));
    let eee = aliases.iter().find(|r| r[0] == "eee").expect("eee");
    assert_eq!(eee[2], "3", "Europe English");
    assert_eq!(lists.get(ListId::SpecialNpcs).len(), 19);
    let commands: Vec<&str> = lists
        .get(ListId::CommandAliases)
        .iter()
        .map(|r| r[0].as_str())
        .collect();
    assert_eq!(commands, ["armor", "ff", "gh"]);
    let transmo = lists.get(ListId::Transmo);
    assert_eq!(transmo.len(), 20);
    assert_eq!(
        transmo[0],
        row(&["charr", "163", "100", "312329", "0", "98820"])
    );
    let health = lists.get(ListId::HealthThresholds);
    assert_eq!(health[0][0], "0", "off");
    assert_eq!(health[0][3], "2353", "Finish Him!");
    assert_eq!(health[1][6], "#00FF00FF");
    let pcons = lists.get(ListId::Pcons);
    assert_eq!(
        pcons.len(),
        crate::pcons::COUNT + crate::pcons::refiller::COUNT
    );
    // GWToolbox's window now starts with Heroes' Trifecta.
    assert_eq!(pcons[0], row(&["trifecta", "5", "1"]), "visible");
    for id in [ListId::PartySort, ListId::ChatWords, ListId::ChatAuthors] {
        assert!(lists.get(id).is_empty(), "{id:?}");
    }
}

/// [`clean`]: a number clamped to its column, a map to a `u32`, a
/// district within the list, a check `1`/`0`, a colour as `#RRGGBBAA`, a
/// text cut at its bound with no newline; an unreadable cell is the
/// column's default. Fails when the clamp is dropped. `{:?}` of the lists
/// prints row counts, never a cell: the Twitch token row is a secret, which a
/// derived `Debug` would print.
#[test]
fn the_lists_debug_prints_no_cell() {
    let mut lists = Lists::default();
    lists.set(ListId::TwitchToken, vec![row(&["oauth-secret-fixture"])]);
    let shown = format!("{lists:?}");
    assert!(!shown.contains("oauth-secret-fixture"), "{shown}");
    assert!(shown.starts_with("Lists"));
}

#[test]
fn cells_are_cleaned_to_their_column() {
    let n = Kind::Number { min: 0, max: 12 };
    assert_eq!(clean(n, "40", "0"), "12");
    assert_eq!(clean(n, "-3", "0"), "0");
    assert_eq!(clean(n, "0x0a", "0"), "10");
    assert_eq!(clean(n, "x", "5"), "5");
    // A map id that is no `u32` is refused (the default), not another map;
    // any `u32` is kept (Eden's own file; no map count is assumed).
    assert_eq!(clean(Kind::Map { any: true }, "-1", "0"), "0");
    assert_eq!(clean(Kind::Map { any: true }, "4294967296", "0"), "0");
    assert_eq!(clean(Kind::Map { any: true }, "9999", "0"), "9999");
    assert_eq!(clean(Kind::Map { any: true }, "882", "0"), "882");
    let d = Kind::Choice(Choices::Districts);
    assert_eq!(clean(d, "12", "0"), "12");
    assert_eq!(clean(d, "13", "0"), "0");
    assert_eq!(clean(Kind::Check, "yes", "1"), "1");
    assert_eq!(clean(Kind::Colour, "#ff000080", "#FFFFFFFF"), "#FF000080");
    assert_eq!(clean(Kind::Text { max: 3 }, "ab\ncdef", ""), "abc");
}

/// A [`Kind::Flags`] cell is its items' bits
/// (`MultiSelectCombo`'s `uint32_t`): bits past the items dropped, a
/// negative or unreadable cell the default; a loot rule's new row has
/// every rarity (`rarities = 0x1f`). Fails when the mask is dropped.
#[test]
fn a_flags_cell_keeps_its_items_bits() {
    let f = Kind::Flags(Flags::Rarities);
    assert_eq!(Flags::Rarities.labels().len(), 5);
    assert_eq!(clean(f, "5", "31"), "5");
    assert_eq!(clean(f, "0x3f", "31"), "31");
    assert_eq!(clean(f, "-1", "31"), "31");
    assert_eq!(clean(f, "x", "31"), "31");
    assert_eq!(clean(f, "0", "31"), "0");
    let row = new_row(ListId::LootBeacons, &[]);
    assert_eq!(row.get(3).map(String::as_str), Some("31"));
}

/// The file: each list a section, rows tab-separated with escapes; a list
/// missing from the file is its defaults, an empty section an empty list
/// — except the aliases, which GWToolbox refills when empty. A row past
/// the columns is cut and noted, an unknown section noted. Fails when the
/// refill is dropped.
#[test]
fn the_file_round_trips_and_keeps_gwtoolboxs_refills() {
    let mut lists = Lists::default();
    assert!(lists.set(
        ListId::ChatWords,
        vec![row(&["wts\tcheap"]), row(&["line\\two"])]
    ));
    assert!(lists.set(ListId::TravelDestinations, Vec::new()));
    let text = encode(&lists);
    let (back, notes) = decode(&text);
    assert!(notes.is_empty(), "{notes:?}");
    assert_eq!(back, lists);
    let (read, notes) =
        decode("[travel_destinations]\n[travel_aliases]\n[nope]\n[chat_words]\na\tb\n");
    assert!(
        read.get(ListId::TravelDestinations).is_empty(),
        "empty stays empty"
    );
    assert_eq!(read.get(ListId::TravelAliases).len(), 19, "refilled");
    assert_eq!(read.get(ListId::ChatWords), [row(&["a"])]);
    assert_eq!(read.get(ListId::SpecialNpcs).len(), 19, "missing: defaults");
    assert_eq!(notes.len(), 2, "{notes:?}");
}

/// A row whose first cell starts with `[` or `#` reads back as that row,
/// not as a section header or a comment; a file written without escapes
/// reads as before. Catches such a row dropped or ending its list.
#[test]
fn rows_starting_like_a_header_or_a_comment_round_trip() {
    let mut lists = Lists::default();
    let patterns = vec![row(&["[A-Z]"]), row(&["after"])];
    let alerts = vec![row(&["[WTS]"]), row(&["#tag"]), row(&["[chat_words]"])];
    assert!(lists.set(ListId::ChatPatterns, patterns));
    assert!(lists.set(ListId::TradeAlerts, alerts));
    let (back, notes) = decode(&encode(&lists));
    assert!(notes.is_empty(), "{notes:?}");
    assert_eq!(back, lists);
    let (old, notes) = decode("[chat_words]\nwts\n# a comment\n[trade_alerts]\nwtb\n");
    assert!(notes.is_empty(), "{notes:?}");
    assert_eq!(old.get(ListId::ChatWords), [row(&["wts"])]);
    assert_eq!(old.get(ListId::TradeAlerts), [row(&["wtb"])]);
}

/// The pcons list holds each pcon once: an unknown key and a second row of
/// one pcon dropped, the missing pcons appended at their defaults. The
/// command aliases read back sorted, an empty alias last
/// (`sort_cmd_aliases`). Fails when the dedup is dropped.
#[test]
fn the_pcons_list_holds_each_pcon_once_and_aliases_sort() {
    let rows = normalise(
        ListId::Pcons,
        vec![
            row(&["grail", "7"]),
            row(&["nope", "1"]),
            row(&["grail", "9"]),
            row(&["essence", "300"]),
        ],
    );
    assert_eq!(
        rows.len(),
        crate::pcons::COUNT + crate::pcons::refiller::COUNT
    );
    assert_eq!(rows[0], row(&["grail", "7", "1"]), "a saved row is visible");
    // The refillers follow the pcons, hidden (`PconRefiller`'s
    // `visible = false`).
    assert_eq!(rows[crate::pcons::COUNT + 1], row(&["lockpick", "50", "0"]));
    assert_eq!(rows[1], row(&["essence", "250", "1"]), "clamped");
    assert_eq!(rows[2][0], "trifecta", "the first missing one");
    let (read, _) = decode("[command_aliases]\nzz\t/a\n\t/b\nab\t/c\n");
    let names: Vec<&str> = read
        .get(ListId::CommandAliases)
        .iter()
        .map(|r| r[0].as_str())
        .collect();
    assert_eq!(names, ["ab", "zz", ""]);
}

/// Catches the own-name list losing its one row (nothing to type in), keeping
/// more than one, or the name not cut to `char[20]`.
#[test]
fn the_own_name_list_is_one_row() {
    assert_eq!(
        normalise(ListId::HideNamesOwn, Vec::new()),
        vec![row(&[""])]
    );
    let two = vec![row(&["Zed Sample"]), row(&["Other"])];
    assert_eq!(
        normalise(ListId::HideNamesOwn, two),
        vec![row(&["Zed Sample"])]
    );
    let long = normalise(ListId::HideNamesOwn, vec![row(&[&"x".repeat(40)])]);
    assert_eq!(long[0][0].len(), 19);
    let mut lists = Lists::default();
    assert_eq!(lists.hide_names_own(), "");
    lists.set(ListId::HideNamesOwn, vec![row(&[" Zed Sample "])]);
    assert_eq!(lists.hide_names_own(), "Zed Sample");
}
