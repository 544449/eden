//! The Hero Builds team editor's model: the edits GWToolbox's
//! editor makes to a [`TeamBuild`], pure.
//!
//! | Here | GWToolbox (`origin/dev` `e5189c58c`) |
//! |---|---|
//! | [`from_party`] | `HeroBuildsWindow.cpp` `FromCurrentTeam` 184-212 ("Add Teambuild" 518-523): eight slots from the party's bars, a slot without a template empty, hero slots when any slot has a hero |
//! | [`player_slot`] | `TeamBuild.cpp` `DrawHeroBuildsContent` 909-913: the first build with no hero |
//! | [`add_player_slot`], [`add_hero_slot`] | 1229-1246: "Add Player Slot" (no player slot, under 8) inserts first, "Add Hero Slot" (under 8) appends; each `Build("", "", NoHero, 0, 1)` |
//! | [`cycle_behavior`] | 1131-1148: Fight 0 → Guard 1 → Avoid Combat 2 → Fight |
//! | [`toggle_panel`] | 1127-1130 |
//! | [`toggle_skill`], [`enabled_skills`] | 1149-1175: a bit per bar slot; the button reads `n/8` |
//! | [`delete_build`] | the build menu's "Delete build" (1081) |
//! | [`swap_neighbour`], [`duplicate`], [`send_all_lines`] | d67747b9b: the editor's Up / Down (`SwapWithNeighbour`), Duplicate (616-621), "Send all builds in chat" (`Send(true)` 595-601) |
//! | [`move_build`] | d67747b9b 1045-1075: the build menu's "Move up" / "Move down", never across the player's slot |
//!
//! A slot built from the party takes no name (GWToolbox's
//! `GetFallbackBuildName` names it from the decoded template; Eden shows the
//! code's decode at draw time).
//!
//! Source: transcribed from GWToolbox++ `HeroBuildsWindow.cpp` and
//! `Utils/TeamBuild.cpp`.

use super::{Build, DEFAULT_BEHAVIOR, NO_HERO, TeamBuild};

/// The most builds a team holds (`builds.size < 8`).
pub const MAX_SLOTS: usize = 8;
/// `HeroBehavior` values (`Fight`, `Guard`, `AvoidCombat`).
pub const BEHAVIORS: u32 = 3;

/// One party slot for [`from_party`]: its bar's template code (none: an
/// empty slot), its hero (`NO_HERO` for the player), its hero flag's
/// behaviour and its bar's disabled bits.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PartySlot {
    /// `EncodeSkillTemplate` of the bar, when it has one.
    pub code: Option<String>,
    /// The hero in this slot (`party_info->heroes[i - 1].hero_id`).
    pub hero: u32,
    /// `GetHeroFlagInfo(hero)->hero_behavior` (Guard without a flag).
    pub behavior: u32,
    /// `skillbar->disabled & 0xFF`.
    pub disabled_skills: u8,
}

/// An empty slot: `Build("", "", NoHero, 0, 1)`.
fn empty_slot() -> Build {
    Build {
        behavior: DEFAULT_BEHAVIOR,
        ..Build::default()
    }
}

/// `FromCurrentTeam`: a hero team named `name` from the first eight `party`
/// slots (fewer: empty slots after them).
#[must_use]
pub fn from_party(name: String, ui_id: String, party: &[PartySlot]) -> TeamBuild {
    let builds: Vec<Build> = (0..MAX_SLOTS)
        .map(|i| match party.get(i) {
            Some(PartySlot {
                code: Some(code),
                hero,
                behavior,
                disabled_skills,
            }) => Build {
                code: code.clone(),
                hero: if i == 0 { NO_HERO } else { *hero },
                behavior: *behavior,
                disabled_skills: *disabled_skills,
                ..Build::default()
            },
            // `Build build;`: the default build (Guard, `DEFAULT_BEHAVIOR`).
            _ => empty_slot(),
        })
        .collect();
    TeamBuild {
        name,
        ui_id,
        hero_slots: builds.iter().any(|b| b.hero != NO_HERO),
        builds,
        ..TeamBuild::default()
    }
}

/// The player's slot: the first build with no hero.
#[must_use]
pub fn player_slot(team: &TeamBuild) -> Option<usize> {
    team.builds.iter().position(|b| b.hero == NO_HERO)
}

/// "Add Player Slot": first, when the team has none and room; `true` when
/// added.
pub fn add_player_slot(team: &mut TeamBuild) -> bool {
    if player_slot(team).is_some() || team.builds.len() >= MAX_SLOTS {
        return false;
    }
    team.builds.insert(0, empty_slot());
    true
}

/// "Add Hero Slot": last, when there is room; `true` when added.
pub fn add_hero_slot(team: &mut TeamBuild) -> bool {
    if team.builds.len() >= MAX_SLOTS {
        return false;
    }
    team.builds.push(empty_slot());
    true
}

/// "Delete build": `idx` removed (out of range: nothing).
pub fn delete_build(team: &mut TeamBuild, idx: usize) {
    if idx < team.builds.len() {
        team.builds.remove(idx);
    }
}

/// The build menu's "Move up" / "Move down"
/// (`TeamBuild.cpp` d67747b9b 1045-1075): `idx` swapped with its neighbour,
/// never with the player's slot nor the player's slot itself; `true` when
/// moved.
pub fn move_build(team: &mut TeamBuild, idx: usize, up: bool) -> bool {
    let player = player_slot(team);
    let other = if up {
        idx.checked_sub(1)
    } else {
        idx.checked_add(1).filter(|&j| j < team.builds.len())
    };
    let Some(other) = other else {
        return false;
    };
    if idx >= team.builds.len() || player == Some(idx) || player == Some(other) {
        return false;
    }
    team.builds.swap(idx, other);
    true
}

/// `GuiUtils::SwapWithNeighbour`, the
/// editor's Up / Down on the team list: `idx` swapped with the one above or
/// below; `true` when moved.
pub fn swap_neighbour<T>(items: &mut [T], idx: usize, up: bool) -> bool {
    let other = if up {
        idx.checked_sub(1)
    } else {
        idx.checked_add(1)
    };
    match other {
        Some(j) if j < items.len() && idx < items.len() => {
            items.swap(idx, j);
            true
        }
        _ => false,
    }
}

/// `TeamBuild::Duplicate` (d67747b9b 616-621):
/// a copy named `"<name> (Copy)"` with its own `ui_id`.
#[must_use]
pub fn duplicate(team: &TeamBuild, ui_id: String) -> TeamBuild {
    TeamBuild {
        name: format!("{} (Copy)", team.name),
        ui_id,
        ..team.clone()
    }
}

/// "Send all builds in chat" (`Send(true)`,
/// d67747b9b 595-601): the team's name (when it has one), then each build's
/// chat code (`Build::Send`), the empty ones left out.
#[must_use]
pub fn send_all_lines(team: &TeamBuild) -> Vec<String> {
    std::iter::once(team.name.clone())
        .chain(team.builds.iter().map(|b| b.chat_code(&b.name)))
        .filter(|l| !l.is_empty())
        .collect()
}

/// The behaviour button: Fight → Guard → Avoid Combat → Fight.
pub const fn cycle_behavior(build: &mut Build) {
    build.behavior = if build.behavior.saturating_add(1) >= BEHAVIORS {
        0
    } else {
        build.behavior.saturating_add(1)
    };
}

/// The panel button.
pub const fn toggle_panel(build: &mut Build) {
    build.show_panel = !build.show_panel;
}

/// A skill slot's press in the skills popup (`slot` 0..8; others: nothing).
pub const fn toggle_skill(build: &mut Build, slot: u8) {
    if slot < 8 {
        build.disabled_skills ^= 1 << slot;
    }
}

/// The skills button's count (`n/8`): the slots not disabled.
#[must_use]
pub const fn enabled_skills(build: &Build) -> u32 {
    8_u32.saturating_sub(build.disabled_skills.count_ones())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// "Add Teambuild" from the party: eight slots, the player first with no
    /// hero, a slot without a bar empty, hero slots when a hero is there.
    /// Fails when slot 0 keeps its hero.
    #[test]
    fn a_team_from_the_party_takes_eight_slots() {
        let slot = |code: &str, hero| PartySlot {
            code: Some(code.to_owned()),
            hero,
            behavior: 0,
            disabled_skills: 0b10,
        };
        let party = [slot("OQA", 99), slot("OwB", 5), PartySlot::default()];
        let t = from_party("t".to_owned(), "1".to_owned(), &party);
        assert_eq!(t.builds.len(), MAX_SLOTS);
        assert_eq!(t.builds[0].hero, NO_HERO, "the player");
        assert_eq!(t.builds[1].hero, 5);
        assert_eq!(t.builds[1].disabled_skills, 0b10);
        assert_eq!(t.builds[2].code, "");
        assert_eq!(
            t.builds[2].behavior, DEFAULT_BEHAVIOR,
            "an empty slot guards"
        );
        assert!(t.hero_slots);
        assert!(!from_party(String::new(), String::new(), &[]).hero_slots);
    }

    /// The editor's buttons. Fails when "Add Player Slot" appends.
    #[test]
    fn the_editor_buttons_change_the_team_as_gwtoolbox() {
        let mut t = TeamBuild::default();
        for _ in 0..3 {
            assert!(add_hero_slot(&mut t));
        }
        for b in &mut t.builds {
            b.hero = 7;
        }
        assert_eq!(player_slot(&t), None);
        assert!(add_player_slot(&mut t));
        assert_eq!(player_slot(&t), Some(0));
        assert!(!add_player_slot(&mut t), "one player slot");
        assert_eq!(t.builds[0].behavior, DEFAULT_BEHAVIOR);
        while add_hero_slot(&mut t) {}
        assert_eq!(t.builds.len(), MAX_SLOTS);
        delete_build(&mut t, 0);
        delete_build(&mut t, 99);
        assert_eq!(t.builds.len(), MAX_SLOTS - 1);
        let b = &mut t.builds[0];
        b.behavior = 0;
        cycle_behavior(b);
        assert_eq!(b.behavior, 1);
        cycle_behavior(b);
        cycle_behavior(b);
        assert_eq!(b.behavior, 0, "Avoid Combat back to Fight");
        toggle_panel(b);
        assert!(b.show_panel);
        toggle_skill(b, 3);
        toggle_skill(b, 9);
        assert_eq!(enabled_skills(b), 7);
        toggle_skill(b, 3);
        assert_eq!(enabled_skills(b), 8);
    }

    /// "Move up" / "Move down" swap neighbours
    /// and never cross the player's slot (`prev_is_player` /
    /// `next_is_player`). Fails when the player checks are dropped.
    #[test]
    fn move_build_never_crosses_the_players_slot() {
        let mut t = TeamBuild::default();
        for hero in [NO_HERO, 1, 2, 3] {
            assert!(add_hero_slot(&mut t));
            if let Some(b) = t.builds.last_mut() {
                b.hero = hero;
            }
        }
        let heroes = |t: &TeamBuild| t.builds.iter().map(|b| b.hero).collect::<Vec<_>>();
        assert!(!move_build(&mut t, 1, true), "onto the player's slot");
        assert!(!move_build(&mut t, 0, false), "the player's slot itself");
        assert!(!move_build(&mut t, 3, false), "past the end");
        assert!(!move_build(&mut t, 9, true), "out of range");
        assert!(move_build(&mut t, 1, false));
        assert_eq!(heroes(&t), [NO_HERO, 2, 1, 3]);
        assert!(move_build(&mut t, 3, true));
        assert_eq!(heroes(&t), [NO_HERO, 2, 3, 1]);
    }

    /// Up / Down stop at the ends, Duplicate
    /// renames and re-ids, "Send all" lists the name then the non-empty
    /// codes. Fails when the " (Copy)" suffix is dropped.
    #[test]
    fn team_up_down_duplicate_and_send_all() {
        let mut teams = vec![1, 2, 3];
        assert!(!swap_neighbour(&mut teams, 0, true));
        assert!(!swap_neighbour(&mut teams, 2, false));
        assert!(swap_neighbour(&mut teams, 1, true));
        assert_eq!(teams, [2, 1, 3]);
        let t = TeamBuild {
            name: "T".to_owned(),
            ui_id: "4".to_owned(),
            builds: vec![
                Build {
                    name: "a".to_owned(),
                    code: "OQ".to_owned(),
                    ..Build::default()
                },
                Build::default(),
            ],
            ..TeamBuild::default()
        };
        let d = duplicate(&t, "9".to_owned());
        assert_eq!((d.name.as_str(), d.ui_id.as_str()), ("T (Copy)", "9"));
        assert_eq!(d.builds, t.builds);
        assert_eq!(send_all_lines(&t), ["T", "[a;OQ]"]);
    }
}
