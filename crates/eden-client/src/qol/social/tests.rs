use std::time::{Duration, Instant};

use super::{
    AwayClock, AwayPrefs, InviteFacts, InvitePrefs, ONLINE_GUARD, StatusMemory, accepts_invitation,
};
use crate::friends::status;

/// An outpost leader, ticked, in a party of `mine` invited by one of
/// `theirs`.
fn ticked(mine: usize, theirs: usize) -> InviteFacts {
    InviteFacts {
        outpost: true,
        leader: true,
        ticked: true,
        mine: Some(mine),
        theirs: Some(theirs),
        ..InviteFacts::default()
    }
}

const ALL_ON: InvitePrefs = InvitePrefs {
    invites: true,
    join_requests: true,
    friends: true,
    guild: true,
    alliance: true,
};

/// `OnPartyInviteReceived` 2203–2209: an invitation from a party at least as
/// big while ticked; a request from a smaller one.
#[test]
fn the_tick_rule_accepts_by_party_size() {
    let invites = InvitePrefs {
        invites: true,
        ..InvitePrefs::default()
    };
    let requests = InvitePrefs {
        join_requests: true,
        ..InvitePrefs::default()
    };
    assert!(accepts_invitation(invites, ticked(2, 2)));
    assert!(accepts_invitation(invites, ticked(1, 4)));
    assert!(!accepts_invitation(invites, ticked(3, 2)));
    assert!(accepts_invitation(requests, ticked(3, 2)));
    assert!(!accepts_invitation(requests, ticked(2, 2)));
    let unticked = InviteFacts {
        ticked: false,
        ..ticked(1, 4)
    };
    assert!(!accepts_invitation(ALL_ON, unticked), "not ticked");
    let unknown = InviteFacts {
        theirs: None,
        ..ticked(1, 4)
    };
    assert!(!accepts_invitation(invites, unknown), "no party record");
}

/// GWToolbox's early return: only an outpost's leader answers.
#[test]
fn only_an_outpost_leader_accepts() {
    let friend = InviteFacts {
        friend: true,
        guildmate: true,
        ally: true,
        ..ticked(1, 4)
    };
    for facts in [
        InviteFacts {
            outpost: false,
            ..friend
        },
        InviteFacts {
            leader: false,
            ..friend
        },
    ] {
        assert!(!accepts_invitation(ALL_ON, facts));
    }
}

/// Eden's extension: a friend's, guildmate's or ally's party is accepted
/// whatever the tick and the sizes, each by its own switch.
#[test]
fn the_players_groups_accept_whatever_the_tick() {
    let base = InviteFacts {
        ticked: false,
        mine: None,
        theirs: None,
        ..ticked(0, 0)
    };
    let cases = [
        (
            InvitePrefs {
                friends: true,
                ..InvitePrefs::default()
            },
            InviteFacts {
                friend: true,
                ..base
            },
        ),
        (
            InvitePrefs {
                guild: true,
                ..InvitePrefs::default()
            },
            InviteFacts {
                guildmate: true,
                ..base
            },
        ),
        (
            InvitePrefs {
                alliance: true,
                ..InvitePrefs::default()
            },
            InviteFacts { ally: true, ..base },
        ),
    ];
    for (prefs, facts) in cases {
        assert!(accepts_invitation(prefs, facts), "{prefs:?}");
        // Another group's switch does not accept this one.
        let other = InvitePrefs {
            invites: true,
            join_requests: true,
            ..InvitePrefs::default()
        };
        assert!(!accepts_invitation(other, facts), "{prefs:?}");
    }
}

/// Every switch off (the defaults): nothing is accepted, whatever the facts.
#[test]
fn nothing_is_accepted_while_every_switch_is_off() {
    let off = InvitePrefs::default();
    assert!(!off.any());
    let everything = InviteFacts {
        friend: true,
        guildmate: true,
        ally: true,
        ..ticked(1, 4)
    };
    for facts in [everything, ticked(4, 1), ticked(2, 2)] {
        assert!(!accepts_invitation(off, facts));
    }
}

fn on() -> AwayPrefs {
    AwayPrefs {
        away: true,
        delay_minutes: 10,
        online: true,
    }
}

/// `Update` 2094: Away once the delay passed with no input, only from
/// Online; the timer restarts after a set.
#[test]
fn away_follows_the_idle_delay_from_online_only() {
    let t0 = Instant::now();
    let mut clock = AwayClock::new(t0);
    let ten = Duration::from_secs(600);
    assert_eq!(clock.tick(on(), t0 + ten, status::ONLINE), None, "not past");
    let late = t0 + ten + Duration::from_secs(1);
    for mine in [status::AWAY, status::DND, status::OFFLINE] {
        assert_eq!(clock.tick(on(), late, mine), None, "status {mine}");
    }
    assert_eq!(clock.tick(on(), late, status::ONLINE), Some(status::AWAY));
    assert_eq!(
        clock.tick(on(), late + Duration::from_secs(1), status::ONLINE),
        None,
        "restarted"
    );
    // An input restarts the idle time.
    let mut clock = AwayClock::new(t0);
    clock.input(on(), t0 + ten, status::ONLINE);
    assert_eq!(clock.tick(on(), late, status::ONLINE), None);
}

/// `WndProc` 2135–2141: an input sets Online from Away, at most once per
/// [`ONLINE_GUARD`].
#[test]
fn an_input_sets_online_from_away_with_the_guard() {
    let t0 = Instant::now();
    let mut clock = AwayClock::new(t0);
    assert_eq!(clock.input(on(), t0 + ONLINE_GUARD, status::AWAY), None);
    let t1 = t0 + ONLINE_GUARD + Duration::from_millis(1);
    for mine in [status::ONLINE, status::DND, status::OFFLINE] {
        assert_eq!(clock.input(on(), t1, mine), None, "status {mine}");
    }
    assert_eq!(clock.input(on(), t1, status::AWAY), Some(status::ONLINE));
    assert_eq!(
        clock.input(on(), t1 + Duration::from_secs(1), status::AWAY),
        None,
        "guarded"
    );
}

/// Both switches off (the defaults): no status is ever decided.
#[test]
fn nothing_is_set_while_the_switches_are_off() {
    let off = AwayPrefs::default();
    assert_eq!(off.delay_minutes, 10);
    let t0 = Instant::now();
    let mut clock = AwayClock::new(t0);
    let late = t0 + Duration::from_hours(24);
    for mine in [status::ONLINE, status::AWAY] {
        assert_eq!(clock.tick(off, late, mine), None);
        assert_eq!(clock.input(off, late, mine), None);
    }
}

/// `kMapLoaded` records; character select pre-selects it while remembering.
#[test]
fn the_status_at_the_last_map_load_is_remembered_while_on() {
    let mut memory = StatusMemory::default();
    assert_eq!(memory.preselect(true), None);
    memory.map_loaded(status::AWAY);
    memory.map_loaded(status::DND);
    assert_eq!(memory.preselect(true), Some(status::DND));
    assert_eq!(memory.preselect(false), None);
    memory.map_loaded(status::UNKNOWN);
    assert_eq!(memory.preselect(true), Some(status::DND), "out of range");
}
