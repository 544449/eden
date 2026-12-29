//! Edit Account's key sends against the mock: a real link takes them, one
//! add at a time, and an add lost with the link is told as not known. The
//! keys are invented.

use std::time::Duration;

use eden_core::Password;

use super::super::mock::{MockAuthServer, MockGame, MockPortal};
use super::{
    Agent, FakeClock, FlowStage, FlowUpdate, PASSWORD, RealAuth, Rig, at_char_select, login,
};
use crate::session::access_key::AddKeyOutcome;
use crate::session::flow::Flow;

/// An invented key, 25 units as the five groups give it (the wire's
/// `wstr[26]` holds 25 and the terminator).
const KEY: &str = "INVENTEDKEY000000000000AB";

/// A link that is not the mock takes keys as the game does: one press,
/// one check and one add out, and no refusal is told.
#[test]
fn a_real_link_takes_a_key() {
    let rig = Rig::new();
    let mut flow = Flow::new(
        MockPortal::new(rig.portal),
        RealAuth(MockAuthServer::new(rig.auth)),
        MockGame::<Agent>::new(rig.game),
        FakeClock::new(),
        rig.config,
    );
    flow.sign_in(login(), Password::new(PASSWORD.to_owned()))
        .expect("sign-in");
    for _ in 0..64 {
        if flow.stage() == FlowStage::CharSelect {
            break;
        }
        flow.pump(Duration::ZERO);
    }
    assert_eq!(flow.stage(), FlowStage::CharSelect);
    let _ = flow.take_updates();
    flow.check_key(KEY).expect("the check");
    let mut updates = Vec::new();
    for _ in 0..8 {
        flow.pump(Duration::ZERO);
        updates.extend(flow.take_updates());
    }
    flow.add_key(KEY, false).expect("the add");
    for _ in 0..8 {
        flow.pump(Duration::ZERO);
        updates.extend(flow.take_updates());
    }
    assert!(
        !updates
            .iter()
            .any(|u| matches!(u, FlowUpdate::KeyNotSent { .. })),
        "nothing refused"
    );
    assert_eq!(flow.auth.0.key_checks, 1, "one check went out");
    assert_eq!(flow.auth.0.add_key_forces.len(), 1, "one add went out");
}

/// A second add while one is out is refused and told; the first's answer
/// comes once.
#[test]
fn one_add_at_a_time() {
    let mut flow = at_char_select();
    let _ = flow.take_updates();
    flow.add_key(KEY, false).expect("the first add");
    assert!(flow.add_key(KEY, false).is_err(), "one is out");
    let mut updates = flow.take_updates();
    for _ in 0..8 {
        flow.pump(Duration::ZERO);
        updates.extend(flow.take_updates());
    }
    assert!(
        updates
            .iter()
            .any(|u| matches!(u, FlowUpdate::KeyNotSent { add: true }))
    );
    let added = updates
        .iter()
        .filter(|u| matches!(u, FlowUpdate::KeyAdded(_)))
        .count();
    assert_eq!(added, 1);
    assert_eq!(flow.auth.add_key_forces.len(), 1, "one add went out");
}

/// The link going with an add out: after the login screen's stage, the add's
/// result is told as not known.
#[test]
fn an_add_lost_with_the_link_is_not_known() {
    let mut flow = at_char_select();
    let _ = flow.take_updates();
    flow.add_key(KEY, false).expect("the add");
    flow.sign_out();
    let updates = flow.take_updates();
    let stage = updates
        .iter()
        .position(|u| matches!(u, FlowUpdate::Stage(FlowStage::Login { .. })))
        .expect("the login screen");
    let unknown = updates
        .iter()
        .position(|u| matches!(u, FlowUpdate::KeyAdded(AddKeyOutcome::Unknown)))
        .expect("not known");
    assert!(stage < unknown, "told after the stage");
}
