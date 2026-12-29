//! Log Out, Character Select and the program's exit (its goodbye is Log Out's)
//! send a waiting prefs save at once instead of dropping it, on the mock
//! servers (no socket, no host).

use std::time::Duration;

use super::{
    FakeClock, Flow, FlowStage, FlowUpdate, MockAuthServer, MockGame, MockPortal, PASSWORD, Rig,
    TestFlow, pump_until, sign_in,
};
use crate::options::save::{AccountBlob, PrefBlob};
use crate::options::{OptionsPrefs, PrefId, flag};
use crate::prefs::PrefLocation;
use crate::prefs::windows::{WireWindow, read_windows};

const PLACED: WireWindow = WireWindow {
    serial: 49,
    flags: 0x0d,
    edges: [100, 40, 400, 300],
};

/// Signed in at character select; the game hands out a character blob.
fn at_char_select() -> (TestFlow, FakeClock) {
    let mut rig = Rig::new();
    rig.auth.account_prefs = Some(AccountBlob::invented().encode());
    let clock = FakeClock::new();
    let mut flow = Flow::new(
        MockPortal::new(rig.portal),
        MockAuthServer::new(rig.auth),
        MockGame::new(rig.game).with_char_prefs(PrefBlob::invented_char().encode()),
        clock.clone(),
        rig.config,
    );
    sign_in(&mut flow, PASSWORD);
    assert_eq!(
        pump_until(&mut flow, |s| s == FlowStage::CharSelect),
        FlowStage::CharSelect
    );
    (flow, clock)
}

/// In the world; the playing character's key (its `StoC 181`).
fn in_world() -> (TestFlow, FakeClock, String) {
    let (mut flow, clock) = at_char_select();
    flow.play(0).expect("play");
    pump_until(&mut flow, |s| matches!(s, FlowStage::InWorld(_)));
    let key = flow
        .take_updates()
        .into_iter()
        .find_map(|u| match u {
            FlowUpdate::CharPrefs { character, .. } => Some(character),
            _ => None,
        })
        .expect("the character's blob");
    (flow, clock, key)
}

/// A window placed and a character pref changed, both waiting.
fn both_waiting(flow: &mut TestFlow, clock: &FakeClock, key: &str) {
    let mut prefs = OptionsPrefs::new();
    prefs.set_character(Some(key.to_owned()));
    prefs.set(PrefId::Flag(flag::WEAPON_SET_1), 0);
    flow.save_prefs(prefs, false, true);
    flow.save_account_windows(vec![PLACED]);
    clock.advance(Duration::from_secs(1));
    flow.pump(Duration::ZERO);
    assert!(flow.account_prefs_dirty() && flow.character_prefs_dirty());
    assert!(flow.auth.prefs_uploads.is_empty() && flow.game.char_prefs_sent.is_empty());
}

fn sent_windows(flow: &TestFlow) -> Vec<WireWindow> {
    let sent = flow.auth.prefs_uploads.last().expect("the account upload");
    read_windows(PrefLocation::Account, sent).1
}

/// Catches Log Out dropping a window placed under 30 s before it, or the
/// upload going after the goodbye.
#[test]
fn log_out_sends_a_waiting_window_save_before_the_goodbye() {
    let (mut flow, clock) = at_char_select();
    flow.save_account_windows(vec![PLACED]);
    clock.advance(Duration::from_secs(5));
    flow.pump(Duration::ZERO);
    assert!(flow.auth.prefs_uploads.is_empty(), "not yet: 5 s");

    flow.sign_out();
    assert_eq!(flow.auth.prefs_uploads.len(), 1);
    assert_eq!(sent_windows(&flow), [PLACED]);
    assert_eq!(
        flow.auth.flushes.last().map(Vec::as_slice),
        Some(&[14, 13][..]),
        "the goodbye is the last write"
    );
    assert_eq!(flow.auth.violations, <[&str; 0]>::default());
    assert_eq!(flow.stage(), FlowStage::Login { failure: None });
}

/// Catches Character Select dropping a waiting account or character save,
/// or sending the character's after its link is gone.
#[test]
fn character_select_sends_the_waiting_saves_while_the_link_is_up() {
    let (mut flow, clock, key) = in_world();
    both_waiting(&mut flow, &clock, &key);

    flow.leave_world().expect("the world admits a leave");
    assert_eq!(
        flow.game.char_prefs_sent.len(),
        1,
        "CtoS 0x45 before the leave"
    );
    assert_eq!(flow.game.leaves, 1);
    assert_eq!(sent_windows(&flow), [PLACED]);
    assert!(!flow.account_prefs_dirty() && !flow.character_prefs_dirty());
    assert_eq!(flow.stage(), FlowStage::LeavingWorld);
}

/// The program's exit from the world (the flow worker's `Exit` is Log
/// Out): both waiting saves go. Catches either one dropped.
#[test]
fn the_exit_from_the_world_sends_the_waiting_saves() {
    let (mut flow, clock, key) = in_world();
    both_waiting(&mut flow, &clock, &key);

    flow.sign_out();
    assert_eq!(flow.game.char_prefs_sent.len(), 1);
    assert_eq!(sent_windows(&flow), [PLACED]);
    assert_eq!(flow.auth.violations, <[&str; 0]>::default());
}

/// Catches a leave that uploads with nothing waiting.
#[test]
fn nothing_waiting_sends_nothing_on_leaving() {
    let (mut flow, _clock, _key) = in_world();
    flow.leave_world().expect("the world admits a leave");
    pump_until(&mut flow, |s| s == FlowStage::CharSelect);
    flow.sign_out();
    assert_eq!(flow.auth.prefs_uploads.len(), 0, "no account upload");
    assert_eq!(flow.game.char_prefs_sent.len(), 0, "no character save");
}
