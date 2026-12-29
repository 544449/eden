#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    reason = "test fixtures over small literals"
)]

use eden_client::keybinds::KeyBinds;
use eden_client::keybinds::gamepad::{Binding, DEFAULT_SETS};
use eden_client::keybinds::names::KeyNames;
use eden_client::options::OptionsPrefs;

use super::super::keys::KeysData;
use super::super::{OptionsContext, OptionsWindow};
use crate::game::widgets::drop_list::DropList;
use crate::game::{FrameId, Notify, Tree};

/// D-up.
const D_UP: usize = 15;
/// A.
const A: usize = 1;

fn tree() -> Tree {
    crate::game::test_support::stepped_tree([1280, 720])
}

/// Synthetic names: every action `0x80..0x12a` named, so action `a` is the
/// drop lists' row `a - 0x80 + 1` and the pad-only ones follow.
fn data() -> KeysData {
    let actions: Vec<u8> = (0..0xaau32)
        .flat_map(|i| [0x1000 + i, 0x2000 + i])
        .flat_map(u32::to_le_bytes)
        .collect();
    let key_ids: Vec<u8> = (0..0x75u32)
        .flat_map(|i| (0x3000 + i).to_le_bytes())
        .collect();
    KeysData {
        names: KeyNames::from_tables(&actions, &key_ids),
        binds: KeyBinds::defaults(),
        defaults: KeyBinds::defaults(),
    }
}

fn pick(t: &mut Tree, w: &mut OptionsWindow, prefs: &mut OptionsPrefs, id: FrameId, row: u32) {
    t.control_mut::<DropList>(id)
        .unwrap()
        .set_selected(row as usize);
    w.notify(t, prefs, Notify::Selected { id, index: row });
}

fn selected(t: &mut Tree, id: FrameId) -> usize {
    t.control_mut::<DropList>(id).unwrap().selected()
}

/// The pad rows show the LT set's D-up (tap `0xa0` / hold `0xfd`); a hold
/// set to `(none)` makes the press a plain `0xa0`; a pad-only action is
/// offered; the pad's "Restore Defaults" puts back the client's tables
/// and the keys' one leaves the pad alone. Fails when the set list is not read
/// (the base set's D-up shown), or the keys' restore resets the pad.
#[test]
fn the_pad_rows_rebind_a_button_and_restore_the_client_tables() {
    let mut t = tree();
    let mut prefs = OptionsPrefs::new();
    let context = OptionsContext {
        pregame: false,
        tab: 3,
        category: 0,
    };
    let mut w = OptionsWindow::open(&mut t, None, &prefs, context, Vec::new(), Some(data()));
    let pane = &w.keys.as_ref().expect("the pane").1;
    let pad = pane.pad();
    let (set_list, restore, keys_restore) =
        (pad.set_list(), pad.restore_button(), pane.restore_button());
    let (up_press, hold) = pad.drops(D_UP).expect("D-up");
    let (a_press, _) = pad.drops(A).expect("A");
    // Base set: tap 0xcb / hold 0xa0.
    assert_eq!(selected(&mut t, up_press), 0xcb - 0x80 + 1);
    pick(&mut t, &mut w, &mut prefs, set_list, 1);
    assert_eq!(selected(&mut t, up_press), 0xa0 - 0x80 + 1);
    assert_eq!(selected(&mut t, hold), 0xfd - 0x80 + 1);
    pick(&mut t, &mut w, &mut prefs, hold, 0);
    let binds = w.take_binds().expect("changed");
    let plain = Binding {
        key: 0xa0,
        tap: 0,
        hold: 0,
    };
    assert_eq!(binds.pad()[1][D_UP], plain);
    assert_eq!(binds.pad()[0], DEFAULT_SETS[0], "the base set stays");
    // The first pad-only action: 0x12c, after the 0xaa client ones.
    pick(&mut t, &mut w, &mut prefs, a_press, 0xaa + 1);
    let binds = w.take_binds().expect("changed");
    assert_eq!(binds.pad()[1][A].key, 0x12c);
    // The keys' restore keeps the pad; the pad's restores it.
    w.notify(&mut t, &mut prefs, Notify::Activated(keys_restore));
    let binds = w.take_binds().expect("changed");
    assert_eq!(binds.pad()[1][D_UP], plain);
    w.notify(&mut t, &mut prefs, Notify::Activated(restore));
    let binds = w.take_binds().expect("changed");
    assert_eq!(binds.pad(), &DEFAULT_SETS);
    assert_eq!(selected(&mut t, hold), 0xfd - 0x80 + 1);
    w.close(&mut t);
}
