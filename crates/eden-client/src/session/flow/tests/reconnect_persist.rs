//! The reconnect record kept in a store
//! (`ReconnectPersist`): a dropped explorable link leaves it on disk, the next
//! process's login offers it (`FlowUpdate::ReconnectOffer`), Yes reconnects
//! (`CtoA 14` alone) and No deletes it (an ordinary Play).

use std::sync::{Arc, Mutex, PoisonError};

use super::super::{FlowUpdate, ReconnectPersist};
use super::{FlowStage, PASSWORD, Rig, TestFlow, pump_until, sign_in};
use crate::session::reconnect_data::LocalRecord;

/// `CtoA 14` alone: the reconnect arm's write.
const RECONNECT: &[u16] = &[14];
/// `CtoA 14` then `CtoA 41`: an ordinary Play.
const PLAY: &[u16] = &[14, 41];
const BUILD: u32 = 0x98ff;
const MINUTES: u32 = 13_000_000;

/// A store in memory, shared between two flows (two runs).
#[derive(Clone, Default)]
struct Shared(Arc<Mutex<Option<Vec<u8>>>>);

impl LocalRecord for Shared {
    fn read(&self) -> Option<Vec<u8>> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
    fn write(&self, bytes: &[u8]) -> std::io::Result<()> {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(bytes.to_vec());
        Ok(())
    }
    fn delete(&self) -> std::io::Result<()> {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = None;
        Ok(())
    }
}

/// A flow over `store`, every zone explorable (the account join's
/// mission map 1, so the record is written, not deleted).
fn flow_with(store: &Shared, close_after_world: bool) -> TestFlow {
    let mut rig = Rig::new();
    rig.game.close_after_world = close_after_world;
    let (flow, _) = rig.build();
    flow.with_zone_kinds(crate::instance::ZoneKinds::new(vec![2; 4096]))
        .with_reconnect_persist(ReconnectPersist {
            store: Box::new(store.clone()),
            build_id: BUILD,
            minutes: Box::new(|| MINUTES),
        })
}

fn to_char_select(flow: &mut TestFlow) -> bool {
    sign_in(flow, PASSWORD);
    assert_eq!(
        pump_until(flow, |s| s == FlowStage::CharSelect),
        FlowStage::CharSelect
    );
    flow.take_updates()
        .iter()
        .any(|u| matches!(u, FlowUpdate::ReconnectOffer))
}

/// A first run drops its link in an explorable instance: the store keeps the
/// record.
fn dropped_run(store: &Shared) {
    let mut first = flow_with(store, true);
    assert!(!to_char_select(&mut first), "nothing kept yet");
    first.play(0).expect("play");
    pump_until(&mut first, |s| matches!(s, FlowStage::InWorld(_)));
    // The in-world loss keeps the account link (the timed prompt).
    let stage = pump_until(&mut first, |s| s == FlowStage::CharSelect);
    assert_eq!(stage, FlowStage::CharSelect);
    assert_eq!(
        store.read().map(|b| b.len()),
        Some(0x49),
        "written at the join"
    );
}

#[test]
fn the_next_runs_login_offers_the_kept_record_and_yes_reconnects() {
    let store = Shared::default();
    dropped_run(&store);
    let mut next = flow_with(&store, false);
    assert!(to_char_select(&mut next), "offered at the login");
    next.answer_reconnect(true).expect("yes");
    pump_until(&mut next, |s| {
        matches!(s, FlowStage::InWorld(_) | FlowStage::Login { .. })
    });
    assert_eq!(next.auth.flushes.last().map(Vec::as_slice), Some(RECONNECT));
}

#[test]
fn no_deletes_the_kept_record() {
    let store = Shared::default();
    dropped_run(&store);
    let mut next = flow_with(&store, false);
    assert!(to_char_select(&mut next));
    next.answer_reconnect(false).expect("no");
    assert_eq!(store.read(), None, "the record is deleted");
    next.play(0).expect("play");
    pump_until(&mut next, |s| {
        matches!(s, FlowStage::InWorld(_) | FlowStage::Login { .. })
    });
    assert_eq!(next.auth.flushes.last().map(Vec::as_slice), Some(PLAY));
}

#[test]
fn a_record_for_another_build_is_not_offered() {
    let store = Shared::default();
    dropped_run(&store);
    let mut bytes = store.read().expect("kept");
    bytes[1] ^= 1;
    store.write(&bytes).expect("write");
    let mut next = flow_with(&store, false);
    assert!(!to_char_select(&mut next));
}

/// [`flow_with`] whose game connects fail.
fn refusing_flow(store: &Shared) -> TestFlow {
    let mut rig = Rig::new();
    rig.game.refuse_connect = true;
    let (flow, _) = rig.build();
    flow.with_zone_kinds(crate::instance::ZoneKinds::new(vec![2; 4096]))
        .with_reconnect_persist(ReconnectPersist {
            store: Box::new(store.clone()),
            build_id: BUILD,
            minutes: Box::new(|| MINUTES),
        })
}

/// A reconnect whose game connect fails deletes the kept record: the next
/// sign-in offers nothing, not the dead instance until the window runs out.
#[test]
fn a_failed_reconnect_deletes_the_kept_record() {
    let store = Shared::default();
    dropped_run(&store);
    let mut next = refusing_flow(&store);
    assert!(to_char_select(&mut next), "offered at the login");
    next.answer_reconnect(true).expect("yes");
    pump_until(&mut next, |s| matches!(s, FlowStage::Login { .. }));
    assert_eq!(store.read(), None, "the failed attempt deletes it");
    let mut third = flow_with(&store, false);
    assert!(!to_char_select(&mut third), "nothing offered");
}

/// A reconnect whose game link closes before its map loads deletes the kept
/// record too.
#[test]
fn a_reconnect_lost_before_its_map_deletes_the_kept_record() {
    let store = Shared::default();
    dropped_run(&store);
    let mut next = flow_with(&store, false);
    assert!(to_char_select(&mut next));
    next.answer_reconnect(true).expect("yes");
    assert_eq!(next.stage(), FlowStage::Joining);
    // The game link closes before any map: the loss of a join.
    next.link_lost(super::super::FlowFailure::GameDisconnected);
    assert_eq!(store.read(), None);
    let mut third = flow_with(&store, false);
    assert!(!to_char_select(&mut third), "nothing offered");
}

/// A reconnect that reached its map and then lost its link keeps the record:
/// the next sign-in offers it again.
#[test]
fn a_reconnect_lost_after_its_map_still_offers() {
    let store = Shared::default();
    dropped_run(&store);
    let mut next = flow_with(&store, true);
    assert!(to_char_select(&mut next));
    next.answer_reconnect(true).expect("yes");
    pump_until(&mut next, |s| matches!(s, FlowStage::InWorld(_)));
    pump_until(&mut next, |s| s == FlowStage::CharSelect);
    assert!(store.read().is_some(), "kept for the loss after the map");
    let mut third = flow_with(&store, false);
    assert!(to_char_select(&mut third), "offered again");
}

/// A sign-out while the world leave waits for its answer is as deliberate as
/// the leave: the next sign-in offers nothing.
#[test]
fn a_sign_out_during_a_leave_deletes_the_kept_record() {
    let store = Shared::default();
    let mut flow = flow_with(&store, false);
    assert!(!to_char_select(&mut flow));
    flow.play(0).expect("play");
    pump_until(&mut flow, |s| matches!(s, FlowStage::InWorld(_)));
    assert!(store.read().is_some(), "written at the join");
    flow.leave_world().expect("the world admits a leave");
    assert_eq!(flow.stage(), FlowStage::LeavingWorld);
    flow.sign_out();
    assert_eq!(store.read(), None);
}
