use super::*;
use crate::skill::{SkillFlags, SkillRecord};

/// Each rank's cost is the difference of the cumulative costs' neighbours;
/// the top rank (12) raises no further; lowering refunds the rank below's
/// cost; twelve ranks cost 97 in all.
#[test]
fn rank_costs_follow_the_cumulative_table() {
    let costs: Vec<Option<u32>> = (0..=13).map(points_inc).collect();
    let mut want: Vec<Option<u32>> = [1, 2, 3, 4, 5, 6, 7, 9, 11, 13, 16, 20]
        .into_iter()
        .map(Some)
        .collect();
    want.extend([None, None]);
    assert_eq!(costs, want);
    assert_eq!((points_dec(0), points_dec(1), points_dec(12)), (0, 1, 20));
    assert_eq!(rank_cost(12), 97);
    assert_eq!(rank_cost(20), 97, "past the top: the top's");
}

/// The player's agent in these tests.
const PLAYER: u32 = 11;
/// A hero's agent.
const HERO: u32 = 12;
/// Skills 1 and 2 are elite, 3 is not.
const ELITE_A: SkillId = SkillId(1);
const ELITE_B: SkillId = SkillId(2);
const PLAIN: SkillId = SkillId(3);

fn data() -> SkillData {
    let rec = |id: u32, flags: u32| SkillRecord {
        id: SkillId(id),
        flags: SkillFlags(flags),
        ..SkillRecord::default()
    };
    SkillData::from_parts(
        vec![rec(0, 0), rec(1, FLAG_ELITE), rec(2, FLAG_ELITE), rec(3, 0)],
        Vec::new(),
        Vec::new(),
        Vec::new(),
    )
}

/// A sheet with `ELITE_A` in slot 0 and every test skill learned.
fn sheet(data: &SkillData, agent: u32) -> CharacterSheet {
    let mut s = CharacterSheet::mock(data, agent, 1, 0);
    s.set_learned([ELITE_A, ELITE_B, PLAIN]);
    s.bar = [SkillId(0); SLOTS];
    s.bar[0] = ELITE_A;
    s
}

/// `55 AttribInit`
/// starts the sheet empty with its points; the list is every attribute of the
/// primary, the secondary's but its primary-only one, rank 0 included, plus a
/// served attribute of neither profession while it holds a rank. A rank-0
/// attribute of the pair raises and lowers; a foreign one or a dropped one does
/// not; the points are `55`'s. Rows: 0 / 1 (primary-only) of profession 1, 2 /
/// 3 (primary-only) of profession 2, 4 of profession 3. Fails if only the
/// served ids show, the secondary's primary-only attribute shows, the mock's
/// 200 total survives `55`, or a foreign rank-0 attribute raises.
#[test]
fn the_list_is_every_attribute_of_the_pair_and_55_sets_the_points() {
    let rows = vec![
        (1, 0),
        (1, ATTRIB_FLAG_PRIMARY_ONLY),
        (2, 0),
        (2, ATTRIB_FLAG_PRIMARY_ONLY),
        (3, 0),
    ];
    let data = SkillData::with_attribute_rows(Vec::new(), rows);
    let mut s = CharacterSheet::mock(&data, PLAYER, 1, 2);
    s.serve_init(5, 30);
    let shown = |s: &CharacterSheet| -> Vec<u8> {
        s.attribute_lines(&data)
            .iter()
            .map(|l| l.attribute)
            .collect()
    };
    assert_eq!(shown(&s), [0, 1, 2], "the pair's, rank 0, no 3");
    assert_eq!((s.avail(), s.total), (5, 30));
    s.serve_attribs(&[0, 4, 3, 99], &[2, 1, 0, 1], &[2, 1, 0, 1]);
    assert_eq!(
        shown(&s),
        [0, 1, 2, 4],
        "4 holds a rank; 3 and 99 do not show"
    );
    assert!(
        s.raise(&data, 2).is_some(),
        "a rank-0 attribute of the pair"
    );
    assert_eq!(s.avail(), 4, "rank 0 -> 1 costs 1");
    assert!(s.lower(&data, 2).is_some());
    assert_eq!(s.avail(), 5, "refunded");
    assert!(
        s.raise(&data, 4).is_none(),
        "not the character's profession"
    );
    assert!(s.lower(&data, 3).is_none(), "not listed");
}

/// The shared-elites attribute rules: with the bit every attribute of a
/// profession other than `0xb` is listed and raisable, primary-only ones of
/// another profession included, ordered primary's / secondary's / the rest,
/// owned before unowned within each; an unowned one opens at rank 0 for
/// rank 0's cost; profession `0xb` never shows. Rows: 0 / 1 (primary-only)
/// of profession 1 (the primary), 2 of profession 2 (the secondary), 3
/// (primary-only) of 3, 4 of 4, 5 of `0xb`. Fails if the flag-off rule is kept
/// (3, 4 unlisted or shut), `0xb` is listed, the groups are out of order, or
/// the raise is refused for an unowned attribute.
#[test]
fn shared_elites_mode_opens_every_professions_attributes() {
    let rows = vec![
        (1, 0),
        (1, ATTRIB_FLAG_PRIMARY_ONLY),
        (2, 0),
        (3, ATTRIB_FLAG_PRIMARY_ONLY),
        (4, 0),
        (0xb, 0),
    ];
    let data = SkillData::with_attribute_rows(Vec::new(), rows);
    let mut s = CharacterSheet::mock(&data, PLAYER, 1, 2);
    s.serve_init(10, 30);
    s.serve_attribs(&[4], &[1], &[1]);
    let shown = |s: &CharacterSheet| -> Vec<(u8, bool)> {
        s.attribute_lines(&data)
            .iter()
            .map(|l| (l.attribute, l.inc.is_some()))
            .collect()
    };
    assert_eq!(
        shown(&s),
        [(0, true), (1, true), (2, true), (4, false)],
        "flag off: the pair, 4 held but shut"
    );
    s.all_attributes = true;
    assert_eq!(
        shown(&s),
        [(0, true), (1, true), (2, true), (4, true), (3, true)],
        "primary, secondary, then the rest: owned 4 before unowned 3; no 0xb"
    );
    assert!(s.raise(&data, 3).is_some(), "an unowned attribute opens");
    assert_eq!(s.avail(), 9, "rank 0 -> 1 costs 1");
    assert!(s.raise(&data, 5).is_none(), "profession 0xb stays shut");
}

/// The client rule: without it a second elite clears the first; with it both
/// stay.
#[test]
fn second_elite_clears_the_first_unless_shared() {
    let data = data();
    let mut s = sheet(&data, PLAYER);
    let orders = s.place(&data, 3, ELITE_B, false);
    assert_eq!(orders.len(), 2, "slot 0 cleared, slot 3 set: {orders:?}");
    assert_eq!(s.bar[0], SkillId(0));
    assert_eq!(s.bar[3], ELITE_B);

    let mut s = sheet(&data, PLAYER);
    let orders = s.place(&data, 3, ELITE_B, true);
    assert_eq!(orders.len(), 1, "only slot 3 set: {orders:?}");
    assert_eq!((s.bar[0], s.bar[3]), (ELITE_A, ELITE_B));
    assert_eq!(
        check_compatible(&data, PLAIN, 3, &s.bar, false),
        0,
        "a non-elite clears nothing"
    );
}

/// The bar rule: the mission bit and the player's own bar; a hero's
/// bar, agent 0 and a cleared bit keep the one-elite rule.
#[test]
fn only_the_players_bar_shares_elites_under_the_bit() {
    assert!(mission_shares_elites(Some(1)));
    assert!(!mission_shares_elites(Some(0)));
    assert!(!mission_shares_elites(None));
    assert!(bar_shares_elites(true, PLAYER, PLAYER));
    assert!(!bar_shares_elites(true, HERO, PLAYER));
    assert!(!bar_shares_elites(true, 0, 0));
    assert!(!bar_shares_elites(false, PLAYER, PLAYER));
}

/// A served copy count of `u32::MAX` is kept as [`MAX_COPIES`], so the list
/// builds at most that many rows for the skill. **Fails if** the count is
/// stored as sent (about 4·10⁹ rows every frame the window is open).
#[test]
fn a_huge_copy_count_is_capped() {
    let data = data();
    let mut s = sheet(&data, PLAYER);
    s.set_copies(PLAIN, u32::MAX);
    assert_eq!(s.copies_of(PLAIN), MAX_COPIES);
    let rows: Vec<SkillId> = s.groups(&data).into_iter().flat_map(|g| g.skills).collect();
    let plain = rows.iter().filter(|&&r| r == PLAIN).count();
    assert_eq!(plain, usize::try_from(MAX_COPIES).unwrap());
}

/// The list shows a skill once per copy (absent count = 1, a skill not learned none);
/// `LimitSignetsOfCapture` caps Signet of Capture's count at 10 with the switch on.
/// Fails when there is one row per skill.
#[test]
fn a_skill_is_listed_once_per_copy() {
    let data = data();
    let mut s = sheet(&data, PLAYER);
    s.set_copies(PLAIN, 3);
    let rows: Vec<SkillId> = s.groups(&data).into_iter().flat_map(|g| g.skills).collect();
    assert_eq!(rows.iter().filter(|&&r| r == PLAIN).count(), 3);
    assert_eq!(rows.iter().filter(|&&r| r == ELITE_A).count(), 1);
    assert_eq!(s.copies_of(SkillId(99)), 0);
    s.set_learned([ELITE_A]);
    assert!(s.copies.is_empty(), "an unlearned skill's count goes");
    assert_eq!(limit_count(SIGNET_OF_CAPTURE, 25, true), 10);
    assert_eq!(limit_count(SIGNET_OF_CAPTURE, 25, false), 25);
    assert_eq!(limit_count(SkillId(4), 25, true), 25);
}

/// Placing from the list, step 3: a skill with two copies and flag `0x10`
/// placed twice takes copy 0, then copy 1 beside it; a third drop (every copy
/// used) moves copy 0's slot. A one-copy skill moves.
///
/// Fails when the placed copy is fixed at 0 (the second order's copy).
#[test]
fn a_second_copy_takes_the_lowest_free_copy_index() {
    let dup = SkillId(4);
    let rec = |id: u32, flags: u32| SkillRecord {
        id: SkillId(id),
        flags: SkillFlags(flags),
        ..SkillRecord::default()
    };
    let data = SkillData::from_parts(
        vec![
            rec(0, 0),
            rec(1, FLAG_ELITE),
            rec(2, FLAG_ELITE),
            rec(3, 0),
            rec(4, FLAG_DUPLICABLE),
        ],
        Vec::new(),
        Vec::new(),
        Vec::new(),
    );
    let mut s = sheet(&data, PLAYER);
    s.set_learned([ELITE_A, PLAIN, dup]);
    s.set_copies(dup, 2);
    let placed = |orders: &[SkillsWindowCommand]| match orders.last() {
        Some(&SkillsWindowCommand::SetHotKey {
            slot, skill, copy, ..
        }) => (slot, skill, copy),
        other => panic!("no placement: {other:?}"),
    };

    let first = s.place(&data, 2, dup, false);
    assert_eq!((first.len(), placed(&first)), (1, (2, dup, 0)));
    let second = s.place(&data, 5, dup, false);
    assert_eq!(
        (second.len(), placed(&second)),
        (1, (5, dup, 1)),
        "{second:?}"
    );
    assert_eq!(
        (s.bar[2], s.bar_copies[2], s.bar[5], s.bar_copies[5]),
        (dup, 0, dup, 1)
    );

    // Both copies used: slot 2 (copy 0) is cleared and copy 0 goes to 6.
    let third = s.place(&data, 6, dup, false);
    assert_eq!(third.len(), 2, "{third:?}");
    assert!(matches!(
        third.first(),
        Some(&SkillsWindowCommand::SetHotKey {
            slot: 2,
            skill: SkillId(0),
            copy: 0,
            ..
        })
    ));
    assert_eq!(placed(&third), (6, dup, 0));
    assert_eq!((s.bar[5], s.bar_copies[5]), (dup, 1), "copy 1 stays");

    // One copy: the skill moves.
    let moved = s.place(&data, 7, PLAIN, false);
    assert_eq!(placed(&moved), (7, PLAIN, 0));
    let again = s.place(&data, 1, PLAIN, false);
    assert_eq!(again.len(), 2, "slot 7 cleared, slot 1 set: {again:?}");
    assert_eq!(s.bar[7], SkillId(0));
}

/// The skill list: on a map whose flags carry `0x40000` or whose type is 4 a
/// skill with a `PvP` version is listed as that version, once per copy; a
/// record that is itself a `PvP` version, or names none, is listed as itself;
/// elsewhere every skill is itself. Dropping the `PvP` row places the original.
///
/// Fails when `list_row` ignores `pvp_versions` (the `PvE` map's row).
#[test]
fn a_pvp_map_lists_the_pvp_versions() {
    const PVE: SkillId = SkillId(5);
    const PVP: SkillId = SkillId(6);
    const NO_SKILL: u32 = 0xd6e;
    let rec = |id: u32, flags: u32, alias: u32| SkillRecord {
        id: SkillId(id),
        flags: SkillFlags(flags),
        pvp_alias: alias,
        ..SkillRecord::default()
    };
    let aliased = crate::skill::SkillFlags::PVP_ALIASED;
    let data = SkillData::from_parts(
        vec![
            rec(0, 0, NO_SKILL),
            rec(1, FLAG_ELITE, NO_SKILL),
            rec(2, FLAG_ELITE, NO_SKILL),
            rec(3, 0, NO_SKILL),
            rec(4, 0, NO_SKILL),
            rec(5, 0, 6),
            rec(6, aliased, 5),
        ],
        Vec::new(),
        Vec::new(),
        Vec::new(),
    );
    assert!(lists_pvp_versions(Some((0, 0x4_0000))));
    assert!(lists_pvp_versions(Some((4, 0))));
    assert!(!lists_pvp_versions(Some((2, 0))));
    assert!(!lists_pvp_versions(None));

    let mut s = sheet(&data, PLAYER);
    s.set_learned([PVE, PLAIN]);
    s.set_copies(PVE, 2);
    let rows = |s: &CharacterSheet| -> Vec<SkillId> {
        s.groups(&data).into_iter().flat_map(|g| g.skills).collect()
    };
    assert_eq!(
        rows(&s).iter().filter(|&&r| r == PVE).count(),
        2,
        "a PvE map"
    );

    s.pvp_versions = true;
    let pvp = rows(&s);
    assert_eq!(pvp.iter().filter(|&&r| r == PVP).count(), 2, "{pvp:?}");
    assert!(!pvp.contains(&PVE));
    assert!(pvp.contains(&PLAIN), "no version: itself");
    assert_eq!(s.list_row(&data, PVP), PVP, "a PvP version lists as itself");

    let orders = s.place(&data, 4, PVP, false);
    assert!(matches!(
        orders.last(),
        Some(&SkillsWindowCommand::SetHotKey {
            slot: 4,
            skill: PVE,
            ..
        })
    ));
}

/// `214` learns the target and spends a signet copy;
/// the last copy unlearns the signet; a capture of the signet itself
/// changes nothing. Fails when the last copy stays learned.
#[test]
fn a_capture_learns_the_target_and_spends_a_signet() {
    let data = data();
    let mut s = sheet(&data, PLAYER);
    s.set_learned([SIGNET_OF_CAPTURE]);
    s.set_copies(SIGNET_OF_CAPTURE, 2);
    // `PLAIN` is skill 3, the signet's id: two other targets.
    let other = SkillId(77);
    s.capture_complete(other, SIGNET_OF_CAPTURE);
    assert!(s.learned.contains(&other));
    assert_eq!(s.copies_of(SIGNET_OF_CAPTURE), 1);
    s.capture_complete(ELITE_A, SIGNET_OF_CAPTURE);
    assert!(s.learned.contains(&ELITE_A));
    assert_eq!(s.copies_of(SIGNET_OF_CAPTURE), 0, "the last one");
    let before = s.learned.clone();
    s.capture_complete(other, other);
    assert_eq!(s.learned, before);
}

/// A template's preview shows the `PvP` version of a plain skill, a `PvP`
/// skill and one without a version as they are, and the fixed pair only on
/// its missions.
#[test]
fn a_template_shows_pvp_versions() {
    const NO_SKILL: u32 = 0xd6e;
    let mut records: Vec<SkillRecord> = (0..0xbfd)
        .map(|id| SkillRecord {
            id: SkillId(id),
            pvp_alias: NO_SKILL,
            ..SkillRecord::default()
        })
        .collect();
    records[5].pvp_alias = 6;
    records[6].pvp_alias = 5;
    records[6].flags = SkillFlags(crate::skill::SkillFlags::PVP_ALIASED);
    let data = SkillData::from_parts(records, Vec::new(), Vec::new(), Vec::new());
    let shown = |skill, mission| template_row(&data, SkillId(skill), mission).0;
    for (skill, want) in [(0, 0), (3, 3), (5, 6), (6, 6), (0x19b, 0x19b)] {
        assert_eq!(shown(skill, None), want, "{skill:#x}");
        assert_eq!(shown(skill, Some(0x336)), want, "{skill:#x}");
    }
    for mission in [0x31c, 0x337, 0x344] {
        assert_eq!(shown(0x19b, Some(mission)), 0xbfc);
        assert_eq!(shown(5, Some(mission)), 6);
    }
    assert_eq!(shown(0x19b, Some(0x345)), 0x19b);
}

/// A sealed mission's list: the pool in place of the learned skills, of no
/// profession, the primary's, and the secondary's but its elites; everything
/// when the whole pool is asked for. Only the pool's skills place. Fails if
/// the learned skills still list or place, or the secondary's elite shows.
#[test]
fn a_sealed_mission_lists_and_places_the_pool() {
    let rec = |id: u32, profession: u8, flags: u32| SkillRecord {
        id: SkillId(id),
        profession,
        flags: SkillFlags(flags),
        ..SkillRecord::default()
    };
    let data = SkillData::from_parts(
        vec![
            rec(0, 0, 0),
            rec(1, 0, 0),
            rec(2, 1, FLAG_ELITE),
            rec(3, 2, 0),
            rec(4, 2, FLAG_ELITE),
            rec(5, 3, 0),
            rec(6, 1, 0),
        ],
        Vec::new(),
        Vec::new(),
        Vec::new(),
    );
    let mut s = CharacterSheet::mock(&data, PLAYER, 1, 2);
    s.set_learned([SkillId(6)]);
    s.bar = [SkillId(0); SLOTS];
    let listed = |s: &CharacterSheet| -> Vec<u32> {
        let mut ids: Vec<u32> = (s.groups(&data).iter())
            .flat_map(|g| g.skills.iter().map(|k| k.0))
            .collect();
        ids.sort_unstable();
        ids
    };
    assert_eq!(listed(&s), [6]);
    assert!(s.place(&data, 0, SkillId(3), false).is_empty(), "unlearned");

    let pool = |all| SealedPool {
        deck: Arc::new((1..=5).map(SkillId).collect()),
        all,
    };
    s.sealed = Some(pool(false));
    assert_eq!(listed(&s), [1, 2, 3]);
    s.sealed = Some(pool(true));
    assert_eq!(listed(&s), [1, 2, 3, 4, 5]);
    assert_eq!(s.copies_of(SkillId(6)), 0, "learned, not in the pool");
    assert_ne!(s.place(&data, 0, SkillId(3), false).len(), 0);
    assert_eq!(s.bar[0], SkillId(3));
}
