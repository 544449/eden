use super::{AtoC, NET_SUCCESS, opcode};
use crate::msg::error::AtoCError;
use eden_core::Cursor;

/// Builder for a wire message: opcode word then raw field bytes.
fn msg(opcode: u16, body: &[u8]) -> Vec<u8> {
    let mut out = opcode.to_le_bytes().to_vec();
    out.extend_from_slice(body);
    out
}

fn wstr(s: &str) -> Vec<u8> {
    let units: Vec<u16> = s.encode_utf16().collect();
    let mut out = u16::try_from(units.len()).unwrap().to_le_bytes().to_vec();
    for u in units {
        out.extend_from_slice(&u.to_le_bytes());
    }
    out
}

fn arr(bytes: &[u8]) -> Vec<u8> {
    let mut out = u16::try_from(bytes.len()).unwrap().to_le_bytes().to_vec();
    out.extend_from_slice(bytes);
    out
}

fn net_address(port: u16, quad: [u8; 4]) -> Vec<u8> {
    let mut out = 2u16.to_le_bytes().to_vec();
    out.extend_from_slice(&port.to_be_bytes());
    out.extend_from_slice(&quad);
    out.extend_from_slice(&[0u8; 16]);
    out
}

fn decode_all(bytes: &[u8]) -> Result<(AtoC<'_>, usize), AtoCError> {
    let mut cur = Cursor::new(bytes);
    let m = AtoC::decode(&mut cur)?;
    Ok((m, cur.position()))
}

#[test]
fn an_unregistered_opcode_is_its_own_error() {
    // 5 has a descriptor that is never registered; 40 is past the table.
    // 0x8003 is 3 with the provenance bit: the client never expects a masked
    // opcode inbound, and masking it here would silently accept traffic the
    // client tears down on.
    for op in [5u16, 15, 25, 30, 31, 34, 36, 37, 40, 1000, 0x8003] {
        assert_eq!(
            decode_all(&msg(op, &[0u8; 64])).unwrap_err(),
            AtoCError::UnregisteredOpcode { opcode: op }
        );
    }
}

#[test]
fn opcode_3_decodes_and_is_twelve_bytes_unpacked_ten_on_the_wire() {
    let mut body = 7u32.to_le_bytes().to_vec();
    body.extend_from_slice(&NET_SUCCESS.to_le_bytes());
    let bytes = msg(opcode::ERROR_RESPONSE, &body);
    assert_eq!(bytes.len(), 10, "wire min/max from the table is 10");

    let (m, used) = decode_all(&bytes).unwrap();
    assert_eq!(used, 10);
    match m {
        AtoC::ErrorResponse(e) => {
            assert_eq!(e.trans, 7);
            assert_eq!(e.error, NET_SUCCESS);
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn opcode_7_matches_the_record_shape() {
    // A summary of 62 synthetic bytes.
    let mut body = 6u32.to_le_bytes().to_vec();
    body.extend_from_slice(&[0x5a; 16]);
    body.extend_from_slice(&NET_SUCCESS.to_le_bytes());
    body.extend_from_slice(&wstr("Synthetic Alpha"));
    body.extend_from_slice(&arr(&[0xab; 62]));
    let bytes = msg(opcode::CHARACTER_LIST_DATA, &body);

    let (m, used) = decode_all(&bytes).unwrap();
    assert_eq!(used, bytes.len());
    match m {
        AtoC::CharacterListData(c) => {
            assert_eq!(c.trans, 6);
            assert_eq!(c.character_guid.as_bytes(), &[0x5a; 16]);
            assert_eq!(c.error, NET_SUCCESS);
            // A decode that eats the first
            // UTF-16 unit as a length prefix and reports "ynthetic Alpha".
            assert_eq!(c.name, "Synthetic Alpha");
            assert_eq!(c.summary.len(), 62);
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn opcode_7_wire_minimum_and_maximum_are_thirty_and_one_hundred_and_thirty_two() {
    let mut min = 0u32.to_le_bytes().to_vec();
    min.extend_from_slice(&[0; 16]);
    min.extend_from_slice(&0u32.to_le_bytes());
    min.extend_from_slice(&wstr(""));
    min.extend_from_slice(&arr(&[]));
    assert_eq!(msg(opcode::CHARACTER_LIST_DATA, &min).len(), 30);

    let mut max = 0u32.to_le_bytes().to_vec();
    max.extend_from_slice(&[0; 16]);
    max.extend_from_slice(&0u32.to_le_bytes());
    max.extend_from_slice(&wstr(&"a".repeat(19)));
    max.extend_from_slice(&arr(&[0; 64]));
    let bytes = msg(opcode::CHARACTER_LIST_DATA, &max);
    assert_eq!(bytes.len(), 132);
    assert!(
        decode_all(&bytes).is_ok(),
        "the declared maximum must decode"
    );
}

/// Opcode 9: transaction 3, a map token, map 449, 203.0.113.7:6112 and a
/// player token.
fn redirect() -> Vec<u8> {
    let mut body = 3u32.to_le_bytes().to_vec();
    body.extend_from_slice(&0x1234_5678u32.to_le_bytes());
    body.extend_from_slice(&449u32.to_le_bytes());
    body.extend_from_slice(&net_address(6112, [203, 0, 113, 7]));
    body.extend_from_slice(&0xdead_beefu32.to_le_bytes());
    msg(opcode::REDIRECT_CLIENT_RESPONSE, &body)
}

#[test]
fn opcode_9_carries_the_handoff_address() {
    let bytes = redirect();
    assert_eq!(bytes.len(), 42, "wire size from the table");

    let (m, used) = decode_all(&bytes).unwrap();
    assert_eq!(used, 42);
    match m {
        AtoC::RedirectClientResponse(r) => {
            assert_eq!(r.trans, 3);
            assert_eq!(r.map_id, 449, "one of the two sample map ids");
            assert_eq!(r.address.family, 2);
            assert_eq!(r.address.port, 6112);
            assert_eq!(
                r.address.socket_addr().unwrap().to_string(),
                "203.0.113.7:6112"
            );
            assert_eq!(r.player_token, 0xdead_beef);
        }
        other => panic!("{other:?}"),
    }
}

/// The handoff's two tokens and the game-server address never
/// reach a rendering, alone or inside `AtoC`; the transaction and the map
/// do.
#[test]
fn opcode_9_renders_no_token_and_no_address() {
    let bytes = redirect();
    let (m, _) = decode_all(&bytes).unwrap();
    let AtoC::RedirectClientResponse(r) = m else {
        panic!("{m:?}");
    };
    for rendered in [format!("{r:?}"), format!("{m:?}"), format!("{r:#?}")] {
        for secret in [
            "305419896", // map_token
            "12345678",
            "3735928559", // player_token
            "deadbeef",
            "203",
            "6112",
            "17ea", // 6112 in hex
        ] {
            assert!(!rendered.to_lowercase().contains(secret), "{rendered}");
        }
        assert!(rendered.contains("449"), "{rendered}");
        assert!(rendered.contains("[redacted]"), "{rendered}");
    }
}

/// Every other `AtoC` that carries a name, free text, or an opaque payload that
/// may be a key, receipt or client heap renders lengths only — as the struct
/// and inside `AtoC`, `{:?}` and `{:#?}`. Sentinel strings, and the byte `0xAB`
/// (`171`, `ab`) for payloads, must never appear.
#[test]
fn every_name_text_and_opaque_payload_renders_as_a_length() {
    use super::{
        AccountAuthData, AccountTimedKeyData, CharacterListData, FriendListData, FriendNotify,
        LocationUpdated, MailData, ShopValidateReceiptResponse, StringResponse,
    };
    use crate::msg::types::Guid;

    let payload = [0xABu8; 7];
    let units = |s: &str| s.encode_utf16().collect::<Vec<u16>>();
    let name = || units("Sentinelname");
    let text = || units("SENTINEL text");
    let cases = [
        AtoC::StringResponse(StringResponse {
            trans: 1,
            text: text(),
        }),
        AtoC::CharacterListData(CharacterListData {
            trans: 1,
            character_guid: Guid::default(),
            error: 0,
            name: "Sentinelname".to_owned(),
            summary: &payload,
        }),
        AtoC::FriendListData(FriendListData {
            trans: 1,
            player_state: 1,
            guid: Guid::default(),
            name: name(),
        }),
        AtoC::FriendNotify(FriendNotify {
            player_status: 1,
            guid: Guid::default(),
            friend_name: name(),
            character_name: name(),
        }),
        AtoC::AccountTimedKeyData(AccountTimedKeyData {
            unnamed_04: 1,
            unnamed_08: 2,
            keys: &payload,
        }),
        AtoC::MessageListData(MailData {
            mail_type: 1,
            unnamed_08: 2,
            guid: Guid::default(),
            name_a: name(),
            name_b: name(),
            text: text(),
        }),
        AtoC::AccountAuthData(AccountAuthData {
            trans: 1,
            data: &payload,
        }),
        AtoC::FriendLocationUpdated(LocationUpdated {
            map_id: 449,
            district: 3,
            territory: 2,
            language: 0,
            name: name(),
        }),
        AtoC::ShopValidateReceiptResponse(ShopValidateReceiptResponse {
            trans: 1,
            data: &payload,
        }),
    ];
    // Every type is checked before failing, so a failing run names them all.
    let mut leaks = Vec::new();
    for m in &cases {
        let inner = match m {
            AtoC::StringResponse(x) => [format!("{x:?}"), format!("{x:#?}")],
            AtoC::CharacterListData(x) => [format!("{x:?}"), format!("{x:#?}")],
            AtoC::FriendListData(x) => [format!("{x:?}"), format!("{x:#?}")],
            AtoC::FriendNotify(x) => [format!("{x:?}"), format!("{x:#?}")],
            AtoC::AccountTimedKeyData(x) => [format!("{x:?}"), format!("{x:#?}")],
            AtoC::MessageListData(x) => [format!("{x:?}"), format!("{x:#?}")],
            AtoC::AccountAuthData(x) => [format!("{x:?}"), format!("{x:#?}")],
            AtoC::FriendLocationUpdated(x) => [format!("{x:?}"), format!("{x:#?}")],
            AtoC::ShopValidateReceiptResponse(x) => [format!("{x:?}"), format!("{x:#?}")],
            other => panic!("{other:?}"),
        };
        let leaked = inner
            .into_iter()
            .chain([format!("{m:?}"), format!("{m:#?}")])
            .any(|rendered| {
                let lower = rendered.to_lowercase();
                ["sentinel", "171", "ab, ", "0xab"]
                    .iter()
                    .any(|needle| lower.contains(needle))
                    || !(rendered.contains("units") || rendered.contains("_len"))
            });
        if leaked {
            leaks.push(format!("{m:?}"));
        }
    }
    assert!(
        leaks.is_empty(),
        "{} leak(s):\n{}",
        leaks.len(),
        leaks.join("\n")
    );
}

/// Chat text and the sender's name never reach a rendering (`{:?}`,
/// `{:#?}`, alone or inside `AtoC`): a whisper is another player's
/// words, and one `{:?}` in a log line would publish them. Lengths and
/// the integer fields survive.
#[test]
fn opcodes_12_and_13_render_no_chat_text_and_no_sender_name() {
    let mut whisper = 7u32.to_le_bytes().to_vec();
    whisper.extend_from_slice(&wstr("Sentinelname"));
    whisper.extend_from_slice(&wstr("SENTINEL whisper body"));
    let mut system = 42u32.to_le_bytes().to_vec();
    system.extend_from_slice(&5u32.to_le_bytes());
    system.extend_from_slice(&wstr("SENTINEL text a"));
    system.extend_from_slice(&wstr("SENTINEL text b"));
    let whisper = msg(opcode::PLAYER_WHISPER, &whisper);
    let system = msg(opcode::SEND_TEXT, &system);
    for bytes in [&whisper, &system] {
        let (m, used) = decode_all(bytes).unwrap();
        assert_eq!(used, bytes.len());
        let rendered = match &m {
            AtoC::PlayerWhisper(w) => [format!("{w:?}"), format!("{w:#?}")],
            AtoC::SendText(s) => [format!("{s:?}"), format!("{s:#?}")],
            other => panic!("{other:?}"),
        };
        for rendered in rendered
            .into_iter()
            .chain([format!("{m:?}"), format!("{m:#?}")])
        {
            assert!(!rendered.contains("SENTINEL"), "{rendered}");
            assert!(!rendered.contains("Sentinel"), "{rendered}");
            assert!(rendered.contains("units"), "{rendered}");
        }
    }
    let (m, _) = decode_all(&system).unwrap();
    let rendered = format!("{m:?}");
    assert!(
        rendered.contains("42") && rendered.contains('5'),
        "{rendered}"
    );
}

/// `AtoC 8`'s game-server address never reaches a rendering,
/// alone or inside `AtoC`; the other three fields do.
#[test]
fn opcode_8_renders_no_address() {
    let mut body = 3u32.to_le_bytes().to_vec();
    body.extend_from_slice(&2u32.to_le_bytes());
    body.extend_from_slice(&net_address(6112, [198, 51, 100, 23]));
    body.extend_from_slice(&41u32.to_le_bytes());
    let bytes = msg(opcode::LOCATION_ERROR, &body);
    let (m, used) = decode_all(&bytes).unwrap();
    assert_eq!(used, bytes.len());
    let AtoC::LocationError(r) = m else {
        panic!("{m:?}");
    };
    for rendered in [format!("{r:?}"), format!("{m:?}"), format!("{r:#?}")] {
        let lower = rendered.to_lowercase();
        for secret in ["198", "51", "100", "6112", "17ea", "c6"] {
            assert!(!lower.contains(secret), "{secret}: {rendered}");
        }
        assert!(
            rendered.contains("41") && rendered.contains("[redacted]"),
            "{rendered}"
        );
    }
}

#[test]
fn opcode_32_reads_three_narrow_fields_and_is_twelve_bytes_at_minimum() {
    // The trap this test exists for: reading five dwords here consumes
    // 8 bytes too many and desynchronises the stream.
    let mut body = 449u32.to_le_bytes().to_vec();
    body.extend_from_slice(&3u16.to_le_bytes()); // district, 2 wire bytes
    body.push(2); // ETerritory, 1 wire byte
    body.push(0); // language id, 1 wire byte
    body.extend_from_slice(&wstr("Synthetic"));
    let bytes = msg(opcode::FRIEND_LOCATION_UPDATED, &body);

    let (m, used) = decode_all(&bytes).unwrap();
    assert_eq!(used, bytes.len());
    match m {
        AtoC::FriendLocationUpdated(l) => {
            assert_eq!(l.map_id, 449);
            assert_eq!(l.district, 3);
            assert_eq!(l.territory, 2);
            assert_eq!(l.language, 0);
            assert_eq!(l.name, "Synthetic".encode_utf16().collect::<Vec<u16>>());
        }
        other => panic!("{other:?}"),
    }

    let mut min = 0u32.to_le_bytes().to_vec();
    min.extend_from_slice(&[0, 0, 0, 0]);
    min.extend_from_slice(&wstr(""));
    assert_eq!(msg(opcode::FRIEND_LOCATION_UPDATED, &min).len(), 12);
}

#[test]
fn opcode_17_decodes_its_feature_array_as_four_byte_entries() {
    // Five features in twenty bytes: the count is in bytes.
    let mut features = Vec::new();
    for i in 1u32..=5 {
        features.extend_from_slice(&i.to_le_bytes());
    }
    let mut body = 1u32.to_le_bytes().to_vec();
    body.extend_from_slice(&2u32.to_le_bytes()); // ETerritory
    body.extend_from_slice(&0u32.to_le_bytes());
    body.extend_from_slice(&0xffu64.to_le_bytes());
    body.extend_from_slice(&0xeeu64.to_le_bytes());
    body.extend_from_slice(&[0x11; 16]);
    body.extend_from_slice(&[0x22; 16]);
    body.extend_from_slice(&8u32.to_le_bytes()); // net billing info
    body.extend_from_slice(&arr(&features));
    body.push(0x1b); // the u8 slot
    body.extend_from_slice(&0u32.to_le_bytes());
    let bytes = msg(opcode::ACCOUNT_INFO, &body);

    let (m, used) = decode_all(&bytes).unwrap();
    assert_eq!(used, bytes.len());
    match m {
        AtoC::AccountInfo(a) => {
            assert_eq!(a.territory, 2);
            assert_eq!(a.billing, 8);
            assert_eq!(a.features.len(), 20, "the count is in BYTES");
            assert_eq!(a.access_features().collect::<Vec<_>>(), vec![1, 2, 3, 4, 5]);
            assert_eq!(a.unnamed_110, 0x1b, "one wire byte, zero-extended");
            assert_eq!(a.account_guid.as_bytes(), &[0x11; 16]);
            assert_eq!(a.character_guid.as_bytes(), &[0x22; 16]);
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn opcode_26_walks_its_repeat_group_and_refuses_a_twelfth_entry() {
    let mut body = 4u32.to_le_bytes().to_vec();
    body.push(3);
    body.extend_from_slice(&[0, 9, 1, 8, 10, 7]);
    let bytes = msg(opcode::REPORT_INSTANCE_COUNT2, &body);
    let (m, used) = decode_all(&bytes).unwrap();
    assert_eq!(used, 2 + 4 + 1 + 6);
    match m {
        AtoC::ReportInstanceCount2(r) => {
            assert_eq!(r.trans, 4);
            assert_eq!(r.outposts.len(), 3);
            assert_eq!(r.outposts[2].index, 10);
            assert_eq!(r.outposts[2].count, 7);
        }
        other => panic!("{other:?}"),
    }

    let mut over = 4u32.to_le_bytes().to_vec();
    over.push(12);
    over.extend_from_slice(&[0u8; 24]);
    assert_eq!(
        decode_all(&msg(opcode::REPORT_INSTANCE_COUNT2, &over)).unwrap_err(),
        AtoCError::RepeatOverMax {
            at: 6,
            count: 12,
            max: 11
        }
    );
}

#[test]
fn a_repeat_count_the_buffer_cannot_back_is_refused_before_the_vec_is_sized() {
    // 11 entries declared, 2 bytes present. `bounded_count` refuses it,
    // so `Vec::with_capacity` is never reached with a hostile number.
    let mut body = 0u32.to_le_bytes().to_vec();
    body.push(11);
    body.extend_from_slice(&[0, 0]);
    let err = decode_all(&msg(opcode::REPORT_INSTANCE_COUNT2, &body)).unwrap_err();
    assert!(matches!(err, AtoCError::Cursor(_)), "{err:?}");
}

#[test]
fn an_array_count_over_its_reserve_is_refused_for_every_array_on_the_channel() {
    // opcode 7's arr(64) claiming 65.
    let mut body = 0u32.to_le_bytes().to_vec();
    body.extend_from_slice(&[0; 16]);
    body.extend_from_slice(&0u32.to_le_bytes());
    body.extend_from_slice(&wstr(""));
    body.extend_from_slice(&65u16.to_le_bytes());
    body.extend_from_slice(&[0u8; 65]);
    assert_eq!(
        decode_all(&msg(opcode::CHARACTER_LIST_DATA, &body)).unwrap_err(),
        AtoCError::CountOverReserve {
            at: 28,
            count: 65,
            reserve: 64
        }
    );

    // opcode 22's arr(2048) claiming 2049.
    let mut body = 0u32.to_le_bytes().to_vec();
    body.extend_from_slice(&2049u16.to_le_bytes());
    body.extend_from_slice(&[0u8; 2049]);
    assert_eq!(
        decode_all(&msg(opcode::ACCOUNT_AUTH_DATA, &body)).unwrap_err(),
        AtoCError::CountOverReserve {
            at: 6,
            count: 2049,
            reserve: 2048
        }
    );
}

#[test]
fn a_name_of_twenty_units_is_refused_and_nineteen_is_accepted() {
    let make = |n: usize| {
        let mut body = 0u32.to_le_bytes().to_vec();
        body.extend_from_slice(&0u32.to_le_bytes());
        body.extend_from_slice(&[0; 16]);
        body.extend_from_slice(&wstr(&"a".repeat(n)));
        msg(opcode::FRIEND_LIST_DATA, &body)
    };
    assert_eq!(
        decode_all(&make(20)).unwrap_err(),
        AtoCError::StringOverBound {
            at: 26,
            units: 20,
            bound: 20
        }
    );
    assert!(decode_all(&make(19)).is_ok());
}

#[test]
fn every_registered_opcode_decodes_a_minimal_message() {
    // The property that makes decoding the stream possible at all: not
    // one of the 32 falls through to UnregisteredOpcode. A message this
    // crate cannot decode is one it cannot skip either -- there is no
    // length prefix -- so a gap here desynchronises the link.
    //
    // 8 KiB of zeros is a valid body for every message on the channel:
    // every string prefix reads 0 units, every array count reads 0 bytes,
    // and every scalar reads 0.
    let zeros = [0u8; 8192];
    let registered = [
        0u16, 1, 2, 3, 4, 6, 7, 8, 9, 10, 11, 12, 13, 14, 16, 17, 18, 19, 20, 21, 22, 23, 24, 26,
        27, 28, 29, 32, 33, 35, 38, 39,
    ];
    assert_eq!(registered.len(), 32);
    for op in registered {
        let bytes = msg(op, &zeros);
        let (m, used) =
            decode_all(&bytes).unwrap_or_else(|e| panic!("opcode {op} failed to decode: {e:?}"));
        assert_eq!(m.opcode(), op, "opcode() must round-trip");
        assert!(used >= 4, "opcode {op} consumed {used} bytes");
    }
}

#[test]
fn a_truncation_anywhere_in_a_message_is_a_cursor_error_and_never_a_panic() {
    // Every prefix of a valid message must fail cleanly, because that is
    // exactly what a partial socket read hands the driver.
    let mut body = 6u32.to_le_bytes().to_vec();
    body.extend_from_slice(&[0x5a; 16]);
    body.extend_from_slice(&0u32.to_le_bytes());
    body.extend_from_slice(&wstr("Synthetic Alpha"));
    body.extend_from_slice(&arr(&[0xab; 62]));
    let full = msg(opcode::CHARACTER_LIST_DATA, &body);

    for n in 0..full.len() {
        let err = decode_all(full.get(..n).unwrap()).unwrap_err();
        assert!(
            matches!(err, AtoCError::Cursor(_)),
            "prefix of {n} bytes gave {err:?}"
        );
    }
    assert!(decode_all(&full).is_ok());
}

mod properties {
    use super::super::AtoC;
    use eden_core::Cursor;

    quickcheck::quickcheck! {
        /// The decoder never panics, whatever the server sends. This is
        /// the property a fuzz target would check; running it as a
        /// quickcheck keeps it on stable and in CI.
        fn qc_decode_never_panics(bytes: Vec<u8>) -> bool {
            let mut cur = Cursor::new(&bytes);
            #[allow(
                clippy::let_underscore_must_use,
                reason = "the property under test is 'does not panic', not the Result"
            )]
            let _ = AtoC::decode(&mut cur);
            true
        }

        /// A decode either consumes bytes or fails: it can never report
        /// success having consumed nothing, which would make a stream
        /// driver loop forever on a message it thinks it handled.
        fn qc_a_successful_decode_always_consumes(bytes: Vec<u8>) -> bool {
            let mut cur = Cursor::new(&bytes);
            match AtoC::decode(&mut cur) {
                Ok(_) => cur.position() >= 4,
                Err(_) => true,
            }
        }

        /// Prefixing any opcode onto arbitrary bytes never produces an
        /// allocation past the channel's ceiling. The bound is the
        /// descriptor's, not the input's.
        fn qc_no_string_exceeds_its_descriptor_bound(op: u16, tail: Vec<u8>) -> bool {
            let mut bytes = op.to_le_bytes().to_vec();
            bytes.extend_from_slice(&tail);
            let mut cur = Cursor::new(&bytes);
            match AtoC::decode(&mut cur) {
                Ok(AtoC::StringResponse(s)) => s.text.len() < 2048,
                Ok(AtoC::SendText(s)) => {
                    s.text_a.len() < 256 && s.text_b.len() < 256
                }
                Ok(AtoC::FriendNotify(f)) => {
                    f.friend_name.len() < 20 && f.character_name.len() < 20
                }
                _ => true,
            }
        }
    }
}
