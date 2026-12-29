//! The hair stylist's host: kind 3 opens it, every control but the confirm
//! box's yes sends nothing, and the switch off sends nothing at all.

use eden_client::game_order::GameOrder;
use eden_link::game::{ItemMessage, MiscMessage};
use eden_ui::game::Tree;
use eden_ui::game::hair_stylist::HairNotify;

use super::{FEATURE_EXTREME, FEATURE_MAKEOVER, HairHost, INTERACT_HAIR};
use crate::world_ui::test_support::plain_1280x800 as tree;

/// A Warrior's appearance word (the Armory restyle tests').
const WARRIOR: u32 = 0x10_0000;

fn worn() -> u32 {
    WARRIOR
}

fn opened(live: bool) -> (Tree, HairHost) {
    let mut t = tree();
    let mut h = HairHost::new(live);
    h.set_worn(Some(worn()));
    for (feature, a) in [(FEATURE_MAKEOVER, 1_u16), (FEATURE_EXTREME, 1)] {
        h.pump(&ItemMessage::Account(MiscMessage::AccountFeature {
            feature: u16::try_from(feature).unwrap_or(0),
            values: [a, 0],
        }));
    }
    h.pump(&ItemMessage::InteractUi {
        agent: 7,
        kind: INTERACT_HAIR,
        flags: 0,
    });
    h.frame(&mut t, None);
    (t, h)
}

/// Kind 3 opens the window; picks, the size, both checks, Random, an
/// expand, Apply's press and the confirm box's no all send nothing.
///
/// Fails when Apply's press pushes the order.
#[test]
fn the_hair_stylist_sends_nothing_but_the_yes() {
    let (mut t, mut h) = opened(true);
    assert!(h.is_open(), "kind 3 opens it");
    for n in [
        HairNotify::Pick { pick: 1, index: 1 },
        HairNotify::Height(3),
        HairNotify::Extreme(true),
        HairNotify::Extreme(false),
        HairNotify::Helm(false),
        HairNotify::Random,
        HairNotify::Apply,
    ] {
        h.apply(&mut t, n);
        h.frame(&mut t, None);
        assert!(h.take_orders().is_empty(), "{n:?}");
    }
    assert!(h.confirm.is_some(), "Apply asks first");
}

/// The confirm box's yes sends one `SetAppearance` with the previewed word
/// and closes the window.
#[test]
fn the_yes_sends_the_previewed_look() {
    let (mut t, mut h) = opened(true);
    h.apply(&mut t, HairNotify::Pick { pick: 1, index: 1 });
    let look = h.look;
    h.apply(&mut t, HairNotify::Apply);
    h.transform(&mut t);
    assert_eq!(
        h.take_orders(),
        [GameOrder::SetAppearance {
            appearance: look.expect("a look")
        }]
    );
    assert!(!h.is_open());
}

/// With the switch off (not the mock) Apply shows the plain message and
/// nothing is ever sent, not even through a yes.
///
/// Fails when the switch is ignored.
#[test]
fn switched_off_nothing_is_sent() {
    let (mut t, mut h) = opened(false);
    h.apply(&mut t, HairNotify::Pick { pick: 0, index: 1 });
    h.apply(&mut t, HairNotify::Apply);
    assert!(h.note.is_some(), "the plain message");
    assert!(h.confirm.is_none(), "no confirm box");
    h.transform(&mut t);
    assert_eq!(h.take_orders().len(), 0);
}
