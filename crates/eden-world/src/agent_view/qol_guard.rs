//! The agent view's last word on a selection. The world
//! UI types every drawn agent each frame ([`super::AgentLook::refused`],
//! `eden_client::qol::select_guard`); an agent it refused is never a pick
//! candidate (`Candidate::rank = None`, so neither clicked nor hovered) and never sent
//! as `CtoS 193` (`Live::select_drawn`, every selection path's one sender: a world
//! click, a name tag, a party bar, a compass or mission map dot, the tab cycle, chat
//! `/target`, hotkeys, the dev menu).
//!
//! In a live session an agent the UI has not typed yet is not selected either
//! (the client always knows an agent's class; Eden waits one frame). Offline
//! sets (no session) select as before.

use eden_client::pick::walk::AgentTarget;
use eden_client::qol::select_guard::{GadgetWords, gadget_pickable};

use super::selection::AgentLook;

/// Whether a selection of the agent with this `look` may go out; `live`: a
/// session is attached; `gadget`: a gadget's last `277` state word
/// and its class's word (`select_guard::gadget_pickable`), neither for any
/// other agent; `picking_up`: a ground item someone is picking up
/// (`select_guard::Pickups`: the client refuses it).
pub(super) fn may_select(
    look: Option<&AgentLook>,
    live: bool,
    gadget: GadgetWords,
    picking_up: bool,
) -> bool {
    !picking_up && gadget_pickable(gadget) && look.map_or(!live, |l| !l.refused)
}

/// The pick-type test failed: the agent is no pick candidate (`rank = None`).
pub(super) fn apply(
    target: &mut AgentTarget,
    look: Option<&AgentLook>,
    gadget: GadgetWords,
    picking_up: bool,
) {
    if picking_up || look.is_some_and(|l| l.refused) || !gadget_pickable(gadget) {
        target.candidate.rank = None;
    }
}

#[cfg(test)]
mod tests {
    use super::super::Live;
    use super::super::selection::AgentLook;
    use super::may_select;
    use eden_client::game_order::GameOrder;
    use eden_client::inventory::ItemOrder;
    use eden_client::qol::select_guard::GadgetWords;

    fn sent(live: &Live) -> Vec<u32> {
        live.orders
            .iter()
            .filter_map(|o| match o {
                ItemOrder::Game(GameOrder::AgentSelection { active, .. }) => Some(*active),
                _ => None,
            })
            .collect()
    }

    /// A refused agent (a minipet's class) is not selected and queues no
    /// `CtoS 193`; a typed selectable one does. Fails when `select_drawn` has
    /// no guard.
    #[test]
    fn a_refused_agent_is_never_sent() {
        let mut live = Live::default();
        let refused = AgentLook {
            refused: true,
            ..AgentLook::default()
        };
        live.looks.insert(7, refused);
        live.looks.insert(8, AgentLook::default());
        live.select_target(7);
        assert!(sent(&live).is_empty(), "the minipet");
        assert_eq!(live.selection.agent, None);
        live.select_target(8);
        assert_eq!(sent(&live), [8]);
    }

    /// Agent 7 as a pick candidate, before `apply`.
    fn target() -> eden_client::pick::walk::AgentTarget {
        let cylinder = eden_assets::model::collision::BoundingCylinder {
            radius: 20.0,
            top: 100.0,
            bottom: 0.0,
        };
        eden_client::pick::walk::AgentTarget::living_character(7, [0.0, 0.0, 0.0], cylinder, 1.0)
    }

    /// A view in which agents 7 and 8 passed their looks.
    fn two_looked() -> Live {
        let mut live = Live::default();
        live.looks.insert(7, AgentLook::default());
        live.looks.insert(8, AgentLook::default());
        live
    }

    /// A refused agent is no pick candidate: no click, no hover (both read
    /// `Live::agent_targets`). Fails when `apply` keeps the rank.
    #[test]
    fn a_refused_agent_is_no_pick_candidate() {
        let mut t = target();
        super::apply(
            &mut t,
            Some(&AgentLook::default()),
            GadgetWords::default(),
            false,
        );
        assert_eq!(t.candidate.rank, Some(0.0));
        let refused = AgentLook {
            refused: true,
            ..AgentLook::default()
        };
        super::apply(&mut t, Some(&refused), GadgetWords::default(), false);
        assert_eq!(t.candidate.rank, None);
    }

    /// Untyped: refused in a live session, as before offline.
    #[test]
    fn an_untyped_agent_waits_in_a_live_session() {
        let none = GadgetWords::default();
        assert!(!may_select(None, true, none, false));
        assert!(may_select(None, false, none, false));
        let ok = AgentLook::default();
        assert!(may_select(Some(&ok), true, none, false));
    }

    /// A drawn gadget whose last `277` state has bit `0x20`
    /// (unselectable) is no pick candidate and queues no
    /// `CtoS 193`, though its look passed; in state `0x1f` it is selected.
    /// Fails when `select_drawn` passes no gadget state.
    #[test]
    fn an_unselectable_gadget_is_never_picked_nor_sent() {
        let mut live = two_looked();
        let state = |s| GadgetWords {
            state: Some(s),
            class: None,
        };
        live.gadgets = vec![(7, state(0x21)), (8, state(0x1f))];
        live.select_target(7);
        assert!(sent(&live).is_empty(), "the unselectable gadget");
        live.select_target(8);
        assert_eq!(sent(&live), [8]);
        let mut t = target();
        super::apply(&mut t, Some(&AgentLook::default()), state(0x21), false);
        assert_eq!(t.candidate.rank, None);
    }

    /// A drawn gadget of an invisible class (class word 1 in `264`) is no pick
    /// candidate and queues no `CtoS 193` in a selectable state, though its
    /// look passed; a class word with `& 6` is selected. Fails when
    /// `may_select` / `apply` test `gadget_selectable(gadget.state)` only.
    #[test]
    fn an_invisible_gadget_class_is_never_picked_nor_sent() {
        use eden_client::qol::select_guard::GADGET_CLASS_INVISIBLE;
        let mut live = two_looked();
        let class = |c| GadgetWords {
            state: Some(0x1),
            class: Some(c),
        };
        live.gadgets = vec![(7, class(GADGET_CLASS_INVISIBLE)), (8, class(0x6))];
        live.select_target(7);
        assert!(sent(&live).is_empty(), "the invisible class");
        live.select_target(8);
        assert_eq!(sent(&live), [8]);
        let mut t = target();
        super::apply(&mut t, Some(&AgentLook::default()), class(0x6), false);
        assert_eq!(t.candidate.rank, Some(0.0));
        super::apply(
            &mut t,
            Some(&AgentLook::default()),
            class(GADGET_CLASS_INVISIBLE),
            false,
        );
        assert_eq!(t.candidate.rank, None);
    }

    /// A drawn ground item someone is picking up (`345`) is no pick candidate
    /// and queues no `CtoS 193`, though its look passed; the item beside it is
    /// selected; once its row goes (the frame's `resolve` without it) a later
    /// agent in that place is selectable again. Fails when `may_select` ignores
    /// `picking_up` (7 sent), `apply` ignores it (rank kept) or `select_drawn`
    /// passes `false` (7 sent).
    #[test]
    fn an_item_being_picked_up_is_never_picked_nor_sent() {
        let mut live = two_looked();
        live.pickups.picked_up(0x4411);
        live.pickups.resolve([(7, 0x4411), (8, 0x4412)]);
        live.select_target(7);
        assert!(sent(&live).is_empty(), "the item being picked up");
        assert_eq!(live.selection.agent, None);
        live.select_target(8);
        assert_eq!(sent(&live), [8]);
        let mut t = target();
        super::apply(
            &mut t,
            Some(&AgentLook::default()),
            GadgetWords::default(),
            live.pickups.refuses(7),
        );
        assert_eq!(t.candidate.rank, None);
        live.pickups.resolve([(8, 0x4412)]);
        live.select_target(7);
        assert_eq!(sent(&live), [8, 7], "its row went");
    }

    /// **A DROPPED ITEM IS CLICKED AGAIN**: picked up (`345`), refused; the
    /// server adds it again (drop, same agent and item ids, `Pickups::forget`
    /// from the agent feed), and a click selects it (`CtoS 193`). Fails when
    /// the pair is kept refused while drawn.
    #[test]
    fn a_dropped_item_is_selected_by_a_click_again() {
        let mut live = Live::default();
        live.looks.insert(7, AgentLook::default());
        live.pickups.picked_up(0x4411);
        live.pickups.resolve([(7, 0x4411)]);
        live.select_target(7);
        assert!(sent(&live).is_empty(), "being picked up");
        live.pickups.forget(7);
        live.pickups.resolve([(7, 0x4411)]);
        live.select_target(7);
        assert_eq!(sent(&live), [7], "dropped again: selected");
    }

    /// The agent view's gadget words join each gadget row to its
    /// own `277` word (by agent) and its class's word (by the row's model id,
    /// the class); a non-gadget row is not one. Fixture: agent ids and class
    /// ids differ, and the NPC row shares the gadget's model id. Fails when the
    /// class is looked up by `row.id`.
    #[test]
    fn the_drawn_gadgets_carry_their_class_word() {
        use eden_client::agent_model::AgentKinds;
        use eden_client::world::{AgentId, AgentKind, AgentSnapshot, WorldSnapshot};
        use eden_pathing::MapPoint;
        let row = |id: u32, model_id: u32, kind: AgentKind| AgentSnapshot {
            id: AgentId(id),
            model_id,
            kind,
            flags: 0,
            point: MapPoint::new(0.0, 0.0, 0),
            z: Some(0.0),
            facing: 0.0,
            direction: [1.0, 0.0],
            velocity: [0.0; 2],
            moving: false,
            movement_animation: None,
            radius: 0.0,
        };
        let mut kinds = AgentKinds::default();
        kinds.set_gadget_state(5, 0x1f);
        kinds.set_gadget_class_word(0x40, 1);
        kinds.set_gadget_class_word(5, 6);
        let snapshot = WorldSnapshot {
            time_ms: 0,
            agents: vec![
                row(5, 0x40, AgentKind::Gadget(2)),
                row(6, 0x41, AgentKind::Gadget(2)),
                row(7, 0x40, AgentKind::Living),
            ],
        };
        assert_eq!(
            super::super::drawn_gadgets(&snapshot, &kinds),
            [
                (
                    5,
                    GadgetWords {
                        state: Some(0x1f),
                        class: Some(1)
                    }
                ),
                (6, GadgetWords::default()),
            ]
        );
    }

    /// Marking the selected gadget unselectable
    /// drops its selected look (its primary selection cleared: no ring, no
    /// overlay clock) and nothing else: the selection stays and no `CtoS 193`
    /// goes. The bit clearing brings nothing back, nor does selecting it
    /// again (the same target changes nothing); a changed selection does. Fails
    /// when `unselectable_look` does nothing (shown), the drop clears
    /// `selection.agent`, `select` does not reset `unshown` on a change (8
    /// unshown), or `unselectable_look` resets `unshown` when the bit clears.
    #[test]
    fn a_gadget_turning_unselectable_loses_its_ring_not_its_selection() {
        let mut live = two_looked();
        let state = |s| GadgetWords {
            state: Some(s),
            class: None,
        };
        live.gadgets = vec![(7, state(0x1))];
        live.select_target(7);
        live.unselectable_look();
        assert_eq!(live.selection.shown(), Some(7));
        live.gadgets = vec![(7, state(0x21))];
        live.unselectable_look();
        assert_eq!(live.selection.agent, Some(7), "the selection stays");
        assert_eq!(live.selection.shown(), None, "no ring");
        live.selection.frame(0.25, |_| true);
        assert_eq!(live.selection.clock.seconds(), 0.0, "no overlay");
        live.gadgets = vec![(7, state(0x1))];
        live.unselectable_look();
        live.select_target(7);
        assert_eq!(
            live.selection.shown(),
            None,
            "the bit clearing restores nothing"
        );
        assert_eq!(sent(&live), [7], "no CtoS 193 for the drop");
        live.select_target(8);
        assert_eq!(live.selection.shown(), Some(8));
        assert_eq!(sent(&live), [7, 8]);
    }
}
