//! `TitleTrackerWidget.cpp`'s rules.

use std::cmp::Ordering;

use eden_text::{CONCAT_CODED, TERM_FINAL, encode_u32};

use super::{
    COUNT, HERO_BAR_MAX, Selection, compare, continent, hero_bar, map, overlay, picked, ratio,
    region, rows, secondary, tier_label, title, title_max, titles_for_map,
};
use crate::titles::{TOP, TitleBook, TitleInv, TitleUpdate, text};

/// A progress text's string id (any; its `%str1%` takes the number).
const PROGRESS_ID: u32 = 0x1234;
/// A tier name's string id.
const TIER_ID: u32 = 0x155;

/// `id` as a terminated coded string.
fn coded(id: u32) -> Vec<u16> {
    let mut u = encode_u32(id);
    u.push(TERM_FINAL);
    u
}

fn inv(flags: u32, points: u32, tier: u32, tier_points: u32, next_points: u32) -> TitleInv {
    TitleInv {
        flags,
        points,
        tier,
        tier_points,
        next_points,
        ..TitleInv::default()
    }
}

/// A `246` row for `t` with [`PROGRESS_ID`].
fn full(book: &mut TitleBook, t: u32, inv: TitleInv) {
    book.apply(TitleUpdate::Full {
        title: t,
        inv,
        progress: coded(PROGRESS_ID),
        name: Vec::new(),
    });
}

/// Catches the per-mille cap, the top, the overall cap table or the
/// current-tier switch drifting from `GetTitleProgressRatio`.
#[test]
fn the_ratio_is_gwtoolbox_s() {
    // Per-mille: min(points, 1000) / 1000, whatever the tier.
    assert!((ratio(title::TYRIAN_CARTO, &inv(1, 1500, 0, 0, 10), false) - 1.0).abs() < 1e-6);
    assert!((ratio(title::TYRIAN_CARTO, &inv(1, 640, 0, 0, 10), true) - 0.64).abs() < 1e-6);
    // The top tier is full; no points is empty.
    assert!((ratio(title::NORN, &inv(0, 5, 0, 0, TOP), false) - 1.0).abs() < 1e-6);
    assert!(ratio(title::NORN, &inv(0, 0, 0, 0, 1000), false).abs() < 1e-6);
    // Overall: over `GetTitleMax` (Norn 160 000); by tier: over the next
    // tier's points; a title with no cap uses the next tier's points.
    let norn = inv(0, 40_000, 3, 26_000, 80_000);
    assert!((ratio(title::NORN, &norn, false) - 0.25).abs() < 1e-6);
    assert!((ratio(title::NORN, &norn, true) - 0.5).abs() < 1e-6);
    assert!((ratio(title::COMMANDER, &norn, false) - 0.5).abs() < 1e-6);
    assert_eq!(title_max(title::COMMANDER), None);
    assert_eq!(title_max(title::KOABD), Some(30));
    assert_eq!(title_max(title::SURVIVOR), Some(1_337_500));
    // At most 1.
    assert!((ratio(title::KOABD, &inv(0, 40, 0, 0, 50), false) - 1.0).abs() < 1e-6);
}

/// Catches the order putting a top title first, sorting by the smaller ratio,
/// or breaking ties by the larger id.
#[test]
fn titles_below_their_top_come_first_then_the_larger_ratio() {
    let mut book = TitleBook::default();
    full(&mut book, title::HERO, inv(0, 50_000, 0, 0, 60_000));
    full(&mut book, title::NORN, inv(0, 40_000, 0, 0, 80_000));
    full(&mut book, title::ASURAN, inv(0, 40_000, 0, 0, 80_000));
    full(&mut book, title::GAMER, inv(0, 9, 0, 9, TOP));
    // Hero 0.5 over Norn 0.25; Asura and Norn tie: the smaller id first.
    assert_eq!(
        compare(&book, title::HERO, title::NORN, false),
        Ordering::Less
    );
    assert_eq!(
        compare(&book, title::ASURAN, title::NORN, false),
        Ordering::Less
    );
    assert_eq!(
        compare(&book, title::GAMER, title::NORN, false),
        Ordering::Greater
    );
    // Two titles without a row: after the others, by id.
    let mut ids = [99, title::GAMER, 98, title::NORN];
    super::hero_order(&book, &mut ids, false);
    assert_eq!(ids, [title::NORN, title::GAMER, 98, 99]);
    let mut ids = [title::GAMER, title::NORN, title::HERO, title::ASURAN];
    super::hero_order(&book, &mut ids, false);
    assert_eq!(ids, [title::HERO, title::ASURAN, title::NORN, title::GAMER]);
    // The override's bars.
    assert_eq!(
        hero_bar(&book, title::NORN, false),
        Some((250, HERO_BAR_MAX))
    );
    assert_eq!(
        hero_bar(&book, title::NORN, true),
        Some((500, HERO_BAR_MAX))
    );
    assert_eq!(hero_bar(&book, 99, false), None);
}

/// Catches a title drawn that is neither picked nor the map's, a completed
/// title drawn while they hide, or a title past Codex.
#[test]
fn rows_are_the_picked_and_the_map_s_titles() {
    let mut book = TitleBook::default();
    full(&mut book, title::NORN, inv(0, 40_000, 0, 0, 80_000));
    full(&mut book, title::ASURAN, inv(0, 20_000, 0, 0, 80_000));
    full(&mut book, title::LUXON, inv(0, 1_000_000, 0, 0, 2_000_000));
    full(&mut book, title::GAMER, inv(0, 9, 0, 9, TOP));
    full(&mut book, title::CODEX, inv(0, 9, 0, 0, 100));
    let ids = |sel: &Selection<'_>| -> Vec<u32> {
        rows(&book, sel, [(0, 0), (3_000, 10_000)])
            .iter()
            .map(|r| r.title)
            .collect()
    };
    let mut sel = Selection {
        show: [1 << title::GAMER, 0],
        auto: &[title::NORN],
        hide_completed: true,
        current_tier: false,
    };
    assert_eq!(ids(&sel), [title::NORN], "Gamer is at its top");
    sel.hide_completed = false;
    assert_eq!(ids(&sel), [title::NORN, title::GAMER]);
    sel.auto = &[title::KURZICK, title::LUXON];
    let drawn = rows(&book, &sel, [(0, 0), (3_000, 10_000)]);
    assert_eq!(drawn.len(), 2, "no Kurzick row in the book");
    assert_eq!(drawn[0].title, title::LUXON);
    assert!((drawn[0].secondary - 0.3).abs() < 1e-6, "the Luxon strip");
    assert!(drawn[1].secondary.abs() < 1e-6);
    // Codex is not tracked, picked or not.
    sel.show = [u32::MAX, u32::MAX];
    sel.auto = &[];
    assert!(!ids(&sel).contains(&title::CODEX));
    assert!(ids(&sel).contains(&title::ASURAN));
}

/// Catches the overlay's number not following the row's kind, the per-mille not
/// capped at 100.0, or a bar drawn with no progress text.
#[test]
fn the_overlay_is_the_progress_text_with_gwtoolbox_s_number() {
    let mut book = TitleBook::default();
    full(&mut book, 1, inv(2, 3, 0, 0, 10));
    full(&mut book, 2, inv(1, 1_500, 0, 0, 0));
    full(&mut book, 3, inv(0, 77, 0, 0, 100));
    full(&mut book, 4, inv(2, 12, 0, 12, TOP));
    book.apply(TitleUpdate::Full {
        title: 5,
        inv: inv(0, 1, 0, 0, 100),
        progress: Vec::new(),
        name: Vec::new(),
    });
    let units = |t: u32| overlay(&book, t).map(|w| w.units().to_vec());
    let expect = |id: u32, nums: &[u32]| {
        let mut u = encode_u32(PROGRESS_ID);
        u.push(eden_text::PARAM_SEGMENT_FIRST);
        u.extend(super::numbers(id, nums));
        u.extend([1, TERM_FINAL]);
        u
    };
    assert_eq!(units(1), Some(expect(text::COUNT, &[3, 10])));
    assert_eq!(units(2), Some(expect(text::TENTHS, &[100, 0])));
    assert_eq!(units(3), Some(expect(text::NUMBER, &[77])));
    assert_eq!(units(4), Some(expect(text::COUNT, &[12, 12])), "the top");
    assert_eq!(units(5), None, "no progress text");
    assert_eq!(units(6), None, "no row");
}

/// Catches the rank not appended, appended at rank 0, or the label drawn
/// without the tier's row.
#[test]
fn the_tier_label_is_the_tier_name_and_its_rank() {
    let mut book = TitleBook::default();
    let name = coded(TIER_ID);
    for (tier, rank) in [(7, 3), (8, 0)] {
        book.apply(TitleUpdate::Tier {
            tier,
            flags: 0,
            rank,
            name: name.clone(),
        });
    }
    full(&mut book, 1, inv(0, 1, 7, 0, 10));
    full(&mut book, 2, inv(0, 1, 8, 0, 10));
    full(&mut book, 3, inv(0, 1, 9, 0, 10));
    let mut ranked = encode_u32(TIER_ID);
    ranked.push(CONCAT_CODED);
    ranked.extend(crate::qol::lines::literal_body(" (3)").unwrap_or_default());
    ranked.push(TERM_FINAL);
    let units = |t: u32| tier_label(&book, t).map(|w| w.units().to_vec());
    assert_eq!(units(1), Some(ranked));
    assert_eq!(units(2), Some(name));
    assert_eq!(units(3), None);
}

/// Catches a named map losing to its region, the region table, or the continent
/// fallback drifting from `GetTitlesForMap`.
#[test]
fn the_map_titles_are_named_maps_then_region_then_continent() {
    let none = Some(0);
    assert_eq!(titles_for_map(map::THE_DEEP, none, none), [title::LUXON]);
    assert_eq!(
        titles_for_map(map::URGOZS_WARREN, none, none),
        [title::KURZICK]
    );
    // A Gate Too Far is in the Far Shiverpeaks: Deldrimor wins.
    let gate = map::DELDRIMOR[12];
    assert_eq!(
        titles_for_map(gate, Some(region::FAR_SHIVERPEAKS), none),
        [title::DELDRIMOR]
    );
    assert_eq!(
        titles_for_map(map::GRAND_COURT_OF_SEBELKEH, none, Some(continent::ELONA)),
        [title::LIGHTBRINGER]
    );
    // Every Margonite map of Elona is Lightbringer's, whatever
    // its region (Sunspear by continent otherwise). Fails when the eight maps
    // are left out.
    for m in map::LIGHTBRINGER {
        assert_eq!(
            titles_for_map(m, none, Some(continent::ELONA)),
            [title::LIGHTBRINGER],
            "{m}"
        );
    }
    assert_eq!(
        titles_for_map(map::VANGUARD[0], none, none),
        [title::VANGUARD]
    );
    let other = 1;
    let of = |r: u32, c: u32| titles_for_map(other, Some(r), Some(c));
    assert_eq!(of(region::TARNISHED_COAST, 0), [title::ASURAN]);
    assert_eq!(of(region::FAR_SHIVERPEAKS, 0), [title::NORN]);
    assert_eq!(of(region::ASCALON, 0), [title::VANGUARD]);
    assert_eq!(of(region::CHARR_HOMELANDS, 0), [title::VANGUARD]);
    assert_eq!(of(region::DOMAIN_OF_ANGUISH, 5), [title::LIGHTBRINGER]);
    assert_eq!(of(region::DESOLATION, 4), [title::LIGHTBRINGER]);
    assert_eq!(of(region::KURZICK, 2), [title::KURZICK, title::LUXON]);
    assert_eq!(of(region::LUXON, 2), [title::KURZICK, title::LUXON]);
    assert_eq!(of(12, continent::ELONA), [title::SUNSPEAR]);
    assert_eq!(of(0, continent::REALM_OF_TORMENT), [title::LIGHTBRINGER]);
    assert!(of(0, 0).is_empty(), "no title");
    assert!(titles_for_map(other, None, None).is_empty(), "no map row");
}

/// The shot page's rows come in `CompareTitleProgress` order, every title
/// picked (most without a row). Catches a title without a row breaking the
/// sort.
#[test]
fn the_shot_rows_are_in_gwtoolbox_s_order() {
    let book = super::shot_book();
    let sel = Selection {
        show: [u32::MAX, super::HIGH_ALL],
        auto: &[],
        hide_completed: false,
        current_tier: false,
    };
    let ids: Vec<u32> = rows(&book, &sel, [(0, 0), (0, 0)])
        .iter()
        .map(|r| r.title)
        .collect();
    assert_eq!(
        ids,
        [title::TYRIAN_CARTO, title::NORN, title::LUXON, title::LUCKY]
    );
}

/// Catches a mask bit off by one, or a title past Codex picked.
#[test]
fn the_masks_pick_titles_below_codex() {
    assert!(picked(1, 0, title::HERO));
    assert!(!picked(1, 0, title::TYRIAN_CARTO));
    assert!(picked(0, 1, 32));
    assert!(picked(0, super::HIGH_ALL, COUNT - 1));
    assert!(!picked(u32::MAX, u32::MAX, COUNT));
    assert!(secondary(5, 0).abs() < 1e-6);
}
