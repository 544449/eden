use super::{
    HENCHMAN_NAME_UNITS, HenchmanName, InvitationEvent as E, MemberEvent, PartyMessage as P,
};
use crate::game::decode::{Field, Message, decode};
use crate::game::error::GameDecodeError;
use crate::game::table::RECV_TABLE;
use crate::game::typed::tests::{MARK, typed};
use crate::game::typed::{GameMessage, TypedError};
use eden_core::Cursor;

/// A henchman name of `len` units, the first the redaction marker.
fn henchman(len: u8) -> HenchmanName {
    let mut units = [0u16; HENCHMAN_NAME_UNITS];
    for (i, unit) in units.iter_mut().take(usize::from(len)).enumerate() {
        *unit = if i == 0 {
            MARK
        } else {
            0x600 | u16::try_from(i).expect("small")
        };
    }
    HenchmanName { units, len }
}

/// One sample per party opcode (`446`–`459`, `464`–`467`), fields distinct.
/// `447`'s name is 19 units, one below the `wstr[20]` bound.
pub(in crate::game::typed) fn samples() -> Vec<GameMessage> {
    let invitation = |party, event| P::Invitation { party, event };
    [
        P::HardMode { on: 1 },
        P::HenchmanAdd {
            party: 0x0601,
            agent: 0x0602,
            name: henchman(19),
            profession: 6,
            level: 20,
        },
        P::HenchmanRemove {
            party: 0x0603,
            agent: 0x0604,
        },
        P::HenchmanRemoveAll { party: 0x0605 },
        P::HeroAdd {
            party: 0x0606,
            owner: 0x0607,
            agent: 0x0608,
            hero: 25,
            level: 15,
        },
        P::HeroRemove {
            party: 0x0609,
            owner: 0x060a,
            agent: 0x060b,
        },
        invitation(0x060c, E::Sent),
        invitation(0x060d, E::Received),
        invitation(0x060e, E::CancelSent),
        invitation(0x060f, E::CancelReceived),
        invitation(0x0610, E::DeclineSent),
        invitation(0x0611, E::DeclineReceived),
        P::Leadership { leader: 1 },
        P::MemberAdd {
            party: 0x0612,
            player: 0x0613,
            flags: 3,
        },
        P::MemberRemove {
            party: 0x0614,
            player: 0x0615,
        },
        P::MemberSignal {
            party: 0x0616,
            player: 0x0617,
            signalled: 1,
        },
        P::MembershipBegin { party: 0x0618 },
        P::MembershipEnd { party: 0x0619 },
        P::MemberState {
            party: 0x061a,
            player: 0x061b,
            event: MemberEvent::ConnectSoft,
        },
        P::MemberState {
            party: 0x061c,
            player: 0x061d,
            event: MemberEvent::DisconnectSoft,
        },
        P::MemberState {
            party: 0x061e,
            player: 0x061f,
            event: MemberEvent::EnterWorld,
        },
        P::MemberState {
            party: 0x0620,
            player: 0x0621,
            event: MemberEvent::LeaveWorld,
        },
    ]
    .into_iter()
    .map(GameMessage::Party)
    .collect()
}

/// `447`'s name (`wstr[20]` into `Henchman.name`, `wchar_t[20]`): 19 units,
/// the most below the bound, round-trip through `units_fixed` and `Debug`
/// prints the count only. 20 units are refused by the encoder and by the
/// decoder (`units < param`); a hand-built
/// 21-unit field is a `TypedError`, not a write past the array.
#[test]
fn a_henchman_name_is_bounded_and_prints_its_length_only() {
    let add = |name| {
        GameMessage::Party(P::HenchmanAdd {
            party: 0x0601,
            agent: 0x0602,
            name,
            profession: 6,
            level: 20,
        })
    };
    let message = add(henchman(19));
    let wire = message.to_wire().expect("19 units encode");
    let decoded = typed(&wire);
    assert_eq!(decoded, message);
    let text = format!("{decoded:?} {decoded:#?}");
    assert!(
        text.contains("HenchmanName([19 units])") && !text.contains("31354"),
        "{text}"
    );

    let full = HenchmanName {
        units: [MARK; HENCHMAN_NAME_UNITS],
        len: 20,
    };
    assert!(add(full).to_wire().is_err(), "20 units do not encode");
    // The 19-unit wire with its count (after the two u16s) raised to 20 and
    // one more unit behind the name.
    let mut over = wire.clone();
    over[6..8].copy_from_slice(&20u16.to_le_bytes());
    over.splice(46..46, MARK.to_le_bytes());
    assert!(matches!(
        decode(&mut Cursor::new(&over)),
        Err(GameDecodeError::StringOverBound {
            units: 20,
            bound: 20,
            ..
        })
    ));

    let units = [0x41u8, 0].repeat(21);
    let message = Message {
        format: &RECV_TABLE[447],
        fields: vec![
            Field::Int(1),
            Field::Int(2),
            Field::Text(&units),
            Field::Int(3),
            Field::Int(4),
        ],
        wire_len: 0,
    };
    assert_eq!(
        GameMessage::from_message(&message),
        Err(TypedError { opcode: 447 })
    );
}
