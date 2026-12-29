use super::{
    AgentId, CTOS_ORDER_ATTACK_SKILL, CTOS_ORDER_MOVE_DIR, CTOS_ORDER_MOVE_POS, CTOS_ORDER_ROTATE,
    CTOS_ORDER_SKILL, CTOS_ORDER_STOP, CTOS_PING_REPLY, CTOS_SKILL_SET_HOT_KEYS, CTOS_VIEW_STALLED,
    CtosOpcode, HardwareReport, PingReply, PlatformReport, SkillId, SkillKey, SkillOrder,
    encode_disconnect, encode_order_move_dir, encode_order_move_pos, encode_order_rotate,
    encode_order_skill, encode_order_stop, encode_ping_reply, encode_skill_set_hot_keys,
    encode_view_stall, send_format, split_ctos,
};
use crate::game::descriptor::{validate, wire_span};
use crate::game::encode::PROVENANCE_MASK;
use crate::game::error::{GameDecodeError, GameEncodeError};
use crate::game::typed::Coord;

/// Every send format is well formed, and `split_ctos` measures what the
/// encoders write — the mock's framing and the session's sends agree.
#[test]
fn the_send_formats_are_valid_and_measure_the_encoders() {
    for opcode in CtosOpcode::ALL.iter().map(|op| op.code()) {
        let format = send_format(opcode).expect("known");
        validate(format).unwrap_or_else(|e| panic!("{opcode}: {e}"));
        wire_span(format).expect("sized");
    }
    let wire = encode_ping_reply(PingReply::default(), true).expect("encodes");
    assert_eq!(wire.len(), 10);
    assert_eq!(split_ctos(&wire), Ok(Some((CTOS_PING_REPLY, 10))));
    assert_eq!(
        split_ctos(&wire[..9]),
        Ok(None),
        "a prefix is not a message"
    );
    assert_eq!(
        split_ctos(&0x8000_u16.wrapping_add(0x03e7).to_le_bytes()),
        Err(GameDecodeError::UnregisteredOpcode { opcode: 0x03e7 })
    );
}

/// `{9, rate, gamepad}`; the default is the client's own fallback.
#[test]
fn the_ping_reply_is_rate_and_gamepad() {
    let wire = encode_ping_reply(PingReply::default(), true).expect("encodes");
    assert_eq!(
        u16::from_le_bytes([wire[0], wire[1]]),
        CTOS_PING_REPLY | PROVENANCE_MASK
    );
    assert_eq!(&wire[2..6], &40u32.to_le_bytes());
    assert_eq!(&wire[6..10], &0u32.to_le_bytes());
    assert_eq!(encode_disconnect(false), 8u16.to_le_bytes());
}

/// Stalled is `12`, resumed `13`, no body.
#[test]
fn the_view_stall_notices_are_bare_opcodes() {
    assert_eq!(encode_view_stall(true, false), 12u16.to_le_bytes());
    assert_eq!(encode_view_stall(false, false), 13u16.to_le_bytes());
    let wire = encode_view_stall(true, true);
    assert_eq!(split_ctos(&wire), Ok(Some((CTOS_VIEW_STALLED, 2))));
}

/// `{opcode, f32 x, f32 y, u32 plane}` = 16 unpacked, 14 wire bytes.
#[test]
fn the_move_order_is_fourteen_wire_bytes() {
    let wire = encode_order_move_pos(Coord { x: 1.5, y: -2.0 }, 3, true).expect("encodes");
    assert_eq!(wire.len(), 14);
    assert_eq!(
        u16::from_le_bytes([wire[0], wire[1]]),
        CTOS_ORDER_MOVE_POS | PROVENANCE_MASK
    );
    assert_eq!(&wire[2..6], &1.5f32.to_le_bytes());
    assert_eq!(&wire[6..10], &(-2.0f32).to_le_bytes());
    assert_eq!(&wire[10..14], &3u32.to_le_bytes());
}

/// `61 {x, y, plane, dx, dy, move type}` is 26 wire bytes and `71 {x, y,
/// plane}` 14, in that field order, and both measure.
#[test]
fn the_directional_move_and_the_stop_are_twenty_six_and_fourteen_bytes() {
    let wire = encode_order_move_dir(
        Coord {
            x: 9250.0,
            y: -1200.0,
        },
        2,
        Coord {
            x: 587.5,
            y: -493.25,
        },
        8,
        true,
    )
    .expect("encodes");
    assert_eq!(wire.len(), 26);
    assert_eq!(
        u16::from_le_bytes([wire[0], wire[1]]),
        CTOS_ORDER_MOVE_DIR | PROVENANCE_MASK
    );
    assert_eq!(&wire[2..6], &9250.0f32.to_le_bytes());
    assert_eq!(&wire[6..10], &(-1200.0f32).to_le_bytes());
    assert_eq!(&wire[10..14], &2u32.to_le_bytes());
    assert_eq!(&wire[14..18], &587.5f32.to_le_bytes());
    assert_eq!(&wire[18..22], &(-493.25f32).to_le_bytes());
    assert_eq!(&wire[22..26], &8u32.to_le_bytes());
    assert_eq!(split_ctos(&wire), Ok(Some((CTOS_ORDER_MOVE_DIR, 26))));
    let stop = encode_order_stop(Coord { x: 1.0, y: 2.0 }, 0, false).expect("encodes");
    assert_eq!(stop.len(), 14);
    assert_eq!(u16::from_le_bytes([stop[0], stop[1]]), CTOS_ORDER_STOP);
    assert_eq!(split_ctos(&stop), Ok(Some((CTOS_ORDER_STOP, 14))));
}

/// `64 {angle bits, rate bits}`: 10 wire bytes; `±inf` and a finite angle
/// both go out as their exact bit patterns (the two cases of a turn in place).
///
/// Catches the floats converted to integers, the pair swapped, or the wrong
/// opcode.
#[test]
fn the_rotation_order_is_the_two_floats_bits() {
    for (angle, rate) in [
        (f32::INFINITY, 0.5f32),
        (f32::NEG_INFINITY, 2.0),
        (-1.25, 1.0),
    ] {
        let wire = encode_order_rotate(angle, rate, true).expect("encodes");
        assert_eq!(wire.len(), 10);
        assert_eq!(
            u16::from_le_bytes([wire[0], wire[1]]),
            CTOS_ORDER_ROTATE | PROVENANCE_MASK
        );
        assert_eq!(&wire[2..6], &angle.to_bits().to_le_bytes(), "{angle}");
        assert_eq!(&wire[6..10], &rate.to_bits().to_le_bytes(), "{rate}");
        assert_eq!(split_ctos(&wire), Ok(Some((CTOS_ORDER_ROTATE, 10))));
    }
}

fn hardware() -> HardwareReport {
    HardwareReport {
        session_guid: [0x11; 16],
        os_version: [10, 0, 19045],
        cpu_vendor: *b"TestVendorXX",
        words: [1, 2, 3, 4, 5, 6, 7],
        adapter: "Test Adapter".encode_utf16().collect(),
        driver: "1.2.3".encode_utf16().collect(),
    }
}

fn platform() -> PlatformReport {
    PlatformReport {
        session_guid: [0x11; 16],
        device_type: 0,
        gamepad_count: 0,
        ram_mb: 1,
        cpu_count: 2,
        os_name: "Test".encode_utf16().collect(),
        client_version: "Test/0".encode_utf16().collect(),
    }
}

/// Both reports encode against the client's send formats, measure
/// back to their own length, and refuse an over-long string.
#[test]
fn the_reports_encode_and_refuse_an_overlong_string() {
    for (opcode, wire) in [
        (10u16, hardware().encode(true).expect("10")),
        (11, platform().encode(true).expect("11")),
    ] {
        assert_eq!(split_ctos(&wire), Ok(Some((opcode, wire.len()))));
    }
    let mut long = hardware();
    long.driver = vec![0x41; 20];
    assert!(matches!(
        long.encode(true),
        Err(GameEncodeError::StringOverBound {
            units: 20,
            bound: 20
        })
    ));
}

/// The cast and the bar set: each writes `send_format`'s fields in the
/// sender's order, measures back to its own length, and the bar set refuses a
/// ninth skill (the slot edits and hero commands: `wire_tests`). Values are
/// invented.
///
/// Catches a field written out of order or at the wrong width, or the cast
/// going out under the wrong opcode.
#[test]
fn the_skill_encoders_write_the_senders_fields_in_order() {
    let le = |w: &[u8], at: usize| u32::from_le_bytes([w[at], w[at + 1], w[at + 2], w[at + 3]]);
    let key = SkillKey {
        skill: SkillId(999),
        copy: 2,
    };
    let order = SkillOrder {
        key,
        target: AgentId(77),
        alert: true,
    };
    for (attack, opcode) in [(false, CTOS_ORDER_SKILL), (true, CTOS_ORDER_ATTACK_SKILL)] {
        let wire = encode_order_skill(order, attack, true).expect("encodes");
        assert_eq!(wire.len(), 15, "2 + 4 + 4 + 4 + 1");
        assert_eq!(
            u16::from_le_bytes([wire[0], wire[1]]),
            opcode | PROVENANCE_MASK
        );
        assert_eq!([le(&wire, 2), le(&wire, 6), le(&wire, 10)], [999, 2, 77]);
        assert_eq!(wire[14], 1, "alert");
        assert_eq!(split_ctos(&wire), Ok(Some((opcode, 15))));
    }

    let bar = [SkillId(1), SkillId(2), SkillId(3)];
    let all = encode_skill_set_hot_keys(AgentId(7), &bar, false).expect("encodes");
    assert_eq!(all.len(), 2 + 4 + 2 + 3 * 4, "u16 count, then the ids");
    assert_eq!(u16::from_le_bytes([all[6], all[7]]), 3);
    assert_eq!([le(&all, 8), le(&all, 12), le(&all, 16)], [1, 2, 3]);
    assert_eq!(
        split_ctos(&all),
        Ok(Some((CTOS_SKILL_SET_HOT_KEYS, all.len())))
    );
    assert!(matches!(
        encode_skill_set_hot_keys(AgentId(7), &[SkillId(1); 9], false),
        Err(GameEncodeError::ArrayOverReserve { .. })
    ));
}

/// The reports are machine-identifying: `Debug` prints lengths only.
#[test]
fn a_report_prints_no_value() {
    let text = format!("{:?} {:?}", hardware(), platform());
    for forbidden in ["Test", "19045", "17", "Vendor"] {
        assert!(!text.contains(forbidden), "{forbidden} in {text}");
    }
}
