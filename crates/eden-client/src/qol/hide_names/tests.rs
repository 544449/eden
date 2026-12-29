//! The Obfuscator's rules on synthetic names (no real player's).

#![allow(clippy::expect_used, clippy::unwrap_used, reason = "test fixtures")]

use super::*;

fn u(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

fn on(rename_others: bool, rename_self: bool) -> HidePrefs {
    HidePrefs {
        enabled: true,
        rename_friends: true,
        rename_others,
        rename_self,
    }
}

/// String `0xaa9` with `7` the name, as `names::player_name` builds it.
fn coded(name: &str) -> Vec<u16> {
    let mut units = vec![0xaa9, LITERAL];
    units.extend(u(name));
    units.extend([TERM_INTERMEDIATE, 0]);
    units
}

const WORLD: Seen<'static> = Seen {
    in_char_select: false,
    map_loaded: true,
    own: &[],
    friends: &[],
};

#[test]
fn the_switches_start_off_as_gwtoolbox_ships_them() {
    assert_eq!(
        HidePrefs::default(),
        HidePrefs {
            enabled: false,
            // GWToolbox's `rename_friends_to_alias = true`.
            rename_friends: true,
            rename_others: false,
            rename_self: false
        }
    );
}

#[test]
fn others_are_renamed_only_with_rename_other_players() {
    let mut off = HideNames::new(on(false, false), 1);
    assert_eq!(off.name(&u("Bo Example"), WORLD), None);
    let mut names = HideNames::new(on(true, false), 1);
    let swap = names.name(&u("Bo Example"), WORLD).expect("renamed");
    assert!(NAME_POOL.iter().any(|p| u(p) == swap));
    // The same swap again, and a different one for another name.
    assert_eq!(names.name(&u("Bo Example"), WORLD), Some(swap.clone()));
    let other = names.name(&u("Cy Example"), WORLD).expect("renamed");
    assert_ne!(other, swap);
    assert_eq!(names.unobfuscate(&swap), Some(u("Bo Example").as_slice()));
}

#[test]
fn the_own_name_is_kept_unless_rename_self() {
    let own = [u("Me Example")];
    let seen = Seen { own: &own, ..WORLD };
    let mut keep = HideNames::new(on(true, false), 2);
    assert_eq!(keep.name(&u("Me Example"), seen), None);
    let mut both = HideNames::new(on(true, true), 2);
    assert!(both.name(&u("Me Example"), seen).is_some());
    // `rename_self` alone renames nobody in the world (no own name set).
    let mut alone = HideNames::new(on(false, true), 2);
    assert_eq!(alone.name(&u("Me Example"), seen), None);
    // The character select renames every character while no map is loaded.
    let select = Seen {
        in_char_select: true,
        map_loaded: false,
        own: &own,
        friends: &[],
    };
    assert!(keep.name(&u("Alt Example"), select).is_some());
}

#[test]
fn a_name_is_sanitized_before_its_swap() {
    let mut names = HideNames::new(on(true, false), 3);
    let a = names.name(&u("Bo Example [TAG]"), WORLD).unwrap();
    assert_eq!(names.name(&u("Bo Example"), WORLD), Some(a));
}

#[test]
fn the_rewrite_swaps_names_in_literal_runs_only() {
    let mut names = HideNames::new(on(true, false), 4);
    let swap = names.name(&u("Bo"), WORLD).unwrap();
    let rewrite = names.rewrite();
    let mut want = vec![0xaa9, LITERAL];
    want.extend(&swap);
    want.extend([TERM_INTERMEDIATE, 0]);
    assert_eq!(rewrite.apply(&coded("Bo")), Some(want));
    // A chat body (`0x108 0x107 text 0x1`): every occurrence.
    let mut both = vec![0xaa9, LITERAL];
    both.extend(&swap);
    both.extend(u(", "));
    both.extend(&swap);
    both.extend(u("!"));
    both.extend([TERM_INTERMEDIATE, 0]);
    assert_eq!(rewrite.apply(&coded("Bo, Bo!")), Some(both));
    // Not outside a literal run, and nothing without one.
    let encoded = [0xaa9, u16::from(b'B'), u16::from(b'o'), 0];
    assert_eq!(rewrite.apply(&encoded), None);
    assert_eq!(rewrite.apply(&coded("Cy")), None);
}

#[test]
fn the_roster_copy_and_the_whisper_go_both_ways() {
    let mut names = HideNames::new(on(true, false), 5);
    let swap = names.name(&u("Current Name"), WORLD).unwrap();
    names.alias(&u("Invited Name"), &swap);
    let rewrite = names.rewrite();
    let mut want = vec![0xaa9, LITERAL];
    want.extend(&swap);
    want.extend([TERM_INTERMEDIATE, 0]);
    assert_eq!(rewrite.apply(&coded("Invited Name")), Some(want));
    let mut line = vec![crate::chat::channel::designator::WHISPER];
    line.extend(&swap);
    line.extend(u(",hi"));
    let mut real = vec![crate::chat::channel::designator::WHISPER];
    real.extend(u("Current Name,hi"));
    assert_eq!(whisper_recipient(&names, &line), Some(real));
    assert_eq!(whisper_recipient(&names, &u("#hi")), None);
}

#[test]
fn hideme_and_obfuscate_are_the_commands() {
    assert!(is_command(&u("/hideme")));
    assert!(is_command(&u("/obfuscate now")));
    assert!(!is_command(&u("hideme")));
    assert!(!is_command(&u("/hidemenot")));
}

#[test]
fn the_pool_wraps_when_every_name_is_used() {
    let mut names = HideNames::new(on(true, false), 6);
    let first = names.name(&u("n0"), WORLD).unwrap();
    for i in 1..NAME_POOL.len() {
        names.name(&u(&format!("n{i}")), WORLD).unwrap();
    }
    assert_eq!(names.name(&u("wrapped"), WORLD), Some(first));
}

/// (`GetObfuscatedName` 294–306): with the switch on, a friend's
/// character shows the friend's alias (and unobfuscates back); an alias
/// already handed out keeps its name; the switch off, or the character
/// select before a map loads, gives the alias nothing; an alias equal to
/// the name is no swap. Fails when the switch is not read, or the handed-out
/// alias is renamed again.
#[test]
fn a_friends_character_shows_the_friends_alias() {
    let friends = [
        (u("Bo Example"), u("Bob")),
        (u("Cy Example"), u("Cy Example")),
    ];
    let seen = Seen {
        friends: &friends,
        ..WORLD
    };
    let mut names = HideNames::new(on(true, false), 3);
    assert_eq!(names.name(&u("Bo Example"), seen), Some(u("Bob")));
    assert_eq!(
        names.unobfuscate(&u("Bob")),
        Some(u("Bo Example").as_slice())
    );
    // "Bob" itself is now a handed-out alias: never renamed.
    let mut alias_seen = HideNames::new(on(true, false), 3);
    assert!(alias_seen.name(&u("Bo Example"), seen).is_some());
    assert_eq!(alias_seen.name(&u("Bob"), seen), None);
    // The alias equal to the name: the pool, as any other player.
    assert!(
        names
            .name(&u("Cy Example"), seen)
            .is_some_and(|n| n != u("Cy Example"))
    );
    let off = HidePrefs {
        rename_friends: false,
        ..on(false, false)
    };
    assert_eq!(HideNames::new(off, 3).name(&u("Bo Example"), seen), None);
    let select = Seen {
        in_char_select: true,
        map_loaded: false,
        ..seen
    };
    let mut at_select = HideNames::new(on(false, false), 3);
    assert_ne!(at_select.name(&u("Bo Example"), select), Some(u("Bob")));
}

/// Catches the own name not given to the player with `rename_self`, given
/// without it, given to another player, or not given to every character select
/// name before a map loads.
#[test]
fn the_own_name_goes_to_the_player_with_rename_self() {
    let own = [u("Bo Example")];
    let seen = Seen { own: &own, ..WORLD };
    let mut names = HideNames::new(on(true, true), 1).with_own_name("Zed Sample");
    assert_eq!(names.name(&u("Bo Example"), seen), Some(u("Zed Sample")));
    let other = names.name(&u("Cy Example"), seen).expect("renamed");
    assert!(NAME_POOL.iter().any(|p| u(p) == other), "a pool name");
    let mut off = HideNames::new(on(true, false), 1).with_own_name("Zed Sample");
    assert_eq!(off.name(&u("Bo Example"), seen), None);
    let select = Seen {
        in_char_select: true,
        map_loaded: false,
        ..WORLD
    };
    let mut chars = HideNames::new(on(false, true), 1).with_own_name("Zed Sample");
    assert_eq!(chars.name(&u("Cy Example"), select), Some(u("Zed Sample")));
    // Empty: a pool name.
    let mut pool = HideNames::new(on(true, true), 1).with_own_name("");
    let swap = pool.name(&u("Bo Example"), seen).expect("renamed");
    assert!(NAME_POOL.iter().any(|p| u(p) == swap));
}
