//! From `ui_flow/world_feed.rs`.

use eden_client::session::flow::MoveCommand;
use eden_client::world::control::OrderRotate;

use crate::ui_flow::world_feed::WorldFeed;

/// Orders given outside the world are dropped, not held for the next
/// instance (where their coordinates would walk the player toward a
/// point of the old map); in the world they go out. **Fails if** the
/// queue is left untouched outside the world.
#[test]
fn orders_given_outside_the_world_are_dropped() {
    let world = WorldFeed::default();
    let turn = || {
        MoveCommand::Rotate(OrderRotate {
            angle: 1.0,
            rate: 1.0,
        })
    };
    world.world.push_moves([turn()]);
    let none: [eden_client::session::flow::MoveCommand; 0] = [];
    assert_eq!(crate::ui_flow::moves_for_link(false, &world), none);
    assert!(world.take_moves().is_empty(), "dropped, not kept");
    world.world.push_moves([turn()]);
    assert_eq!(crate::ui_flow::moves_for_link(true, &world).len(), 1);
}
