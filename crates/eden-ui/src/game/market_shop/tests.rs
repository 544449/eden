#![allow(clippy::unwrap_used, reason = "test fixtures")]

use super::*;
use crate::game::{ScaleInputs, UiScale, UiScaleLevel};

fn tree_at(level: UiScaleLevel) -> Tree {
    let mut t = crate::game::test_support::tree([1280, 800]);
    t.set_scale(UiScale::new(
        ScaleInputs::desktop(level),
        &crate::game::test_support::heights(),
        [1280, 800],
    ));
    t
}

fn on_screen(t: &Tree, id: FrameId) -> bool {
    let r = t.rect(id).unwrap();
    let [sw, sh] = t.scale().screen;
    r.x >= -1e-3 && r.y >= -1e-3 && r.right() <= sw + 1e-3 && r.bottom() <= sh + 1e-3
}

fn fields() -> ShopFields {
    ShopFields {
        name: "Ruby".encode_utf16().collect(),
        description: "Two\nlines".encode_utf16().collect(),
        quantity: 3,
        currency: 1,
        price: 5,
    }
}

/// Catches either window, or one of its rows, off a 1280 × 800 screen at some
/// interface size, or the buttons leaving the client area.
#[test]
fn both_windows_fit_the_screen_at_every_interface_size() {
    for level in UiScaleLevel::ALL {
        let mut t = tree_at(level);
        let mut shop = MyShopWindow::open(&mut t);
        let key = StringKey::Id(0);
        let rows = vec![
            ShopRowView {
                name: key,
                quantity: key,
                price: key,
            };
            12
        ];
        shop.set_rows(&mut t, &rows);
        assert!(on_screen(&t, shop.window), "{level:?}: My Shop");
        let win = t.rect(shop.window).unwrap();
        for id in [shop.add, shop.close, shop.verify] {
            let r = t.rect(id).unwrap();
            assert!(
                r.bottom() <= win.bottom() && r.right() <= win.right(),
                "{level:?}"
            );
        }
        let edit = shop.row(0).unwrap()[3];
        assert!(t.rect(edit).unwrap().right() <= t.rect(shop.view).unwrap().right());
        let mut item = ShopItemWindow::open(&mut t, false, &fields());
        item.set_lines(&mut t, &vec![(key, None); 20]);
        assert!(on_screen(&t, item.window), "{level:?}: the item window");
        let win = t.rect(item.window).unwrap();
        for id in [
            item.save,
            item.cancel,
            item.remove.unwrap(),
            item.price.1[1],
        ] {
            let r = t.rect(id).unwrap();
            assert!(
                r.bottom() <= win.bottom() && r.right() <= win.right(),
                "{level:?}"
            );
        }
    }
}

/// Catches My Shop's clicks not reaching the host, an "Edit" of a hidden row
/// taken, "Verify Shop" shown when verified, or the empty line shown with
/// items.
#[test]
fn my_shop_routes_its_clicks_and_shows_its_state() {
    let mut t = crate::game::test_support::tree([1280, 800]);
    let mut w = MyShopWindow::open(&mut t);
    assert!(t.visible(w.verify) && t.visible(w.empty));
    w.set_status(&mut t, true);
    assert!(!t.visible(w.verify));
    let key = StringKey::Id(0);
    let row = ShopRowView {
        name: key,
        quantity: key,
        price: key,
    };
    w.set_rows(&mut t, &[row, row]);
    assert!(!t.visible(w.empty));
    let edit1 = w.row(1).unwrap()[3];
    assert_eq!(
        w.on_notify(Notify::Activated(edit1)),
        Some(MyShopAction::Edit(1))
    );
    w.set_rows(&mut t, &[row]);
    assert_eq!(w.on_notify(Notify::Activated(edit1)), None, "hidden");
    assert_eq!(
        w.on_notify(Notify::Activated(w.verify)),
        Some(MyShopAction::Verify)
    );
    assert_eq!(
        w.on_notify(Notify::Activated(w.add)),
        Some(MyShopAction::Add)
    );
    assert_eq!(
        w.on_notify(Notify::Activated(w.close)),
        Some(MyShopAction::Close)
    );
    assert_eq!(
        w.on_notify(Notify::CloseClicked(w.window)),
        Some(MyShopAction::Close)
    );
}

/// Catches the fields not read back as opened, a step not moving its box by one
/// (nor stopping at 0), "Remove Item" on a new item, or a button not routed.
#[test]
fn the_item_window_keeps_its_fields_and_routes_its_buttons() {
    let mut t = crate::game::test_support::tree([1280, 800]);
    let w = ShopItemWindow::open(&mut t, false, &fields());
    let mut want = fields();
    want.description = "Two lines".encode_utf16().collect();
    assert_eq!(w.fields(&mut t), want, "a line break shows as a space");
    let [minus, plus] = w.quantity.1;
    assert_eq!(
        w.on_notify(&mut t, Notify::Activated(plus)),
        Some(ShopItemAction::Consumed)
    );
    assert_eq!(w.fields(&mut t).quantity, 4);
    for _ in 0..6 {
        let _ = w.on_notify(&mut t, Notify::Activated(minus));
    }
    assert_eq!(w.fields(&mut t).quantity, 0);
    let _ = w.on_notify(&mut t, Notify::Activated(w.price.1[0]));
    assert_eq!(w.fields(&mut t).price, 4);
    assert_eq!(
        w.on_notify(&mut t, Notify::Activated(w.save)),
        Some(ShopItemAction::Save)
    );
    assert_eq!(
        w.on_notify(&mut t, Notify::Activated(w.remove.unwrap())),
        Some(ShopItemAction::Remove)
    );
    assert_eq!(
        w.on_notify(&mut t, Notify::CloseClicked(w.window)),
        Some(ShopItemAction::Cancel)
    );
    w.close(&mut t);
    let new = ShopItemWindow::open(&mut t, true, &fields());
    assert!(new.remove.is_none());
}
