//! LMB+RMB walks: the walk's mouse bits ([`MouseWalk`]) and the whole frame
//! through [`Live`].

#![allow(clippy::float_cmp, reason = "exact replays of one deterministic set")]

use eden_client::keybinds::{KeyBinds, KeySlot, action};
use eden_client::walk::{MOUSE_WALK_FORWARD, MOUSE_WALK_LEFT, MOUSE_WALK_RIGHT, WalkSend};
use eden_pathing::MapPoint;

use super::env_sets::parse_kinds;
use super::input::{CameraInput, game_key};
use super::{Live, MouseWalk};

/// The frame, seconds.
const FRAME: f32 = 0.05;
/// The game's key code for W, bound to the walk's forward.
const KEY_W: u8 = 0x57;
/// The look's per-frame drag, mouse units (frame space).
const LOOK: [f32; 2] = [-40.0, 0.0];

fn button(button: egui::PointerButton, pressed: bool) -> egui::Event {
    egui::Event::PointerButton {
        pos: egui::pos2(400.0, 300.0),
        button,
        pressed,
        modifiers: egui::Modifiers::default(),
    }
}

/// The walk's bits: a right press then a left press is both buttons and a left press
/// during the look; a left press alone is not during a look; releases clear their bit; a
/// press off the map counts nothing; no button down clears all.
///
/// Fails when the left press during the look is not flagged: the click-move
/// would go out.
#[test]
fn the_walks_mouse_bits_follow_the_buttons() {
    use egui::PointerButton::{Primary, Secondary};
    let everywhere = |_| true;
    let mut mouse = MouseWalk::default();
    mouse.frame(&[button(Secondary, true)], true, true);
    assert_eq!(mouse.bits(), MOUSE_WALK_RIGHT);
    let left = [button(Primary, true)];
    assert!(
        mouse.left_clicks(&left, everywhere).is_empty(),
        "the left press came mid-look: no click"
    );
    mouse.frame(&left, true, true);
    assert_eq!(mouse.bits(), MOUSE_WALK_FORWARD);
    mouse.frame(&[button(Primary, false)], false, true);
    assert_eq!(mouse.bits(), MOUSE_WALK_RIGHT, "released anywhere");

    let mut alone = MouseWalk::default();
    assert_eq!(alone.left_clicks(&left, everywhere).len(), 1);
    assert!(
        alone.left_clicks(&left, |_| false).is_empty(),
        "off the map"
    );
    alone.frame(&left, true, true);
    assert_eq!(alone.bits(), MOUSE_WALK_LEFT);

    // The middle button holds the look too.
    let middle = MouseWalk::default();
    let presses = [
        button(egui::PointerButton::Middle, true),
        button(Primary, true),
    ];
    assert!(
        middle.left_clicks(&presses, everywhere).is_empty(),
        "a left press mid middle-look"
    );

    let mut off = MouseWalk::default();
    off.frame(&[button(Secondary, true)], false, true);
    assert_eq!(off.bits(), 0, "a press over the UI is not the game view's");

    mouse.frame(&[], true, false);
    assert_eq!(mouse.bits(), 0, "nothing down: nothing held");
}

/// The camera keeps the NPC dialog open: a right or middle press (the look's
/// drag) and a lone left press do not close the interaction dialogs; only a
/// left press while a look button is held does.
///
/// Fails when every press on the game view closes them.
#[test]
fn only_a_left_press_during_a_look_closes_the_interaction_dialogs() {
    use egui::PointerButton::{Middle, Primary, Secondary};
    for look in [Secondary, Middle] {
        let mut mouse = MouseWalk::default();
        mouse.frame(&[button(look, true)], true, true);
        assert!(!mouse.take_pressed(), "{look:?}: the look's drag keeps it");
        mouse.frame(&[button(Primary, true)], true, true);
        assert!(mouse.take_pressed(), "{look:?}: a left press mid-look");
        assert!(!mouse.take_pressed(), "taken once");
    }
    let mut alone = MouseWalk::default();
    alone.frame(&[button(Primary, true)], true, true);
    assert!(!alone.take_pressed(), "a lone left press");
    let mut off = MouseWalk::default();
    off.frame(
        &[button(Secondary, true), button(Primary, true)],
        false,
        true,
    );
    assert!(!off.take_pressed(), "over the UI");
}

/// One run: the player set, `frames` frames of `LOOK`, with W held and/or the
/// mouse bits. The walk's sends and the drawn player's final point.
fn run(hold_w: bool, mouse: &[egui::Event]) -> (Vec<WalkSend>, MapPoint, [f32; 2]) {
    run_as(false, hold_w, mouse)
}

/// [`run`], `observing` (the session's observer flag) or not.
fn run_as(
    observing: bool,
    hold_w: bool,
    mouse: &[egui::Event],
) -> (Vec<WalkSend>, MapPoint, [f32; 2]) {
    let player = parse_kinds("p100000").expect("parses");
    let mut set = eden_client::agent_model::synthetic::SyntheticAgents::around([0.0, 0.0], &player);
    set.step(FRAME);
    let id = set.local_player().expect("a player");
    let mut live = Live {
        synthetic: Some(set),
        observing,
        ..Live::default()
    };
    let flat = |_: MapPoint| Some(0.0);
    let still = CameraInput::default();
    for _ in 0..20 {
        live.advance_frame(FRAME, still, None, &flat);
    }
    let mut binds = KeyBinds::unbound();
    binds.set(KeySlot::new(KEY_W).expect("a slot"), action::MOVE_FORWARD.0);
    if hold_w {
        game_key(&mut live.keys, &binds, KEY_W, true, false, false);
    }
    live.mouse.frame(mouse, true, true);
    let look = CameraInput {
        look: LOOK,
        ..CameraInput::default()
    };
    for _ in 0..30 {
        live.advance_frame(FRAME, look, None, &flat);
    }
    let set = live.synthetic.as_ref().expect("the set");
    let snapshot = set.snapshot(&flat);
    let row = snapshot.agent(id).expect("the player");
    (set.walk_sends().to_vec(), row.point, row.direction)
}

/// Holding left and right while dragging walks and steers exactly as W held
/// during the same right-drag — the same sends, the same path, the same facing.
/// Right alone does not walk.
///
/// Fails when left and right together are not counted as forward: LMB+RMB
/// stands still.
#[test]
fn left_and_right_walk_like_w_during_a_right_drag() {
    use egui::PointerButton::{Primary, Secondary};
    let both = [button(Secondary, true), button(Primary, true)];
    let (w_sends, w_point, w_dir) = run(true, &[button(Secondary, true)]);
    let (m_sends, m_point, m_dir) = run(false, &both);
    assert!(
        w_sends.iter().any(|s| matches!(s, WalkSend::MoveDir(_))),
        "W walks: {w_sends:?}"
    );
    assert_eq!(m_sends, w_sends);
    assert_eq!((m_point, m_dir), (w_point, w_dir));
    let (r_sends, ..) = run(false, &[button(Secondary, true)]);
    assert!(
        !r_sends.iter().any(|s| matches!(s, WalkSend::MoveDir(_))),
        "right alone only looks: {r_sends:?}"
    );
}

/// Observing: left and right together walk no one, the player stands where
/// right alone leaves it; the buttons still reach the camera's look. A ground
/// press orders no move (the left mouse-down's step after the agent pick), as
/// with mouse walking off.
///
/// Fails when `walk_bits` returns the bits while observing: the LMB+RMB walk
/// sends `MoveDir`.
#[test]
fn observing_the_mouse_walks_no_one() {
    use super::mouse_walk::ground_click_walks;
    use egui::PointerButton::{Primary, Secondary};
    let both = [button(Secondary, true), button(Primary, true)];
    let (sends, point, _) = run_as(true, false, &both);
    assert!(
        !sends.iter().any(|s| matches!(s, WalkSend::MoveDir(_))),
        "observing, LMB+RMB walks: {sends:?}"
    );
    let (_, still, _) = run_as(true, false, &[button(Secondary, true)]);
    assert_eq!(point, still);
    let mut mouse = MouseWalk::default();
    mouse.frame(&both, true, true);
    assert_eq!(mouse.walk_bits(true), 0);
    assert_eq!(mouse.walk_bits(false), MOUSE_WALK_FORWARD);
    assert!(mouse.looking(), "the look keeps the right button");
    assert!(ground_click_walks(false, false));
    assert!(!ground_click_walks(true, false), "observing");
    assert!(!ground_click_walks(false, true), "mouse walking off");
}

/// Cancel Action (Escape) removes the client's control of the walk; the mouse bits keep the
/// held left button (the client has no left-button park), and the next
/// button press on the game view gives it back.
/// Fails when `button_went_down` ignores presses: the control stays removed.
#[test]
fn cancel_action_sets_walk_flag_2_until_the_next_button_press() {
    use egui::PointerButton::{Primary, Secondary};
    let mut walker = eden_client::walk::Walker::default();
    let mut mouse = MouseWalk::default();
    mouse.frame(&[button(Primary, true)], true, true);
    mouse.press_picked();
    assert_eq!(mouse.walk_bits(false), MOUSE_WALK_LEFT);
    walker.drop_own_control();
    mouse.frame(&[], true, true);
    assert!(!mouse.button_went_down(false));
    assert_eq!(
        mouse.walk_bits(false),
        MOUSE_WALK_LEFT,
        "the bits keep the left"
    );
    assert!(walker.client_control_removed());
    mouse.frame(&[button(Secondary, true)], true, true);
    assert!(mouse.button_went_down(false));
    assert!(!mouse.button_went_down(true), "observing: no button state");
    walker.on_button_down();
    assert!(!walker.client_control_removed(), "a press clears it");
}
