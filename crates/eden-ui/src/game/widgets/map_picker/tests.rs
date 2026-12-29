use super::*;
use crate::game::test_support;

const EN: Language = Language::ENGLISH;

fn rows() -> Vec<MapRow> {
    vec![
        MapRow {
            id: 449,
            name: 10,
            available: true,
        },
        MapRow {
            id: 77,
            name: 11,
            available: true,
        },
        MapRow {
            id: 5,
            name: 0,
            available: false,
        },
        MapRow {
            id: 248,
            name: 12,
            available: true,
        },
    ]
}

fn names(id: u32) -> Option<String> {
    match id {
        10 => Some("Kamadan, Jewel of Istan".into()),
        11 => Some("House zu Heltzer".into()),
        12 => Some("Great Temple of Balthazar".into()),
        _ => None,
    }
}

/// GWToolbox's `ImGuiTextFilter`: comma-separated terms, any
/// plain term found passes, a `-term` found rejects, case-insensitive; an
/// empty search or only exclusions pass the rest.
/// Fails on a filter that matches differently.
#[test]
fn the_search_is_imguis_text_filter() {
    assert!(passes("", "Kamadan (449)"));
    assert!(passes("kAmA", "Kamadan (449)"));
    assert!(passes("449", "Kamadan (449)"), "the id is in the text");
    assert!(!passes("lion", "Kamadan (449)"));
    assert!(passes("lion, kama", "Kamadan (449)"));
    assert!(!passes("-kama", "Kamadan (449)"));
    assert!(passes("-lion", "Kamadan (449)"));
    assert!(passes(" , ", "Kamadan (449)"), "blank terms are skipped");
}

/// `DrawMapPicker`'s default list: a name, not
/// `IsExcludedMapInfo` (placeholder name 3, both bogus flags, the debug
/// flag), not region Unknown (20) or `DevRegion` (21).
/// Fails on a map listed or hidden against GWToolbox's rule.
#[test]
fn the_default_list_is_gwtoolboxs_available_maps() {
    assert!(available(100, 10, 0));
    assert!(!available(0, 10, 0), "no name");
    assert!(!available(3, 10, 0), "the placeholder name");
    assert!(!available(100, 10, 0x0500_0000), "both bogus flags");
    assert!(available(100, 10, 0x0100_0000), "one bogus flag alone");
    assert!(!available(100, 10, 0x8000_0000), "the debug flag");
    assert!(!available(100, 20, 0) && !available(100, 21, 0));
}

/// `MapPickerLabel`, the sort and the rows: "Name (id)"
/// ("Map id" without a name), sorted by label; one map: the none row first
/// when it has a label; several: a chosen map the list lacks added
/// "(unavailable)"; the search filters the rows. A pending name waits.
/// Fails on a label, order or row GWToolbox would not show.
#[test]
fn the_rows_are_gwtoolboxs_labels_in_order() {
    let catalog = rows();
    let one = PickerSpec::ANY_MAP_ID;
    let got = listing(&catalog, &one, &[0], "", &mut names, EN).unwrap();
    let labels: Vec<&str> = got.iter().map(|(_, l)| l.as_str()).collect();
    assert_eq!(
        labels,
        [
            "Great Temple of Balthazar (248)",
            "House zu Heltzer (77)",
            "Kamadan, Jewel of Istan (449)",
            "Map 5",
        ]
    );
    let with_none = PickerSpec {
        none_label: Some(EdenText::MapPickerAnyMap),
        include_unavailable: false,
        ..one
    };
    let got = listing(&catalog, &with_none, &[0], "", &mut names, EN).unwrap();
    assert_eq!(got[0], (RowValue::None, "Any map (0)".into()));
    assert_eq!(got.len(), 4, "the unavailable map 5 left out");
    let several = PickerSpec::SEVERAL;
    let got = listing(&catalog, &several, &[5], "map", &mut names, EN).unwrap();
    assert_eq!(got, [(RowValue::Map(5), "Map 5 (unavailable)".into())]);
    let got = listing(&catalog, &several, &[], "77", &mut names, EN).unwrap();
    assert_eq!(got, [(RowValue::Map(77), "House zu Heltzer (77)".into())]);
    let mut pending = |id: u32| (id != 11).then(|| names(id)).flatten();
    assert!(listing(&catalog, &one, &[], "", &mut pending, EN).is_none());
}

/// With no name landed, one call asks for every listed map's name. Fails if
/// it stops at the first: the list then waits a frame for each name.
#[test]
fn one_listing_asks_for_every_name() {
    let mut asked = Vec::new();
    let mut none = |id: u32| {
        asked.push(id);
        None
    };
    let got = listing(&rows(), &PickerSpec::SEVERAL, &[], "", &mut none, EN);
    assert_eq!(got, None);
    assert_eq!(asked, [10, 11, 12]);
}

/// The preview and the picks: one map shows its label,
/// several "n maps selected", none "Select map..." (one) or "None"
/// (several); a pick of one map replaces, several toggle; the none row is
/// map 0. Fails on a preview or pick GWToolbox does not make.
#[test]
fn the_preview_and_picks_follow_gwtoolbox() {
    let catalog = rows();
    let one = PickerSpec::ANY_MAP_ID;
    let several = PickerSpec::SEVERAL;
    let p = |spec: &PickerSpec, sel: &[u32]| preview(&catalog, spec, sel, &mut names, EN);
    assert_eq!(p(&one, &[0]).as_deref(), Some("Select map..."));
    assert_eq!(p(&one, &[77]).as_deref(), Some("House zu Heltzer (77)"));
    assert_eq!(p(&several, &[]).as_deref(), Some("None"));
    assert_eq!(p(&several, &[77, 449]).as_deref(), Some("2 maps selected"));
    let mut sel = vec![0];
    assert!(pick(false, &mut sel, RowValue::Map(77)));
    assert!(!pick(false, &mut sel, RowValue::Map(77)), "the same map");
    assert!(pick(false, &mut sel, RowValue::None) && sel == [0]);
    let mut sel = vec![];
    assert!(pick(true, &mut sel, RowValue::Map(77)));
    assert!(pick(true, &mut sel, RowValue::Map(449)) && sel == [77, 449]);
    assert!(pick(true, &mut sel, RowValue::Map(77)) && sel == [449]);
    assert!(pick(true, &mut sel, RowValue::Any) && sel.is_empty());
}

/// The picker in a tree: the bar opens the list
/// (search box focused; Clear only for several), the search filters the
/// rows, a pick of one map writes it and closes the list, several keep it
/// open, Clear empties them, a second click on the bar closes it.
/// Fails on a list that opens, stays or picks unlike GWToolbox's.
#[test]
#[allow(clippy::assert_is_empty, reason = "test fixtures")]
fn the_picker_opens_searches_and_picks() {
    let mut tree = test_support::tree([1280, 720]);
    let catalog: MapCatalog = rows().into();
    let root = tree.root();
    let mut one = MapPicker::add(
        &mut tree,
        (root, Rect::new(10.0, 10.0, 160.0, 24.0), 0),
        Arc::clone(&catalog),
        PickerSpec::ANY_MAP_ID,
        vec![0],
    );
    assert_eq!(
        one.on_notify(&mut tree, Notify::Activated(one.bar)),
        Some(false)
    );
    let o = one.open.unwrap();
    assert!(o.clear.is_none());
    assert_eq!(tree.key_focus(), Some(o.search));
    assert!(tree.rect(o.popup).is_some_and(|r| r.w >= POPUP_MIN_W));
    if let Some(e) = tree.control_mut::<EditBox>(o.search) {
        let _ = e.set_text(&"kama".encode_utf16().collect::<Vec<_>>());
    }
    assert_eq!(
        one.on_notify(&mut tree, Notify::EditChanged(o.search)),
        Some(false)
    );
    let r = tree.control_mut::<MapPickerRows>(o.rows).unwrap();
    assert_eq!(r.filter, "kama");
    r.picked = Some(RowValue::Map(449));
    assert_eq!(
        one.on_notify(&mut tree, Notify::Activated(o.rows)),
        Some(true)
    );
    assert_eq!(one.map(&mut tree), 449);
    assert!(!one.is_open(&mut tree), "one map closes the list");
    let mut several = MapPicker::add(
        &mut tree,
        (root, Rect::new(10.0, 60.0, 160.0, 24.0), 0),
        catalog,
        PickerSpec::SEVERAL,
        vec![],
    );
    several.on_notify(&mut tree, Notify::Activated(several.bar));
    let o = several.open.unwrap();
    for id in [77, 248] {
        tree.control_mut::<MapPickerRows>(o.rows).unwrap().picked = Some(RowValue::Map(id));
        assert_eq!(
            several.on_notify(&mut tree, Notify::Activated(o.rows)),
            Some(true)
        );
    }
    assert_eq!(several.selected(&mut tree), [77, 248]);
    assert!(several.is_open(&mut tree), "several keep it open");
    let clear = o.clear.unwrap();
    assert_eq!(
        several.on_notify(&mut tree, Notify::Activated(clear)),
        Some(true)
    );
    assert!(several.selected(&mut tree).is_empty());
    several.on_notify(&mut tree, Notify::Activated(several.bar));
    assert!(!several.is_open(&mut tree));
    assert_eq!(
        several.on_notify(&mut tree, Notify::Activated(FrameId(9999))),
        None
    );
}
