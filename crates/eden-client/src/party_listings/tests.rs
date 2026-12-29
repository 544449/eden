use super::*;

/// The player's own listing.
const OWN: u16 = 1;

/// German district 2 of an 8-player European outpost.
const HERE: Here = Here {
    region: EUROPE,
    language: 3,
    district: 2,
    max_party_size: 8,
};

/// The leader of a party of two.
const LEADER: Party = Party {
    leads: true,
    members: 2,
};

/// A listing here: invented leader and text (no player's).
fn listing(id: u16, timestamp: u32) -> Listing {
    let u = |s: &str| s.encode_utf16().collect::<Vec<u16>>();
    Listing {
        id,
        leader: u("Secret Leader"),
        message: u("Secret Text"),
        party_size: 3,
        hero_count: 0,
        search_type: 0,
        hard_mode: false,
        district: 2,
        language: 3,
        professions: [1, 7],
        level: 20,
        timestamp,
    }
}

fn invite(from: u16, to: u16, added: bool) -> SearchUpdate {
    SearchUpdate::Invitation { from, to, added }
}

/// Listings 1 to 5, 1 the player's own: 2 invited the player, 3 was
/// invited, 4 both, 5 neither.
fn invited() -> PartyListings {
    let mut t = PartyListings::default();
    for id in 1..=5 {
        t.apply(&SearchUpdate::Add(listing(id, 10)));
    }
    t.apply(&SearchUpdate::Own { id: OWN });
    for (from, to) in [(2, OWN), (OWN, 3), (OWN, 4), (4, OWN)] {
        t.apply(&invite(from, to, true));
    }
    t
}

fn ids(c: &Category<'_>) -> Vec<u16> {
    c.shown.iter().map(|l| l.id).collect()
}

#[test]
fn invitations_follow_the_own_listing() {
    let mut t = invited();
    let all = |t: &PartyListings| [2, 3, 4, 5].map(|id| t.invitation(id));
    let start = [
        Invitation::Received,
        Invitation::Sent,
        Invitation::Both,
        Invitation::None,
    ];
    assert_eq!(all(&t), start);
    // Between two others, or with an unknown listing: nothing.
    t.apply(&invite(5, 2, true));
    t.apply(&invite(OWN, 9, true));
    t.apply(&SearchUpdate::Add(listing(9, 10)));
    assert_eq!(all(&t), start);
    assert_eq!(t.invitation(9), Invitation::None);
    // One direction removed leaves the other; a replaced listing keeps its
    // invitation, a removed one does not.
    t.apply(&invite(4, OWN, false));
    assert_eq!(t.invitation(4), Invitation::Sent);
    t.apply(&SearchUpdate::Add(listing(3, 11)));
    assert_eq!(t.invitation(3), Invitation::Sent);
    t.apply(&SearchUpdate::Remove { id: 3 });
    t.apply(&SearchUpdate::Add(listing(3, 12)));
    assert_eq!(t.invitation(3), Invitation::None);
    // A new own listing drops them all; 0 is none.
    t.apply(&SearchUpdate::Own { id: 0 });
    assert_eq!(t.own(), None);
    assert_eq!(all(&t), [Invitation::None; 4]);
    t.apply(&invite(OWN, 2, true));
    assert_eq!(t.invitation(2), Invitation::None, "no own listing");
}

#[test]
fn counts_and_modes_change_known_listings_only() {
    let mut t = invited();
    for id in [5, 99] {
        t.apply(&SearchUpdate::Count {
            id,
            party_size: 6,
            hero_count: 2,
        });
        t.apply(&SearchUpdate::Mode {
            id,
            search_type: 3,
            hard_mode: true,
        });
    }
    let l = t.get(5).expect("known");
    assert_eq!((l.party_size, l.hero_count, l.hard_mode), (6, 2, true));
    assert_eq!(t.get(99), None);
    assert_eq!(ids(&t.category(3, HERE, false)), [5], "moved category");
    assert_eq!(t.category(0, HERE, false).total, 4);
}

/// Both, sent, received, the rest; the smaller timestamp first in each.
#[test]
fn rows_are_ordered_by_invitation_then_timestamp() {
    let mut t = invited();
    for id in 6..=9 {
        t.apply(&SearchUpdate::Add(listing(id, 5)));
    }
    for (from, to) in [(6, OWN), (OWN, 7), (OWN, 8), (8, OWN)] {
        t.apply(&invite(from, to, true));
    }
    let rows = t.category(0, HERE, false);
    assert_eq!(ids(&rows), [8, 4, 7, 3, 6, 2, 9, 1, 5]);
}

#[test]
fn another_language_is_hidden_in_europe_only() {
    let mut t = invited();
    for id in [2, 5] {
        let mut l = listing(id, 10);
        l.language = 2;
        t.apply(&SearchUpdate::Add(l));
    }
    let hidden = t.category(0, HERE, false);
    assert_eq!(ids(&hidden), [4, 3, 2, 1], "2 stays: it invited us");
    assert_eq!(hidden.total, 5);
    assert_eq!(t.category(0, HERE, true).shown.len(), 5);
    let america = Here { region: 0, ..HERE };
    assert_eq!(t.category(0, america, false).shown.len(), 5);
}

#[test]
fn the_size_text_follows_the_merged_party() {
    let t = invited();
    let text = |id, heroes, members| {
        let mut l = listing(id, 10);
        l.hero_count = heroes;
        t.size_text(&l, members, HERE)
    };
    let n = StringKey::numbered;
    assert_eq!(text(5, 0, 4), n(0xcc2f, &[3, 8]));
    assert_eq!(text(5, 0, 5), n(0xcc30, &[3, 8]));
    assert_eq!(text(5, 0, 6), n(0xcc31, &[3, 8]));
    assert_eq!(text(5, 2, 4), n(0xe1bc, &[3, 8, 2]));
    assert_eq!(text(5, 2, 5), n(0xe1be, &[3, 8, 2]));
    assert_eq!(text(5, 2, 6), n(0xe1c0, &[3, 8, 2]));
    assert_eq!(text(OWN, 0, 6), n(0xcc2f, &[3, 8]), "the own is plain");
}

#[test]
fn the_district_text_marks_the_players_district() {
    let t = invited();
    let text = |id, language, district, region| {
        let mut l = listing(id, 10);
        (l.language, l.district) = (language, district);
        t.district_text(&l, Here { region, ..HERE })
    };
    let named = |id, name, n| StringKey::nested_numbered(id, &[name], n);
    let n = StringKey::numbered;
    assert_eq!(text(5, 3, 2, EUROPE), named(0xe1a2, 0xe1c7, 2));
    assert_eq!(text(5, 2, 2, EUROPE), named(0xe1a1, 0xe1c6, 2));
    assert_eq!(text(5, 3, 4, EUROPE), named(0xe1a1, 0xe1c7, 4));
    assert_eq!(text(OWN, 3, 2, EUROPE), named(0xe1a1, 0xe1c7, 2));
    assert_eq!(text(5, 3, 2, 0), n(0xcc2e, &[2]));
    assert_eq!(text(5, 3, 4, 0), n(0xcc2d, &[4]));
    assert_eq!(
        [9, 10, 11, 17, 18].map(short_language),
        [0xe1cd, 0xe59e, NO_STRING, 0xe1ce, NO_STRING]
    );
}

#[test]
fn the_players_page_buttons() {
    use ButtonState::{Disabled, Enabled};
    let t = invited();
    let none = Buttons::default();
    let other = Buttons {
        whisper: Enabled,
        report: Enabled,
        ..none
    };
    let of = |id, party| t.player_buttons(Some(id), party, HERE);
    assert_eq!(t.player_buttons(None, LEADER, HERE), none);
    assert_eq!(of(99, LEADER), none, "an unknown listing");
    let member = Party {
        leads: false,
        ..LEADER
    };
    let whisper = |whisper| Buttons { whisper, ..none };
    assert_eq!(of(OWN, LEADER), whisper(Disabled));
    assert_eq!(of(OWN, member), whisper(Enabled));
    for id in 2..=5 {
        assert_eq!(of(id, member), other, "only the leader acts");
    }
    // 3 + 5 fills the 8; 3 + 6 is too many.
    for (members, fits) in [(5, Enabled), (6, Disabled)] {
        let party = Party {
            leads: true,
            members,
        };
        let received = Buttons {
            accept: fits,
            reject: Enabled,
            ..other
        };
        let sent = Buttons {
            uninvite: Enabled,
            ..other
        };
        let join = Buttons {
            join: fits,
            ..other
        };
        assert_eq!(of(2, party), received);
        assert_eq!(of(3, party), sent);
        assert_eq!(of(4, party), other, "invited both ways");
        assert_eq!(of(5, party), join);
    }
    let elsewhere = Here {
        district: 7,
        ..HERE
    };
    let far = t.player_buttons(Some(4), LEADER, elsewhere);
    assert_eq!(far.report, Disabled, "another district");
}

/// Each button sends its own message for the selected listing, and only
/// while it can be pressed.
#[test]
fn each_button_sends_its_order() {
    use PlayerPress::{Accept, Join, Reject, Uninvite};
    let t = invited();
    let full = Party {
        members: 6,
        ..LEADER
    };
    let member = Party {
        leads: false,
        ..LEADER
    };
    let text: Vec<u16> = "LF".encode_utf16().collect();
    let press = |t: &PartyListings, press, id, party| t.press(press, id, party, HERE, (4, &text));
    let add = |party| Some(GameOrder::SearchInviteAdd { party });
    let remove = |party| Some(GameOrder::SearchInviteRemove { party });
    for (id, accept, reject, uninvite, join) in [
        (OWN, None, None, None, None),
        (2, add(2), remove(2), None, None),
        (3, None, None, remove(3), None),
        (4, None, None, None, None),
        (5, None, None, None, add(5)),
        (99, None, None, None, None),
    ] {
        let sent = [Accept, Reject, Uninvite, Join].map(|b| press(&t, b, Some(id), LEADER));
        assert_eq!(sent, [accept, reject, uninvite, join], "listing {id}");
        for b in [Accept, Reject, Uninvite, Join] {
            assert_eq!(press(&t, b, Some(id), member), None, "a member, {id}");
            assert_eq!(press(&t, b, None, LEADER), None, "nothing selected");
        }
    }
    assert_eq!(press(&t, Accept, Some(2), full), None, "too many");
    assert_eq!(press(&t, Reject, Some(2), full), remove(2));
    assert_eq!(press(&t, Join, Some(5), full), None, "too many");
    // Without a search of one's own "Join" begins one for the listing.
    let mut idle = t.clone();
    idle.apply(&SearchUpdate::Own { id: 0 });
    let begun = search_begin_for(4, &text, 5);
    assert_eq!(press(&idle, Join, Some(5), LEADER), Some(begun));
    assert!(matches!(begun, GameOrder::SearchBegin { value: 5, .. }));
}

/// A new description begins again, a new purpose alone changes the purpose,
/// neither sends nothing.
#[test]
fn seeking_sends_only_what_changed() {
    let t = invited();
    let own = &t.get(OWN).expect("listed").message;
    assert_eq!(t.begin(0, own, None), None);
    let mode = GameOrder::SearchUpdateMode { mode: 3 };
    assert_eq!(t.begin(3, own, None), Some(mode));
    assert_eq!(t.begin(0, &[], None), Some(search_begin_for(0, &[], 0)));
    let mut idle = t.clone();
    idle.apply(&SearchUpdate::Own { id: 0 });
    assert_eq!(idle.begin(0, own, None), Some(search_begin_for(0, own, 0)));
    let gone = idle.begin(0, own, Some(99));
    assert_eq!(gone, Some(search_begin_for(0, own, 0)), "a gone target");
}

#[test]
fn a_double_click_joins_else_accepts() {
    let t = invited();
    let at = |id| t.player_buttons(Some(id), LEADER, HERE).double_click();
    assert_eq!(at(5), PlayerPress::Join);
    assert_eq!(at(2), PlayerPress::Accept);
}

#[test]
fn only_a_received_invitation_has_a_chat_line() {
    let t = invited();
    let by = |from, to, added| t.invited_by(&invite(from, to, added)).map(|l| l.id);
    assert_eq!(by(2, OWN, true), Some(2));
    assert_eq!(by(OWN, 3, true), None, "sent");
    assert_eq!(by(2, OWN, false), None, "taken back");
    assert_eq!(by(99, OWN, true), None, "unknown");
    assert_eq!(by(2, 5, true), None, "not ours");
}

#[test]
fn the_hero_and_henchman_page_buttons() {
    use ButtonState::{Disabled, Enabled};
    let none = Buttons::default();
    for (inside, add, kick) in [(false, Enabled, Disabled), (true, Disabled, Enabled)] {
        let hero = Buttons {
            add_hero: add,
            kick,
            ..none
        };
        let henchman = Buttons {
            add_henchman: add,
            kick,
            ..none
        };
        assert_eq!(hero_buttons(Some(inside)), hero);
        assert_eq!(henchman_buttons(true, Some(inside)), henchman);
        assert_eq!(henchman_buttons(false, Some(inside)), none);
    }
    assert_eq!(hero_buttons(None), none);
    assert_eq!(henchman_buttons(true, None), none);
}

#[test]
fn debug_hides_the_leader_and_the_text() {
    let t = invited();
    let shown = format!("{t:?} {:?}", t.category(0, HERE, false));
    // As text and as a list of wire units ("S" is 83, "e" 101).
    assert!(!shown.contains("Secret") && !shown.contains("83, 101"));
}

/// The invite row is the leader's while a member and a player fit; a guild
/// hall has no limit. **Fails if** one limit is not read, or a full party may
/// still invite.
#[test]
fn the_leader_invites_while_there_is_room() {
    let most = [8, 4];
    for (leads, hall, party, can) in [
        (true, false, [7, 3], true),
        (true, false, [8, 3], false),
        (true, false, [7, 4], false),
        (true, true, [8, 4], true),
        (false, false, [1, 1], false),
        (false, true, [1, 1], false),
    ] {
        assert_eq!(super::can_invite(leads, hall, party, most), can);
    }
}
