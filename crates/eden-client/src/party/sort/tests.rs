//! `party::sort`: GWToolbox's `PartySortHandler` / `RefreshPartySortHandler`.

use super::{ANY, PartySorting, choose, parse, rank, sort_players};

/// The game's profession bytes the tests use.
const WARRIOR: u8 = 1;
const MONK: u8 = 3;
const NECROMANCER: u8 = 4;
const MESMER: u8 = 5;
const ELEMENTALIST: u8 = 6;

fn rule(map_id: u32, party_size: u32, order: &[(u8, u8)]) -> PartySorting {
    PartySorting {
        map_id,
        party_size,
        order: order.to_vec(),
    }
}

/// (player id, professions).
fn sorted(rule: &PartySorting, players: &[(u32, (u8, u8))]) -> Vec<u32> {
    let mut players = players.to_vec();
    sort_players(&mut players, rule, |p| Some(p.1));
    players.into_iter().map(|p| p.0).collect()
}

#[test]
fn the_profession_order_places_players() {
    let r = rule(
        0,
        0,
        &[(MONK, ANY), (ELEMENTALIST, ANY), (NECROMANCER, ANY)],
    );
    let players = [
        (1, (NECROMANCER, MESMER)),
        (2, (ELEMENTALIST, MONK)),
        (3, (MONK, ELEMENTALIST)),
    ];
    assert_eq!(sorted(&r, &players), [3, 2, 1]);
}

#[test]
fn a_full_match_beats_a_primary_match_on_the_same_entry() {
    let r = rule(0, 0, &[(MONK, ELEMENTALIST)]);
    let players = [(1, (MONK, WARRIOR)), (2, (MONK, ELEMENTALIST))];
    assert_eq!(sorted(&r, &players), [2, 1]);
}

/// The score starts at −1 (:487): a player matching nothing takes entry 0
/// with score 0, behind entry 0's matches and ahead of entry 1's.
#[test]
fn a_player_matching_nothing_ranks_on_entry_zero() {
    assert_eq!(
        rank(&[(MONK, ANY), (ELEMENTALIST, ANY)], (WARRIOR, ANY)),
        Some((0, 0))
    );
    let r = rule(0, 0, &[(MONK, ANY), (ELEMENTALIST, ANY)]);
    let players = [
        (1, (ELEMENTALIST, ANY)),
        (2, (WARRIOR, ANY)),
        (3, (MONK, ANY)),
    ];
    assert_eq!(sorted(&r, &players), [3, 2, 1]);
}

#[test]
fn equal_players_keep_the_client_order() {
    let r = rule(0, 0, &[(MONK, ANY)]);
    let players = [
        (4, (MONK, WARRIOR)),
        (2, (MONK, MESMER)),
        (7, (MONK, ANY)),
        (1, (WARRIOR, ANY)),
        (3, (MESMER, ANY)),
    ];
    assert_eq!(sorted(&r, &players), [4, 2, 7, 1, 3]);
}

#[test]
fn an_empty_order_places_nobody_and_keeps_the_order() {
    assert_eq!(rank(&[], (MONK, ANY)), None);
    let players = [(2, (MONK, ANY)), (1, (WARRIOR, ANY))];
    assert_eq!(sorted(&rule(0, 0, &[]), &players), [2, 1]);
}

#[test]
fn unknown_professions_rank_as_any() {
    let r = rule(0, 0, &[(ELEMENTALIST, ANY), (MONK, ANY)]);
    let mut players = [(1, Some((MONK, ANY))), (2, None)];
    sort_players(&mut players, &r, |p| p.1);
    assert_eq!(players.map(|p| p.0), [2, 1]);
}

#[test]
fn the_most_specific_fitting_rule_is_chosen() {
    let any = rule(0, 0, &[(MONK, ANY)]);
    let map = rule(7, 0, &[(WARRIOR, ANY)]);
    let size = rule(0, 8, &[(MESMER, ANY)]);
    let both = rule(7, 8, &[(NECROMANCER, ANY)]);
    let rules = [map.clone(), any.clone(), size.clone(), both.clone()];
    assert_eq!(choose(&rules, 7, 8), Some(&both));
    assert_eq!(choose(&rules, 7, 4), Some(&map));
    // An any-map rule never replaces a map rule, even one more specific in
    // size (:539).
    assert_eq!(choose(&[map.clone(), size.clone()], 7, 8), Some(&map));
    assert_eq!(choose(&rules[1..3], 9, 8), Some(&size));
    assert_eq!(choose(&rules[1..2], 9, 4), Some(&any));
    assert_eq!(choose(&rules[..1], 9, 4), None);
    // Equally specific: the later rule wins.
    let later = rule(7, 0, &[(MONK, ANY)]);
    assert_eq!(choose(&[map, later.clone()], 7, 4), Some(&later));
}

#[test]
fn the_rules_file_reads_and_skips_bad_lines() {
    let text = "# map size order\n0 0 3/0 6/0\n\n7 8 1/3 # comment\n7 8\nx 0 1/0\n0 0 1-3\n";
    let (rules, skipped) = parse(text);
    assert_eq!(
        rules,
        [
            rule(0, 0, &[(MONK, ANY), (ELEMENTALIST, ANY)]),
            rule(7, 8, &[(WARRIOR, MONK)]),
        ]
    );
    assert_eq!(skipped, 3);
}

/// The list's rows as rules — the order cell's pairs as acronyms (any case) or
/// bytes, a row whose order does not read or is empty dropped; and back for the
/// import. Fails when the acronyms are not read.
#[test]
fn the_list_rows_are_rules() {
    use super::{rows_from_rules, rules_from_rows};
    let row = |cells: [&str; 3]| cells.iter().map(|&c| c.to_owned()).collect::<Vec<_>>();
    let rules = rules_from_rows(&[
        row(["7", "8", "Mo/Any e/W"]),
        row(["0", "0", "3/0"]),
        row(["0", "0", "Xx/Any"]),
        row(["0", "0", ""]),
    ]);
    assert_eq!(
        rules,
        [
            rule(7, 8, &[(MONK, ANY), (6, WARRIOR)]),
            rule(0, 0, &[(MONK, ANY)]),
        ]
    );
    assert_eq!(
        rows_from_rules(&rules[..1]),
        [row(["7", "8", "Mo/Any E/W"])]
    );
}

#[test]
fn a_bom_and_an_unknown_profession_are_handled() {
    let (rules, skipped) = parse("\u{feff}0 0 3/0\n7 0 1/0\n");
    assert_eq!(
        rules,
        [rule(0, 0, &[(MONK, ANY)]), rule(7, 0, &[(WARRIOR, ANY)])]
    );
    assert_eq!(skipped, 0);
    let (rules, skipped) = parse("\u{feff}# a comment\n0 0 30/0\n0 0 3/11\n");
    assert_eq!(rules, []);
    assert_eq!(skipped, 2, "only the two bad professions");
}
