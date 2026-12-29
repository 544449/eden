use super::*;

fn ready(faction: u8, points: u32) -> Standing {
    Standing {
        guild: true,
        dominant: NO_DOMINANT,
        alliance: Some((faction, 100)),
        points,
    }
}

/// The transfer check: a guild, no other dominant faction, the alliance's faction
/// this one, and 5000 points (unless only the alliance is asked). Fails when
/// the points test is dropped.
#[test]
fn a_transfer_needs_the_alliance_and_5000_points() {
    assert!(ready(0, 5000).can_transfer(0, false));
    assert!(!ready(0, 4999).can_transfer(0, false));
    assert!(ready(0, 4999).can_transfer(0, true), "the cost line");
    assert!(!ready(1, 9000).can_transfer(0, false), "the other alliance");
    let other = Standing {
        dominant: 1,
        ..ready(0, 9000)
    };
    assert!(!other.can_transfer(0, false), "the other faction dominant");
    let same = Standing {
        dominant: 0,
        ..ready(0, 9000)
    };
    assert!(same.can_transfer(0, false));
    let lone = Standing {
        guild: false,
        ..ready(0, 9000)
    };
    assert!(!lone.can_transfer(0, false));
}

/// The greeting's order: another dominant faction, no guild, another
/// alliance faction, then the points' three bands. Fails when the 2500 band is
/// dropped.
#[test]
fn the_greeting_follows_the_standing() {
    let [enough, dominant, low, alliance, middle, no_guild] = FACTIONS[1].greet;
    assert_eq!(ready(1, 5000).greeting(1), Some(enough));
    assert_eq!(ready(1, 4999).greeting(1), Some(middle));
    assert_eq!(ready(1, 2500).greeting(1), Some(middle));
    assert_eq!(ready(1, 2499).greeting(1), Some(low));
    assert_eq!(ready(0, 9000).greeting(1), Some(alliance));
    let st = Standing {
        guild: false,
        ..ready(1, 9000)
    };
    assert_eq!(st.greeting(1), Some(no_guild));
    let st = Standing {
        dominant: 0,
        guild: false,
        ..ready(1, 9000)
    };
    assert_eq!(st.greeting(1), Some(dominant), "dominance first");
    assert_eq!(ready(2, 0).greeting(2), None);
}

/// The letter: the button needs the name typed (20 units compared) and no
/// pledge pending; a pledge sends `53 {0, faction, 5000}` once and waits for
/// this service's answer. Fails when the pledge does not set `pending`.
#[test]
fn the_pledge_wants_the_name_and_waits_for_the_answer() {
    let name: Vec<u16> = "Eden Example".encode_utf16().collect();
    let st = ready(0, 5000);
    let mut l = Letter::new(0);
    assert!(l.shown(&st) && !l.pledge_enabled(&st));
    assert_eq!(l.pledge(&st), None, "off");
    l.typed(&"Eden Exampl".encode_utf16().collect::<Vec<_>>(), &name);
    assert!(!l.pledge_enabled(&st));
    l.typed(&name, &name);
    assert!(l.pledge_enabled(&st));
    assert_eq!(
        l.pledge(&st),
        Some(PledgeOrder {
            value: 0,
            faction: 0,
            amount: 5000
        })
    );
    assert!(!l.enabled(&st) && l.pledge(&st).is_none(), "pending");
    assert!(!l.on_answer(8), "another service");
    assert!(l.on_answer(SERVICE));
    assert!(l.pledge_enabled(&st));
    assert!(!ready(0, 10).can_transfer(0, false) && !l.shown(&ready(0, 10)));
}

/// The 20-unit compare: units past the twentieth do not count.
#[test]
fn the_name_compares_twenty_units() {
    let long: Vec<u16> = "ABCDEFGHIJKLMNOPQRSTUVWX".encode_utf16().collect();
    let cut: Vec<u16> = long.iter().copied().take(20).collect();
    assert!(name_matches(&cut, &long));
    assert!(!name_matches(&long[..19], &long));
}

/// GWToolbox's switch: with the button shown and off, the name is taken as
/// typed and the edit hidden; not when the page cannot transfer. Fails when
/// `matched` is not set.
#[test]
fn the_switch_fills_the_name() {
    let mut l = Letter::new(1);
    assert!(!l.skip_name(&ready(1, 10)), "no button");
    assert!(l.skip_name(&ready(1, 5000)));
    assert!(l.skipped && l.pledge_enabled(&ready(1, 5000)));
    assert!(!l.skip_name(&ready(1, 5000)), "already on");
}

/// The dominant faction: equal points → none; a tie
/// otherwise goes Luxon. The alliance's faction: the first ally's faction,
/// the members' (rank > 1) points of it summed; no list → the own guild.
/// Fails when the rank filter is dropped.
#[test]
fn the_dominant_faction_and_the_alliances_points() {
    assert_eq!(dominant(5, 5), NO_DOMINANT);
    assert_eq!(dominant(5, 6), 1);
    assert_eq!(dominant(7, 6), 0);
    let ally = |faction, points, rank| AllyGuild {
        faction,
        points,
        rank,
    };
    let allies = [
        ally(1, 100, 3),
        ally(1, 50, 2),
        ally(0, 70, 2),
        ally(1, 9, 1),
    ];
    assert_eq!(alliance_faction(&allies, Some((0, 1))), Some((1, 150)));
    assert_eq!(alliance_faction(&[], Some((0, 33))), Some((0, 33)));
    assert_eq!(alliance_faction(&[], None), None);
}

/// A player's coded name gives its plain name back.
#[test]
fn a_coded_player_name_gives_its_text() {
    let text: Vec<u16> = "Eden Example".encode_utf16().collect();
    let coded = crate::agent_text::names::player_name(&text).expect("coded");
    assert_eq!(plain_player_name(&coded), Some(text));
    let other = crate::agent_text::names::hero_name(0x8101).expect("coded");
    assert_eq!(plain_player_name(&other), None);
}
