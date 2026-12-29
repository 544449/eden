//! The free camera's vertical keys (OURS). The client's debug camera takes
//! PageUp/PageDown for up/down, and ignores Space (`0x15`) and Ctrl (`0x01`).
//! Eden swaps them: Space rises, either Ctrl sinks, PageUp/PageDown do nothing
//! — and while the free camera is on, Space and Ctrl drive only the camera (no
//! Interact, no all-names tags, no alert).

#![allow(clippy::float_cmp, reason = "exact sums of exact binary fractions")]

use eden_client::keybinds::{GameKey, KeyBinds};
use eden_client::walk::camera::FollowTarget;

use super::Live;
use super::env_sets::parse_kinds;
use super::input::{CameraInput, game_key, owns_vertical_key};

/// Key codes (`eden-platform` `keys.rs`).
const CONTROL_LEFT: u8 = 0x01;
const SHIFT: u8 = 0x02;
const SPACE: u8 = 0x15;
const PAGE_DOWN: u8 = 0x1a;
const PAGE_UP: u8 = 0x1b;
const KEY_F: u8 = 0x46;
const KEY_W: u8 = 0x57;
const CONTROL_RIGHT: u8 = 0x73;

const FRAME: f32 = 0.05;

/// A set with a player, followed long enough to settle.
fn following() -> (Live, FollowTarget) {
    let player = parse_kinds("p100000").expect("parses");
    let mut set = eden_client::agent_model::synthetic::SyntheticAgents::around([0.0, 0.0], &player);
    set.step(FRAME);
    let mut live = Live {
        synthetic: Some(set),
        ..Live::default()
    };
    let drawn = FollowTarget {
        position: [0.0, 0.0, -100.0],
        facing: [1.0, 0.0],
        height: 100.0,
        low: false,
        dead: false,
    };
    for _ in 0..40 {
        live.follow(FRAME, CameraInput::default(), &drawn)
            .expect("following");
    }
    (live, drawn)
}

/// [`following`], with the debug camera toggled on.
fn flying() -> (Live, FollowTarget) {
    let (mut live, drawn) = following();
    let binds = KeyBinds::unbound();
    let unlocked = true;
    for code in [CONTROL_LEFT, SHIFT] {
        game_key(&mut live.keys, &binds, code, true, false, unlocked);
    }
    let on = game_key(&mut live.keys, &binds, KEY_F, true, false, unlocked);
    assert_eq!(on, GameKey::DebugCamera(true));
    for code in [CONTROL_LEFT, SHIFT, KEY_F] {
        game_key(&mut live.keys, &binds, code, false, false, unlocked);
    }
    // The smoothed points settle on the debug camera's start.
    for _ in 0..80 {
        live.follow(FRAME, CameraInput::default(), &drawn)
            .expect("the debug camera");
    }
    (live, drawn)
}

/// The look-at point's height after holding `code` for 20 frames (the game is
/// `−Z` up: up lowers `z`), from where it stood.
fn height_change(code: u8) -> (GameKey, f32) {
    let (mut live, drawn) = flying();
    let binds = KeyBinds::unbound();
    let (_, before) = live
        .follow(FRAME, CameraInput::default(), &drawn)
        .expect("the debug camera");
    let key = game_key(&mut live.keys, &binds, code, true, false, true);
    let mut after = before;
    for _ in 0..20 {
        (_, after) = live
            .follow(FRAME, CameraInput::default(), &drawn)
            .expect("flying");
    }
    (key, after[2] - before[2])
}

/// Space flies up and either Ctrl down; Page Up and Page Down move nothing.
///
/// Fails when Space and Ctrl are dropped from `DEBUG_KEYS` (PageUp/PageDown
/// back): no vertical move on them.
#[test]
fn the_free_camera_goes_up_on_space_and_down_on_ctrl() {
    let (key, up) = height_change(SPACE);
    assert_eq!(key, GameKey::Debug);
    assert!(up < 0.0, "Space rises (−Z up): {up}");
    for code in [CONTROL_LEFT, CONTROL_RIGHT] {
        let (key, down) = height_change(code);
        assert_eq!(key, GameKey::Debug, "{code:#x}");
        assert!(down > 0.0, "{code:#x} sinks: {down}");
    }
    for code in [PAGE_UP, PAGE_DOWN] {
        let (key, moved) = height_change(code);
        assert_ne!(key, GameKey::Debug, "{code:#x} is not the debug camera's");
        assert_eq!(moved, 0.0, "{code:#x} moves nothing");
    }
}

/// While the free camera is on, a press of Space or Ctrl is the camera's
/// alone (`map_view::keys` then skips the game layer's Interact and the name
/// filters' Ctrl hold); W stays as before, and a release always reaches the
/// name filters. With the free camera off neither is taken.
///
/// Fails when `owns_vertical_key` ignores the debug camera: Space is taken in
/// the follow camera.
#[test]
fn space_and_ctrl_drive_only_the_free_camera() {
    let (walking, _) = following();
    let (flying, _) = flying();
    assert!(flying.keys.debug_camera(), "on");
    for code in [SPACE, CONTROL_LEFT, CONTROL_RIGHT] {
        assert!(owns_vertical_key(&flying.keys, code, true), "{code:#x}");
        assert!(
            !owns_vertical_key(&flying.keys, code, false),
            "{code:#x} up"
        );
        assert!(
            !owns_vertical_key(&walking.keys, code, true),
            "{code:#x} walking"
        );
    }
    for code in [KEY_W, PAGE_UP, PAGE_DOWN, SHIFT] {
        assert!(!owns_vertical_key(&flying.keys, code, true), "{code:#x}");
    }
}
