#![allow(clippy::integer_division, reason = "fixture bit words")]
use super::data::{self, campaign, region_type};
use super::{
    AreaRow, Areas, COLUMNS, CharacterCompletion, Completion, DecodeError, Entry, HARD, HEADER,
    Line, MAX_CHARACTERS, Section, lines,
};
use crate::maps::world_map::icons::MissionBits;

fn units(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

/// Bits OR in and stay: a later `148` without a bit does not clear it
/// (`write[i] |= buffer[i]`). Catches a replace instead of an OR, or a change
/// reported for nothing new.
#[test]
fn mission_bits_or_in_and_stay() {
    let mut c = CharacterCompletion::default();
    let first = MissionBits {
        primary: vec![0b100],
        hard_primary: vec![0, 0b1],
        vanquish: vec![0b10],
        unlocked: vec![0b111],
        ..MissionBits::default()
    };
    assert!(c.merge_bits(&first));
    assert!(!c.merge_bits(&first), "nothing new");
    let later = MissionBits {
        primary: vec![0b001],
        ..MissionBits::default()
    };
    assert!(c.merge_bits(&later));
    assert_eq!(c.missions[0], vec![0b101]);
    assert_eq!(c.missions[2], vec![0, 0b1]);
    assert_eq!(c.vanquishes, vec![0b10]);
    assert!(c.merge_skills([33, 1]));
    assert!(!c.merge_skills([33]));
    assert_eq!(c.skills, vec![0b10, 0b10]);
    assert!(c.merge_heroes([5, 38]));
    assert!(!c.merge_heroes([38]));
}

/// The file round-trips; a bad header is refused, junk lines and arrays
/// before a character are skipped. Catches a lost array or hero, or a partial
/// read of another format.
#[test]
fn the_file_round_trips_and_skips_junk() {
    let mut all = Completion::default();
    let c = all.character_mut(&units("Alpha")).expect("room");
    c.merge_bits(&MissionBits {
        primary: vec![1, 0xffff_0000],
        hard_secondary: vec![4],
        unlocked: vec![9],
        vanquish: vec![2],
        ..MissionBits::default()
    });
    c.merge_skills([364, 3431]);
    c.merge_heroes([20, 1]);
    // The festival hats' line round-trips too.
    assert!(c.merge_hats([3, 38]));
    assert!(!c.merge_hats([38]), "nothing new");
    let text = all.encode();
    assert!(text.contains("\nf 8 40\n"), "{text}");
    assert!(text.starts_with(HEADER), "{text}");
    assert_eq!(Completion::decode(&text), Ok(all.clone()));
    assert_eq!(Completion::decode("nope\n"), Err(DecodeError::Header));
    let junk = format!("{HEADER}\nm 1 2\ncharacter zz\nm 1\ncharacter 0041\nm 1 xyz 4\nq 1\n");
    let got = Completion::decode(&junk).expect("header");
    assert_eq!(got.characters.len(), 1);
    assert_eq!(got.characters[&units("A")].missions[0], vec![1]);
}

/// At most [`MAX_CHARACTERS`] characters are kept. Catches an unbounded map.
#[test]
fn characters_are_bounded() {
    let mut all = Completion::default();
    for i in 0..=MAX_CHARACTERS {
        let _ = all.character_mut(&units(&format!("c{i}")));
    }
    assert_eq!(all.characters.len(), MAX_CHARACTERS);
    assert!(all.character_mut(&[]).is_none());
}

/// A map row of `campaign` and `kind` with a name of its own.
fn row(campaign: u32, kind: u32, name_id: u32) -> AreaRow {
    AreaRow {
        campaign,
        region: 0,
        kind,
        flags: 0,
        thumbnail: 1,
        name_id,
    }
}

/// `Initialize`'s map loop: a mission needs a thumbnail and is also an
/// outpost (but Augury Rock, Fort Aspenwood, Jade Quarry); hidden,
/// pre-Searing, festival maps and a name already taken are skipped; an
/// explorable is a vanquish only with the flag (not Talmark's war map); Domain of
/// Anguish is an outpost; the Eye of the North list and the dungeons
/// follow. Catches each rule dropped.
#[test]
fn the_area_rule_picks_missions_outposts_and_vanquishes() {
    let p = campaign::PROPHECIES;
    let mut rows = vec![AreaRow::default(); 900];
    rows[10] = row(p, region_type::MISSION_OUTPOST, 100);
    rows[11] = AreaRow {
        thumbnail: 0,
        ..row(p, region_type::MISSION_OUTPOST, 101)
    };
    rows[12] = AreaRow {
        flags: data::FLAG_NOT_ON_WORLD_MAP,
        ..row(p, region_type::CITY, 102)
    };
    rows[13] = AreaRow {
        region: data::REGION_PRESEARING,
        ..row(p, region_type::OUTPOST, 103)
    };
    rows[14] = row(p, region_type::OUTPOST, 100);
    rows[15] = AreaRow {
        flags: data::FLAG_VANQUISHABLE,
        ..row(p, region_type::EXPLORABLE_ZONE, 105)
    };
    rows[16] = row(p, region_type::EXPLORABLE_ZONE, 106);
    rows[38] = row(p, region_type::MISSION_OUTPOST, 138);
    rows[808] = row(p, region_type::OUTPOST, 808);
    rows[837] = AreaRow {
        flags: data::FLAG_VANQUISHABLE,
        ..row(p, region_type::EXPLORABLE_ZONE, 837)
    };
    rows[474] = row(campaign::NIGHTFALL, region_type::ELITE_MISSION, 474);
    rows[20] = row(campaign::FACTIONS, region_type::ARENA, 120);
    let a = Areas::from_rows(&rows);
    assert_eq!(a.missions[&p], vec![10, 38]);
    assert_eq!(a.outposts[&p], vec![10]);
    assert_eq!(a.vanquishes[&p], vec![15]);
    assert_eq!(a.outposts[&campaign::NIGHTFALL], vec![474]);
    assert_eq!(a.outposts[&campaign::FACTIONS], vec![20]);
    assert_eq!(
        a.missions[&campaign::EYE_OF_THE_NORTH],
        data::EOTN_MISSIONS.to_vec()
    );
    assert_eq!(
        a.missions[&campaign::BONUS_MISSION_PACK],
        data::DUNGEONS.to_vec()
    );
}

/// The lines: a mission shows four columns, an Eye of the North mission's
/// bonus is its completion, a vanquish sits in the hard-mode column, a
/// campaign heading counts each column; hiding drops what is done in every
/// column, and a campaign left empty. Catches a bonus read for the Eye of the
/// North, a vanquish in the normal column, a wrong count, or a hide that drops
/// half-done entries.
#[test]
fn the_lines_show_columns_counts_and_hide_done() {
    let p = campaign::PROPHECIES;
    let eotn = data::EOTN_MISSIONS[0];
    let mut areas = Areas::default();
    areas.missions.insert(p, vec![10, 11]);
    areas
        .missions
        .insert(campaign::EYE_OF_THE_NORTH, vec![eotn]);
    areas.vanquishes.insert(p, vec![15]);
    let mut c = CharacterCompletion::default();
    let mut bits = MissionBits::default();
    for (array, ids) in [
        (&mut bits.primary, [10, eotn]),
        (&mut bits.secondary, [10, 10]),
        (&mut bits.hard_primary, [10, 10]),
        (&mut bits.hard_secondary, [10, 10]),
        (&mut bits.vanquish, [15, 15]),
    ] {
        for id in ids {
            let i = usize::try_from(id / 32).expect("small");
            if array.len() <= i {
                array.resize(i + 1, 0);
            }
            array[i] |= 1 << (id % 32);
        }
    }
    c.merge_bits(&bits);
    let all = lines(&c, &areas, false);
    let entry = |m| {
        all.iter().find_map(|l| match *l {
            Line::Entry {
                entry: Entry::Map(x),
                done,
            } if x == m => Some(done),
            _ => None,
        })
    };
    assert_eq!(entry(10), Some([Some(true); COLUMNS]));
    assert_eq!(entry(11), Some([Some(false); COLUMNS]));
    assert_eq!(
        entry(eotn),
        Some([Some(true), Some(true), Some(false), Some(false)])
    );
    let mut vanquish = [None; COLUMNS];
    vanquish[HARD] = Some(true);
    assert_eq!(entry(15), Some(vanquish));
    assert!(all.contains(&Line::Campaign {
        section: Section::Missions,
        campaign: p,
        total: 2,
        done: [Some(1); COLUMNS],
        // Mission 10 with its bonus in both modes; 11 not done.
        complete: [1, 1],
    }));
    // The Eye of the North mission: done in normal mode (no bonus there),
    // not in hard mode.
    assert!(all.iter().any(|l| matches!(
        l,
        Line::Campaign {
            campaign: campaign::EYE_OF_THE_NORTH,
            total: 1,
            complete: [1, 0],
            ..
        }
    )));
    // The vanquish counts in both.
    let vanquish_line = all.iter().any(|l| {
        matches!(
            l,
            Line::Campaign { total: 1, done, complete: [1, 1], .. } if done[HARD] == Some(1)
        )
    });
    assert!(vanquish_line);
    assert_eq!(all.first(), Some(&Line::Section(Section::Missions)));
    let hidden = lines(&c, &areas, true);
    assert!(!hidden.iter().any(|l| matches!(
        l,
        Line::Entry {
            entry: Entry::Map(10 | 15),
            ..
        }
    )));
    assert!(hidden.iter().any(|l| matches!(
        l,
        Line::Entry {
            entry: Entry::Map(11),
            ..
        }
    )));
    assert!(!hidden.contains(&Line::Section(Section::Vanquishes)));
    assert!(
        hidden
            .iter()
            .any(|l| matches!(l, Line::Section(Section::Heroes)))
    );
}

/// The fixed lists: skills by learned bit, heroes by id, one column.
/// Catches a skill or hero read from the wrong array.
#[test]
fn skills_and_heroes_read_their_own_sets() {
    let mut c = CharacterCompletion::default();
    c.merge_skills([364]);
    c.merge_heroes([38]);
    let all = lines(&c, &Areas::default(), false);
    let find = |e| {
        all.iter().find_map(|l| match *l {
            Line::Entry { entry, done } if entry == e => Some(done[0]),
            _ => None,
        })
    };
    assert_eq!(find(Entry::Skill(364)), Some(Some(true)));
    assert_eq!(find(Entry::Skill(317)), Some(Some(false)));
    assert_eq!(find(Entry::Hero(38)), Some(Some(true)));
    assert_eq!(find(Entry::Hero(39)), Some(Some(false)));
}

/// `hide_account_unlocked_skills`
/// leaves the account's unlocked skills out of the skill sections (and a
/// campaign left with none), and nothing else; off, they stay. **Fails if**
/// an unlocked skill shows with the box on or a map entry is touched.
#[test]
fn unlocked_skills_hide_with_their_box() {
    use super::{Hide, lines_unlocked};
    use std::collections::BTreeSet;
    let c = CharacterCompletion::default();
    let areas = Areas::default();
    let (_, first) = data::PVE_SKILLS[0];
    let unlocked: BTreeSet<u32> = first.iter().copied().collect();
    let skill =
        |l: &Line| matches!(l, Line::Entry { entry: Entry::Skill(s), .. } if unlocked.contains(s));
    let off = lines_unlocked(&c, &areas, Hide::default(), &unlocked);
    assert!(off.iter().any(skill), "off: listed");
    let hide = Hide {
        unlocked_skills: true,
        ..Hide::default()
    };
    let on = lines_unlocked(&c, &areas, hide, &unlocked);
    assert!(!on.iter().any(skill), "on: left out");
    assert_eq!(
        on.len() + first.len() + 1,
        off.len(),
        "the entries and their campaign line"
    );
}

/// A hero is shown by the party's name for them, a Tormented weapon and a
/// minipet by the client's names, the rest in English; the English name (the
/// wiki's page) stays beside it. **Fails if** the hero or weapon table shifts
/// against the entries, by the client's own English strings.
#[test]
fn hall_entries_take_the_clients_names() {
    use super::{HomLine, HomName, hom_lines, minipets};
    let lines = hom_lines(None, &[], false);
    // Gwen is a minipet too, in the first monument.
    let shown = |want: &str| {
        lines.iter().rev().find_map(|l| match *l {
            HomLine::Entry { name, shown, .. } if name == want => Some(shown),
            _ => None,
        })
    };
    let hero = |i: usize| Some(HomName::Client(crate::party::hero_name_ids()[i]));
    for (name, id) in [
        ("Zenmai", 13),
        ("Norgu", 1),
        ("Master Of Whispers", 4),
        ("Pyre Fierceshot", 19),
        ("Gwen", 24),
        ("Olias", 14),
        ("MOX", 16),
    ] {
        assert_eq!(shown(name), hero(id), "{name}");
    }
    for name in ["Animal Companion", "Eternal Hero", "Oppressor Axe"] {
        assert_eq!(shown(name), Some(HomName::English), "{name}");
    }
    assert_eq!(shown("Tormented Axe"), Some(HomName::Client(67095)));
    assert_eq!(shown("Tormented Sword"), Some(HomName::Client(67103)));
    assert_eq!(shown(minipets::NAMES[3].1), Some(HomName::Minipet(3)));
    let client = lines.iter().filter(|l| {
        matches!(
            l,
            HomLine::Entry {
                shown: HomName::Client(_),
                ..
            }
        )
    });
    assert_eq!(client.count(), 26 + 11);
}

/// The Hall of Monuments lines: a header per monument
/// with its counts, the entries; with `hide_unlocked_achievements` the
/// dedicated ones left out; unread, nothing is dedicated. **Fails if** a
/// dedicated entry shows while hidden or the counts drift.
#[test]
fn hall_of_monuments_lines_hide_dedicated_entries() {
    use super::{HomLine, HomName, hom_lines};
    use crate::web_feeds::hom::{ARMOR, Hom, Monument};
    let mut hom = Hom {
        resilience: vec![false; ARMOR.len()],
        ..Hom::default()
    };
    hom.resilience[0] = true;
    let header = |lines: &[HomLine], m: Monument| {
        lines.iter().find_map(|l| match l {
            HomLine::Header {
                monument,
                done,
                total,
                ..
            } if *monument == m => Some((*done, *total)),
            _ => None,
        })
    };
    let shown = hom_lines(Some(&hom), &[], false);
    assert_eq!(header(&shown, Monument::Resilience), Some((1, 20)));
    assert!(shown.contains(&HomLine::Entry {
        name: ARMOR[0],
        shown: HomName::English,
        done: true
    }));
    let hidden = hom_lines(Some(&hom), &[], true);
    assert_eq!(hidden.len() + 1, shown.len());
    assert!(
        !hidden
            .iter()
            .any(|l| matches!(l, HomLine::Entry { done: true, .. }))
    );
    assert_eq!(
        hom_lines(None, &[], true).len(),
        shown.len(),
        "unread: nothing hidden"
    );
}

/// `IsAreaComplete`'s cases: a mission
/// needs its bonus unless `PrimaryOnly` or Eye of the North; hard mode reads
/// the hard-mode columns; elite missions, the Battle Isles and ToPK are
/// complete; an explorable area wants its vanquish.
#[test]
fn is_area_complete_follows_gwtoolbox() {
    use super::{CharacterCompletion, CompletionCheck, is_area_complete};
    let mut c = CharacterCompletion::default();
    // Mission 33 done in normal mode, bonus not; mission 40 both, in HM too.
    c.missions[0] = vec![0, (1 << 1) | (1 << 8)];
    c.missions[1] = vec![0, 1 << 8];
    c.missions[2] = vec![0, 1 << 8];
    c.missions[3] = vec![0, 1 << 8];
    let mission = row(campaign::PROPHECIES, region_type::MISSION_OUTPOST, 1);
    let normal = CompletionCheck::NORMAL;
    let primary = CompletionCheck(normal.0 | CompletionCheck::PRIMARY_ONLY.0);
    assert!(
        !is_area_complete(&c, 33, &mission, 0, normal),
        "bonus missing"
    );
    assert!(
        is_area_complete(&c, 33, &mission, 0, primary),
        "PrimaryOnly"
    );
    assert!(!is_area_complete(
        &c,
        33,
        &mission,
        0,
        CompletionCheck::HARD
    ));
    assert!(is_area_complete(&c, 40, &mission, 0, CompletionCheck::BOTH));
    let eotn = row(campaign::EYE_OF_THE_NORTH, region_type::MISSION_OUTPOST, 2);
    assert!(
        is_area_complete(&c, 33, &eotn, 0, normal),
        "no bonus in EotN"
    );
    let elite = row(campaign::PROPHECIES, region_type::ELITE_MISSION, 3);
    assert!(is_area_complete(&c, 99, &elite, 0, CompletionCheck::BOTH));
    let zone = row(campaign::PROPHECIES, region_type::EXPLORABLE_ZONE, 4);
    assert!(
        !is_area_complete(&c, 50, &zone, 0, normal),
        "not vanquished"
    );
    assert!(is_area_complete(&c, 50, &zone, 3, normal), "Battle Isles");
    c.vanquishes = vec![0, 1 << (50 - 32)];
    assert!(is_area_complete(&c, 50, &zone, 0, normal), "vanquished");
    assert!(
        is_area_complete(&c, 82, &mission, 0, CompletionCheck::BOTH),
        "ToPK"
    );
}
