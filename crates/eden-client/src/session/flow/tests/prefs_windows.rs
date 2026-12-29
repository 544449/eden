//! A window placed goes to the account as the blob's `'w'` record, 30 s later,
//! on the mock auth server (no socket, no host).

use std::time::Duration;

use super::{FakeClock, PASSWORD, Rig, TestFlow, pump_until, sign_in};
use crate::options::save::AccountBlob;
use crate::prefs::PrefLocation;
use crate::prefs::windows::{WireWindow, read_windows};
use crate::session::flow::FlowStage;

fn logged_in() -> (TestFlow, FakeClock) {
    let mut rig = Rig::new();
    rig.auth.account_prefs = Some(AccountBlob::invented().encode());
    let (mut flow, clock) = rig.build();
    sign_in(&mut flow, PASSWORD);
    assert_eq!(
        pump_until(&mut flow, |s| s == FlowStage::CharSelect),
        FlowStage::CharSelect
    );
    (flow, clock)
}

/// Catches a placed window sent after only 3 s (or never), the `'w'`
/// record not re-written from the placements, or a second placement pushing the
/// deadline out.
#[test]
fn a_placed_window_is_uploaded_thirty_seconds_after_the_first_change() {
    let (mut flow, clock) = logged_in();
    let placed = WireWindow {
        serial: 49,
        flags: 0x0d,
        edges: [100, 40, 400, 300],
    };
    flow.save_account_windows(vec![placed]);
    clock.advance(Duration::from_secs(20));
    flow.save_account_windows(vec![WireWindow {
        edges: [120, 40, 420, 300],
        ..placed
    }]);
    clock.advance(Duration::from_secs(9));
    flow.pump(Duration::ZERO);
    assert!(flow.auth.prefs_uploads.is_empty(), "not yet: 29 s");
    assert!(flow.account_prefs_dirty());
    clock.advance(Duration::from_secs(1));
    for _ in 0..4 {
        flow.pump(Duration::ZERO);
    }
    let sent = flow.auth.prefs_uploads.last().expect("uploaded at 30 s");
    let (_, windows) = read_windows(PrefLocation::Account, sent);
    assert_eq!(
        windows,
        [WireWindow {
            edges: [120, 40, 420, 300],
            ..placed
        }]
    );
    assert!(!flow.account_prefs_dirty());
}
