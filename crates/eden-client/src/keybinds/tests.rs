//! Key bindings on synthetic bytes only. Every expected value is worked by
//! hand.

#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    reason = "test fixtures over literal bytes"
)]

use super::{
    DEFAULT_KEYS, GameKey, GameKeys, KeyAction, KeyBinds, KeyBindsFile, KeyBindsFileError, KeySlot,
    SLOT_COUNT, UNIDENTIFIED, WalkInput, action, game_keys::META_CTRL_SHIFT,
};
use crate::prefs::{BlobLoad, PrefLocation, load_blob};
use crate::walk::WalkKeys;

/// The UI key codes the tests press.
const W: u8 = 0x57;
const S: u8 = 0x53;
const A: u8 = 0x41;
const D: u8 = 0x44;
const R: u8 = 0x52;
const Q: u8 = 0x51;
const E: u8 = 0x45;
const ARROW_UP: u8 = 0x1f;
const CAPS_LOCK: u8 = 0x05;

fn slot(code: u8) -> KeySlot {
    KeySlot::new(code).unwrap()
}

/// An account blob (version 8) holding `records`.
fn blob(records: &[Vec<u8>]) -> Vec<u8> {
    let mut b = 8u16.to_le_bytes().to_vec();
    for r in records {
        b.extend_from_slice(r);
    }
    b
}

/// A `'K'` record with `pairs`, its `len` field honest.
fn k_record(pairs: &[(u16, u16)]) -> Vec<u8> {
    k_record_len(pairs, 2 + 4 * pairs.len())
}

fn k_record_len(pairs: &[(u16, u16)], len: usize) -> Vec<u8> {
    let mut r = vec![b'K'];
    r.extend_from_slice(&u16::try_from(len).unwrap().to_le_bytes());
    r.extend_from_slice(&u16::try_from(pairs.len()).unwrap().to_le_bytes());
    for (s, v) in pairs {
        r.extend_from_slice(&s.to_le_bytes());
        r.extend_from_slice(&v.to_le_bytes());
    }
    r
}

/// An unread record (`'w'`), whose being skipped or applied the tests read
/// back through a `'K'` record placed after it.
fn other_record(body: &[u8]) -> Vec<u8> {
    let mut r = vec![b'w'];
    r.extend_from_slice(&u16::try_from(body.len()).unwrap().to_le_bytes());
    r.extend_from_slice(body);
    r
}

fn loaded(bytes: &[u8]) -> (KeyBinds, BlobLoad) {
    let mut binds = fixture();
    let load = load_blob(PrefLocation::Account, bytes, &mut binds);
    (binds, load)
}

/// The tests' table: [`KeyBinds::unbound`] with the walk on the default
/// keys (W and Up forward, S backward, A/D turn, Q/E
/// strafe, R autorun) and one slot on Unidentified. **Synthetic**.
fn fixture() -> KeyBinds {
    let mut binds = KeyBinds::unbound();
    for (code, walk) in [
        (ARROW_UP, action::MOVE_FORWARD),
        (W, action::MOVE_FORWARD),
        (S, action::MOVE_BACKWARD),
        (A, action::TURN_LEFT),
        (D, action::TURN_RIGHT),
        (Q, action::STRAFE_LEFT),
        (E, action::STRAFE_RIGHT),
        (R, action::AUTORUN),
    ] {
        binds.set(slot(code), walk.0);
    }
    binds.set(slot(UNBOUND_SLOT), UNIDENTIFIED);
    binds
}

/// A slot the fixture binds to Unidentified.
const UNBOUND_SLOT: u8 = 0x2c;

/// UI key F12: the logout dialog's default key.
const F12: u8 = 0x2b;

/// The default table binds the walk keys, the fixture's way: a key bound to
/// itself or to Unidentified dispatches nothing, an action's keys are listed
/// lowest slot first; the unbound base binds nothing.
#[test]
fn the_default_table_binds_the_walk_keys() {
    let binds = KeyBinds::defaults();
    assert_eq!(binds, KeyBinds::with_table(DEFAULT_KEYS));
    for (key, want) in [
        (W, Some(action::MOVE_FORWARD)),
        (A, Some(action::TURN_LEFT)),
        (Q, Some(action::STRAFE_LEFT)),
        (R, Some(action::AUTORUN)),
        (CAPS_LOCK, None),
        (UNBOUND_SLOT, None),
        (F12, Some(action::LOGOUT_DIALOG)),
    ] {
        assert_eq!(binds.action(slot(key)), want, "key {key:#x}");
    }
    let forward: Vec<u8> = binds
        .keys_for(action::MOVE_FORWARD)
        .map(KeySlot::code)
        .collect();
    assert_eq!(
        forward,
        [ARROW_UP, W],
        "the key enumeration: lowest slot first"
    );
    let unbound = KeyBinds::unbound();
    assert!((0..SLOT_COUNT).all(|i| unbound.action(slot(u8::try_from(i).unwrap())).is_none()));
}

/// No blob, an empty one, one byte, a newer version: the defaults. An older
/// version would need upgrading (not done): also untouched.
#[test]
fn a_blob_that_cannot_be_walked_leaves_the_defaults() {
    for bytes in [&[][..], &[8][..], &9u16.to_le_bytes()[..]] {
        let (binds, load) = loaded(bytes);
        assert_eq!(load, BlobLoad::Dropped, "{bytes:?}");
        assert_eq!(binds, fixture());
    }
    let mut older = 7u16.to_le_bytes().to_vec();
    older.extend(k_record(&[(u16::from(W), 0x0ac)]));
    let (binds, load) = loaded(&older);
    assert_eq!(load, BlobLoad::Older(7));
    assert_eq!(binds, fixture());
}

/// An empty `'K'` changes nothing and the next record is read at +5; three
/// pairs change exactly their slots.
#[test]
fn a_k_record_patches_exactly_its_slots() {
    let (binds, load) = loaded(&blob(&[k_record(&[]), k_record(&[(5, 0xad)])]));
    assert_eq!(load, BlobLoad::Walked { complete: true });
    assert_eq!(binds.action(slot(CAPS_LOCK)), Some(action::MOVE_FORWARD));
    let (binds, _) = loaded(&blob(&[k_record(&[(5, 0xad), (0x57, 0x57), (0x30, 0xa4)])]));
    let mut want = fixture();
    want.set(slot(5), 0xad);
    want.set(slot(0x57), 0x57);
    want.set(slot(0x30), 0xa4);
    assert_eq!(binds, want);
}

/// `count > 117` is legal; the last write per slot wins.
#[test]
fn more_pairs_than_slots_all_apply_and_the_last_wins() {
    let pairs: Vec<(u16, u16)> = (0..200_u16).map(|i| (i % 117, 0x100 + i)).collect();
    let (binds, load) = loaded(&blob(&[k_record(&pairs)]));
    assert_eq!(load, BlobLoad::Walked { complete: true });
    // Slot 0 was written at i = 0 and i = 117.
    assert_eq!(binds.value(slot(0)), 0x100 + 117);
    assert_eq!(binds.value(slot(116)), 0x100 + 116);
}

/// A slot past `0x74` stops the loop with the earlier pairs applied and
/// abandons the blob: a later record is not read.
#[test]
fn a_bad_slot_applies_what_came_before_and_abandons_the_rest() {
    let bytes = blob(&[
        k_record(&[(5, 0xad), (0x75, 0xac), (6, 0xac)]),
        k_record(&[(7, 0xa2)]),
    ]);
    let (binds, load) = loaded(&bytes);
    assert_eq!(load, BlobLoad::Walked { complete: false });
    assert_eq!(binds.value(slot(5)), 0xad, "pair 1 applied");
    assert_eq!(binds.value(slot(6)), fixture().value(slot(6)), "pair 3 not");
    assert_eq!(
        binds.value(slot(7)),
        fixture().value(slot(7)),
        "the next record not"
    );
}

/// Truncated mid-pair: pair 1 applied, the blob abandoned.
#[test]
fn a_truncated_pair_applies_what_came_before() {
    let mut bytes = blob(&[k_record(&[(5, 0xad), (6, 0xac)])]);
    bytes.truncate(bytes.len() - 2);
    let (binds, load) = loaded(&bytes);
    assert_eq!(load, BlobLoad::Walked { complete: false });
    assert_eq!(binds.value(slot(5)), 0xad);
    assert_eq!(binds.value(slot(6)), fixture().value(slot(6)));
}

/// The length field is not used — the next tag is read after the pairs. With
/// `len` 10 for one pair, a record placed at +9 is read; one at +13 would have
/// been a body byte.
#[test]
fn the_walk_follows_the_count_not_the_length() {
    let mut bytes = blob(&[k_record_len(&[(5, 0xad)], 10)]);
    bytes.extend(k_record(&[(6, 0xac)]));
    let (binds, load) = loaded(&bytes);
    assert_eq!(load, BlobLoad::Walked { complete: true });
    assert_eq!(binds.value(slot(6)), 0xac, "read at the end of the pairs");
}

/// The legacy `'k'` (`u8` count and pairs), same rules.
#[test]
fn the_legacy_record_reads_at_byte_width() {
    let legacy = |pairs: &[(u8, u8)]| {
        let mut r = vec![b'k'];
        r.extend_from_slice(&u16::try_from(1 + 2 * pairs.len()).unwrap().to_le_bytes());
        r.push(u8::try_from(pairs.len()).unwrap());
        for (s, v) in pairs {
            r.extend_from_slice(&[*s, *v]);
        }
        r
    };
    let (binds, load) = loaded(&blob(&[legacy(&[(5, 0xad), (0x75, 0xac)])]));
    assert_eq!(load, BlobLoad::Walked { complete: false });
    assert_eq!(binds.value(slot(5)), 0xad);
}

/// A character's blob parses its `'K'` and discards it; an unread record before
/// it is skipped by its length.
#[test]
fn a_character_blob_never_changes_the_binds() {
    let mut bytes = 5u16.to_le_bytes().to_vec();
    bytes.extend(other_record(&[1, 2, 3]));
    bytes.extend(k_record(&[(5, 0xad)]));
    let mut binds = fixture();
    let load = load_blob(PrefLocation::Character, &bytes, &mut binds);
    assert_eq!(load, BlobLoad::Walked { complete: true });
    assert_eq!(binds, fixture());
    // The same records in an account blob do apply, past the skipped one.
    let (binds, _) = loaded(&blob(&[other_record(&[1, 2, 3]), k_record(&[(5, 0xad)])]));
    assert_eq!(binds.value(slot(5)), 0xad);
}

/// A value is stored as-is and `0xffff` walks nothing.
#[test]
fn an_out_of_range_value_is_stored_and_walks_nothing() {
    let (binds, _) = loaded(&blob(&[k_record(&[(u16::from(W), 0xffff)])]));
    assert_eq!(binds.value(slot(W)), 0xffff);
    let mut walk = WalkInput::default();
    assert!(!walk.on_key(slot(W), true, false, &binds));
    assert_eq!(walk.keys(), WalkKeys::default());
}

/// The walk to a point: a ground click's walk ends autorun; the
/// other flags stay.
#[test]
fn a_ground_click_stops_autorun() {
    let binds = fixture();
    let mut walk = WalkInput::default();
    walk.on_key(slot(R), true, false, &binds);
    walk.on_key(slot(R), false, false, &binds);
    walk.on_key(slot(A), true, false, &binds);
    assert!(walk.keys().autorun);
    walk.stop_auto();
    assert!(!walk.keys().autorun);
    assert!(
        walk.keys().turn_left || walk.keys().strafe_left,
        "A stays held"
    );
}

/// The 5th mouse button is bound, saved and walked with as any other key, and
/// its name carries the button's number.
///
/// Fails without `key_name`'s arm for the mouse buttons.
#[test]
fn a_mouse_button_walks_while_it_is_held() {
    const FIFTH: u8 = 0x6f;
    let forward = fixture().value(slot(W));
    let (binds, _) = loaded(&blob(&[k_record(&[(u16::from(FIFTH), forward)])]));
    let mut walk = WalkInput::default();
    assert!(walk.on_key(slot(FIFTH), true, false, &binds));
    assert!(walk.keys().forward);
    assert!(walk.on_key(slot(FIFTH), false, false, &binds));
    assert_eq!(walk.keys(), WalkKeys::default());
    let names = super::names::KeyNames::client();
    let words = names.key_name(slot(FIFTH));
    let fourth = names.key_name(slot(0x6e));
    assert!(matches!(
        (&words, &fourth),
        (
            Some(super::names::KeyLabel::Text(_)),
            Some(super::names::KeyLabel::Text(_))
        )
    ));
    assert_ne!(words, fourth);
}

/// The last turn pressed wins; releasing it re-asserts the other.
#[test]
fn the_last_turn_wins_and_a_release_re_asserts_the_other() {
    let binds = fixture();
    let mut walk = WalkInput::default();
    walk.on_key(slot(A), true, false, &binds);
    walk.on_key(slot(D), true, false, &binds);
    assert!(walk.keys().turn_right && !walk.keys().turn_left);
    walk.on_key(slot(D), false, false, &binds);
    assert!(
        walk.keys().turn_left && !walk.keys().turn_right,
        "re-asserted"
    );
    walk.on_key(slot(A), false, false, &binds);
    assert_eq!(walk.keys(), WalkKeys::default());
    // The other order: right, then left wins.
    walk.on_key(slot(D), true, false, &binds);
    walk.on_key(slot(A), true, false, &binds);
    assert!(walk.keys().turn_left && !walk.keys().turn_right);
}

/// Two keys on one action, one released: the action stops (the release
/// re-checks only the opposite).
#[test]
fn releasing_one_of_two_forward_keys_stops_forward() {
    let binds = fixture();
    let mut walk = WalkInput::default();
    walk.on_key(slot(W), true, false, &binds);
    walk.on_key(slot(ARROW_UP), true, false, &binds);
    walk.on_key(slot(W), false, false, &binds);
    assert!(!walk.keys().forward, "the client's quirk");
    // Backward held under forward is re-asserted on forward's release.
    walk.on_key(slot(S), true, false, &binds);
    walk.on_key(slot(ARROW_UP), true, false, &binds);
    walk.on_key(slot(ARROW_UP), false, false, &binds);
    assert!(walk.keys().backward && !walk.keys().forward);
}

/// Autorun toggles, cancels forward/backward, and is cancelled by them; an
/// auto-repeat press does not toggle it.
#[test]
fn autorun_and_forward_cancel_each_other() {
    let binds = fixture();
    let mut walk = WalkInput::default();
    assert!(walk.on_key(slot(R), true, false, &binds));
    walk.on_key(slot(R), false, false, &binds);
    assert!(walk.keys().autorun);
    assert!(
        walk.on_key(slot(R), true, true, &binds),
        "a repeat: consumed"
    );
    assert!(walk.keys().autorun, "but not toggled");
    walk.on_key(slot(W), true, false, &binds);
    assert!(walk.keys().forward && !walk.keys().autorun);
    walk.on_key(slot(R), true, false, &binds);
    assert!(walk.keys().autorun && !walk.keys().forward);
    // Backward cancels it too.
    walk.on_key(slot(S), true, false, &binds);
    assert!(walk.keys().backward && !walk.keys().autorun);
}

/// The walk follows the TABLE, not a layout: move forward from W to `CapsLock`
/// and `W` stops walking.
#[test]
fn a_rebound_forward_key_walks_and_the_old_one_does_not() {
    let mut binds = fixture();
    binds.set(slot(W), u16::from(W));
    binds.set(slot(CAPS_LOCK), action::MOVE_FORWARD.0);
    let mut walk = WalkInput::default();
    assert!(!walk.on_key(slot(W), true, false, &binds));
    assert!(!walk.keys().forward);
    assert!(walk.on_key(slot(CAPS_LOCK), true, false, &binds));
    assert!(walk.keys().forward);
}

/// A release reaches the action its press reached, even after a rebind.
#[test]
fn a_release_reaches_what_its_press_reached() {
    let mut binds = fixture();
    let mut walk = WalkInput::default();
    walk.on_key(slot(W), true, false, &binds);
    binds.set(slot(W), action::TURN_LEFT.0);
    walk.on_key(slot(W), false, false, &binds);
    assert_eq!(walk.keys(), WalkKeys::default(), "forward released");
}

/// The pad's rebinds in the local file: only the buttons that differ from
/// the client's tables are written, they read back and apply; a set or
/// button out of range, a short line and a repeat are refused by line.
/// Fails on: Every button written, or the file's pad ignored by `apply_file`.
#[test]
fn the_pad_rebinds_round_trip_through_the_local_file() {
    use super::gamepad::{Binding, DEFAULT_SETS};
    let mut binds = KeyBinds::defaults();
    assert!(KeyBindsFile::pad_rebinds(&binds).is_empty());
    // LT + D-up: tap 0xa0 / hold 0xfd becomes a plain 0xfd.
    let plain = Binding {
        key: 0xfd,
        tap: 0,
        hold: 0,
    };
    binds.set_pad(1, 15, plain);
    let file = KeyBindsFile {
        pad: KeyBindsFile::pad_rebinds(&binds),
        ..Default::default()
    };
    let text = file.encode();
    assert_eq!(text, "eden-keybinds 1\npad 1 0f 00fd 0000 0000\n");
    assert_eq!(KeyBindsFile::decode(&text), Ok(file.clone()));
    let mut fresh = KeyBinds::defaults();
    fresh.apply_file(&file);
    assert_eq!(fresh.pad()[1][15], plain);
    assert_eq!(fresh.pad()[0], DEFAULT_SETS[0]);
    assert!(fresh.same_keys(&KeyBinds::defaults()), "the keys stay");
    for bad in [
        "eden-keybinds 1\npad 3 0f 00fd 0 0\n",
        "eden-keybinds 1\npad 1 15 00fd 0 0\n",
        "eden-keybinds 1\npad 1 0f 00fd 0\n",
        "eden-keybinds 1\npad 1 0f 00fd 0 0 0\n",
    ] {
        assert_eq!(
            KeyBindsFile::decode(bad),
            Err(KeyBindsFileError::Malformed(2)),
            "{bad}"
        );
    }
    assert_eq!(
        KeyBindsFile::decode("eden-keybinds 1\npad 1 0f fd 0 0\npad 1 f 1 0 0\n"),
        Err(KeyBindsFileError::Malformed(3))
    );
}

/// The Eden-local file: round trip, comments, and refusals by line.
#[test]
fn the_local_file_round_trips_and_refuses_by_line() {
    let mut file = KeyBindsFile::default();
    file.rebinds.insert(slot(CAPS_LOCK), action::MOVE_FORWARD.0);
    file.rebinds.insert(slot(W), u16::from(W));
    let text = file.encode();
    assert_eq!(text, "eden-keybinds 1\n05 00ad\n57 0057\n");
    assert_eq!(KeyBindsFile::decode(&text), Ok(file.clone()));
    let with_notes = "\n# mine\neden-keybinds 1\n\n05 ad # caps walks\n";
    assert!(
        KeyBindsFile::decode(with_notes).is_err(),
        "a trailing note is a field"
    );
    assert_eq!(
        KeyBindsFile::decode("eden-keybinds 1\n# mine\n05 ad\n")
            .unwrap()
            .rebinds
            .len(),
        1
    );
    assert_eq!(KeyBindsFile::decode(""), Ok(KeyBindsFile::default()));
    assert_eq!(
        KeyBindsFile::decode("eden-keybinds 2\n"),
        Err(KeyBindsFileError::Malformed(1))
    );
    assert_eq!(
        KeyBindsFile::decode("eden-keybinds 1\n75 ad\n"),
        Err(KeyBindsFileError::Slot(2))
    );
    assert_eq!(
        KeyBindsFile::decode("eden-keybinds 1\n05 ad\n05 ac\n"),
        Err(KeyBindsFileError::Malformed(3))
    );
    let mut binds = fixture();
    binds.apply_file(&file);
    assert_eq!(binds.action(slot(CAPS_LOCK)), Some(KeyAction(0xad)));
    assert_eq!(binds.action(slot(W)), None);
}

/// The meta keys and the toggle.
const ALT: u8 = 0x00;
const CONTROL: u8 = 0x01;
const SHIFT: u8 = 0x02;
const CONTROL_RIGHT: u8 = 0x73;
const F: u8 = 0x46;

/// Presses (`true`) or releases `code` through `keys`, unlocked.
fn game(keys: &mut GameKeys, code: u8, pressed: bool) -> GameKey {
    keys.on_key(slot(code), pressed, false, &fixture(), true)
}

/// Ctrl+Shift+F turns the debug camera on, which stops the walk and takes
/// no walk key until it is off again; a key pressed meanwhile walks only
/// once pressed again.
#[test]
fn ctrl_shift_f_toggles_the_debug_camera_and_suspends_the_walk() {
    let binds = fixture();
    let mut keys = GameKeys::default();
    let forward = binds.keys_for(action::MOVE_FORWARD).next().unwrap();
    assert_eq!(game(&mut keys, forward.code(), true), GameKey::Walk);
    assert!(keys.walk_keys().forward);
    assert_eq!(game(&mut keys, CONTROL, true), GameKey::Unused);
    assert_eq!(game(&mut keys, SHIFT, true), GameKey::Unused);
    assert_eq!(keys.meta(), META_CTRL_SHIFT);
    // Locked: F is only F.
    let locked = keys.on_key(slot(F), true, false, &binds, false);
    assert_eq!(locked, GameKey::Unused);
    assert!(!keys.debug_camera() && keys.walk_keys().forward);
    game(&mut keys, F, false);
    assert_eq!(game(&mut keys, F, true), GameKey::DebugCamera(true));
    assert_eq!(keys.walk_keys(), WalkKeys::default(), "the walk stopped");
    game(&mut keys, forward.code(), false);
    let back = binds.keys_for(action::MOVE_BACKWARD).next().unwrap();
    // S is the debug camera's (by its raw code).
    assert_eq!(game(&mut keys, back.code(), true), GameKey::Debug);
    assert_eq!(keys.walk_keys(), WalkKeys::default(), "no walk key");
    game(&mut keys, F, false);
    assert_eq!(game(&mut keys, F, true), GameKey::DebugCamera(false));
    assert_eq!(keys.walk_keys(), WalkKeys::default());
    assert_eq!(game(&mut keys, back.code(), false), GameKey::Unused);
    assert_eq!(game(&mut keys, back.code(), true), GameKey::Walk);
    assert!(keys.walk_keys().backward);
}

/// The debug camera's keys: raw codes, the last pressed of a pair wins, a
/// release clears its own bit, an auto-repeat does nothing, `-`/`=` scale the
/// speed by 0.75; turning the camera off drops the bits.
///
/// Fails when a press does not clear its pair (W then S holds both).
#[test]
fn the_debug_cameras_keys_set_bits_by_raw_code() {
    use super::game_keys::{DEBUG_SCALE_STEP, debug_bits as bit};
    const W: u8 = 0x57;
    const S: u8 = 0x53;
    const Q: u8 = 0x51;
    const MINUS: u8 = 0x07;
    const EQUALS: u8 = 0x08;
    let mut keys = GameKeys::default();
    keys.set_debug_camera(true);
    assert_eq!(game(&mut keys, W, true), GameKey::Debug);
    assert_eq!(keys.debug_bits(), bit::FORWARD);
    assert_eq!(game(&mut keys, S, true), GameKey::Debug);
    assert_eq!(keys.debug_bits(), bit::BACK, "the pair's last press wins");
    game(&mut keys, Q, true);
    assert_eq!(keys.debug_bits(), bit::BACK | bit::YAW_LEFT);
    assert_eq!(game(&mut keys, S, false), GameKey::Unused);
    assert_eq!(keys.debug_bits(), bit::YAW_LEFT, "a release clears its bit");
    let repeat = keys.on_key(slot(W), true, true, &fixture(), true);
    assert_eq!(repeat, GameKey::Unused);
    assert_eq!(keys.debug_bits(), bit::YAW_LEFT, "no repeat");
    assert_eq!(game(&mut keys, MINUS, true), GameKey::Debug);
    // Exact: `1 × 0.75`, then `0.75 ÷ 0.75`.
    assert_eq!(keys.debug_scale().to_bits(), DEBUG_SCALE_STEP.to_bits());
    game(&mut keys, EQUALS, true);
    assert_eq!(keys.debug_scale().to_bits(), 1.0_f32.to_bits());
    keys.set_debug_camera(false);
    assert_eq!(keys.debug_bits(), 0);
}

/// The meta state must be exactly Ctrl+Shift, from left Control, on a first
/// press.
#[test]
fn only_exactly_ctrl_shift_on_a_first_press_toggles() {
    let binds = fixture();
    for (held, toggles) in [
        (&[CONTROL, SHIFT][..], true),
        (&[ALT, CONTROL, SHIFT][..], false),
        (&[CONTROL_RIGHT, SHIFT][..], false),
        (&[CONTROL][..], false),
        (&[SHIFT][..], false),
    ] {
        let mut keys = GameKeys::default();
        for &key in held {
            game(&mut keys, key, true);
        }
        assert_eq!(
            game(&mut keys, F, true) == GameKey::DebugCamera(true),
            toggles,
            "{held:?}"
        );
    }
    let mut keys = GameKeys::default();
    game(&mut keys, CONTROL, true);
    game(&mut keys, SHIFT, true);
    keys.on_key(slot(F), true, true, &binds, true);
    assert!(!keys.debug_camera(), "an auto-repeat does not toggle");
    // The meta keys released while the camera is on are seen.
    game(&mut keys, F, true);
    assert!(keys.debug_camera());
    game(&mut keys, SHIFT, false);
    game(&mut keys, F, false);
    game(&mut keys, F, true);
    assert!(keys.debug_camera(), "Ctrl+F alone");
}

/// **ESCAPE, BOUND TO CANCEL ACTION, CANCELS** (action `0xaf`): its first press
/// is [`GameKey::CancelAction`] and turns autorun off; a repeat, a release, an
/// unbound Escape and the debug camera's turn do not. Fails on: Esc reaching
/// nothing in the world, or cancelling on a repeat.
#[test]
fn escape_bound_to_cancel_action_cancels_and_stops_autorun() {
    const ESCAPE: u8 = 0x09;
    let mut binds = fixture();
    binds.set(slot(ESCAPE), action::CANCEL_ACTION.0);
    let mut keys = GameKeys::default();
    let key = |keys: &mut GameKeys, code, pressed, repeat| {
        keys.on_key(slot(code), pressed, repeat, &binds, true)
    };
    key(&mut keys, R, true, false);
    key(&mut keys, R, false, false);
    assert!(keys.walk_keys().autorun);
    assert_eq!(key(&mut keys, ESCAPE, true, false), GameKey::CancelAction);
    assert!(!keys.walk_keys().autorun, "autorun off");
    assert_eq!(
        key(&mut keys, ESCAPE, true, true),
        GameKey::Unused,
        "repeat"
    );
    assert_eq!(
        key(&mut keys, ESCAPE, false, false),
        GameKey::Unused,
        "release"
    );
    keys.set_debug_camera(true);
    assert_ne!(key(&mut keys, ESCAPE, true, false), GameKey::CancelAction);
    let mut unbound = GameKeys::default();
    assert_eq!(game(&mut unbound, ESCAPE, true), GameKey::Unused, "unbound");
}

/// A pad action with no key reaches the walk and Cancel Action by itself:
/// forward down walks and its up stops; autorun toggles; Cancel Action
/// cancels and stops autorun; another action is unused; the debug camera
/// takes none. Fails on: The walk read through a key slot (nothing bound here,
/// so nothing walks).
#[test]
fn a_pad_action_with_no_key_walks_and_cancels() {
    let binds = KeyBinds::unbound();
    let mut keys = GameKeys::default();
    assert_eq!(
        keys.on_action(action::MOVE_FORWARD, true, &binds),
        GameKey::Walk
    );
    assert!(keys.walk_keys().forward);
    assert_eq!(
        keys.on_action(action::MOVE_FORWARD, false, &binds),
        GameKey::Walk
    );
    assert!(!keys.walk_keys().forward);
    keys.on_action(action::AUTORUN, true, &binds);
    keys.on_action(action::AUTORUN, false, &binds);
    assert!(keys.walk_keys().autorun);
    assert_eq!(
        keys.on_action(action::CANCEL_ACTION, true, &binds),
        GameKey::CancelAction
    );
    assert!(!keys.walk_keys().autorun, "autorun off");
    assert_eq!(
        keys.on_action(KeyAction(0x8c), true, &binds),
        GameKey::Unused
    );
    keys.set_debug_camera(true);
    assert_eq!(
        keys.on_action(action::MOVE_FORWARD, true, &binds),
        GameKey::Unused
    );
}

/// Setting the mode from outside stops the walk too.
#[test]
fn setting_the_debug_camera_stops_the_walk() {
    let binds = fixture();
    let mut keys = GameKeys::default();
    let left = binds.keys_for(action::TURN_LEFT).next().unwrap();
    game(&mut keys, left.code(), true);
    assert!(keys.walk_keys().turn_left);
    keys.set_debug_camera(false);
    assert!(keys.walk_keys().turn_left, "no change, no stop");
    keys.set_debug_camera(true);
    assert_eq!(keys.walk_keys(), WalkKeys::default());
    keys.set_debug_camera(false);
    assert_eq!(keys.walk_keys(), WalkKeys::default());
    assert_eq!(game(&mut keys, left.code(), false), GameKey::Unused);
}

/// **WHILE OBSERVING THE WALK TAKES NO KEY**: no walk flag moves, a walk under
/// way stops, Cancel Action still cancels, and the walk is back when observing
/// ends. Fails on: a movement key driving an agent while observing, or the gate
/// swallowing the other actions.
#[test]
fn observing_the_walk_keys_move_nothing() {
    const ESCAPE: u8 = 0x09;
    let mut binds = fixture();
    binds.set(slot(ESCAPE), action::CANCEL_ACTION.0);
    let mut keys = GameKeys::default();
    let key =
        |keys: &mut GameKeys, code, pressed| keys.on_key(slot(code), pressed, false, &binds, true);
    assert_eq!(key(&mut keys, W, true), GameKey::Walk);
    assert!(keys.walk_keys().forward);
    keys.set_observing(true);
    assert_eq!(
        keys.walk_keys(),
        WalkKeys::default(),
        "observing stops the walk"
    );
    for code in [W, S, A, D, Q, E, R, ARROW_UP] {
        // The free camera's (`observer_key`).
        assert_eq!(key(&mut keys, code, true), GameKey::Debug, "{code:#x} down");
        assert_eq!(key(&mut keys, code, false), GameKey::Unused, "{code:#x} up");
    }
    assert_eq!(keys.walk_keys(), WalkKeys::default(), "no flag moved");
    assert_eq!(key(&mut keys, ESCAPE, true), GameKey::CancelAction);
    key(&mut keys, ESCAPE, false);
    keys.set_observing(false);
    assert_eq!(key(&mut keys, W, true), GameKey::Walk);
    assert!(keys.walk_keys().forward, "the walk is back");
}

/// The interface toggle: H with exactly Ctrl+Shift,
/// a first press only (a repeat is dropped, not passed on), not while a
/// modal is up, and never a release.
///
/// Fails when `hide_ui_key` ignores the meta state (a bare H toggles).
#[test]
fn the_interface_chord_is_h_with_exactly_ctrl_and_shift() {
    use super::root_keys::{HIDE_UI_KEY, hide_ui_key, meta, meta_of};
    use super::{HIDE_UI, HideUiKey};
    let ctrl_shift = meta_of(false, true, true);
    assert_eq!((HIDE_UI.key(), HIDE_UI.meta()), (0x48, META_CTRL_SHIFT));
    assert_eq!(ctrl_shift, META_CTRL_SHIFT);
    let key =
        |key, meta, pressed, repeat, modal| hide_ui_key(HIDE_UI, key, meta, pressed, repeat, modal);
    assert_eq!(
        key(HIDE_UI_KEY, ctrl_shift, true, false, false),
        Some(HideUiKey::Toggle)
    );
    assert_eq!(
        key(HIDE_UI_KEY, ctrl_shift, true, true, false),
        Some(HideUiKey::Dropped),
        "an auto-repeat is nobody's"
    );
    assert_eq!(key(HIDE_UI_KEY, ctrl_shift, false, false, false), None);
    assert_eq!(
        key(HIDE_UI_KEY, ctrl_shift, true, false, true),
        None,
        "modal"
    );
    for other in [
        0,
        meta::CTRL,
        meta::SHIFT,
        meta::ALL,
        meta::ALT | meta::SHIFT,
    ] {
        assert_eq!(key(HIDE_UI_KEY, other, true, false, false), None, "{other}");
    }
    assert_eq!(key(0x46, ctrl_shift, true, false, false), None, "F");
}

/// The chord is the client's in every table and Eden's local file may move
/// it (OURS): `hide-ui kk m` round-trips, applies, and refuses a bad key, a
/// bad meta and a second line.
///
/// Fails when `apply_file` drops `hide_ui` (the rebound chord stays H).
#[test]
fn the_local_file_rebinds_the_interface_chord() {
    use super::{HIDE_UI, HotKey};
    assert_eq!(KeyBinds::unbound().hide_ui(), HIDE_UI);
    let ctrl_alt_u = HotKey::new(0x55, 3).unwrap();
    let file = KeyBindsFile {
        hide_ui: Some(ctrl_alt_u),
        ..KeyBindsFile::default()
    };
    let text = file.encode();
    assert_eq!(text, "eden-keybinds 1\nhide-ui 55 3\n");
    assert_eq!(KeyBindsFile::decode(&text), Ok(file.clone()));
    let mut binds = KeyBinds::unbound();
    binds.apply_file(&file);
    assert_eq!(binds.hide_ui(), ctrl_alt_u);
    binds.apply_file(&KeyBindsFile::default());
    assert_eq!(binds.hide_ui(), ctrl_alt_u, "no line keeps it");
    for (bad, line) in [
        ("eden-keybinds 1\nhide-ui 75 6\n", 2),
        ("eden-keybinds 1\nhide-ui 48 8\n", 2),
        ("eden-keybinds 1\nhide-ui 48\n", 2),
        ("eden-keybinds 1\nhide-ui 48 6\nhide-ui 48 6\n", 3),
    ] {
        assert_eq!(
            KeyBindsFile::decode(bad),
            Err(KeyBindsFileError::Malformed(line)),
            "{bad:?}"
        );
    }
    assert_eq!(
        KeyBindsFile::decode("eden-keybinds 1\nhide-ui zz 6\n"),
        Err(KeyBindsFileError::Slot(2))
    );
    assert!(HotKey::new(0x74, 7).is_some());
    assert_eq!(HotKey::new(0x75, 6), None);
}

/// The key badge: the digit row and the numpad digits share cells 0-9, F1-F12
/// take 10-21, any other key none; an action's badge is its first key's, even
/// when that key has none and a later one would.
#[test]
fn a_key_badge_is_its_first_keys_cell() {
    use super::{USE_SKILL_FIRST, badge_cell};
    assert_eq!(badge_cell(0x31), Some(0), "1");
    assert_eq!(badge_cell(0x38), Some(7), "8");
    assert_eq!(badge_cell(0x39), Some(8), "9");
    assert_eq!(badge_cell(0x30), Some(9), "0");
    assert_eq!(badge_cell(0x60), Some(0), "numpad 1");
    assert_eq!(badge_cell(0x5f), Some(9), "numpad 0");
    assert_eq!(badge_cell(0x20), Some(10), "F1");
    assert_eq!(badge_cell(0x2b), Some(21), "F12");
    assert_eq!(badge_cell(W), None);
    let mut binds = KeyBinds::unbound();
    let skill = |i: u16| KeyAction(USE_SKILL_FIRST + i);
    binds.set(slot(0x33), USE_SKILL_FIRST + 2);
    assert_eq!(binds.badge_cell(skill(2)), Some(2));
    assert_eq!(binds.badge_cell(skill(3)), None, "unbound");
    binds.set(slot(0x21), USE_SKILL_FIRST + 3);
    binds.set(slot(E), USE_SKILL_FIRST + 3);
    assert_eq!(binds.badge_cell(skill(3)), Some(11), "F2, the lower slot");
    binds.set(slot(0x05), USE_SKILL_FIRST + 4);
    binds.set(slot(0x35), USE_SKILL_FIRST + 4);
    assert_eq!(
        binds.badge_cell(skill(4)),
        None,
        "the first key has no badge"
    );
}
