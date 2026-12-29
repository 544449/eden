//! Play over synthesised bytes: `CtoA 10`, then `CtoA 41` for the
//! character's outpost, then `AtoC 9` and the game handoff.
//!
//! A child of the session suite so it shares its keyed peer and fixtures
//! (`login_reply` gives character `i` the outpost `400 + i`, every `AtoC 7`
//! the `Guid` `0x44…`, the login `AtoC 17` account `0x11…`). Names invented.

use eden_account::msg::Guid;
use eden_account::msg::atoc::CharacterListData;

use super::{
    LOGIN_TRANS, Peer, SELECT_TRANS, arr, error_response, keyed, login_reply, open_all, sends,
    summary,
};
use crate::instance::ZoneKinds;
use crate::options::save::PrefBlob;
use crate::options::value;
use crate::options::wire::values;
use crate::session::play::{InstanceAsk, NET_ERROR_ASK_AGAIN, PLAY_MAP_TYPE, Place};
use crate::session::{Directive, Inbound, Session, SessionError, SessionEvent, SessionState};

const REQUEST_TRANS: u32 = SELECT_TRANS + 1;

fn pregame() -> (Session, Peer) {
    let (mut session, mut peer) = keyed();
    let reply = peer.seal(login_reply(&["Test Alpha", "Test Beta"], &[1]));
    let out = session.handle(SessionEvent::Received(&reply)).unwrap();
    open_all(&mut peer, &out);
    assert_eq!(session.state(), SessionState::Pregame);
    (session, peer)
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(*bytes[at..].first_chunk().unwrap())
}

/// The re-select `AtoC 17`: reduced, carrying `character`.
fn reselect_info(trans: u32, character: [u8; 16]) -> Vec<u8> {
    let mut out = 17u16.to_le_bytes().to_vec();
    out.extend_from_slice(&trans.to_le_bytes());
    out.extend_from_slice(&[0; 4 + 4 + 8 + 8]);
    out.extend_from_slice(&[0x11; 16]);
    out.extend_from_slice(&character);
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.push(0);
    out.extend_from_slice(&0u32.to_le_bytes());
    out
}

/// `AtoC 9` to `198.51.100.9:6112` (TEST-NET-2).
pub(super) fn redirect(trans: u32, map_id: u32) -> Vec<u8> {
    let mut out = 9u16.to_le_bytes().to_vec();
    out.extend_from_slice(&trans.to_le_bytes());
    out.extend_from_slice(&0x0102_0304u32.to_le_bytes());
    out.extend_from_slice(&map_id.to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&6112u16.to_be_bytes());
    out.extend_from_slice(&[198, 51, 100, 9]);
    out.extend_from_slice(&[0; 16]);
    out.extend_from_slice(&0x0A0B_0C0Du32.to_le_bytes());
    out
}

/// Zone kinds by mission, `kind` at character 1's outpost (401) and kind 0
/// elsewhere.
fn kinds_with(kind: u32) -> ZoneKinds {
    let mut kinds = vec![0; 402];
    kinds[401] = kind;
    ZoneKinds::new(kinds)
}

/// The request's game type word for a Play into an outpost of `kind`.
fn requested_game_type(kind: u32) -> u32 {
    let (session, mut peer) = pregame();
    let mut session = session.with_zone_kinds(Some(kinds_with(kind)));
    let out = session.play(1).unwrap();
    let _ = peer.open(sends(&out)[0].clone());
    let out = session
        .handle(SessionEvent::Received(
            &peer.seal(error_response(SELECT_TRANS, 0)),
        ))
        .unwrap();
    let flush = peer.open(sends(&out)[0].clone());
    let request = &flush[6..];
    assert_eq!(u32_at(request, 10), 401);
    u32_at(request, 6)
}

/// `CtoA 41`'s second word is the
/// zone's game type, not a constant 0: a Play into kind 10 sends 3, into kind
/// 13 sends 0, into kinds 2 and 14 sends 1.
#[test]
fn the_instance_request_carries_the_zones_game_type() {
    /// `(zone kind, its game type)`.
    const EXPECTED: [(u32, u32); 4] = [(10, 3), (13, 0), (2, 1), (14, 1)];
    for (kind, game_type) in EXPECTED {
        assert_eq!(requested_game_type(kind), game_type, "kind {kind}");
    }
}

/// A card whose map is past the zone kinds is refused before anything is
/// sent (the client requires the map to be inside the table): no select, no
/// `CtoA 41`, the session still at character select. An in-game redirect past
/// them is refused the same way.
#[test]
fn a_map_past_the_zone_table_is_refused_with_nothing_sent() {
    use crate::session::SessionError;
    // Rows up to character 0's outpost (400) only: character 1's 401 is past.
    let short = ZoneKinds::new(vec![0; 401]);
    let (session, _peer) = pregame();
    let mut session = session.with_zone_kinds(Some(short.clone()));
    assert!(matches!(
        session.play(1),
        Err(SessionError::MapPastZoneTable { map_id: 401 })
    ));
    assert_eq!(session.state(), SessionState::Pregame);
    assert!(session.game_handoff().is_none());

    let (session, _peer) = in_game();
    let mut session = session.with_zone_kinds(Some(short));
    assert!(matches!(
        session.redirect_mission(leave_to(401)),
        Err(SessionError::MapPastZoneTable { map_id: 401 })
    ));
    assert_eq!(session.state(), SessionState::PlayInstance);
}

/// `AtoC 22 AccountAuthData {trans, arr(blob)}` carrying an account blob
/// whose only values are the last outpost district's territory (pref 4) and
/// language (pref 3), at their wire serials.
fn district_prefs(territory: u32, language: u32) -> Vec<u8> {
    let mut blob = PrefBlob::invented();
    for (index, v) in [
        (value::DISTRICT_LAST_TERRITORY, territory),
        (value::DISTRICT_LAST_LANGUAGE, language),
    ] {
        let (serial, _) = values()[usize::from(index)];
        blob.values.insert(u32::from(serial), v);
    }
    let mut out = 22u16.to_le_bytes().to_vec();
    out.extend_from_slice(&LOGIN_TRANS.to_le_bytes());
    out.extend_from_slice(&arr(&blob.encode()));
    out
}

/// The request's `{territory, language}` words for a Play of character 1
/// after the login's account blob carried `prefs` (the fixture's home
/// territory is 2).
fn requested_district(prefs: Option<(u32, u32)>) -> (u32, u32) {
    requested_district_with(prefs, None)
}

/// [`requested_district`] with the screens' pick (`Session::set_district_prefs`)
/// set after the login's blob.
fn requested_district_with(prefs: Option<(u32, u32)>, pick: Option<(u32, u32)>) -> (u32, u32) {
    let (mut session, mut peer) = pregame();
    if let Some((territory, language)) = prefs {
        let message = peer.seal(district_prefs(territory, language));
        session.handle(SessionEvent::Received(&message)).unwrap();
    }
    session.set_district_prefs(pick);
    let out = session.play(1).unwrap();
    let _ = peer.open(sends(&out)[0].clone());
    let out = session
        .handle(SessionEvent::Received(
            &peer.seal(error_response(SELECT_TRANS, 0)),
        ))
        .unwrap();
    let flush = peer.open(sends(&out)[0].clone());
    let request = &flush[6..];
    assert_eq!(u32_at(request, 14), 0, "district");
    (u32_at(request, 18), u32_at(request, 22))
}

/// `CtoA 41`'s territory and language are the login completion's
/// (`district::play_district`). With the account's last outpost district Europe
/// / English, a Play from character select sends `{…, 0, 2, 0}`; a last
/// district the home territory may not travel to (5, its own group) sends the
/// current territory and `-1`; no record reads 0 / 0 (assumed: the store starts
/// zeroed).
#[test]
fn the_instance_request_carries_the_preferred_district() {
    assert_eq!(
        requested_district(Some((2, 0))),
        (2, 0),
        "the last district"
    );
    assert_eq!(
        requested_district(Some((2, 9))),
        (2, 9),
        "a European language"
    );
    assert_eq!(
        requested_district(Some((2, 7))),
        (2, 0),
        "7 is no outpost language of Europe: the first one"
    );
    assert_eq!(requested_district(Some((5, 0))), (2, u32::MAX));
    assert_eq!(requested_district(None), (0, 0));
}

/// A district pick after the login (prefs 4/3 set) is what Play's `CtoA 41`
/// carries, not the login blob's copy: the preferred district is read from
/// the prefs at Play. No pick reads the blob's. Fails (`(2, 0)`) when
/// `play_district` reads the blob over the pick.
#[test]
fn a_pick_after_login_is_the_district_play_requests() {
    assert_eq!(
        requested_district_with(Some((2, 0)), Some((2, 9))),
        (2, 9),
        "the pick, not the blob's (2, 0)"
    );
    assert_eq!(
        requested_district_with(None, Some((2, 9))),
        (2, 9),
        "a pick with no blob record"
    );
    assert_eq!(
        requested_district_with(Some((2, 9)), None),
        (2, 9),
        "no pick: the blob's"
    );
}

/// A Play refused in the same read as an earlier message leaves nothing in
/// the plaintext buffer: the flow keeps the session after a refusal, and the
/// next read would decode the read's messages again (the account prefs and
/// the refusal).
#[test]
fn a_refused_play_leaves_no_message_to_apply_again() {
    use crate::session::SessionError;
    let (mut session, mut peer) = pregame();
    let out = session.play(1).unwrap();
    let _ = peer.open(sends(&out)[0].clone());
    let mut read = peer.seal(district_prefs(2, 0));
    read.extend(peer.seal(error_response(SELECT_TRANS, 7)));
    let refused = session.handle(SessionEvent::Received(&read));
    assert!(
        matches!(refused, Err(SessionError::SelectRefused { error: 7 })),
        "{refused:?}"
    );
    assert!(
        session.plain.is_empty(),
        "{} bytes left",
        session.plain.len()
    );
}

/// A plain select (not a Play) still returns to pregame and sends nothing.
#[test]
fn a_plain_select_does_not_request_an_instance() {
    let (mut session, mut peer) = pregame();
    let out = session.select_character(0).unwrap();
    let _ = peer.open(sends(&out)[0].clone());
    let out = session
        .handle(SessionEvent::Received(
            &peer.seal(error_response(SELECT_TRANS, 0)),
        ))
        .unwrap();
    assert!(out.is_empty());
    assert_eq!(session.state(), SessionState::Pregame);
}

fn requested() -> (Session, Peer) {
    let (mut session, mut peer) = pregame();
    let out = session.play(1).unwrap();
    let _ = peer.open(sends(&out)[0].clone());
    let out = session
        .handle(SessionEvent::Received(
            &peer.seal(error_response(SELECT_TRANS, 0)),
        ))
        .unwrap();
    let _ = peer.open(sends(&out)[0].clone());
    (session, peer)
}

/// `AtoC 9` on the request hands over the game server; the handoff then has
/// the login's account `Guid` and the played card's `AtoC 7` `Guid`.
#[test]
fn the_redirect_hands_over_the_game_server_with_both_guids() {
    let (mut session, mut peer) = requested();
    let out = session
        .handle(SessionEvent::Received(
            &peer.seal(redirect(REQUEST_TRANS, 401)),
        ))
        .unwrap();
    assert_eq!(session.state(), SessionState::PlayInstance);
    assert!(matches!(out.as_slice(), [Directive::ConnectGame(r)] if r.map_id == 401));
    let handoff = session.game_handoff().expect("a handoff after AtoC 9");
    assert_eq!(handoff.account_guid, Guid::new([0x11; 16]));
    assert_eq!(handoff.character_guid, Guid::new([0x44; 16]));
    assert_eq!(handoff.redirect.address.port, 6112);
    let debug = format!("{handoff:?}");
    assert!(!debug.contains("198"), "no address in {debug}");
}

/// A redirect on another transaction is counted, not acted on.
#[test]
fn a_redirect_on_another_transaction_is_dropped() {
    let (mut session, mut peer) = requested();
    let dropped = session.dropped_messages();
    let out = session
        .handle(SessionEvent::Received(
            &peer.seal(redirect(REQUEST_TRANS + 5, 401)),
        ))
        .unwrap();
    assert!(out.is_empty());
    assert_eq!(session.state(), SessionState::PlayInstanceRequested);
    assert_eq!(session.dropped_messages(), dropped + 1);
    assert!(session.game_handoff().is_none());
}

/// The re-select `AtoC 17`'s character `Guid` wins over the `AtoC 7` one.
#[test]
fn the_reselect_guid_names_the_played_character() {
    let (mut session, mut peer) = pregame();
    let out = session.play(0).unwrap();
    let _ = peer.open(sends(&out)[0].clone());
    let mut reply = reselect_info(SELECT_TRANS, [0x5A; 16]);
    reply.extend_from_slice(&error_response(SELECT_TRANS, 0));
    let out = session
        .handle(SessionEvent::Received(&peer.seal(reply)))
        .unwrap();
    let _ = peer.open(sends(&out)[0].clone());
    session
        .handle(SessionEvent::Received(
            &peer.seal(redirect(REQUEST_TRANS, 400)),
        ))
        .unwrap();
    let handoff = session.game_handoff().expect("handoff");
    assert_eq!(handoff.character_guid, Guid::new([0x5A; 16]));
}

fn in_game() -> (Session, Peer) {
    let (mut session, mut peer) = requested();
    session
        .handle(SessionEvent::Received(
            &peer.seal(redirect(REQUEST_TRANS, 401)),
        ))
        .unwrap();
    assert_eq!(session.state(), SessionState::PlayInstance);
    (session, peer)
}

/// The observer's leave (the map select while observing).
fn leave_to(mission: u32) -> crate::maps::world_map::district::District {
    crate::maps::world_map::district::District {
        mission,
        territory: crate::maps::world_map::district::TERRITORY_CURRENT,
        language: u32::MAX,
        district: 0,
    }
}

/// An in-game redirect sends `CtoA 41` alone — no `CtoA 14` — with the
/// current territory for `−3`, district 0 and language `−1`; its `AtoC 9`
/// hands the next game server over.
#[test]
fn an_in_game_redirect_sends_the_request_alone_and_hands_over() {
    let (mut session, mut peer) = in_game();
    let out = session.redirect_mission(leave_to(248)).unwrap();
    assert_eq!(session.state(), SessionState::PlayInstanceRequested);
    let request = peer.open(sends(&out)[0].clone());
    assert_eq!(request.len(), 26, "CtoA 41 alone");
    assert_eq!(u16::from_le_bytes([request[0], request[1]]), 0x8029);
    let trans = u32_at(&request, 2);
    assert_eq!(u32_at(&request, 6), PLAY_MAP_TYPE);
    assert_eq!(u32_at(&request, 10), 248);
    assert_eq!(u32_at(&request, 14), 0, "district");
    assert_eq!(u32_at(&request, 18), 0, "the current territory");
    assert_eq!(u32_at(&request, 22), u32::MAX, "language -1");
    // The old link's handoff still answers while the request is out.
    assert_eq!(session.game_handoff().map(|h| h.redirect.map_id), Some(401));
    let out = session
        .handle(SessionEvent::Received(&peer.seal(redirect(trans, 248))))
        .unwrap();
    assert!(matches!(out.as_slice(), [Directive::ConnectGame(r)] if r.map_id == 248));
    assert_eq!(session.state(), SessionState::PlayInstance);
    assert_eq!(session.game_handoff().map(|h| h.redirect.map_id), Some(248));
}

/// Net error 20 on a Play's `CtoA 41`: no refusal yet; `CtoA 41 {trans', 1,
/// 0, 0, current territory, -1}` alone, once. A second 20 on that request
/// (mission 0) ends the Play as any refusal does.
#[test]
fn error_20_asks_once_more_for_mission_0() {
    let (mut session, mut peer) = requested();
    let out = session
        .handle(SessionEvent::Received(
            &peer.seal(error_response(REQUEST_TRANS, NET_ERROR_ASK_AGAIN)),
        ))
        .unwrap();
    assert_eq!(session.state(), SessionState::PlayInstanceRequested);
    let request = peer.open(sends(&out)[0].clone());
    assert_eq!(request.len(), 26, "CtoA 41 alone");
    assert_eq!(u16::from_le_bytes([request[0], request[1]]), 0x8029);
    let trans = u32_at(&request, 2);
    assert_ne!(trans, REQUEST_TRANS);
    assert_eq!(u32_at(&request, 6), 1, "game type");
    assert_eq!(u32_at(&request, 10), 0, "mission");
    assert_eq!(u32_at(&request, 14), 0, "district");
    assert_eq!(u32_at(&request, 18), 0, "the current territory");
    assert_eq!(u32_at(&request, 22), u32::MAX, "language -1");
    let refused = session.handle(SessionEvent::Received(
        &peer.seal(error_response(trans, NET_ERROR_ASK_AGAIN)),
    ));
    assert!(
        matches!(
            refused,
            Err(SessionError::InstanceRefused {
                error: 20,
                ask: InstanceAsk {
                    opcode: 41,
                    map_id: 401,
                    district: 0,
                    asked_again: true
                }
            })
        ),
        "{refused:?}"
    );
    assert_eq!(session.state(), SessionState::Pregame);
}

/// A refused in-game redirect leaves the session on its game link.
#[test]
fn a_refused_in_game_redirect_keeps_the_instance() {
    let (mut session, mut peer) = in_game();
    let out = session.redirect_mission(leave_to(248)).unwrap();
    let trans = u32_at(&peer.open(sends(&out)[0].clone()), 2);
    session
        .handle(SessionEvent::Received(&peer.seal(error_response(trans, 7))))
        .unwrap();
    assert_eq!(session.state(), SessionState::PlayInstance);
    assert_eq!(session.game_handoff().map(|h| h.redirect.map_id), Some(401));
    let told = session.take_redirect_refusal().expect("told");
    assert_eq!((told.0, told.1.opcode, told.1.map_id), (7, 41, 248));
    assert_eq!(session.take_redirect_refusal(), None, "once");
    assert!(session.redirect_mission(leave_to(248)).is_ok(), "again");
}

/// A guild hall by its mission alone is `CtoA 37 {trans, 2, mission, 0,
/// current territory, no guild}`, never a `41`.
///
/// Fails (sends `41`) when the hall's game type is not looked at.
#[test]
fn a_redirect_to_a_halls_mission_sends_37() {
    let (session, mut peer) = in_game();
    let mut session = session.with_zone_kinds(Some(kinds_with(4)));
    let out = session.redirect_mission(leave_to(401)).unwrap();
    let request = peer.open(sends(&out)[0].clone());
    assert_eq!(request.len(), 38);
    assert_eq!(u16::from_le_bytes([request[0], request[1]]), 0x8025);
    assert_eq!(u32_at(&request, 6), 2);
    assert_eq!(u32_at(&request, 10), 401);
    assert_eq!(request[22..], [0; 16]);
}

/// The guild hall while observing: `CtoA 37 {trans, 2, 0, 0, current
/// territory, guild}` alone; its `AtoC 9` hands the hall's game server over.
#[test]
fn an_in_game_guild_hall_redirect_sends_37_alone_and_hands_over() {
    let guild = Guid::new([0x5a; 16]);
    let (mut session, _peer) = requested();
    assert!(
        session.redirect_guild_hall(guild).is_err(),
        "not in the world"
    );
    let (mut session, mut peer) = in_game();
    let out = session.redirect_guild_hall(guild).unwrap();
    assert_eq!(session.state(), SessionState::PlayInstanceRequested);
    let request = peer.open(sends(&out)[0].clone());
    assert_eq!(request.len(), 38, "CtoA 37 alone");
    assert_eq!(u16::from_le_bytes([request[0], request[1]]), 0x8025);
    let trans = u32_at(&request, 2);
    assert_eq!(u32_at(&request, 6), 2, "the guild hall's game type");
    assert_eq!(u32_at(&request, 10), 0, "mission");
    assert_eq!(u32_at(&request, 14), 0, "district");
    assert_eq!(u32_at(&request, 18), 0, "the current territory");
    assert_eq!(&request[22..], guild.as_bytes(), "the guild's Guid");
    let out = session
        .handle(SessionEvent::Received(&peer.seal(redirect(trans, 4))))
        .unwrap();
    assert!(matches!(out.as_slice(), [Directive::ConnectGame(r)] if r.map_id == 4));
    assert_eq!(session.state(), SessionState::PlayInstance);
}

/// A session at character select whose character 1 goes to `place`, and what
/// its Play sends behind the select and `CtoA 14`, with zone kinds `kinds`.
fn request_from(place: Place, kinds: ZoneKinds) -> (Session, Peer, Vec<u8>) {
    let (session, mut peer) = pregame();
    let mut session = session.with_zone_kinds(Some(kinds));
    session.places[1] = place;
    let out = session.play(1).unwrap();
    let _ = peer.open(sends(&out)[0].clone());
    let select = peer.seal(error_response(SELECT_TRANS, 0));
    let out = session.handle(SessionEvent::Received(&select)).unwrap();
    assert_eq!(sends(&out).len(), 1, "one write");
    let flush = peer.open(sends(&out)[0].clone());
    assert_eq!(flush[..6], [0x0E, 0x80, 1, 0, 0, 0], "CtoA 14 leads");
    (session, peer, flush[6..].to_vec())
}

/// A character last in its guild's hall asks for the hall: `CtoA 37 {trans,
/// 2, 0, 0, current territory, guild}`. Its map may be past the zone table;
/// a refusal with error 20 asks once more for mission 0, and the final one
/// names the first request.
///
/// Fails (nothing sent) when `play_as` reads the zone table for a hall too.
#[test]
fn a_play_from_the_guild_hall_sends_37() {
    let guild = Guid::new([0x5a; 16]);
    let short = ZoneKinds::new(vec![0; 10]);
    let (mut session, mut peer, request) = request_from(Place::GuildHall(guild), short);
    assert_eq!(request.len(), 38);
    assert_eq!(u16::from_le_bytes([request[0], request[1]]), 0x8025);
    assert_eq!(u32_at(&request, 2), REQUEST_TRANS);
    let words = [6, 10, 14, 18].map(|at| u32_at(&request, at));
    assert_eq!(words, [2, 0, 0, 2], "the login's territory");
    assert_eq!(&request[22..], guild.as_bytes());

    let refusal = peer.seal(error_response(REQUEST_TRANS, NET_ERROR_ASK_AGAIN));
    let out = session.handle(SessionEvent::Received(&refusal)).unwrap();
    let second = peer.open(sends(&out)[0].clone());
    assert_eq!(u16::from_le_bytes([second[0], second[1]]), 0x8029);
    let refusal = peer.seal(error_response(u32_at(&second, 2), 7));
    let Err(SessionError::InstanceRefused { error: 7, ask }) =
        session.handle(SessionEvent::Received(&refusal))
    else {
        panic!("the second refusal ends the play");
    };
    assert_eq!((ask.opcode, ask.map_id, ask.asked_again), (37, 401, true));
    assert_eq!(session.state(), SessionState::Pregame);
}

/// A summary that did not import, and an outpost of the kind no Play enters,
/// ask for mission 0 in the current territory with language `-1`; the next
/// kind asks for the outpost.
///
/// Fails when either half of `entered` is removed.
#[test]
fn a_play_with_no_place_of_its_own_asks_for_mission_0() {
    let asked = |place, kind| {
        let (_, _, request) = request_from(place, kinds_with(kind));
        assert_eq!(u16::from_le_bytes([request[0], request[1]]), 0x8029);
        [10, 18, 22].map(|at| u32_at(&request, at))
    };
    assert_eq!(asked(Place::Unread, 10), [0, 2, u32::MAX]);
    assert_eq!(asked(Place::Outpost, 0x15), [0, 2, u32::MAX]);
    assert_eq!(asked(Place::Outpost, 0x14)[0], 401);
}

/// The place is read from the summary: a hall by its valid `Guid`, a member
/// of a guild elsewhere has none, and an unreadable one is told apart.
#[test]
fn the_summary_tells_the_place() {
    let place = |summary: &[u8]| {
        let record = CharacterListData {
            trans: LOGIN_TRANS,
            character_guid: Guid::new([0x44; 16]),
            error: 0,
            name: "Test Alpha".to_owned(),
            summary,
        };
        match Session::classify_character(&record).unwrap() {
            Inbound::Character { place, .. } => place,
            _ => panic!("a character"),
        }
    };
    let hall = Place::GuildHall(Guid::new([0x77; 16]));
    assert_eq!(place(&summary(4, 20, 1, true)), hall);
    assert_eq!(place(&summary(55, 20, 1, false)), Place::Outpost);
    assert_eq!(place(&[9, 9, 9]), Place::Unread);
}

/// Off the world there is no game to redirect from; a leave still works
/// while one is pending.
#[test]
fn an_in_game_redirect_needs_the_world() {
    let (mut session, _peer) = requested();
    assert!(session.redirect_mission(leave_to(248)).is_err());
    let (mut session, _peer) = in_game();
    session.redirect_mission(leave_to(248)).unwrap();
    assert!(session.redirect_mission(leave_to(248)).is_err());
    assert!(session.leave_game().is_ok());
    assert_eq!(session.state(), SessionState::Pregame);
}
