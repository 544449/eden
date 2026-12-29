//! The team code's layout, pinned by hand from
//! GWToolbox's `TeamBuildEncoder.cpp` (it ships no example codes), over an
//! invented skill table.

use super::*;
use crate::skill::{SkillFlags, SkillRecord};

/// Seven skills: 1 Strength and 2 Axe Mastery (Warrior), 3 a title `PvE`
/// skill, 4 a Monk skill the unlock table lacks, 5 Healing Prayers (Monk),
/// 6 a `PvP` Warrior skill, 7 an unplayable Warrior skill; Warrior and Monk
/// attribute rows.
fn table() -> SkillData {
    let skill = |id: u32, profession: u8, attribute: u8, flags: u32, title: u8| SkillRecord {
        id: SkillId(id),
        profession,
        attribute,
        flags: SkillFlags(flags),
        title,
        equip_type: 1,
        ..SkillRecord::default()
    };
    let records = vec![
        skill(0, 0, 0x33, 0, 0x30),
        skill(1, 1, 17, 0, 0x30),
        skill(2, 1, 18, 0, 0x30),
        skill(3, 0, 0x33, FLAG_PVE, 20),
        skill(4, 3, 13, 0, 0x30),
        skill(5, 3, 13, 0, 0x30),
        skill(6, 1, 17, FLAG_PVP, 0x30),
        skill(7, 1, 17, FLAG_UNPLAYABLE, 0x30),
    ];
    let mut rows = vec![(0_u8, 0_u32); 45];
    for a in [17, 18, 19, 20, 21] {
        rows[a] = (1, 0);
    }
    for a in [13, 14, 15, 16] {
        rows[a] = (3, 0);
    }
    SkillData::with_attribute_rows(records, rows)
}

/// Warrior / Monk, Strength 12 and Healing Prayers 3, bar 2 1 - 5 3.
fn template() -> SkillTemplate {
    let mut t = SkillTemplate {
        primary: 1,
        secondary: 3,
        attribute_count: 2,
        ..SkillTemplate::default()
    };
    t.attributes[..2].copy_from_slice(&[17, 13]);
    t.ranks[..2].copy_from_slice(&[12, 3]);
    t.skills = [2, 1, 0, 5, 3, 0, 0, 0];
    t
}

/// `GetAccessibleSkills`: the player's order is primary hot, `PvE`,
/// secondary hot, primary cold (Axe is the Warrior's fourth); a hero's is
/// primary hot, primary cold, secondary hot, without a
/// `PvE` bucket; `PvP`, unplayable and locked skills never show. Fails when the
/// player's bucket order is `[0, 1, 2, ...]`.
#[test]
fn accessible_skills_follow_the_buckets() {
    let data = table();
    assert_eq!(accessible_skills(&data, 1, 3, false), [1, 3, 5, 2]);
    assert_eq!(accessible_skills(&data, 1, 3, true), [1, 2, 5]);
    assert_eq!(
        accessible_skills(&data, 3, 0, false),
        [5, 3],
        "Monk: hot, then PvE"
    );
    assert!(is_equippable(5) && !is_equippable(4) && !is_equippable(70 * 32));
}

/// The header alone: magic `0xE` and count 0 is byte `0x0E`, the 9-bit
/// value 14, `U+0020 + 14` = `'.'`; the Asian magic `0xD` is `'-'`. One
/// build is 108 bits (8 header, 14 hero / professions, 4 + 9 slots, two
/// ranks, 1 + 8 x 8 skills): 14 bytes, 13 characters.
#[test]
fn the_layout_is_gwtoolbox_s() {
    let data = table();
    assert_eq!(encode(&[], &data, false), ".");
    assert_eq!(encode(&[], &data, true), "-");
    let code = encode(&[(NO_HERO, template())], &data, false);
    assert_eq!(code.chars().count(), 13);
    // The first character: magic 0xE, count 1, hero 0's low bit: value
    // 0x1E, past the first two ranges (27 + 1): `U+003F + 2` = `'A'`.
    assert_eq!(code.chars().next(), Some('A'));
}

/// A player build and a hero build round-trip (the hero's `PvE` skill,
/// not in its list, reads back empty); a character outside the table, a
/// wrong magic or a cut code do not decode. Fails when `read_build` reads a
/// rank in 3 bits.
#[test]
fn codes_round_trip() {
    let data = table();
    let mut hero = template();
    hero.skills[4] = 0;
    for asian in [false, true] {
        let code = encode(&[(NO_HERO, template()), (6, template())], &data, asian);
        assert_eq!(
            decode(&code, &data),
            Some(vec![(NO_HERO, template()), (6, hero)]),
            "asian {asian}"
        );
        let cut: String = code.chars().take(5).collect();
        assert_eq!(decode(&cut, &data), None, "a cut code");
    }
    assert_eq!(decode("\u{4e00}", &data), None);
    assert_eq!(decode("!", &data), None, "magic 1");
    assert_eq!(decode("", &data), None);
}

/// The team half: builds whose code does not decode are left out; the
/// team read back names the same skill codes and heroes, hero slots when
/// any build has a hero; `[TB;code]` and the 120 limit. Fails when hero slots
/// need a hero in every build. A team of 16 builds encodes its first 15 (the
/// count's 4 bits) and decodes to them; a count wrapped to 0 would decode to no
/// team.
#[test]
fn a_team_past_fifteen_builds_keeps_its_first_fifteen() {
    let data = table();
    let team = vec![(NO_HERO, template()); MAX_TEAM_BUILDS + 1];
    let code = encode(&team, &data, false);
    assert_eq!(decode(&code, &data), Some(team[..MAX_TEAM_BUILDS].to_vec()));
}

#[test]
fn a_team_round_trips_through_its_code() {
    let data = table();
    let skill_code = String::from_utf16_lossy(&template::encode_skill(&template()));
    let build = |code: &str, hero| Build {
        code: code.to_owned(),
        hero,
        ..Build::default()
    };
    let team = TeamBuild {
        builds: vec![
            build(&skill_code, NO_HERO),
            build("", 6),
            build("!!", 6),
            build(&skill_code, 6),
        ],
        ..TeamBuild::default()
    };
    let code = team_code(&team, &data, false).expect("a code");
    let back = team_from_code(&code, &data).expect("decodes");
    let heroes: Vec<u32> = back.builds.iter().map(|b| b.hero).collect();
    assert_eq!(heroes, [NO_HERO, 6]);
    assert_eq!(back.builds[0].code, skill_code);
    assert!(back.hero_slots);
    assert_eq!(back.ui_id, code);
    assert_eq!(team_line("ab"), "[TB;ab]");
    assert!(!too_long(&"a".repeat(114)) && too_long(&"a".repeat(115)) && !too_long(""));
}

/// Over the retail skill table (the game executable beside `EDEN_GAME_DAT`): a player
/// build of a real code round-trips (its attributes, its profession
/// skills; a no-profession skill is lost, as GWToolbox's), and a team of
/// it and two heroes stays within the client's chat line. Fails when the unlock
/// table is empty (the player's skills no longer index).
#[test]
fn a_retail_code_round_trips() {
    let Some(dat) = crate::retail_dat::game_dat() else {
        return;
    };
    let data = SkillData::from_exe(&dat.with_file_name("Gw.exe")).expect("skill tables");
    let skill_code = "OgkjYxXYpS8Weh/GDZ8G0GbGCAA";
    let build = |hero| Build {
        code: skill_code.to_owned(),
        hero,
        ..Build::default()
    };
    let team = TeamBuild {
        builds: vec![build(NO_HERO), build(1), build(14)],
        ..TeamBuild::default()
    };
    let code = team_code(&team, &data, false).expect("a code");
    assert!(!too_long(&code), "{} characters", code.chars().count());
    let back = team_from_code(&code, &data).expect("decodes");
    assert_eq!(back.builds.len(), 3);
    let read = |c: &str| {
        let units: Vec<u16> = c.encode_utf16().collect();
        template::decode_skill(&units, &data).expect("a skill code")
    };
    let (want, got) = (read(skill_code), read(&back.builds[0].code));
    assert_eq!((got.primary, got.secondary), (want.primary, want.secondary));
    // The ranks come back in `BuildAttrSlots` order.
    let pairs = |t: &SkillTemplate| {
        let mut p: Vec<(u32, u32)> = t.attribute_pairs().collect();
        p.sort_unstable();
        p
    };
    assert_eq!(pairs(&got), pairs(&want));
    // Skill 2 (Resurrection Signet) has no profession: `GetAccessibleSkills`
    // never lists one, so GWToolbox's code drops it too.
    assert_eq!(want.skills[7], 2);
    assert_eq!(got.skills[..7], want.skills[..7]);
    assert_eq!(got.skills[7], 0);
}
