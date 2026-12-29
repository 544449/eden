use std::time::{Duration, Instant};

use super::{
    EMPTY_PARTY_TIMEOUT, Here, LOAD_WINDOW, LoadDue, Origin, PendingLoad, Plan, RerollPrefs,
    STAGE_TIMEOUT, Seen, Stage, Step, WorldSteps, character_for, plan,
};

const ON: RerollPrefs = RerollPrefs {
    travel_back: true,
    rejoin_party: true,
    return_on_fail: false,
};

/// Kamadan, Europe German district 2.
const KAMADAN: Here = Here {
    mission: 449,
    outpost: true,
    region: 2,
    language: 3,
    district: 2,
};

/// The reroll target's own last outpost (Embark Beach, American).
const EMBARK: Here = Here {
    mission: 857,
    outpost: true,
    region: 0,
    language: 0,
    district: 1,
};

fn leader() -> Vec<u16> {
    "Leader Name".encode_utf16().collect()
}

fn seen(here: Option<Here>, party_size: usize) -> Seen<'static> {
    Seen {
        here,
        unlocked: &|_| true,
        party_size,
    }
}

/// `Draw` 588–599 and `Reroll`: both switches on keep the map and the
/// leader; rejoin alone keeps both only with another player (and then
/// forces the map); travel alone keeps no leader; an explorable area or a
/// map `IsValidOutpost` refuses keeps no map (OURS).
///
/// Fails on the rejoin-only row when `same_map` is without `same_party` (travel
/// back only).
#[test]
fn the_click_keeps_gwtoolboxs_map_and_leader() {
    let both = plan(ON, Some(KAMADAN), true, 2, Some(leader()));
    assert_eq!(both.back, Some(Origin::of(KAMADAN)));
    assert_eq!(both.leader, Some(leader()));

    let rejoin = RerollPrefs {
        travel_back: false,
        rejoin_party: true,
        return_on_fail: false,
    };
    let with_party = plan(rejoin, Some(KAMADAN), true, 2, Some(leader()));
    assert_eq!(with_party.back, Some(Origin::of(KAMADAN)), "forced");
    assert_eq!(with_party.leader, Some(leader()));
    assert_eq!(
        plan(rejoin, Some(KAMADAN), true, 1, None),
        Plan::default(),
        "alone: nothing"
    );

    let travel = RerollPrefs {
        travel_back: true,
        rejoin_party: false,
        return_on_fail: false,
    };
    let only_map = plan(travel, Some(KAMADAN), true, 2, Some(leader()));
    assert_eq!(only_map.back, Some(Origin::of(KAMADAN)));
    assert_eq!(only_map.leader, None);

    let off = RerollPrefs {
        travel_back: false,
        rejoin_party: false,
        return_on_fail: false,
    };
    assert_eq!(
        plan(off, Some(KAMADAN), true, 2, Some(leader())),
        Plan::default()
    );

    let explorable = Here {
        outpost: false,
        ..KAMADAN
    };
    assert_eq!(plan(ON, Some(explorable), true, 2, None).back, None);
    assert_eq!(plan(ON, Some(KAMADAN), false, 2, None).back, None);
    assert_eq!(plan(ON, None, true, 2, None).back, None);
}

/// `Update` after the select, both switches on, from another map: the
/// first outpost sends the travel back with district 0, the map's arrival
/// in another district sends its district, the district's arrival leaves
/// the party, the empty party gets one `/invite <leader>`; then nothing.
///
/// Fails when `WaitForActiveDistrict` skips its district travel.
#[test]
fn the_world_travels_back_leaves_and_invites_once() {
    let now = Instant::now();
    let mut steps = WorldSteps::new(plan(ON, Some(KAMADAN), true, 2, Some(leader())), now);
    assert_eq!(steps.step(seen(None, 1), now), None, "no map yet");
    let first = steps.step(seen(Some(EMBARK), 1), now);
    assert_eq!(
        first,
        Some(Step::Travel(Origin {
            district: 0,
            ..Origin::of(KAMADAN)
        }))
    );
    assert_eq!(steps.step(seen(Some(EMBARK), 1), now), None, "once");
    let other_district = Here {
        district: 1,
        ..KAMADAN
    };
    assert_eq!(
        steps.step(seen(Some(other_district), 1), now),
        Some(Step::Travel(Origin::of(KAMADAN)))
    );
    assert_eq!(steps.step(seen(Some(other_district), 1), now), None);
    assert_eq!(
        steps.step(seen(Some(KAMADAN), 3), now),
        Some(Step::LeaveParty)
    );
    assert_eq!(steps.step(seen(Some(KAMADAN), 3), now), None, "waits");
    let mut invite: Vec<u16> = "/invite ".encode_utf16().collect();
    invite.extend(leader());
    assert_eq!(
        steps.step(seen(Some(KAMADAN), 1), now),
        Some(Step::Invite(invite))
    );
    assert_eq!(steps.stage(), Stage::Done);
    assert_eq!(steps.step(seen(Some(KAMADAN), 1), now), None);
}

/// Already in the map: no travel; alone in the party: no leave, just the
/// invite. No leader (alone before the reroll): nothing at all.
///
/// Fails when `WaitForCharacterLoad` travels even when `IsInMap`.
#[test]
fn in_the_map_and_alone_only_the_invite_goes() {
    let now = Instant::now();
    let mut steps = WorldSteps::new(plan(ON, Some(KAMADAN), true, 2, Some(leader())), now);
    assert_eq!(steps.step(seen(Some(KAMADAN), 1), now), None);
    assert_eq!(
        steps.step(seen(Some(KAMADAN), 1), now),
        None,
        "nothing to leave"
    );
    assert!(matches!(
        steps.step(seen(Some(KAMADAN), 1), now),
        Some(Step::Invite(_))
    ));

    let mut alone = WorldSteps::new(plan(ON, Some(KAMADAN), true, 1, None), now);
    for _ in 0..4 {
        assert_eq!(alone.step(seen(Some(KAMADAN), 1), now), None);
    }
    assert_eq!(alone.stage(), Stage::Done);
}

/// No plan, a locked map, or a stage past its timeout: nothing is sent.
///
/// Fails when the timeout check is dropped (the late travel goes out).
#[test]
fn without_a_plan_a_locked_map_or_in_time_nothing_is_sent() {
    let now = Instant::now();
    let mut none = WorldSteps::new(Plan::default(), now);
    assert_eq!(none.step(seen(Some(EMBARK), 3), now), None);
    assert_eq!(none.stage(), Stage::Done);

    let mut locked = WorldSteps::new(plan(ON, Some(KAMADAN), true, 2, None), now);
    let refused = Seen {
        here: Some(EMBARK),
        unlocked: &|_| false,
        party_size: 1,
    };
    assert_eq!(locked.step(refused, now), None);
    assert_eq!(locked.stage(), Stage::Done);

    let mut late = WorldSteps::new(plan(ON, Some(KAMADAN), true, 2, None), now);
    let after = now + STAGE_TIMEOUT + Duration::from_millis(1);
    assert_eq!(late.step(seen(Some(EMBARK), 1), after), None);
    assert_eq!(late.stage(), Stage::Done);

    // A party that never empties: no invite after 3 s.
    let mut stuck = WorldSteps::new(plan(ON, Some(KAMADAN), true, 2, Some(leader())), now);
    assert_eq!(stuck.step(seen(Some(KAMADAN), 3), now), None);
    assert_eq!(
        stuck.step(seen(Some(KAMADAN), 3), now),
        Some(Step::LeaveParty)
    );
    let after = now + EMPTY_PARTY_TIMEOUT + Duration::from_millis(1);
    assert_eq!(stuck.step(seen(Some(KAMADAN), 1), after), None);
}

/// `FindAvailableCharForProfession` without a
/// preferred character: the roster's first card of that primary; none for
/// no profession or none in the roster. Fails when the last match is taken.
#[test]
fn the_reroll_character_is_the_first_of_the_build_s_primary() {
    let roster = [1, 6, 3, 6];
    assert_eq!(character_for(roster, 6), Some(1));
    assert_eq!(character_for(roster, 3), Some(2));
    assert_eq!(character_for(roster, 5), None);
    assert_eq!(character_for([0, 0], 0), None, "no profession");
}

/// `Build::Update`: the pending load waits while the
/// reroll runs, loads once it is over, and is dropped more than 10 s after
/// the press, rerolling or not. Fails when the window is checked after the
/// reroll's end.
#[test]
fn a_reroll_load_waits_for_the_reroll_within_ten_seconds() {
    let at = Instant::now();
    let mut load = PendingLoad {
        build: crate::qol::builds::Build {
            code: "OQhkAqCalIPvQLDBbSXjHOgbNA".to_owned(),
            ..crate::qol::builds::Build::default()
        },
        at,
    };
    assert_eq!(load.due(true, false, at), LoadDue::Wait);
    assert_eq!(load.due(false, false, at + LOAD_WINDOW), LoadDue::Load);
    let late = at + LOAD_WINDOW + Duration::from_millis(1);
    assert_eq!(load.due(false, false, late), LoadDue::Drop);
    assert_eq!(load.due(true, false, late), LoadDue::Drop);
    assert_eq!(load.at, at, "no load: the window stays the press's");
    // The plan carries it unchanged (the shell hands the plan across).
    let plan = Plan {
        load: Some(load.clone()),
        ..Plan::default()
    };
    assert_eq!(plan.clone().load, Some(load));
}

/// (`RerollFailed` 310-331): a stage past its
/// timeout or a locked map ends the reroll; with `return_on_fail`'s card
/// the step is the reroll back to it (no travel, no leader, the reason
/// kept; none from a reroll back). Catches a failure that does not go back, or
/// a reroll back that goes back again.
#[test]
fn a_failed_reroll_goes_back_to_the_first_character_once() {
    use super::Failure;
    let locked = |_: u32| false;
    let seen = Seen {
        here: Some(Here {
            mission: 1,
            ..KAMADAN
        }),
        unlocked: &locked,
        party_size: 1,
    };
    let back = Origin::of(KAMADAN);
    let plan = |revert| Plan {
        back: Some(back),
        revert,
        ..Plan::default()
    };
    let t0 = Instant::now();
    let mut steps = WorldSteps::new(plan(Some(3)), t0);
    assert_eq!(
        steps.step(seen, t0),
        Some(Step::RerollBack {
            slot: 3,
            plan: Plan::reverting(Failure::MapLocked),
        }),
        "the map is locked"
    );
    assert_eq!(steps.stage(), Stage::Done);
    let mut steps = WorldSteps::new(plan(None), t0);
    assert_eq!(steps.step(seen, t0), None, "off: it stops");
    let late = t0 + STAGE_TIMEOUT + Duration::from_millis(1);
    let none = Seen { here: None, ..seen };
    let mut steps = WorldSteps::new(plan(Some(3)), t0);
    assert_eq!(
        steps.step(none, late),
        Some(Step::RerollBack {
            slot: 3,
            plan: Plan::reverting(Failure::TimedOut),
        }),
        "timed out"
    );
    let mut steps = WorldSteps::new(Plan::reverting(Failure::TimedOut), t0);
    assert_eq!(steps.step(none, late), None, "a reroll back: no further");
    assert_eq!(Plan::reverting(Failure::NotPlayed).revert, None);
}

/// A character switch or map load in
/// progress keeps the pending load waiting past the press's 10 s, and the
/// normal window runs from the load's end. Catches the 10 s counted from the
/// press through a slow load.
#[test]
fn a_reroll_load_waits_out_a_slow_load_then_its_window() {
    let at = Instant::now();
    let mut load = PendingLoad {
        build: crate::qol::builds::Build::default(),
        at,
    };
    let secs = Duration::from_secs;
    // A 25 s character switch and map load, the reroll's steps over.
    assert_eq!(load.due(false, true, at + secs(5)), LoadDue::Wait);
    assert_eq!(load.due(false, true, at + secs(25)), LoadDue::Wait);
    // Loaded: within the window from the load's end it loads ...
    assert_eq!(load.due(false, false, at + secs(30)), LoadDue::Load);
    // ... and past it, it is dropped.
    let end = at + secs(25) + LOAD_WINDOW + Duration::from_millis(1);
    assert_eq!(load.due(false, false, end), LoadDue::Drop);
}

/// `CmdReroll`'s order: no argument, no roster, a profession whose name
/// contains the word (its preferred card, else the first not excluded),
/// then the first not excluded name containing it. Catches a name matched
/// before the professions, or an excluded card picked.
#[test]
fn the_reroll_command_picks_as_gwtoolbox() {
    use super::{Card, Choice, CommandError, command};
    use crate::args::CharacterName;
    let names = ["Ab Cd", "Ef Mon", "Gh-Ij"].map(|n| CharacterName::new(n.to_owned()));
    let cards: Vec<Card<'_>> = names
        .iter()
        .zip([3, 3, 6])
        .map(|(name, primary)| Card { primary, name })
        .collect();
    let row = |cells: &[&str]| cells.iter().map(|c| (*c).to_owned()).collect::<Vec<_>>();
    let none = Choice::default();
    assert_eq!(
        command(None, Some(&cards), &none),
        Err(CommandError::Syntax)
    );
    assert_eq!(
        command(Some("ab"), None, &none),
        Err(CommandError::NoCharacters)
    );
    // "mon" is the Monk before the name "Ef Mon".
    assert_eq!(command(Some("mon"), Some(&cards), &none), Ok((0, true)));
    assert_eq!(command(Some("gh-ij"), Some(&cards), &none), Ok((2, false)));
    assert_eq!(
        command(Some("zz"), Some(&cards), &none),
        Err(CommandError::NoMatch)
    );
    assert_eq!(
        command(Some("dervish"), Some(&cards), &none),
        Err(CommandError::NoProfession)
    );
    // Excluded (case and punctuation folded): skipped by name and profession.
    let choice = Choice::from_lists(&[row(&["AB CD"]), row(&["ghij"])], &[]);
    assert_eq!(command(Some("monk"), Some(&cards), &choice), Ok((1, true)));
    assert_eq!(
        command(Some("cd"), Some(&cards), &choice),
        Err(CommandError::NoMatch)
    );
    assert_eq!(
        command(Some("ele"), Some(&cards), &choice),
        Err(CommandError::NoProfession)
    );
    // Preferred: wins over the exclusion; one of another primary is not taken.
    let choice = Choice::from_lists(
        &[row(&["ab cd"])],
        &[row(&["2", "Ab Cd"]), row(&["5", "Ab Cd"])],
    );
    assert_eq!(command(Some("monk"), Some(&cards), &choice), Ok((0, true)));
    assert_eq!(choice.preferred(&cards, 6), None);
}

/// The names offered are those the command finds that very character by; not
/// the played one, nor one left out in Options. Synthetic names only.
#[test]
fn only_the_names_reroll_finds_are_offered() {
    use crate::CharacterName;
    use crate::qol::reroll::{Card, Choice, values};
    let names = ["Ab Cd", "Ab Cd Ef", "Gh-Ij", "Monk Kl"];
    let names = names.map(|n| CharacterName::new(n.to_owned()));
    let cards: Vec<Card<'_>> = names.iter().map(|name| Card { primary: 1, name }).collect();
    let offered = values(&cards, &Choice::default(), Some(2));
    let words: Vec<&str> = offered
        .iter()
        .map(crate::qol::command_list::Value::word)
        .collect();
    // "Monk Kl" reads as no profession: none of them holds it.
    assert_eq!(words, ["Ab Cd", "Ab Cd Ef", "Monk Kl"]);
    assert!(!format!("{offered:?}").contains("Ab"));
}
