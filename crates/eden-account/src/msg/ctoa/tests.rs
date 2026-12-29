use super::{AccessKey, AccessKeyGetType, AccountAddCdKey, AccountCreateByKey};
use super::{
    AccountLoginPortal, CharacterDelete, CharacterSelect, CharacterSetData, CtoA, FriendAdd,
    FriendSetName, FriendUpdate, NAME_BOUND, PORTAL_CLIENT_KIND, RequestGameInstance,
    RequestGuildHall, Unnamed1, Unnamed2, Unnamed8, opcode,
};
use crate::msg::error::CtoAError;
use crate::msg::types::{ComputerName, GameToken, Guid, MachineId, UserId, UserName};

#[test]
fn opcode_41_is_twenty_six_bytes_of_six_dwords() {
    // The one CtoA whose wire size is fully determined and matches the
    // grammar's prediction: 2 + 6*4. Every field is a plain int32, so
    // this is also the message that proves the opcode word is 2 bytes and
    // not 4.
    let bytes = CtoA::RequestGameInstance(RequestGameInstance {
        trans: 7,
        map_type: 1,
        map_id: 449,
        region: 2,
        territory: 0,
        language: 0,
    })
    .to_vec(false)
    .unwrap();

    assert_eq!(bytes.len(), 26);
    assert_eq!(&bytes[..2], &[0x29, 0x00], "opcode 41, two bytes");
    assert_eq!(&bytes[10..14], &449u32.to_le_bytes(), "map_id, third u32");
}

#[test]
fn opcode_37_is_thirty_eight_bytes() {
    let bytes = CtoA::RequestGuildHall(RequestGuildHall {
        trans: 1,
        map_type: 2,
        map_id: 3,
        region: 4,
        territory: 5,
        guid: Guid::new([0x77; 16]),
    })
    .to_vec(false)
    .unwrap();
    assert_eq!(bytes.len(), 38, "2 + 5*4 + 16");
    assert_eq!(&bytes[22..], &[0x77; 16], "the blob(16) is unprefixed");
}

// The heartbeat is not a bare opcode: the client's sender carries a u32
// payload, and a 2-byte ping would only show up as a dropped connection.
#[test]
fn the_three_single_dword_messages_are_six_bytes() {
    for (msg, op) in [
        (
            CtoA::Ping {
                timestamp: 0x1234_5679,
            },
            opcode::PING,
        ),
        (CtoA::Disconnect { unnamed_04: 1 }, opcode::DISCONNECT),
        (
            CtoA::SetPlayerStatus { status: 1 },
            opcode::SET_PLAYER_STATUS,
        ),
        (CtoA::MotdCrc { crc32: 0xdead_beef }, opcode::MOTD_CRC),
        (CtoA::SetLanguage { language: 2 }, opcode::SET_LANGUAGE),
        (
            CtoA::ShopGetPromotionBits { trans: 2 },
            opcode::SHOP_GET_PROMOTION_BITS,
        ),
    ] {
        let bytes = msg.to_vec(false).unwrap();
        assert_eq!(bytes.len(), 6, "opcode {op}");
        assert_eq!(&bytes[..2], &op.to_le_bytes(), "opcode {op}");
    }
    let ping = CtoA::Ping {
        timestamp: 0x0102_0305,
    };
    assert_eq!(
        ping.to_vec(false).unwrap(),
        vec![0x00, 0x00, 0x05, 0x03, 0x02, 0x01]
    );
}

#[test]
fn opcode_10_encodes_the_name_as_a_length_prefixed_utf16_string() {
    let bytes = CtoA::CharacterSelect(CharacterSelect {
        trans: 6,
        name: "Zeta",
    })
    .to_vec(false)
    .unwrap();

    assert_eq!(bytes.len(), 2 + 4 + 2 + 8);
    // Byte pin: CtoA 10 on the wire.
    assert_eq!(&bytes[..2], &[0x0a, 0x00]);
    assert_eq!(&bytes[6..8], &4u16.to_le_bytes(), "unit count, not bytes");
    assert_eq!(
        &bytes[8..],
        &[b'Z', 0, b'e', 0, b't', 0, b'a', 0],
        "UTF-16LE, and no NUL on the wire"
    );
}

#[test]
fn opcode_7_is_twenty_four_bytes_for_an_eight_unit_name() {
    // 2 opcode + 4 trans + 2 units + 8 * 2. The name is a fixture.
    let bytes = CtoA::CharacterDelete(CharacterDelete {
        trans: 3,
        name: "Test Del",
    })
    .to_vec(true)
    .unwrap();

    assert_eq!(bytes.len(), 24);
    assert_eq!(&bytes[..2], &0x8007u16.to_le_bytes());
    assert_eq!(&bytes[2..6], &3u32.to_le_bytes(), "the transaction id");
    assert_eq!(&bytes[6..8], &8u16.to_le_bytes(), "unit count, not bytes");
    assert_eq!(&bytes[8..10], &[b'T', 0], "UTF-16LE, no NUL on the wire");
}

/// No message carrying a character name renders it, alone or
/// inside `CtoA`, in `{:?}` or `{:#?}`; the length and the transaction
/// do render. Nor does `CtoA 9`'s summary, or `CtoA 56`'s tokens.
#[test]
fn no_message_renders_a_character_name_or_a_summary() {
    const NAME: &str = "Zyxqwv Fixturename";
    let user = UserId::new(Guid::new([0x5A; 16]));
    let token = GameToken::new(Guid::new([0xC3; 16]));
    let summary = [0xE7u8; 62];
    let messages = [
        CtoA::CharacterDelete(CharacterDelete {
            trans: 71,
            name: NAME,
        }),
        CtoA::CharacterSelect(CharacterSelect {
            trans: 71,
            name: NAME,
        }),
        CtoA::CharacterSetData(CharacterSetData {
            trans: 71,
            name: NAME,
            summary: &summary,
        }),
        CtoA::Unnamed8(Unnamed8 {
            unnamed_04: 71,
            name: NAME,
        }),
        CtoA::AccountLoginPortal(AccountLoginPortal {
            trans: 71,
            user_id: &user,
            game_token: &token,
            character_name: NAME,
        }),
    ];
    for msg in &messages {
        for rendered in [format!("{msg:?}"), format!("{msg:#?}")] {
            let lower = rendered.to_lowercase();
            for secret in [
                "zyxqwv",
                "fixturename",
                "231",
                "e7",
                "90",
                "5a",
                "195",
                "c3",
            ] {
                assert!(!lower.contains(secret), "{secret}: {rendered}");
            }
            assert!(rendered.contains("71"), "{rendered}");
            assert!(rendered.contains("18 units"), "{rendered}");
        }
    }
}

#[test]
fn opcode_56_lays_out_two_guids_then_two_strings() {
    let user = UserId::new(Guid::new([0x11; 16]));
    let token = GameToken::new(Guid::new([0x22; 16]));
    let bytes = CtoA::AccountLoginPortal(AccountLoginPortal {
        trans: 1,
        user_id: &user,
        game_token: &token,
        character_name: "Zeta",
    })
    .to_vec(false)
    .unwrap();

    // 2 opcode + 4 trans + 16 + 16 + (2 + 8) + (2 + 12)
    assert_eq!(bytes.len(), 62);
    assert_eq!(&bytes[6..22], &[0x11; 16], "userId first");
    assert_eq!(&bytes[22..38], &[0x22; 16], "gameToken second");
    assert_eq!(&bytes[38..40], &4u16.to_le_bytes());

    // Field 5 is a compile-time literal and is not a parameter.
    let tail: Vec<u16> = PORTAL_CLIENT_KIND.encode_utf16().collect();
    assert_eq!(
        &bytes[48..50],
        &u16::try_from(tail.len()).unwrap().to_le_bytes()
    );
    assert_eq!(&bytes[50..52], &[b'P', 0]);
}

#[test]
fn opcode_56_carries_no_credential_bytes_only_derived_tokens() {
    // Everything after the opcode and transaction id is either a portal-issued
    // Guid or a character name. There is nowhere for a password or an e-mail to
    // be.
    let user = UserId::new(Guid::new([0xAA; 16]));
    let token = GameToken::new(Guid::new([0xBB; 16]));
    let msg = CtoA::AccountLoginPortal(AccountLoginPortal {
        trans: 0,
        user_id: &user,
        game_token: &token,
        character_name: "",
    });
    let bytes = msg.to_vec(false).unwrap();
    assert_eq!(bytes.len(), 2 + 4 + 16 + 16 + 2 + 14);

    // And the message's own Debug never renders either token.
    let rendered = format!("{msg:?}");
    assert!(rendered.contains("[redacted user id]"), "{rendered}");
    assert!(rendered.contains("[redacted game token]"), "{rendered}");
    assert!(!rendered.contains("170"), "{rendered}"); // 0xAA
}

#[test]
fn a_name_of_twenty_units_is_refused_on_the_send_side() {
    let name = "a".repeat(20);
    for msg in [
        CtoA::CharacterDelete(CharacterDelete {
            trans: 0,
            name: &name,
        }),
        CtoA::CharacterSelect(CharacterSelect {
            trans: 0,
            name: &name,
        }),
    ] {
        assert_eq!(
            msg.to_vec(false).unwrap_err(),
            CtoAError::StringOverBound {
                units: 20,
                bound: 20
            },
            "{msg:?}"
        );
    }
    // 19 is the longest the client will send.
    assert!(
        CtoA::CharacterSelect(CharacterSelect {
            trans: 0,
            name: &"a".repeat(19),
        })
        .to_vec(false)
        .is_ok()
    );
}

#[test]
fn a_summary_over_sixty_four_bytes_is_refused() {
    let big = [0u8; 65];
    let err = CtoA::CharacterSetData(CharacterSetData {
        trans: 0,
        name: "Synthetic",
        summary: &big,
    })
    .to_vec(false)
    .unwrap_err();
    assert_eq!(
        err,
        CtoAError::ArrayOverReserve {
            len: 65,
            reserve: 64
        }
    );
}

#[test]
fn the_provenance_bit_touches_only_the_opcode_word() {
    let msg = CtoA::CharacterSelect(CharacterSelect {
        trans: 0x0102_0304,
        name: "x",
    });
    let bare = msg.to_vec(false).unwrap();
    let masked = msg.to_vec(true).unwrap();

    assert_eq!(bare.len(), masked.len());
    assert_eq!(&bare[2..], &masked[2..], "only the first word differs");
    // Wire pins: CtoA 10, bare and with the provenance bit.
    assert_eq!(u16::from_le_bytes([bare[0], bare[1]]), 10);
    assert_eq!(u16::from_le_bytes([masked[0], masked[1]]), 0x800a);
}

/// `CtoA 17 {wstr[256]}`: opcode, a unit count, the units; 255 fit, 256
/// do not; `Debug` shows no text. Offline: no link is opened.
#[test]
fn send_text_is_a_counted_wstr_256_and_never_debugs_its_text() {
    let m = CtoA::SendText(super::SendText { text: "!Zq9" });
    assert_eq!(
        m.to_vec(false).unwrap(),
        [
            0x11, 0x00, 0x04, 0x00, 0x21, 0x00, 0x5a, 0x00, 0x71, 0x00, 0x39, 0x00
        ]
    );
    assert_eq!(m.opcode(), opcode::SEND_TEXT);
    assert!(!format!("{m:?}").contains("Zq9"));
    let fits = "a".repeat(255);
    assert!(
        CtoA::SendText(super::SendText { text: &fits })
            .to_vec(false)
            .is_ok()
    );
    let over = "a".repeat(256);
    assert!(
        CtoA::SendText(super::SendText { text: &over })
            .to_vec(false)
            .is_err()
    );
}

/// `CtoA 12 / 26 / 27` in the client's field order (`{0xc, trans, state,
/// &guid}`, `{0x1a, trans, state, char, friend}`, `{0x1b, trans, &guid,
/// name}`); no name or `Guid` in `Debug`. Invented names.
#[test]
fn the_friend_sends_lay_out_field_by_field() {
    let guid = Guid::new([0x6b; 16]);
    let update = CtoA::FriendUpdate(FriendUpdate {
        trans: 9,
        state: 0,
        guid,
    });
    let bytes = update.to_vec(true).unwrap();
    assert_eq!(bytes.len(), 2 + 4 + 4 + 16);
    assert_eq!(&bytes[..2], &0x800cu16.to_le_bytes());
    assert_eq!(&bytes[2..6], &9u32.to_le_bytes());
    assert_eq!(&bytes[6..10], &0u32.to_le_bytes(), "state 0: a remove");
    assert_eq!(&bytes[10..], &[0x6b; 16], "blob(16), unprefixed");

    let add = CtoA::FriendAdd(FriendAdd {
        trans: 10,
        state: 1,
        character_name: "Qx Char",
        friend_name: "Qx Acct",
    });
    let bytes = add.to_vec(false).unwrap();
    assert_eq!(bytes.len(), 2 + 4 + 4 + (2 + 14) + (2 + 14));
    assert_eq!(&bytes[..2], &26u16.to_le_bytes());
    assert_eq!(&bytes[6..10], &1u32.to_le_bytes(), "player state");
    assert_eq!(&bytes[10..12], &7u16.to_le_bytes());
    assert_eq!(&bytes[12..14], &[b'Q', 0], "the character name first");
    assert_eq!(&bytes[26..28], &7u16.to_le_bytes());

    let rename = CtoA::FriendSetName(FriendSetName {
        trans: 11,
        guid,
        name: "Qx",
    });
    let bytes = rename.to_vec(false).unwrap();
    assert_eq!(bytes.len(), 2 + 4 + 16 + 2 + 4);
    assert_eq!(&bytes[..2], &27u16.to_le_bytes());
    assert_eq!(&bytes[6..22], &[0x6b; 16], "the Guid before the name");
    assert_eq!(&bytes[22..24], &2u16.to_le_bytes());

    for msg in [update, add, rename] {
        let rendered = format!("{msg:?}");
        assert!(!rendered.contains("Qx"), "{rendered}");
        assert!(!rendered.contains("107"), "{rendered}"); // 0x6b
    }
    let over = "a".repeat(NAME_BOUND);
    assert!(
        CtoA::FriendSetName(FriendSetName {
            trans: 1,
            guid,
            name: &over,
        })
        .to_vec(false)
        .is_err()
    );
}

#[test]
fn encode_appends_rather_than_replacing() {
    let mut buf = vec![0xff, 0xfe];
    CtoA::Disconnect { unnamed_04: 1 }
        .encode(false, &mut buf)
        .unwrap();
    assert_eq!(buf.len(), 8);
    assert_eq!(&buf[..2], &[0xff, 0xfe]);
}

#[test]
fn opcode_1_is_two_strings_and_nothing_else() {
    // Two wstr[32] and no transaction id.
    let user_name = UserName::new("username".to_owned());
    let computer_name = ComputerName::new("COMPANY-07".to_owned());
    let msg = CtoA::Unnamed1(Unnamed1 {
        user_name: &user_name,
        computer_name: &computer_name,
    });
    let bytes = msg.to_vec(false).unwrap();

    // 2 opcode + (2 + 16) + (2 + 20): "username" is 8 units and
    // "COMPANY-07" 10. No leading u32 anywhere.
    assert_eq!(bytes.len(), 42);
    // Byte pin: CtoA 1 on the wire.
    assert_eq!(&bytes[..2], &[0x01, 0x00]);
    assert_eq!(&bytes[2..4], &8u16.to_le_bytes(), "unit count comes first");
    assert_eq!(&bytes[4..6], &[b'u', 0]);
    assert_eq!(&bytes[18..22], &[b'e', 0, 10, 0], "then the computer name");
    assert_eq!(&bytes[22..24], &[b'C', 0]);

    // Neither name reaches a rendering of the message.
    let rendered = format!("{msg:?}");
    assert!(rendered.contains("[redacted user name]"), "{rendered}");
    assert!(rendered.contains("[redacted computer name]"), "{rendered}");
    assert!(!rendered.contains("username"), "{rendered}");
    assert!(!rendered.contains("COMPANY"), "{rendered}");
}

#[test]
fn opcode_1_refuses_a_name_of_thirty_two_units() {
    // wstr[32] is `units < 32`, so 31 is the longest the client sends.
    let long = UserName::new("a".repeat(32));
    let computer_name = ComputerName::new("c".to_owned());
    assert_eq!(
        CtoA::Unnamed1(Unnamed1 {
            user_name: &long,
            computer_name: &computer_name,
        })
        .to_vec(false)
        .unwrap_err(),
        CtoAError::StringOverBound {
            units: 32,
            bound: 32
        }
    );

    let ok = UserName::new("a".repeat(31));
    assert!(
        CtoA::Unnamed1(Unnamed1 {
            user_name: &ok,
            computer_name: &computer_name,
        })
        .to_vec(false)
        .is_ok()
    );
}

#[test]
fn opcode_2_leads_with_the_build_id_not_a_transaction_id() {
    // The leading `int32` is the build id. Naming it `trans` would have put a
    // build number wherever a caller tracks pending transactions -- silent, and
    // only visible as replies never matching.
    let machine = MachineId::new(Guid::new([0xCD; 16]));
    let msg = CtoA::Unnamed2(Unnamed2 {
        build_id: 38881,
        machine_id: &machine,
    });
    let bytes = msg.to_vec(false).unwrap();

    assert_eq!(bytes.len(), 22, "2 + 4 + 16");
    // Byte pin: CtoA 2 on the wire.
    assert_eq!(&bytes[..2], &[0x02, 0x00]);
    assert_eq!(&bytes[2..6], &38881u32.to_le_bytes());
    assert_eq!(&bytes[6..], &[0xCD; 16], "blob(16), unprefixed");

    // The install fingerprint never reaches a rendering either.
    let rendered = format!("{msg:?}");
    assert!(rendered.contains("[redacted machine id]"), "{rendered}");
    assert!(!rendered.contains("cd"), "{rendered}");
    assert!(!rendered.contains("205"), "{rendered}");
}

/// The three access-key sends' wire layout (an
/// invented key, name and digest). Catches a field dropped, reordered or
/// bounded wrongly.
#[test]
fn access_key_sends_encode_as_their_descriptors() {
    let key = AccessKey("AAAAA-BBBBB");
    let units = |s: &str| -> Vec<u8> {
        let mut v = u16::try_from(s.encode_utf16().count())
            .unwrap()
            .to_le_bytes()
            .to_vec();
        v.extend(s.encode_utf16().flat_map(u16::to_le_bytes));
        v
    };
    let get = CtoA::AccessKeyGetType(AccessKeyGetType { trans: 5, key })
        .to_vec(false)
        .unwrap();
    let mut want = vec![28, 0, 5, 0, 0, 0];
    want.extend(units(key.0));
    assert_eq!(get, want);
    let add = CtoA::AccountAddCdKey(AccountAddCdKey {
        trans: 6,
        unnamed_08: 1,
        key,
    })
    .to_vec(false)
    .unwrap();
    let mut want = vec![30, 0, 6, 0, 0, 0, 1, 0, 0, 0];
    want.extend(units(key.0));
    assert_eq!(add, want);
    let digest = [0xA5; 20];
    let name = "new@example.invalid";
    let create = CtoA::AccountCreateByKey(AccountCreateByKey {
        trans: 7,
        name,
        digest: &digest,
        key,
    })
    .to_vec(false)
    .unwrap();
    let mut want = vec![3, 0, 7, 0, 0, 0];
    want.extend(units(name));
    want.extend(digest);
    want.extend(units(key.0));
    assert_eq!(create, want);
    // `wstr[26]`: 26 units is over the bound (`units < param`).
    let long = "K".repeat(26);
    assert!(matches!(
        CtoA::AccessKeyGetType(AccessKeyGetType {
            trans: 1,
            key: AccessKey(&long)
        })
        .to_vec(false),
        Err(CtoAError::StringOverBound { .. })
    ));
}

/// `CtoA 38 {int8}` is the opcode and one byte, with the provenance bit like
/// every send.
#[test]
fn the_eula_accept_is_three_bytes() {
    let bytes = CtoA::AccountSetEulaVersion { version: 27 }
        .to_vec(true)
        .unwrap();
    assert_eq!(bytes, [38, 0x80, 27]);
}

/// `CtoA 42` / `55` are the opcode, the
/// transaction and the two `wstr[20]`s, in that order; `Debug` shows no
/// name.
#[test]
fn the_renames_are_trans_and_two_names() {
    use super::CharacterRename;
    let m = CharacterRename {
        trans: 7,
        old_name: "Ab",
        new_name: "Cde",
    };
    let free = CtoA::CharacterRename(m).to_vec(false).unwrap();
    let mut want = 42u16.to_le_bytes().to_vec();
    want.extend_from_slice(&7u32.to_le_bytes());
    want.extend_from_slice(&2u16.to_le_bytes());
    want.extend("Ab".encode_utf16().flat_map(u16::to_le_bytes));
    want.extend_from_slice(&3u16.to_le_bytes());
    want.extend("Cde".encode_utf16().flat_map(u16::to_le_bytes));
    assert_eq!(free, want);
    let paid = CtoA::CharacterPaidRename(m).to_vec(false).unwrap();
    assert_eq!(&paid[..2], &55u16.to_le_bytes());
    assert_eq!(&paid[2..], &want[2..]);
    let shown = format!("{m:?}");
    assert!(!shown.contains("Cde") && !shown.contains("Ab\""), "{shown}");
}

/// `CtoA 23` is the opcode and the
/// transaction.
#[test]
fn the_resend_is_opcode_23_and_the_transaction() {
    let bytes = CtoA::AccountResendEmail { trans: 9 }.to_vec(false).unwrap();
    let mut want = 23u16.to_le_bytes().to_vec();
    want.extend_from_slice(&9u32.to_le_bytes());
    assert_eq!(bytes, want);
}
