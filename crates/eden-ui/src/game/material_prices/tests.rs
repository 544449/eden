//! The material price viewer over a synthetic tree.

#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::float_cmp)]

use eden_client::qol::material_prices::{History, HistoryRange, ItemIcon, Point, Tab};

use super::{MaterialPricesWindow, PriceName, PriceRowView, PricesAction};
use crate::game::widgets::label::Label;
use crate::game::{Control, DrawList, FrameView, GameInput, Notify, Rect, Resources, Tree};

fn tree() -> Tree {
    crate::game::test_support::stepped_tree([1280, 800])
}

fn row(name: &str, icon: Option<ItemIcon>) -> PriceRowView {
    PriceRowView {
        icon,
        name: PriceName::Site(name.to_owned()),
        buy: "120g".to_owned(),
        sell: "1.50k".to_owned(),
        per_100k: Some(8333),
    }
}

fn click(t: &mut Tree, id: crate::game::FrameId) -> Vec<Notify> {
    let r = t.abs_rect(id).unwrap();
    let p = [r.x + r.w / 2.0, r.y + r.h / 2.0];
    t.input(GameInput::PointerMoved(p));
    crate::game::test_support::click(t, p)
}

/// The rows show as given (an icon only where one was learned); a click on
/// a row is its `Row`, on a tab its `Tab`; rebuilt rows replace the old.
#[test]
fn rows_tabs_and_clicks() {
    let mut t = tree();
    let mut w = MaterialPricesWindow::open(&mut t, Tab::Common);
    let icon = ItemIcon {
        file: 7,
        color: 0,
        flags: 0,
        material: 0,
    };
    w.pane.set_rows(
        &mut t,
        &[row("10 x Bone", Some(icon)), row("10 x Feather", None)],
    );
    assert_eq!(w.pane.shown(), 2);
    assert_eq!(w.pane.icon(&mut t, 0), Some(icon));
    assert_eq!(w.pane.icon(&mut t, 1), None);
    let hit = w.pane.row(1).unwrap()[0];
    let actions: Vec<_> = click(&mut t, hit)
        .into_iter()
        .filter_map(|n| w.pane.on_notify(n))
        .collect();
    assert_eq!(actions, [PricesAction::Row(1)]);
    let rare = w.pane.tab(Tab::Rare).unwrap();
    let actions: Vec<_> = click(&mut t, rare)
        .into_iter()
        .filter_map(|n| w.pane.on_notify(n))
        .collect();
    assert_eq!(actions, [PricesAction::Tab(Tab::Rare)]);
    w.pane.set_rows(&mut t, &[row("Glob of Ectoplasm", None)]);
    assert_eq!(w.pane.shown(), 1);
    assert!(!w.take_closed(&mut t));
    w.close(&mut t);
}

/// The history panel replaces the table; its chart draws each line as
/// steps inside its rect, the newest price at the right edge.
#[test]
fn the_history_draws_steps_in_its_rect() {
    let mut t = tree();
    let mut w = MaterialPricesWindow::open(&mut t, Tab::Rare);
    let range = HistoryRange {
        from_ms: 1_000_000,
        to_ms: 2_000_000,
    };
    let history = History {
        range: Some(range),
        buy: vec![
            Point { t: 1000, price: 80 },
            Point { t: 1500, price: 90 },
            Point { t: 2000, price: 90 },
        ],
        sell: Vec::new(),
    };
    w.pane.set_history(
        &mut t,
        &PriceName::Site("Glob of Ectoplasm".to_owned()),
        history.clone(),
        0,
    );
    w.pane.show_history(&mut t, true);
    assert_eq!(w.pane.history(&mut t), Some(history.clone()));
    assert!(!t.visible(w.pane.list) && t.visible(w.pane.chart));
    let chart = super::HistoryChart {
        history,
        ..Default::default()
    };
    let r = Rect::new(0.0, 0.0, 100.0, 50.0);
    let segs = chart.segments(r, &chart.history.buy);
    // 80 → 90 at the middle: a low run, a rise, a high run.
    assert_eq!(
        segs,
        [
            [0.0, 50.0, 50.0, 50.0],
            [50.0, 50.0, 50.0, 0.0],
            [50.0, 0.0, 100.0, 0.0]
        ]
    );
    let back = click(&mut t, w.pane.back);
    assert!(
        back.into_iter()
            .any(|n| w.pane.on_notify(n) == Some(PricesAction::Back))
    );
}

/// The icon is a square as tall as the row, centred in
/// its cell, where the row text's cap band centres (`text::text_runs`).
/// Fails with the inventory's place (left edge, `0.8125 × h`).
#[test]
fn the_icon_is_a_row_tall_square_on_the_text_band() {
    let at = super::icon_square(crate::game::Rect::new(0.0, 100.0, 28.0, 24.0));
    assert_eq!((at.x, at.y, at.w, at.h), (2.0, 100.0, 24.0, 24.0));
    // A narrow column: the side is the column's width.
    let at = super::icon_square(crate::game::Rect::new(0.0, 0.0, 20.0, 30.0));
    assert_eq!((at.w, at.h, at.y), (20.0, 20.0, 5.0));
}

/// The tabs without the 100k column give its room to the names, and the
/// headings stand over their prices on every tab, whichever it opened on.
/// Catches names cut beside an empty column, or headings left behind at a tab
/// press.
#[test]
fn the_names_have_the_empty_columns_room() {
    let edges = |t: &mut Tree, w: &mut MaterialPricesWindow| {
        w.pane.set_rows(t, &[row("Bone", None)]);
        let texts = w.pane.rows[0].texts;
        let x = |id| t.abs_rect(id).unwrap();
        assert_eq!(x(w.pane.header[1]).x, x(texts[1]).x, "buy");
        assert_eq!(x(w.pane.header[2]).x, x(texts[2]).x, "sell");
        assert!(x(texts[0]).x + x(texts[0]).w <= x(texts[1]).x);
        x(texts[0]).w
    };
    let mut t = tree();
    let mut w = MaterialPricesWindow::open(&mut t, Tab::Common);
    let common = edges(&mut t, &mut w);
    w.pane.select_tab(&mut t, Tab::Runes);
    let runes = edges(&mut t, &mut w);
    assert!((runes - common - super::COUNT_W - super::GAP).abs() < 0.5);
    w.pane.select_tab(&mut t, Tab::Rare);
    assert!((edges(&mut t, &mut w) - common).abs() < 0.5);
    let mut t = tree();
    let mut w = MaterialPricesWindow::open(&mut t, Tab::Dyes);
    assert!((edges(&mut t, &mut w) - runes).abs() < 0.5);
}

/// A name wider than its column takes a second line inside its row,
/// left of the price; one that fits keeps to one line.
/// Catches a long name running into the price.
#[test]
fn a_long_name_takes_a_second_line() {
    let mut t = crate::game::test_support::tree([1280, 800]);
    let mut res = crate::game::test_support::resources();
    crate::game::test_support::insert_ascii_faces(&mut res);
    let mut w = MaterialPricesWindow::open(&mut t, Tab::Runes);
    let long = "Runa de Guardabosques (Supervivencia en la naturaleza de grado excepcional)";
    w.pane
        .set_rows(&mut t, &[row(long, None), row("Runa", None)]);
    let scale = *t.scale();
    let ink = |t: &mut Tree, res: &mut Resources, id| {
        let r = t.abs_rect(id).unwrap();
        let mut out = DrawList::recording(scale.to_device(Rect::new(0.0, 0.0, 1280.0, 800.0)));
        let view = FrameView::new(id, r, &scale);
        t.control_mut::<Label>(id)
            .unwrap()
            .draw(&view, &mut out, res);
        let ink = out.take_text_inks()[0];
        (ink.lines, ink.visible, scale.to_device(r))
    };
    let texts = w.pane.rows[0].texts;
    let (lines, name, at) = ink(&mut t, &mut res, texts[0]);
    let (_, price, _) = ink(&mut t, &mut res, texts[1]);
    assert_eq!(lines, 2);
    assert!(name.x + name.w <= price.x, "{name:?} {price:?}");
    assert!(name.y >= at.y && name.y + name.h <= at.y + at.h);
    assert_eq!(ink(&mut t, &mut res, w.pane.rows[1].texts[0]).0, 1);
}
