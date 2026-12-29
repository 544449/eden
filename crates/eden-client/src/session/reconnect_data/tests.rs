//! The reconnect record's layout and the read's refusals
//! (malformed input included).

use std::net::Ipv4Addr;

use eden_account::msg::atoc::RedirectClientResponse;
use eden_account::msg::{Guid, NetAddress};

use super::{RECORD_LEN, ReconnectData, ReconnectDataError};

const BUILD: u32 = 0x98ff;
const NOW: u32 = 13_000_000;

fn data() -> ReconnectData {
    ReconnectData {
        redirect: RedirectClientResponse {
            trans: 0,
            map_token: 0x1122_3344,
            map_id: 449,
            address: NetAddress {
                family: NetAddress::AF_INET,
                port: 9112,
                addr: Ipv4Addr::new(192, 0, 2, 7),
            },
            player_token: 0x5566_7788,
        },
        mission_map: 3,
        unknown1: 0,
        character: Guid::new([0xab; Guid::LEN]),
        written: NOW - 2,
    }
}

#[test]
fn a_record_round_trips_in_the_clients_layout() {
    let bytes = data().encode(BUILD);
    assert_eq!(bytes.len(), RECORD_LEN);
    assert_eq!(bytes[0], 1, "version");
    assert_eq!(bytes[1..5], BUILD.to_le_bytes());
    assert_eq!(bytes[9..13], 449_u32.to_le_bytes(), "EMission at +9");
    assert_eq!(
        bytes[0x13..0x15],
        9112_u16.to_be_bytes(),
        "the port in network order"
    );
    assert_eq!(bytes[0x15..0x19], [192, 0, 2, 7]);
    assert_eq!(bytes[0x31..0x41], [0xab; 16], "the Guid at +0x31");
    assert_eq!(
        bytes[0x45..0x49],
        super::crc32(&bytes[..0x45]).to_le_bytes(),
        "the CRC over the first 0x45 bytes"
    );
    assert_eq!(ReconnectData::decode(&bytes, BUILD, NOW), Ok(data()));
    assert_eq!(
        ReconnectData::decode_for(&bytes, BUILD, NOW, Guid::new([0xab; Guid::LEN])),
        Ok(data())
    );
}

#[test]
fn malformed_records_are_refused() {
    let good = data().encode(BUILD);
    assert_eq!(
        ReconnectData::decode(&good[..RECORD_LEN - 1], BUILD, NOW),
        Err(ReconnectDataError::Length(RECORD_LEN - 1)),
        "truncated"
    );
    let mut long = good.to_vec();
    long.push(0);
    assert_eq!(
        ReconnectData::decode(&long, BUILD, NOW),
        Err(ReconnectDataError::Length(RECORD_LEN + 1)),
        "trailing byte"
    );
    assert_eq!(
        ReconnectData::decode(&[], BUILD, NOW),
        Err(ReconnectDataError::Length(0))
    );
    let mut version = good;
    version[0] = 2;
    assert_eq!(
        ReconnectData::decode(&version, BUILD, NOW),
        Err(ReconnectDataError::Version(2))
    );
    assert_eq!(
        ReconnectData::decode(&good, BUILD + 1, NOW),
        Err(ReconnectDataError::Build)
    );
    let mut flipped = good;
    flipped[0x20] ^= 1;
    assert_eq!(
        ReconnectData::decode(&flipped, BUILD, NOW),
        Err(ReconnectDataError::Checksum)
    );
    assert_eq!(
        ReconnectData::decode(&good, BUILD, NOW + 9),
        Err(ReconnectDataError::Stale),
        "11 minutes old"
    );
    assert!(
        ReconnectData::decode(&good, BUILD, NOW + 8).is_ok(),
        "10 minutes old"
    );
    assert_eq!(
        ReconnectData::decode(&good, BUILD, NOW - 3),
        Err(ReconnectDataError::Stale),
        "written in the future"
    );
    assert_eq!(
        ReconnectData::decode_for(&good, BUILD, NOW, Guid::new([1; Guid::LEN])),
        Err(ReconnectDataError::Character)
    );
}
