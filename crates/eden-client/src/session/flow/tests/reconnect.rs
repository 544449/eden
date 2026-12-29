//! Play's reconnect arm (`Flow::reconnect`): a
//! dropped game link leaves a record, and the next Play of that character
//! inside [`RECONNECT_WINDOW`] sends `CtoA 14 {1}` and joins the kept instance
//! with no `CtoA 41`. A deliberate leave, an expired record or a failed
//! reconnect leaves an ordinary Play (`{14, 41}`).

use std::time::Duration;

use super::super::RECONNECT_WINDOW;
use super::{FlowStage, PASSWORD, Rig, TestFlow, pump_until, sign_in};

/// `CtoA 14` alone: the reconnect arm's write.
const RECONNECT: &[u16] = &[14];
/// `CtoA 14` then `CtoA 41`: an ordinary Play of the current character.
const PLAY: &[u16] = &[14, 41];

fn last_flush(flow: &TestFlow) -> Option<&[u16]> {
    flow.auth.flushes.last().map(Vec::as_slice)
}

fn back_to_char_select(flow: &mut TestFlow) {
    sign_in(flow, PASSWORD);
    assert_eq!(
        pump_until(flow, |s| s == FlowStage::CharSelect),
        FlowStage::CharSelect
    );
}

/// Plays slot 0 until the server's close in the world: the account link stays, the flow is
/// back at character select and offers the timed prompt.
fn play_until_dropped(flow: &mut TestFlow) {
    flow.play(0).expect("play");
    let stage = pump_until(flow, |s| s == FlowStage::CharSelect);
    assert_eq!(stage, FlowStage::CharSelect);
    assert!(
        flow.take_updates()
            .iter()
            .any(|u| matches!(u, super::super::FlowUpdate::ReconnectOfferTimed)),
        "the timed prompt"
    );
}

/// A drop, a new login, Play: the reconnect arm (no `CtoA 41`), and the kept
/// instance joined again.
#[test]
fn a_dropped_link_reconnects_on_the_next_play() {
    let mut rig = Rig::explorable();
    rig.game.close_after_world = true;
    let (mut flow, _) = rig.build();
    back_to_char_select(&mut flow);
    play_until_dropped(&mut flow);
    play_once(&mut flow);
    assert_eq!(
        last_flush(&flow),
        Some(RECONNECT),
        "{:?}",
        flow.auth.flushes
    );
    assert_eq!(flow.game.connects, 2);
}

/// Plays slot 0 and pumps until the map loads or the link drops.
fn play_once(flow: &mut TestFlow) {
    flow.play(0).expect("play");
    pump_until(flow, |s| {
        matches!(s, FlowStage::InWorld(_) | FlowStage::Login { .. })
    });
}

/// Past [`RECONNECT_WINDOW`] the record is dropped: an ordinary Play.
#[test]
fn an_expired_record_is_an_ordinary_play() {
    let mut rig = Rig::explorable();
    rig.game.close_after_world = true;
    let (mut flow, clock) = rig.build();
    back_to_char_select(&mut flow);
    play_until_dropped(&mut flow);
    clock.advance(RECONNECT_WINDOW + Duration::from_secs(1));
    // The timed prompt's Yes with the record expired: back to the login.
    flow.answer_reconnect(true).expect("yes");
    let stage = pump_until(&mut flow, |s| matches!(s, FlowStage::Login { .. }));
    assert!(matches!(stage, FlowStage::Login { .. }), "{stage:?}");
    back_to_char_select(&mut flow);
    // The next game stays up: the last flush is the Play's, not a loss's leave.
    flow.game.script_mut().close_after_world = false;
    play_once(&mut flow);
    assert_eq!(last_flush(&flow), Some(PLAY), "{:?}", flow.auth.flushes);
}

/// Log Out from the world sends `CtoS 8` first, a deliberate leave: the next
/// login's Play of the same character is an ordinary one, not a reconnect.
#[test]
fn signing_out_of_the_world_leaves_nothing_to_reconnect_to() {
    let (mut flow, _) = Rig::new().build();
    back_to_char_select(&mut flow);
    flow.play(0).expect("play");
    pump_until(&mut flow, |s| matches!(s, FlowStage::InWorld(_)));
    flow.sign_out();
    back_to_char_select(&mut flow);
    play_once(&mut flow);
    assert_eq!(last_flush(&flow), Some(PLAY), "{:?}", flow.auth.flushes);
}

/// A reconnect that fails before the map drops the record: Eden has no
/// reconnect Yes/No prompt, so without this every Play of the
/// character inside the window retries the dead instance.
#[test]
fn a_failed_reconnect_leaves_an_ordinary_play() {
    let mut rig = Rig::explorable();
    rig.game.close_after_world = true;
    let (mut flow, _) = rig.build();
    back_to_char_select(&mut flow);
    play_until_dropped(&mut flow);
    flow.game.script_mut().refuse_connect = true;
    // The timed prompt's Yes: the reconnect attempt.
    flow.answer_reconnect(true).expect("yes");
    pump_until(&mut flow, |s| {
        matches!(s, FlowStage::InWorld(_) | FlowStage::Login { .. })
    });
    assert_eq!(last_flush(&flow), Some(RECONNECT), "the attempt");
    assert!(matches!(flow.stage(), FlowStage::Login { .. }));
    flow.game.script_mut().refuse_connect = false;
    // The next game stays up: the last flush is the Play's, not a loss's leave.
    flow.game.script_mut().close_after_world = false;
    back_to_char_select(&mut flow);
    play_once(&mut flow);
    assert_eq!(last_flush(&flow), Some(PLAY), "{:?}", flow.auth.flushes);
}

/// The timed prompt's No forgets the record
/// and returns to the login; the next login plays an ordinary Play.
#[test]
fn the_timed_prompts_no_returns_to_the_login() {
    let mut rig = Rig::explorable();
    rig.game.close_after_world = true;
    let (mut flow, _) = rig.build();
    back_to_char_select(&mut flow);
    play_until_dropped(&mut flow);
    flow.answer_reconnect(false).expect("no");
    assert!(matches!(flow.stage(), FlowStage::Login { failure: None }));
    flow.game.script_mut().close_after_world = false;
    back_to_char_select(&mut flow);
    play_once(&mut flow);
    assert_eq!(last_flush(&flow), Some(PLAY), "{:?}", flow.auth.flushes);
}

/// A timed prompt left unanswered by a Log Out belongs to that sign-in: on
/// the next one, No to the reconnect offer stays at character select. Before,
/// the lost-link mark survived the sign-out and No went to the login.
#[test]
fn a_sign_out_forgets_the_lost_links_prompt() {
    let mut rig = Rig::explorable();
    rig.game.close_after_world = true;
    let (mut flow, _) = rig.build();
    back_to_char_select(&mut flow);
    play_until_dropped(&mut flow);
    flow.sign_out();
    back_to_char_select(&mut flow);
    flow.answer_reconnect(false).expect("no");
    assert_eq!(flow.stage(), FlowStage::CharSelect);
}
