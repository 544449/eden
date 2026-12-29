//! `CtoA 9`: a played character's summary, over synthesised bytes. Names,
//! `Guid`s and looks invented.

use eden_account::msg::Guid;
use eden_core::Cursor;

use super::play::redirect;
use super::{
    LOGIN_TRANS, Peer, account_info, arr, error_response, keyed, open_all, sends, summary, wstr,
};
use crate::armory::{CostumeSets, EQUIP_SLOTS, EquipSlot};
use crate::instance::ZoneKinds;
use crate::inventory::ItemData;
use crate::qol::beta_modes::BetaModes;
use crate::session::own_summary::OwnCharacter;
use crate::session::{Session, SessionEvent, SessionState};

/// An outpost, an explorable's mission, a guild hall, one whose flag keeps
/// the place, one of kind 0.
const OUTPOST: u32 = 410;
const HALL: u32 = 411;
const KEEPS: u32 = 412;
const KIND_0: u32 = 413;

const COMPOSITE: u32 = 0x4;
const DYED: u32 = 0x2000_0000;

/// Bytes the encoder must carry over: what the client leaves unwritten.
const UNKNOWN: std::ops::Range<usize> = 0x21..0x25;

/// Character `i`'s received record: its own unknown bytes, five pieces.
fn received(i: u8) -> Vec<u8> {
    let mut bytes = summary(
        [400, 401][usize::from(i)],
        [10, 11][usize::from(i)],
        1,
        false,
    );
    bytes[0x1f] = 0xA0 | i;
    bytes[UNKNOWN].fill(0xB0 | i);
    for (n, piece) in (1..).zip(bytes[0x25..].as_chunks_mut::<5>().0) {
        *piece = [n, 0x10 | i, 0, 0, 0];
    }
    bytes
}

fn zones() -> ZoneKinds {
    let mut kinds = vec![2; 420];
    let mut flags = vec![0; 420];
    kinds[HALL as usize] = 4;
    kinds[KIND_0 as usize] = 0;
    flags[KEEPS as usize] = 0x400;
    ZoneKinds::new(kinds).with_flags(flags)
}

fn piece(file_id: u32, color: u16, material: u8) -> ItemData {
    ItemData {
        file_id,
        color,
        material,
        flags: COMPOSITE | DYED,
        ..ItemData::default()
    }
}

/// Character `i` in the outpost, a level up, in new armor.
fn own(i: u8) -> OwnCharacter {
    let mut slots = [None; EQUIP_SLOTS];
    let base = [0x1000, 0x2000][usize::from(i)];
    slots[EquipSlot::Chest.index()] = Some(piece(base | 2, 0x0102, 7));
    slots[EquipSlot::Legs.index()] = Some(piece(base | 3, 0x0103, 0));
    slots[EquipSlot::Head.index()] = Some(piece(base | 4, 0x0104, 9));
    slots[EquipSlot::Boots.index()] = Some(piece(base | 5, 0x0105, 9));
    slots[EquipSlot::Gloves.index()] = Some(piece(base | 6, 0x0106, 9));
    OwnCharacter {
        mission: OUTPOST,
        map: 0,
        observer: false,
        start_token: Some(0x0D0C_0B0A),
        appearance: 0x0040_0000 | u32::from(i),
        level: [11, 12][usize::from(i)],
        secondary: 5,
        helm_shown: true,
        modes: BetaModes::NONE,
        slots,
        own_hall: None,
    }
}

/// A session at character select with two characters, and its server.
fn pregame() -> (Session, Peer) {
    let (session, mut peer) = keyed();
    let mut session = session.with_zone_kinds(Some(zones()));
    let mut reply = Vec::new();
    for (i, name) in [(0, "Test Alpha"), (1, "Test Beta")] {
        reply.extend(7u16.to_le_bytes());
        reply.extend(LOGIN_TRANS.to_le_bytes());
        reply.extend([0x44; 16]);
        reply.extend(0u32.to_le_bytes());
        reply.extend(wstr(name));
        reply.extend(arr(&received(i)));
    }
    reply.extend(account_info(LOGIN_TRANS, &[1]));
    reply.extend(error_response(LOGIN_TRANS, 0));
    answer(&mut session, &mut peer, reply);
    assert_eq!(session.state(), SessionState::Pregame);
    (session, peer)
}

fn answer(session: &mut Session, peer: &mut Peer, plain: Vec<u8>) -> Vec<u8> {
    let sealed = peer.seal(plain);
    let out = session.handle(SessionEvent::Received(&sealed)).unwrap();
    plain_of(peer, &out)
}

fn plain_of(peer: &mut Peer, out: &[crate::session::Directive]) -> Vec<u8> {
    let sent = sends(out).into_iter();
    sent.flat_map(|bytes| peer.open(bytes.clone())).collect()
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(*bytes[at..].first_chunk().unwrap())
}

/// Plays character `index` as far as its game link; the instance request.
fn play(session: &mut Session, peer: &mut Peer, index: usize) -> Vec<u8> {
    let out = session.play(index).unwrap();
    let select = plain_of(peer, &out);
    let request = answer(session, peer, error_response(u32_at(&select, 2), 0));
    // After `CtoA 14 {1}`: 41 or 37, then its transaction.
    let trans = u32_at(&request, 8);
    let _ = answer(session, peer, redirect(trans, OUTPOST));
    request[6..].to_vec()
}

fn leave(session: &mut Session, peer: &mut Peer) {
    let out = session.leave_game().unwrap();
    open_all(peer, &out);
}

/// What one write sent: its transaction, name and summary.
fn written(session: &mut Session, peer: &mut Peer, own: &OwnCharacter) -> Option<Write> {
    let out = session.write_summary(own, &CostumeSets::client());
    let plain = plain_of(peer, &out);
    if plain.is_empty() {
        return None;
    }
    assert_eq!(&plain[..2], &[9, 0x80], "CtoA 9");
    let mut r = Cursor::new(&plain[2..]);
    let trans = r.u32_le().unwrap();
    let units = r.u16_le().unwrap();
    let name = (0..units).map(|_| u8::try_from(r.u16_le().unwrap()).unwrap());
    let name = name.map(char::from).collect();
    let count = r.u16_le().unwrap();
    let summary = r.take(count.into()).unwrap().to_vec();
    assert!(r.is_empty(), "one message");
    Some(Write {
        trans,
        name,
        summary,
    })
}

#[derive(Debug)]
struct Write {
    trans: u32,
    name: String,
    summary: Vec<u8>,
}

/// Two characters in one session: each write starts from that character's own
/// record, and goes on from its own last one.
///
/// Fails when every write starts from record 0 (Beta gets Alpha's unknown
/// bytes).
#[test]
fn each_character_is_written_from_its_own_record() {
    let (mut session, mut peer) = pregame();
    let mut last = [received(0), received(1)];
    for round in [0u8, 1] {
        for (i, name) in [(0u8, "Test Alpha"), (1, "Test Beta")] {
            let index = usize::from(i);
            let _ = play(&mut session, &mut peer, index);
            let mut own = own(i);
            own.level |= round << 4;
            let write = written(&mut session, &mut peer, &own).expect("a level up");
            assert_eq!(write.name, name);
            assert_eq!(write.summary[0x1f], 0xA0 | i);
            assert_eq!(write.summary[UNKNOWN], last[index][UNKNOWN]);
            assert_eq!(u32::from(write.summary[2]), OUTPOST & 0xFF);
            assert_eq!(u32_at(&write.summary, 4), 0x0D0C_0B0A, "the token");
            assert_eq!(write.summary[8], i, "its own look");
            let _ = answer(&mut session, &mut peer, error_response(write.trans, 0));
            assert!(session.take_summary_written());
            last[index] = write.summary;
            leave(&mut session, &mut peer);
        }
    }
}

/// The pieces in the record's order (head, chest, gloves, legs, boots) with
/// their dye: material 0 without the dye flag, the plain one for a dyed piece
/// without a material; a weapon and an item that is no armor stay out.
#[test]
fn the_armor_goes_out_in_the_records_order_with_its_dye() {
    let (mut session, mut peer) = pregame();
    let _ = play(&mut session, &mut peer, 0);
    let mut own = own(0);
    own.slots[EquipSlot::RightHand.index()] = Some(piece(0x2222, 0, 0));
    let boots = own.slots[EquipSlot::Boots.index()].as_mut().unwrap();
    boots.flags = COMPOSITE;
    own.slots[EquipSlot::Gloves.index()].as_mut().unwrap().flags = DYED;
    let write = written(&mut session, &mut peer, &own).unwrap();
    assert_eq!(write.summary[0x20], 4);
    let expected = [
        [0x04, 0x10, 0x04, 0x01, 9],
        [0x02, 0x10, 0x02, 0x01, 7],
        [0x03, 0x10, 0x03, 0x01, 0x2B],
        [0x05, 0x10, 0x05, 0x01, 0],
    ];
    assert_eq!(write.summary[0x25..], expected.concat());
}

/// A costume body stands for the four body pieces and a hat for the head,
/// with the costume item's dye, also over an empty slot.
///
/// Fails when the override is skipped, or the dye of the piece under it is
/// taken.
#[test]
fn a_costume_and_a_hat_are_what_the_record_holds() {
    let sets = CostumeSets::client();
    let body = (1..0x1_0000).find(|m| sets.body_set(*m).is_some()).unwrap();
    let hat = (1..0x1_0000).find(|m| sets.hat_set(*m).is_some()).unwrap();
    let mut own = own(0);
    own.slots[EquipSlot::Head.index()] = None;
    own.slots[EquipSlot::CostumeBody.index()] = Some(piece(body, 0x0A0B, 3));
    own.slots[EquipSlot::CostumeHead.index()] = Some(piece(hat, 0x0C0D, 0));
    let (mut session, mut peer) = pregame();
    let _ = play(&mut session, &mut peer, 0);
    let write = written(&mut session, &mut peer, &own).unwrap();
    assert_eq!(write.summary[0x20], 5);
    let order = [
        EquipSlot::Head,
        EquipSlot::Chest,
        EquipSlot::Gloves,
        EquipSlot::Legs,
        EquipSlot::Boots,
    ];
    for (got, slot) in write.summary[0x25..].as_chunks::<5>().0.iter().zip(order) {
        // Primary profession 4, as the appearance word has it.
        let id = sets.override_for(slot, 4, body, hat).unwrap();
        assert_eq!(u32::from(u16::from_le_bytes([got[0], got[1]])), id);
        let dye = if slot == EquipSlot::Head {
            [0x0D, 0x0C, 0x2B]
        } else {
            [0x0B, 0x0A, 3]
        };
        assert_eq!(got[2..], dye, "{slot:?}");
    }
}

/// The place stays where the character does not come back to: an explorable
/// area, a zone of kind 0, one with the flag. The rest is written.
///
/// Dropping one of the three conditions fails its case.
#[test]
fn only_a_place_to_come_back_to_is_written() {
    for (mission, map) in [(OUTPOST, 1), (KIND_0, 0), (KEEPS, 0)] {
        let (mut session, mut peer) = pregame();
        let _ = play(&mut session, &mut peer, 0);
        let own = OwnCharacter {
            mission,
            map,
            ..own(0)
        };
        let write = written(&mut session, &mut peer, &own).unwrap();
        assert_eq!(write.summary[2..8], received(0)[2..8], "{mission} {map}");
        assert_eq!(write.summary[8..12], own.appearance.to_le_bytes());
    }
}

/// Left in the own guild's hall, the next Play goes to that hall
/// (`CtoA 37`); left in a town after it, to the town (`CtoA 41`).
#[test]
fn the_next_play_goes_where_the_record_says() {
    let (mut session, mut peer) = pregame();
    let guild = Guid::new([0x5A; 16]);
    let request = play(&mut session, &mut peer, 0);
    assert_eq!((request[0], u32_at(&request, 10)), (41, 400));
    let hall = OwnCharacter {
        mission: HALL,
        own_hall: Some(guild),
        ..own(0)
    };
    let write = written(&mut session, &mut peer, &hall).unwrap();
    assert_eq!(write.summary[12..28], [0x5A; 16]);
    let _ = answer(&mut session, &mut peer, error_response(write.trans, 0));
    leave(&mut session, &mut peer);

    let request = play(&mut session, &mut peer, 0);
    assert_eq!(request[0], 37, "the hall");
    // A town with the hall still named: the kind decides.
    let town = OwnCharacter {
        own_hall: Some(guild),
        ..own(0)
    };
    let write = written(&mut session, &mut peer, &town).unwrap();
    assert_eq!(write.summary[12..28], [0; 16], "no hall");
    let _ = answer(&mut session, &mut peer, error_response(write.trans, 0));
    leave(&mut session, &mut peer);
    let request = play(&mut session, &mut peer, 0);
    assert_eq!((request[0], u32_at(&request, 10)), (41, OUTPOST));
}

/// The card follows the server's yes, not the write.
#[test]
fn the_card_changes_when_the_server_took_the_record() {
    let (mut session, mut peer) = pregame();
    let _ = play(&mut session, &mut peer, 1);
    let level = |s: &Session| {
        let card = &s.pregame().unwrap().characters()[1];
        (card.level, u32::from(card.last_outpost))
    };
    let write = written(&mut session, &mut peer, &own(1)).unwrap();
    assert_eq!(level(&session), (11, 401), "not yet");
    assert!(!session.take_summary_written());
    let _ = answer(&mut session, &mut peer, error_response(write.trans, 0));
    assert_eq!(level(&session), (12, OUTPOST));
    assert!(session.take_summary_written());
    assert!(!session.take_summary_written(), "once");
}

/// The same state again sends nothing, before the answer and after it.
#[test]
fn an_unchanged_character_is_not_written_twice() {
    let (mut session, mut peer) = pregame();
    let _ = play(&mut session, &mut peer, 0);
    let write = written(&mut session, &mut peer, &own(0)).unwrap();
    assert!(written(&mut session, &mut peer, &own(0)).is_none());
    let _ = answer(&mut session, &mut peer, error_response(write.trans, 0));
    assert!(written(&mut session, &mut peer, &own(0)).is_none());
}

/// A refused record changes nothing and is not sent again; a changed one is.
///
/// Fails when the refused record is forgotten.
#[test]
fn a_refused_record_waits_for_a_change() {
    let (mut session, mut peer) = pregame();
    let _ = play(&mut session, &mut peer, 0);
    let write = written(&mut session, &mut peer, &own(0)).unwrap();
    let _ = answer(&mut session, &mut peer, error_response(write.trans, 5));
    assert!(!session.take_summary_written());
    let card = &session.pregame().unwrap().characters()[0];
    assert_eq!((card.level, card.last_outpost), (10, 400), "the old card");
    assert!(written(&mut session, &mut peer, &own(0)).is_none());
    let next = OwnCharacter {
        level: 12,
        ..own(0)
    };
    assert!(written(&mut session, &mut peer, &next).is_some());
}

/// Nothing goes out for a state that is not this character's whole one: only
/// watching, a level or profession that is not its own, no armor at all, a
/// piece no record can hold, a mission past the zone table, no zone table.
#[test]
fn a_doubtful_state_is_never_written() {
    type Change = fn(&mut OwnCharacter);
    let cases: [(&str, Change); 6] = [
        ("observer", |o| o.observer = true),
        ("level", |o| o.level = 9),
        ("profession", |o| o.appearance = 0x0050_0000),
        ("no armor", |o| o.slots = [None; EQUIP_SLOTS]),
        ("wide id", |o| {
            o.slots[EquipSlot::Chest.index()] = Some(piece(0x1_0000, 0, 0));
        }),
        ("mission", |o| o.mission = 420),
    ];
    let (mut session, mut peer) = pregame();
    let _ = play(&mut session, &mut peer, 0);
    for (what, change) in cases {
        let mut own = own(0);
        change(&mut own);
        assert!(written(&mut session, &mut peer, &own).is_none(), "{what}");
    }
    assert!(written(&mut session, &mut peer, &own(0)).is_some());

    let (session, mut peer) = pregame();
    let mut session = session.with_zone_kinds(None);
    let _ = play(&mut session, &mut peer, 0);
    assert!(written(&mut session, &mut peer, &own(0)).is_none(), "zones");
}

/// A delete moves the records with the cards: Beta, now first, is still
/// written from its own.
///
/// Fails when a delete leaves the records alone.
#[test]
fn a_delete_moves_the_records_too() {
    let (mut session, mut peer) = pregame();
    let out = session.delete_character(0).unwrap();
    let sent = plain_of(&mut peer, &out);
    let _ = answer(&mut session, &mut peer, error_response(u32_at(&sent, 2), 0));
    let _ = play(&mut session, &mut peer, 0);
    let write = written(&mut session, &mut peer, &own(1)).unwrap();
    assert_eq!(write.name, "Test Beta");
    assert_eq!(write.summary[0x1f], 0xA1);
}

/// Neither the state nor the record shows in a debug print.
#[test]
fn nothing_of_a_character_is_printed() {
    assert_eq!(format!("{:?}", own(0)), "OwnCharacter([redacted])");
}
