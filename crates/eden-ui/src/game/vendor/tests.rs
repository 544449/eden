use super::*;

/// Every control the pages place is in Eden's own layout.
#[test]
fn the_plain_layout_holds_every_placed_control() {
    let forms = PLAIN.forms();
    for kind in [
        PageKind::Buy,
        PageKind::Sell,
        PageKind::TradeBuy,
        PageKind::TradeSell,
    ] {
        let (list, detail, action) = kind.parts();
        let page = forms.form(kind.form()).expect("page form");
        for ctl in ["TxtHelp", "BtnExit", list, detail, action] {
            assert!(page.control(ctl).is_some(), "{} {ctl}", kind.form());
        }
        let row = forms.form(kind.row_form()).expect("row form");
        assert!(row.control("TxtName").is_some() && row.control("Gold").is_some());
        let d = forms.form(kind.detail_form()).expect("detail form");
        // The trader's details have no quantity; its pages a quote button.
        assert_eq!(d.control("QuantityEdit").is_some(), !kind.is_trader());
        assert!(d.control("TxtDesc").is_some(), "{}", kind.detail_form());
        assert_eq!(page.control("BtnRequestQuote").is_some(), kind.is_trader());
    }
    assert!(
        forms
            .form("VnPlayerInventory")
            .and_then(|f| f.control("ListItems"))
            .is_some()
    );
}

/// A window kept for a new NPC's session shows that NPC's name and only its
/// tabs, with their captions. Fails if `update` only appends tabs and keeps
/// the title: the old "Buy" / "Sell" tabs and the old name stay.
#[test]
fn a_new_session_takes_its_title_and_tabs() {
    let forms = PLAIN.forms();
    let mut tree = tree();
    let mut w = VendorWindow::open(&mut tree, Some(forms), &view(PageKind::Buy));
    let old = w.tabs.clone();
    let mut v = view(PageKind::TradeBuy);
    v.title = StringKey::Id(3);
    v.tabs = vec![PageKind::TradeBuy];
    v.active = 0;
    w.update(&mut tree, Some(forms), &v);
    assert_eq!(w.tab_kinds, [PageKind::TradeBuy]);
    assert_eq!(w.tabs.len(), 1);
    assert!(
        old.iter().all(|&id| tree.rect(id).is_none()),
        "the old tabs go"
    );
    let title = tree
        .control_mut::<Window>(w.window)
        .and_then(|win| win.title_key());
    assert_eq!(title, Some(StringKey::Id(3)));
}

/// `TxtDesc` sits under the name at its form rect while a description
/// is given, and hides for an empty one.
#[test]
fn the_detail_places_the_description() {
    let forms = PLAIN.forms();
    let mut tree = tree();
    let mut v = view(PageKind::Buy);
    v.active = 0;
    let mut w = VendorWindow::open(&mut tree, Some(forms), &v);
    let desc = w.page.detail_desc;
    assert!(tree.visible(desc));
    let r = tree.rect(desc).expect("placed");
    let name = tree.rect(w.page.detail_name).expect("placed");
    assert!(r.y >= name.y + name.h && r.h > 0.0, "{r:?} under {name:?}");
    v.page.detail_desc = None;
    w.update(&mut tree, Some(forms), &v);
    assert!(!tree.visible(desc));
}

/// The detail's name stands right of its picture, up to the quantity.
/// **Fails if** the name starts at the detail's left edge, over the picture.
#[test]
fn the_details_name_is_beside_its_picture() {
    let forms = PLAIN.forms();
    for (kind, active) in [(PageKind::Buy, 0), (PageKind::Sell, 1)] {
        let mut tree = tree();
        let mut v = view(kind);
        v.active = active;
        let w = VendorWindow::open(&mut tree, Some(forms), &v);
        let rect = |id| tree.rect(id).expect("placed");
        let (icon, name) = (rect(w.page.detail_icon), rect(w.page.detail_name));
        assert!(name.x >= icon.right(), "{kind:?}: {name:?} over {icon:?}");
        assert!(
            name.right() <= rect(w.page.quantity).x,
            "{kind:?}: {name:?}"
        );
    }
}

/// The quantity edit is the quantity frame's `Edit` (`[VnQuantity]`) inside
/// the detail's `QuantityEdit`, on the buy and the sell side: lower than the
/// frame and centred down it, between the label and the spinner. Fails with the
/// edit at the whole `QuantityEdit` rect.
#[test]
fn the_quantity_edit_is_the_quantity_frames_edit() {
    let forms = PLAIN.forms();
    for (kind, active) in [(PageKind::Buy, 0), (PageKind::Sell, 1)] {
        let mut tree = tree();
        let mut v = view(kind);
        v.active = active;
        let w = VendorWindow::open(&mut tree, Some(forms), &v);
        let detail = tree.rect(w.page.detail).expect("detail");
        let q = form_rect(
            forms,
            kind.detail_form(),
            "QuantityEdit",
            [detail.w, detail.h],
            [0.0; 2],
            tree.scale().screen,
        )
        .expect("QuantityEdit");
        let edit = tree.rect(w.page.quantity).expect("placed");
        assert!(edit.h < q.h, "{kind:?} {edit:?} in {q:?}");
        // No `t`/`b` lock keeps the edit centred.
        let mid = (q.h - edit.h) / 2.0;
        assert!(
            (edit.y - q.y - mid).abs() <= 1.0,
            "{kind:?} {edit:?} in {q:?}"
        );
        let label = tree.rect(w.page.quantity_label).expect("label");
        let spin = tree.rect(w.page.quantity_spin).expect("spinner");
        assert!((label.x - q.x).abs() < 1e-3, "{label:?} in {q:?}");
        assert!((spin.right() - q.right()).abs() < 1e-3, "{spin:?} in {q:?}");
        assert!(
            label.right() <= edit.x && edit.right() <= spin.x,
            "{kind:?} {edit:?}"
        );
        assert!(tree.visible(w.page.quantity_label) && tree.visible(w.page.quantity_spin));
    }
}

/// Typing: the edit's change reads its text (empty or 0 read 0, for the
/// host's set rule) and the text stays as typed while the edit holds the
/// key focus, whatever the value; losing the focus writes the value back; a
/// spinner arrow, which reaches the host as the quantity's spin (top arrow
/// up), writes it at once. Fails if the value is written back every frame, or
/// the spinner's notify is not taken.
#[test]
fn a_typed_quantity_stays_as_typed_until_the_edit_loses_the_focus() {
    let forms = PLAIN.forms();
    let mut tree = tree();
    let mut v = view(PageKind::Buy);
    v.active = 0;
    let mut w = VendorWindow::open(&mut tree, Some(forms), &v);
    let id = w.page.quantity;
    let text = |tree: &mut Tree| {
        tree.control_mut::<EditBox>(id)
            .map_or_default(|e| String::from_utf16_lossy(e.typed_units()))
    };
    tree.set_key_focus(Some(id));
    for (typed, read) in [("", 0), ("0", 0), ("12", 12)] {
        if let Some(e) = tree.control_mut::<EditBox>(id) {
            let _ = e.set_text(&typed.encode_utf16().collect::<Vec<_>>());
        }
        assert_eq!(
            w.notify(&mut tree, Notify::EditChanged(id)),
            VendorNotify::Quantity(read)
        );
        // The host's set rule makes 0 the maximum (40); the text stays.
        v.page.quantity = if read == 0 { 40 } else { read };
        w.update(&mut tree, Some(forms), &v);
        assert_eq!(text(&mut tree), typed);
    }
    tree.set_key_focus(None);
    w.update(&mut tree, Some(forms), &v);
    assert_eq!(text(&mut tree), "12");
    tree.set_key_focus(Some(id));
    let _ = w.notify(&mut tree, Notify::EditChanged(id));
    let id = w.page.quantity_spin;
    let up = super::super::inventory::gold::spin::UP;
    let down = super::super::inventory::gold::spin::DOWN;
    assert_eq!(
        w.notify(&mut tree, Notify::Selected { id, index: down }),
        VendorNotify::QuantitySpin(false)
    );
    assert_eq!(
        w.notify(&mut tree, Notify::Selected { id, index: up }),
        VendorNotify::QuantitySpin(true)
    );
    v.page.quantity = 13;
    w.update(&mut tree, Some(forms), &v);
    assert_eq!(text(&mut tree), "13");
}

/// The crafter's quantity frame places `[VnQuantity]` too: the label at its
/// left, the lower edit, the spinner at its right, inside the frame left of
/// the cost column, all shown. Fails with the crafter's edit placed alone at
/// the frame (no label, no spinner).
#[test]
fn the_crafters_quantity_frame_has_its_label_edit_and_spinner() {
    let mut tree = tree();
    let mut res = crate::game::test_support::resources();
    let mut view = view(PageKind::Craft);
    view.tabs = vec![PageKind::Craft];
    view.active = 0;
    view.page.quantity_shown = true;
    view.page.detail_craft = Some(craft::CraftView {
        cells: [None; 4],
        stat: None,
    });
    let mut w = VendorWindow::open(&mut tree, None, &view);
    w.measure(&mut tree, &mut res);
    assert!(tree.visible(w.page.quantity_label) && tree.visible(w.page.quantity_spin));
    let e = tree.rect(w.page.quantity).expect("edit");
    let l = tree.rect(w.page.quantity_label).expect("label");
    let s = tree.rect(w.page.quantity_spin).expect("spinner");
    assert!(e.w > 0.0 && e.h < s.h && e.y > s.y, "{s:?} {e:?}");
    assert!(l.right() <= e.x && e.right() <= s.x, "{l:?} {e:?} {s:?}");
}

/// A bag button's cells: the base by bag, the state bits.
#[test]
fn bag_cells_follow_the_art_switch() {
    use eden_client::vendor::bags::EQUIPPED;
    assert_eq!(bag_image(0, true, false, false), 0);
    assert_eq!(
        bag_image(4, true, false, true),
        2,
        "bag 4 shares bag 0's cells"
    );
    assert_eq!(bag_image(1, false, true, true), 5, "disabled wins");
    assert_eq!(bag_image(2, true, true, true), 11);
    assert_eq!(bag_image(3, true, true, false), 13);
    assert_eq!(bag_image(EQUIPPED, true, false, true), 18);
    assert!(bag_image(EQUIPPED, true, true, true) < 20, "20 cells");
}

fn tree() -> Tree {
    crate::game::test_support::tree([1024, 768])
}

fn view(kind: PageKind) -> VendorView {
    let row = RowView {
        item: 7,
        name: StringKey::Id(1),
        icon: None,
        price: 10,
        count: Some(2),
        craft: None,
    };
    VendorView {
        title: StringKey::Id(2),
        tabs: vec![PageKind::Buy, PageKind::Sell],
        active: 1,
        page: PageView {
            kind,
            rows: vec![row, RowView { item: 8, ..row }],
            selected: Some(0),
            quantity: 1,
            quantity_shown: true,
            action_enabled: true,
            gold: 100,
            bags: vec![
                BagView {
                    bag: eden_client::vendor::bags::EQUIPPED,
                    enabled: true,
                    checked: false,
                },
                BagView {
                    bag: 0,
                    enabled: true,
                    checked: true,
                },
            ],
            headers: vec![HeaderView {
                before: 0,
                text: StringKey::Id(3),
            }],
            detail_shown: true,
            detail_price: 10,
            detail_desc: Some(StringKey::Id(4)),
            quote: None,
            help: None,
            professions: None,
            detail_craft: None,
            collect: None,
        },
    }
}

/// The
/// Vendor takes its row (made-up rows: both axes; at least 470×400),
/// its grip grows it, and the next layout grows the list (`ListItems`
/// `ltrb`) with it. Fails when `resizable` is a literal `false`, or `measure`
/// does not lay out again on a resize (the list keeps its size).
#[test]
fn its_grip_grows_it_and_the_list_follows() {
    let row = super::super::window_styles::vendor();
    let mut t = tree();
    let v = view(PageKind::Buy);
    let mut w = VendorWindow::open(&mut t, None, &v);
    assert!(!w.resized(&t));
    let list = t.rect(w.page.list_box).unwrap();
    let [before, after] = super::super::toolbox::drag_grip(&mut t, w.window, [120.0, 90.0]);
    assert!((after.w - before.w - 120.0).abs() < 1e-3, "{after:?}");
    assert!((after.h - before.h - 90.0).abs() < 1e-3, "{after:?}");
    assert!(w.resized(&t));
    let mut res = crate::game::test_support::resources();
    w.measure(&mut t, &mut res);
    assert!(!w.resized(&t));
    let grown = t.rect(w.page.list_box).unwrap();
    assert!(
        (grown.w - list.w - 120.0).abs() < 1e-3,
        "{list:?} {grown:?}"
    );
    assert!((grown.h - list.h - 90.0).abs() < 1e-3, "{list:?} {grown:?}");
    // Never past the screen (the cursor is clamped to it).
    let [_, big] = super::super::toolbox::drag_grip(&mut t, w.window, [5000.0, 5000.0]);
    let [sw, sh] = t.scale().screen;
    assert!(big.right() <= sw && big.bottom() <= sh, "{big:?}");
    // Not below the form's minimum.
    let [_, small] = super::super::toolbox::drag_grip(&mut t, w.window, [-2000.0, -2000.0]);
    assert_eq!([small.w, small.h], row.min);
}

/// The largest interface size on a short screen (the test faces scale less
/// than the game's, so 1280 × 620 here stands for the game's 1280 × 800):
/// the form's least height is past the screen, yet the window opens cut to the screen and on
/// it, its least size the screen's, as a dialog frame is cut at the root
/// (Buy and Goodbye stay reachable). Fails when the tree's least size is not
/// cut at the screen (the least height holds the window past its foot).
#[test]
fn it_fits_the_screen_at_the_largest_interface_size() {
    use super::super::{ScaleInputs, UiScale, UiScaleLevel};
    let row = super::super::window_styles::vendor();
    let heights = crate::game::test_support::heights();
    let scale = UiScale::new(
        ScaleInputs::desktop(UiScaleLevel::Level4),
        &heights,
        [1280, 620],
    );
    let mut t = Tree::new(scale);
    let [sw, sh] = t.scale().screen;
    assert!(row.min[1] > sh, "the case: {:?} on {sw} x {sh}", row.min);
    let mut w = VendorWindow::open(&mut t, None, &view(PageKind::Buy));
    let v = view(PageKind::Buy);
    w.update(&mut t, None, &v);
    let r = t.rect(w.window).unwrap();
    assert!(
        r.x >= 0.0 && r.y >= 0.0 && r.right() <= sw && r.bottom() <= sh,
        "{r:?}"
    );
    assert!(t.resize_min(w.window)[1] <= sh);
}

/// The crafter page: a row's gold at its right
/// `{80, 14}`, its cells left of it `T` apart (only the recipe's
/// shown), the stat cell left of them; the detail's gold at the top
/// right after `g`, the cells under it.
#[test]
fn the_crafter_lays_out_its_cells() {
    use craft::{CellView, CraftView};
    let forms = PLAIN.forms();
    let mut tree = tree();
    let mut res = crate::game::test_support::resources();
    let cell = |element| {
        Some(CellView {
            element,
            need: 10,
            have: 5,
        })
    };
    let costs = CraftView {
        cells: [cell(0x26), cell(5), None, None],
        stat: Some((2, 1)),
    };
    let mut view = view(PageKind::Craft);
    view.tabs = vec![PageKind::Craft];
    view.active = 0;
    for row in &mut view.page.rows {
        row.craft = Some(costs);
    }
    view.page.detail_craft = Some(costs);
    let mut window = VendorWindow::open(&mut tree, Some(forms), &view);
    window.measure(&mut tree, &mut res);
    let t = super::super::screens::char_select::text_height(u32::MAX, tree.scale());
    let row = &window.page.rows[0];
    let r = tree.rect(row.frame).expect("row");
    let gold = tree.rect(row.gold).expect("gold");
    assert_eq!((gold.x, gold.w, gold.h), (r.w - 80.0, 80.0, 14.0));
    let parts = row.craft.as_ref().expect("cells");
    let shown: Vec<FrameId> = parts
        .icons()
        .into_iter()
        .filter(|&id| tree.visible(id))
        .collect();
    assert_eq!(shown.len(), 3, "two materials and the stat");
    let second = tree.rect(shown[1]).expect("placed");
    assert_eq!(
        second.x + second.w,
        r.w - 80.0 - t,
        "the last cell ends T left of the gold"
    );
    let detail = tree.rect(window.page.detail).expect("detail");
    let total = tree.rect(window.page.total).expect("total");
    assert_eq!((total.x, total.y), (detail.w - 80.0, t * 0.5));
}

/// The rune Buy page: eleven buttons at `profBtn0..10` in one row, evenly
/// apart at 32 × 32; a click checks one, unchecks the rest and reports
/// its profession; without the view's buttons they go.
#[test]
fn the_profession_buttons_place_check_and_report() {
    use eden_client::vendor::trader::PROFESSION_BUTTONS;
    const MONK: u8 = 3;
    let forms = PLAIN.forms();
    let mut tree = tree();
    let mut v = view(PageKind::TradeBuy);
    v.active = 0;
    v.page.professions = Some(ProfessionsView {
        checked: Some(MONK),
    });
    let mut w = VendorWindow::open(&mut tree, Some(forms), &v);
    let buttons = w.page.professions.clone();
    assert_eq!(
        buttons.iter().map(|&(p, _)| p).collect::<Vec<_>>(),
        PROFESSION_BUTTONS
    );
    let first = tree.rect(buttons[0].1).expect("placed");
    let step = tree.rect(buttons[1].1).expect("placed").x - first.x;
    assert!(step >= PROFESSION_BUTTON, "{step}");
    for (i, &(_, id)) in buttons.iter().enumerate() {
        let r = tree.rect(id).expect("placed");
        #[allow(clippy::cast_precision_loss, reason = "eleven buttons")]
        let dx = step * i as Unit;
        assert_eq!(
            (r.x - first.x, r.y, r.w, r.h),
            (dx, first.y, PROFESSION_BUTTON, PROFESSION_BUTTON)
        );
    }
    let checked = |tree: &mut Tree| {
        buttons
            .iter()
            .filter(|&&(_, id)| {
                tree.control_mut::<ProfessionButton>(id)
                    .is_some_and(|b| b.checked())
            })
            .map(|&(p, _)| p)
            .collect::<Vec<_>>()
    };
    assert_eq!(checked(&mut tree), [MONK]);
    let (paragon, id) = buttons[9];
    assert_eq!(
        w.notify(&mut tree, Notify::Activated(id)),
        VendorNotify::Profession(paragon)
    );
    assert_eq!(checked(&mut tree), [paragon]);
    v.page.professions = None;
    w.update(&mut tree, Some(forms), &v);
    assert_eq!(w.page.professions.len(), 0);
    assert!(tree.rect(id).is_none(), "removed");
}

/// The client's profession cells, the push in bit 0.
#[test]
fn profession_cells_follow_the_table() {
    assert_eq!(profession_image(0, false), 20, "common");
    assert_eq!(profession_image(1, true), 1, "warrior pushed");
    assert_eq!(profession_image(10, false), 16, "dervish");
    assert!(profession_image(11, true) < 22, "22 cells");
}

/// The sale confirm: yes notifies once and closes; the error box is
/// replaced, not stacked, and its button only closes it.
#[test]
fn the_boxes_answer_and_close() {
    let mut tree = tree();
    let mut w = VendorWindow::open(&mut tree, None, &view(PageKind::Sell));
    w.ask_sell(&mut tree, StringKey::Id(4));
    assert!(w.confirming());
    let yes = w
        .confirm
        .as_ref()
        .and_then(|b| b.buttons_for_test(SLOT_YES))
        .expect("the yes button");
    assert_eq!(
        w.notify(&mut tree, Notify::Activated(yes)),
        VendorNotify::SellConfirmed
    );
    assert!(!w.confirming());
    w.show_error(&mut tree, 0x43c);
    w.show_error(&mut tree, 0x43d);
    let ok = w
        .error
        .as_ref()
        .and_then(|b| b.buttons_for_test(crate::game::dlg_msg::ERROR_BUTTON.0))
        .expect("the error box's button");
    assert_eq!(
        w.notify(&mut tree, Notify::Activated(ok)),
        VendorNotify::Consumed
    );
    assert!(w.error.is_none());
    w.close(&mut tree);
}

/// A bag button press reports the bag and its new state; the groups'
/// headers sit in the list.
#[test]
fn a_bag_press_reports_the_bag() {
    let mut tree = tree();
    let w = VendorWindow::open(&mut tree, None, &view(PageKind::Sell));
    assert_eq!(w.page.bags.len(), 2);
    assert_eq!(w.page.headers.len(), 1);
    let (bag, id) = w.page.bags[1];
    if let Some(b) = tree.control_mut::<BagButton>(id) {
        b.checked = false;
    }
    let mut w = w;
    assert_eq!(
        w.notify(&mut tree, Notify::Activated(id)),
        VendorNotify::Bag { bag, on: false }
    );
    w.close(&mut tree);
}

/// On the mobile menu each page is placed by its `…Mobile` form when the
/// forms have it, else by its desktop form; on the desktop by its own.
#[test]
fn the_mobile_interface_takes_the_mobile_page_forms() {
    for kind in [
        PageKind::Buy,
        PageKind::Sell,
        PageKind::TradeBuy,
        PageKind::TradeSell,
        PageKind::Craft,
        PageKind::Customize,
    ] {
        let form = |name: &str| eden_client::ui_forms::UiForm {
            name: name.to_owned(),
            def_size: [1, 1],
            contain: false,
            controls: Vec::new(),
        };
        let forms = UiForms::new(vec![form(kind.form()), form(kind.mobile_form())]);
        assert_eq!(kind.placed_form(&forms, false), kind.form());
        assert_eq!(kind.placed_form(&forms, true), kind.mobile_form());
        assert_eq!(kind.placed_form(PLAIN.forms(), true), kind.form());
    }
    assert_eq!(PageKind::Collect.placed_form(PLAIN.forms(), true), "");
}

/// The collector's page laid out again after its texts are measured keeps the
/// forms the window opened with. Fails when that layout is without them.
#[test]
fn the_measured_collector_keeps_its_forms() {
    static WIDE: PlainForms =
        PlainForms::new("[VnBuy] 10 10\n[VnBuy-Item] 300 28\n* .:100 TxtName");
    let mut tree = tree();
    let mut res = crate::game::test_support::resources();
    let mut v = view(PageKind::Collect);
    v.tabs = vec![PageKind::Collect];
    v.active = 0;
    let mut w = VendorWindow::open(&mut tree, Some(WIDE.forms()), &v);
    let name = w.page.rows[0].name;
    let before = tree.rect(name).expect("placed");
    w.measure(&mut tree, &mut res);
    assert!(w.page.collect_sizes.is_some(), "measured");
    assert_eq!(tree.rect(name), Some(before));
}

/// The collector's text is measured at the width it is drawn at, with tabs
/// (the page item's border) and without. **Fails if** it is measured at the
/// window's width: its last line is then cut under tabs.
#[test]
fn the_collectors_text_is_measured_at_its_own_width() {
    for tabs in [
        vec![PageKind::Collect],
        vec![PageKind::Collect, PageKind::Sell],
    ] {
        let mut tree = tree();
        let mut res = crate::game::test_support::resources();
        let mut v = view(PageKind::Collect);
        v.tabs = tabs;
        v.active = 0;
        let mut w = VendorWindow::open(&mut tree, None, &v);
        w.measure(&mut tree, &mut res);
        let help = tree.rect(w.page.help).expect("the text");
        let width = w.collect_width(&tree).expect("open");
        let parts = w.page.collect.as_ref().expect("a collector");
        assert!(parts.count_key.is_none(), "the text fills the band");
        assert_eq!(width.to_bits(), help.w.to_bits(), "{} tabs", v.tabs.len());
    }
}

/// A made-up mobile trader page: the quote and the Buy button in one place,
/// the funds over the help, room above the list.
static PHONE: PlainForms = PlainForms::new(
    "\
[VnBuy] 10 10
[VnTradeBuyMobile] 300 300
12 TxtHelp TxtHelp+TxtGoldLabel:70 TxtHelp+GoldInv:70
30 TxtHelp
50 .
* ListItems
90 ItemDetail+TxtHelpQuote
30 . BtnRequestQuote+BtnBuy:100 BtnExit:100",
);

/// The trader's Buy page on the mobile interface: before a quote Request
/// Quote shows and Buy does not; with a quote held Buy shows and Request
/// Quote does not; they never stand together. Then a finger pressed on
/// Request Quote whose quote arrives before it is lifted: Buy, now under it,
/// takes no click from that release.
#[test]
fn the_mobile_trader_never_shows_quote_and_buy_together() {
    let forms = PHONE.forms();
    let mut tree = tree();
    tree.set_mobile_places(&[]);
    let mut v = view(PageKind::TradeBuy);
    v.tabs = vec![PageKind::TradeBuy];
    v.active = 0;
    v.page.quote = Some(true);
    v.page.detail_shown = false;
    let mut w = VendorWindow::open(&mut tree, Some(forms), &v);
    let (quote, _) = w.page.quote.expect("a trader page");
    let action = w.page.action;
    assert!(
        tree.visible(quote) && !tree.visible(action),
        "before a quote"
    );
    let r = tree.abs_rect(quote).expect("placed");
    let k = tree.scale().px_per_unit;
    let at = [(r.x + r.w * 0.5) * k, (r.y + r.h * 0.5) * k];
    let press = |pressed| crate::game::GameInput::PointerButton {
        pos: at,
        primary: true,
        pressed,
    };
    let _ = tree.input(crate::game::GameInput::PointerMoved(at));
    let _ = tree.input(press(true));
    v.page.detail_shown = true;
    w.update(&mut tree, Some(forms), &v);
    assert!(!tree.visible(quote) && tree.visible(action), "a quote held");
    let released = tree.input(press(false));
    assert!(
        !released.contains(&Notify::Activated(action)),
        "no Buy from the quote's press: {released:?}"
    );
}

/// The trader's Buy page on the mobile interface: the help ends left of
/// "Your funds", and the list starts under the profession buttons and the
/// help rather than leaving room above it.
#[test]
fn the_mobile_trader_page_has_no_overlap_and_a_full_list() {
    let forms = PHONE.forms();
    let mut tree = tree();
    tree.set_mobile_places(&[]);
    let mut v = view(PageKind::TradeBuy);
    v.tabs = vec![PageKind::TradeBuy];
    v.active = 0;
    v.page.quote = Some(true);
    v.page.detail_shown = false;
    let w = VendorWindow::open(&mut tree, Some(forms), &v);
    let rect = |id| tree.rect(id).expect("placed");
    let (help, label) = (rect(w.page.help), rect(w.page.gold_label));
    assert!(help.x + help.w <= label.x, "{help:?} runs under {label:?}");
    let list = rect(w.page.list_box);
    assert!(
        list.y <= help.y + help.h + MOBILE_LIST_GAP + 0.5,
        "the list starts high"
    );
}

/// The page control hides its buttons while it holds fewer than two pages:
/// a merchant with one page shows no tab and its help line sits at the top of
/// the client, where the strip would be. With two, every kind's help line
/// starts inside the page item, its top border below the tab strip, not
/// against the tabs' foot. Fails when `strip_shown` is always true (the lone
/// tab shows and the help sits a strip lower), or the page is laid at the
/// strip's foot (no [`page_client`]).
#[test]
fn a_single_page_shows_no_tab_strip_and_two_put_the_help_below_it() {
    let kinds = [
        PageKind::Buy,
        PageKind::Sell,
        PageKind::TradeBuy,
        PageKind::TradeSell,
        PageKind::Craft,
        PageKind::Collect,
    ];
    let [_, top, ..] = client_border(WINDOW_STYLE);
    for kind in kinds {
        let mut t = tree();
        let mut v = view(kind);
        v.tabs = vec![kind];
        v.active = 0;
        let w = VendorWindow::open(&mut t, None, &v);
        assert!(!t.visible(w.tabs[0]), "{kind:?}: the lone tab hides");
        let help = t.rect(w.page.help).expect("help");
        assert!(help.y < top + TAB_H, "{kind:?}: help {help:?} at the top");
        // Two pages: the strip shows again.
        v.tabs = vec![kind, PageKind::Sell];
        let w = VendorWindow::open(&mut t, None, &v);
        assert!(w.tabs.iter().all(|&id| t.visible(id)), "{kind:?}");
        let help = t.rect(w.page.help).expect("help");
        assert!(
            help.y >= top + TAB_H,
            "{kind:?}: help {help:?} under the strip"
        );
        let tab = t.rect(w.tabs[0]).expect("tab");
        let gap = help.y - (tab.y + tab.h);
        assert!(gap >= 8.0, "{kind:?}: help {help:?} under tab {tab:?}");
    }
}

/// The crafter's rows answer their own size query: two default text
/// heights for a one-line name (the client's 24 at the smallest text; the
/// item forms' rows are 28). Fails with the crafter on `ROW_H`.
#[test]
fn the_crafter_rows_are_two_text_lines_tall() {
    let mut t = tree();
    let w = VendorWindow::open(&mut t, None, &view(PageKind::Craft));
    let line = super::super::screens::char_select::text_height(u32::MAX, t.scale());
    let r = t.rect(w.page.rows[0].frame).expect("row");
    assert!((r.h - 2.0 * line).abs() < 1e-3, "{r:?} for {line}");
    let w = VendorWindow::open(&mut t, None, &view(PageKind::Buy));
    let r = t.rect(w.page.rows[0].frame).expect("row");
    assert!((r.h - ROW_H).abs() < 1e-3, "{r:?}");
}

/// A row draws the client's selection art: the selected one, the lit one
/// under the mouse, both; a hero's row does not light up. Fails with a plain
/// fill for the selected row.
#[test]
fn a_row_draws_the_selection_art() {
    use crate::game::widgets::drop_list::SELECTION;
    let tree = crate::game::test_support::tree([1280, 800]);
    let scale = *tree.scale();
    let mut res = crate::game::test_support::resources();
    let ids = SELECTION.map(|file_id| {
        res.insert_image(eden_client::ui_art::UiImage {
            file_id,
            width: 16,
            height: 16,
            rgba: std::sync::Arc::from(vec![255_u8; 16 * 16 * 4]),
        });
        res.image(file_id).expect("inserted").0.texture_id()
    });
    let rect = Rect::new(10.0, 10.0, 200.0, ROW_H);
    let mut art = |mut row: RowFrame, selected, hovered| {
        row.selected = selected;
        let mut view = FrameView::new(tree.root(), rect, &scale);
        view.hovered = hovered;
        let mut out = DrawList::new(scale.to_device(Rect::new(0.0, 0.0, 1280.0, 800.0)));
        row.draw(&view, &mut out, &mut res);
        let mut drawn: Vec<usize> = out
            .into_draws()
            .iter()
            .map(|d| {
                ids.iter()
                    .position(|&t| t == d.mesh.texture_id)
                    .expect("only the selection art")
            })
            .collect();
        drawn.dedup();
        drawn
    };
    let item = || RowFrame::item(ITEM_SELECTION);
    assert_eq!(art(item(), false, false), Vec::<usize>::new());
    assert_eq!(art(item(), false, true), [0]);
    assert_eq!(art(item(), true, false), [1]);
    assert_eq!(art(item(), true, true), [2]);
    let hero = || RowFrame::plain([0.0; 4]);
    assert_eq!(art(hero(), false, true), Vec::<usize>::new());
    assert_eq!(art(hero(), true, true), [1]);
}
