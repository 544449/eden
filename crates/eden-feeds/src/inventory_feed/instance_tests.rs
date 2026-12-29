//! What an open prompt does when its item changes or its instance ends.

use eden_client::inventory::{BagId, InventoryUpdate, ItemOrder, PLAYER_INVENTORY_KIND, bag_type};
use eden_client::item_drop::DropSource;
use eden_ui::game::inventory::confirm::ConfirmChoice;
use eden_ui::game::{FrameId, Notify, Tree};

use super::InventoryHost;

const INV: u16 = 1;
/// The item that provides the belt pouch.
const POUCH: u32 = 40;

fn tree() -> Tree {
    eden_ui::game::test_support::tree([1280, 800])
}

/// A backpack and an empty belt pouch.
fn host() -> InventoryHost {
    let mut host = InventoryHost::default();
    assert!(host.store.apply(InventoryUpdate::Create {
        inventory: INV,
        kind: PLAYER_INVENTORY_KIND,
    }));
    for (index, item) in [(0, 0), (1, POUCH)] {
        assert!(host.store.apply(InventoryUpdate::AddBag {
            inventory: INV,
            bag_type: bag_type::INVENTORY,
            index,
            bag: BagId(u16::from(index) + 5),
            slots: 10,
            item,
        }));
    }
    host
}

/// Every frame under `id`.
fn below(tree: &Tree, id: FrameId, out: &mut Vec<FrameId>) {
    for &child in tree.children(id) {
        out.push(child);
        below(tree, child, out);
    }
}

/// Presses the Destroy prompt's Yes.
fn press_yes(tree: &mut Tree, host: &mut InventoryHost) {
    let mut frames = Vec::new();
    below(tree, tree.root(), &mut frames);
    let prompt = host.confirm.as_ref().expect("the prompt");
    let yes = frames
        .into_iter()
        .find(|&f| prompt.choice(Notify::Activated(f)) == Some(ConfirmChoice::Confirm))
        .expect("Yes");
    assert_eq!(host.on_notify(tree, None, Notify::Activated(yes)), None);
    assert!(host.confirm.is_none());
}

/// **Fails if** Yes orders the end of a bag that got an item while the
/// prompt was open, or refuses the empty one.
#[test]
fn yes_asks_again_whether_the_item_may_go() {
    let mut t = tree();
    let mut h = host();
    h.ask_destroy(&mut t, POUCH);
    press_yes(&mut t, &mut h);
    assert_eq!(
        std::mem::take(&mut h.commands),
        [ItemOrder::Destroy { item: POUCH }]
    );
    h.ask_destroy(&mut t, POUCH);
    assert!(h.store.apply(InventoryUpdate::Place {
        inventory: INV,
        item: 41,
        bag: BagId(6),
        slot: 0,
    }));
    press_yes(&mut t, &mut h);
    assert_eq!(h.commands, []);
}

/// Another instance: the Destroy and the drop prompts go and send nothing,
/// and a trade just ended is forgotten. **Fails if** one of them stays.
#[test]
fn a_new_instance_closes_the_prompts_and_sends_nothing() {
    let mut t = tree();
    let mut h = host();
    h.ground.set_map(Some(
        eden_client::agent_text::filter::MissionMap::Explorable,
    ));
    h.ask_destroy(&mut t, POUCH);
    let drop = |h: &mut InventoryHost, t: &mut Tree, count| {
        let source = DropSource::Item {
            item: 41,
            flags: 0,
            count,
        };
        h.ground.run(t, source, false, &mut h.commands);
    };
    h.ground.trade_closed();
    drop(&mut h, &mut t, 1);
    h.ground.assign(41, 9, 60.0);
    assert_eq!(h.commands, [], "after a trade the drop asks");
    assert!(h.ground.unnamed_confirm().is_some());
    h.new_instance(&mut t);
    assert!(h.confirm.is_none());
    assert!(h.ground.unnamed_confirm().is_none());
    assert_eq!(h.ground.reservation_owner(41), None);
    assert_eq!(h.commands, []);
    drop(&mut h, &mut t, 1);
    assert_eq!(
        h.commands,
        [ItemOrder::Drop {
            item: 41,
            quantity: 1
        }],
        "no recent trade"
    );
}
