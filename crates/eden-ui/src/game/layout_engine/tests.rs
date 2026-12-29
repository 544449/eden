use super::*;
use LayoutH as H;
use LayoutV as V;

fn r(x: Unit, y: Unit, w: Unit, h: Unit) -> Rect {
    Rect::new(x, y, w, h)
}

fn placed(l: &ControlLayout, content: Rect, f: &impl LayoutFrames) -> Vec<(u32, Rect)> {
    l.size(content, f)
        .unwrap()
        .into_iter()
        .map(|p| (p.id, p.rect))
        .collect()
}

#[test]
fn enum_flags_match_the_client_map() {
    // The client's margin-flag map.
    assert_eq!(margin_flags(H::Left, V::Top, false), 0x14);
    assert_eq!(margin_flags(H::Center, V::Center, false), 0x2);
    assert_eq!(margin_flags(H::Right, V::Bottom, false), 0x9);
    assert_eq!(margin_flags(H::Fill, V::Fill, false), 0x60);
    assert_eq!(margin_flags(H::Left, V::Top, true), 0x194);
    assert_eq!(margin_flags(H::Center, V::Top, true), 0x112);
    assert_eq!(margin_flags(H::Left, V::Center, true), 0x86);
    assert_eq!(margin_flags(H::Center, V::Center, true), 0x2);
}

/// The logout dialog's layout.
fn logout(buttons: u32) -> ControlLayout {
    let mut l = ControlLayout::new();
    l.column(H::Center, V::Top, true);
    l.child(0, H::Left, V::Top, true)
        .set_margins(Margins::all(10.0));
    for id in 1..=buttons {
        l.child(id, H::Fill, V::Top, true)
            .set_dims([150.0, 0.0], DimsType::Min);
    }
    l.end();
    l
}

#[test]
fn logout_dialog_worked_example() {
    let f = FixedFrames::new()
        .with(0, [200.0, 40.0])
        .with(1, [100.0, 24.0])
        .with(2, [100.0, 24.0])
        .with(3, [100.0, 24.0])
        .with(4, [100.0, 24.0]);
    let l = logout(4);
    assert_eq!(l.validate(), Ok(()));
    assert_eq!(l.size_query([0.0, 0.0], &f), Ok([220.0, 156.0]));
    assert_eq!(
        placed(&l, r(0.0, 0.0, 300.0, 200.0), &f),
        vec![
            (0, r(50.0, 10.0, 200.0, 40.0)),
            (1, r(40.0, 60.0, 220.0, 24.0)),
            (2, r(40.0, 84.0, 220.0, 24.0)),
            (3, r(40.0, 108.0, 220.0, 24.0)),
            (4, r(40.0, 132.0, 220.0, 24.0)),
        ]
    );
    // A resize re-runs the placement over the same tree.
    assert_eq!(
        placed(&l, r(0.0, 0.0, 400.0, 200.0), &f).first(),
        Some(&(0, r(100.0, 10.0, 200.0, 40.0)))
    );
}

/// The rename dialog's layout.
fn rename(error_shown: bool) -> ControlLayout {
    let mut l = ControlLayout::new();
    l.column(H::Center, V::Center, true)
        .set_dims([250.0, 125.0], DimsType::Min);
    l.column(H::Center, V::Top, true);
    l.child(2, H::Left, V::Top, true);
    l.gap(1.0, H::Left, V::Top);
    l.child(3, H::Left, V::Top, true)
        .set_dims([250.0, 0.0], DimsType::Min);
    l.gap(10.0, H::Left, V::Top);
    l.child(4, H::Left, V::Top, true);
    l.gap(1.0, H::Left, V::Top);
    l.child(5, H::Left, V::Top, true)
        .set_dims([250.0, 0.0], DimsType::Min);
    l.end();
    if error_shown {
        l.gap(4.0, H::Left, V::Top);
        l.child(6, H::Center, V::Top, true)
            .set_dims([250.0, 0.0], DimsType::Max);
        l.gap(4.0, H::Left, V::Top);
    } else {
        l.gap(15.0, H::Left, V::Top);
    }
    l.row(H::Center, V::Bottom, true);
    l.child(0, H::Left, V::Top, true)
        .set_dims([110.0, 0.0], DimsType::Min);
    l.gap(5.0, H::Left, V::Top);
    l.child(1, H::Left, V::Top, true)
        .set_dims([110.0, 0.0], DimsType::Min);
    l.end();
    l.end();
    l
}

fn rename_frames() -> FixedFrames {
    FixedFrames::new()
        .with(0, [80.0, 24.0])
        .with(1, [80.0, 24.0])
        .with(2, [60.0, 12.0])
        .with(3, [100.0, 20.0])
        .with(4, [60.0, 12.0])
        .with(5, [100.0, 20.0])
        .with(6, [180.0, 12.0])
}

#[test]
fn rename_dialog_worked_example() {
    let f = rename_frames();
    let content = r(0.0, 0.0, 400.0, 300.0);
    let fields = [
        (2, r(75.0, 87.5, 60.0, 12.0)),
        (3, r(75.0, 100.5, 250.0, 20.0)),
        (4, r(75.0, 130.5, 60.0, 12.0)),
        (5, r(75.0, 143.5, 250.0, 20.0)),
    ];
    let buttons = [
        (0, r(87.5, 188.5, 110.0, 24.0)),
        (1, r(202.5, 188.5, 110.0, 24.0)),
    ];

    let hidden = rename(false);
    assert_eq!(hidden.validate(), Ok(()));
    assert_eq!(hidden.size_query([0.0, 0.0], &f), Ok([250.0, 125.0]));
    let want: Vec<_> = fields.iter().chain(&buttons).copied().collect();
    assert_eq!(placed(&hidden, content, &f), want);

    let shown = rename(true);
    assert_eq!(shown.size_query([0.0, 0.0], &f), Ok([250.0, 125.0]));
    let error = (6, r(110.0, 167.5, 180.0, 12.0));
    let want: Vec<_> = fields
        .iter()
        .copied()
        .chain([error])
        .chain(buttons)
        .collect();
    assert_eq!(placed(&shown, content, &f), want);
}

#[test]
fn row_packs_left_from_the_left_right_from_the_right_and_centres_the_rest() {
    let mut l = ControlLayout::new();
    l.row(H::Fill, V::Fill, false);
    l.child(1, H::Left, V::Center, true);
    l.child(2, H::Right, V::Center, true);
    l.child(3, H::Center, V::Center, true);
    l.end();
    let f = FixedFrames::new()
        .with(1, [20.0, 10.0])
        .with(2, [30.0, 10.0])
        .with(3, [40.0, 10.0]);
    assert_eq!(
        placed(&l, r(0.0, 0.0, 200.0, 50.0), &f),
        vec![
            (1, r(0.0, 20.0, 20.0, 10.0)),
            (2, r(170.0, 20.0, 30.0, 10.0)),
            (3, r(75.0, 20.0, 40.0, 10.0)),
        ]
    );
}

#[test]
fn fill_takes_the_remaining_extent_and_collapses_it() {
    let mut l = ControlLayout::new();
    l.row(H::Fill, V::Fill, false);
    l.child(1, H::Left, V::Top, true);
    l.child(2, H::Fill, V::Top, true);
    l.child(3, H::Left, V::Top, true);
    l.end();
    let f = FixedFrames::new()
        .with(1, [20.0, 10.0])
        .with(2, [5.0, 10.0])
        .with(3, [20.0, 10.0]);
    assert_eq!(
        placed(&l, r(0.0, 0.0, 200.0, 50.0), &f),
        vec![
            (1, r(0.0, 0.0, 20.0, 10.0)),
            (2, r(20.0, 0.0, 180.0, 10.0)),
            // The margin processing collapses the rect to its middle.
            (3, r(110.0, 0.0, 20.0, 10.0)),
        ]
    );
}

#[test]
fn fraction_dims_are_exact_parts_of_the_available_size() {
    let mut l = ControlLayout::new();
    l.column(H::Fill, V::Fill, false);
    l.child(1, H::Fill, V::Top, true)
        .set_dims([0.0, 0.25], DimsType::Fraction);
    l.child(2, H::Left, V::Top, true);
    l.end();
    let f = FixedFrames::new()
        .with(1, [10.0, 10.0])
        .with(2, [10.0, 10.0]);
    assert_eq!(
        placed(&l, r(0.0, 0.0, 100.0, 200.0), &f),
        vec![(1, r(0.0, 0.0, 100.0, 50.0)), (2, r(0.0, 50.0, 10.0, 10.0))]
    );
}

#[test]
fn max_dims_cap_the_native_size_and_zero_is_unbounded() {
    let mut l = ControlLayout::new();
    l.column(H::Fill, V::Fill, false);
    l.child(1, H::Left, V::Top, true)
        .set_dims([50.0, 0.0], DimsType::Max);
    l.end();
    let f = FixedFrames::new().with(1, [80.0, 10.0]);
    assert_eq!(
        placed(&l, r(0.0, 0.0, 100.0, 100.0), &f),
        vec![(1, r(0.0, 0.0, 50.0, 10.0))]
    );
}

#[test]
fn a_hidden_child_takes_no_space_unless_size_hidden() {
    let build = |size_hidden| {
        let mut l = ControlLayout::new();
        l.column(H::Fill, V::Fill, false);
        l.child(1, H::Left, V::Top, true).size_hidden(size_hidden);
        l.child(2, H::Left, V::Top, true);
        l.child(9, H::Left, V::Top, true); // absent
        l.end();
        l
    };
    let mut f = FixedFrames::new()
        .with(1, [10.0, 30.0])
        .with(2, [10.0, 10.0]);
    f.set_shown(1, false);
    let content = r(0.0, 0.0, 100.0, 100.0);
    assert_eq!(
        placed(&build(false), content, &f),
        vec![(2, r(0.0, 0.0, 10.0, 10.0))]
    );
    assert_eq!(
        placed(&build(true), content, &f),
        vec![(1, r(0.0, 0.0, 10.0, 30.0)), (2, r(0.0, 30.0, 10.0, 10.0))]
    );
    assert_eq!(build(true).size_query([100.0, 100.0], &f), Ok([10.0, 40.0]));
}

#[test]
fn a_stacking_node_consumes_its_trailing_margin_and_restores_the_cross_axis() {
    let mut l = ControlLayout::new();
    l.column(H::Fill, V::Fill, false);
    l.child(1, H::Left, V::Top, true).set_margins(Margins {
        left: 5.0,
        bottom: 3.0,
        right: 0.0,
        top: 2.0,
    });
    l.child(2, H::Left, V::Top, true);
    l.end();
    let f = FixedFrames::new()
        .with(1, [10.0, 10.0])
        .with(2, [10.0, 10.0]);
    assert_eq!(
        placed(&l, r(0.0, 0.0, 100.0, 100.0), &f),
        vec![(1, r(5.0, 2.0, 10.0, 10.0)), (2, r(0.0, 15.0, 10.0, 10.0))]
    );
}

#[test]
fn a_left_row_is_cut_to_its_natural_width() {
    let mut l = ControlLayout::new();
    l.column(H::Fill, V::Fill, false);
    l.row(H::Left, V::Top, true);
    l.child(1, H::Left, V::Top, true);
    l.child(2, H::Right, V::Top, true);
    l.end();
    l.child(3, H::Left, V::Top, true);
    l.end();
    let f = FixedFrames::new()
        .with(1, [20.0, 10.0])
        .with(2, [30.0, 10.0])
        .with(3, [10.0, 10.0]);
    assert_eq!(
        placed(&l, r(0.0, 0.0, 200.0, 100.0), &f),
        vec![
            (1, r(0.0, 0.0, 20.0, 10.0)),
            (2, r(20.0, 0.0, 30.0, 10.0)),
            (3, r(0.0, 10.0, 10.0, 10.0)),
        ]
    );
}

#[test]
fn a_row_child_consumes_its_right_margin_too() {
    let mut l = ControlLayout::new();
    l.row(H::Fill, V::Fill, false);
    l.child(1, H::Left, V::Top, true).set_margins(Margins {
        left: 5.0,
        bottom: 0.0,
        right: 7.0,
        top: 0.0,
    });
    l.child(2, H::Left, V::Top, true);
    l.end();
    let f = FixedFrames::new()
        .with(1, [10.0, 10.0])
        .with(2, [10.0, 10.0]);
    assert_eq!(
        placed(&l, r(0.0, 0.0, 100.0, 100.0), &f),
        vec![(1, r(5.0, 0.0, 10.0, 10.0)), (2, r(22.0, 0.0, 10.0, 10.0))]
    );
}

#[test]
fn a_fraction_child_does_not_shrink_the_queried_space() {
    let mut l = ControlLayout::new();
    l.column(H::Left, V::Top, false);
    l.child(1, H::Fill, V::Top, true)
        .set_dims([0.0, 0.5], DimsType::Fraction);
    l.child(2, H::Left, V::Top, true);
    l.end();
    let f = FixedFrames::new()
        .with(1, [10.0, 10.0])
        .with(2, [10.0, 80.0]);
    // Child 2 is clamped to the 100 left, not to 50: 50 + 80.
    assert_eq!(l.size_query([100.0, 100.0], &f), Ok([10.0, 130.0]));
}

#[test]
fn space_used_up_reports_the_whole_available_extent() {
    let mut l = ControlLayout::new();
    l.column(H::Left, V::Top, false).set_margins(Margins {
        left: 10.0,
        bottom: 0.0,
        right: 10.0,
        top: 0.0,
    });
    l.child(1, H::Left, V::Top, true);
    l.end();
    let f = FixedFrames::new().with(1, [30.0, 10.0]);
    // 15 < the 20 of margins: nothing is left, so the query answers 15.
    assert_eq!(l.size_query([15.0, 100.0], &f), Ok([15.0, 10.0]));
    assert_eq!(l.size_query([100.0, 100.0], &f), Ok([50.0, 10.0]));
}

#[test]
fn malformed_trees_are_refused() {
    let f = FixedFrames::new();
    let mut l = ControlLayout::new();
    l.column(H::Fill, V::Fill, false);
    assert_eq!(l.validate(), Err(LayoutError::Unterminated));
    l.end();
    l.end();
    assert_eq!(l.validate(), Err(LayoutError::Trailing { index: 1 }));

    let mut l = ControlLayout::new();
    l.child(1, H::Left, V::Top, true);
    assert_eq!(l.validate(), Err(LayoutError::RootNotContainer));

    let mut l = ControlLayout::new();
    l.column(H::Fill, V::Fill, false);
    l.gap(4.0, H::Fill, V::Top);
    l.end();
    assert_eq!(l.validate(), Err(LayoutError::GapFill { index: 1 }));
    assert_eq!(
        l.size(r(0.0, 0.0, 10.0, 10.0), &f),
        Err(LayoutError::GapFill { index: 1 })
    );

    let mut l = ControlLayout::new();
    l.column(H::Fill, V::Fill, false);
    l.gap(4.0, H::Left, V::Top)
        .set_dims([1.0, 1.0], DimsType::Exact);
    l.end();
    assert_eq!(l.validate(), Err(LayoutError::GapExact { index: 1 }));

    let mut l = ControlLayout::new();
    l.column(H::Fill, V::Fill, false)
        .set_dims([-0.5, 0.5], DimsType::Fraction);
    l.end();
    assert_eq!(
        l.size_query([10.0, 10.0], &f),
        Err(LayoutError::NegativeFraction { index: 0 })
    );
}

#[test]
fn an_empty_layout_places_nothing() {
    let f = FixedFrames::new();
    let l = ControlLayout::new();
    assert_eq!(l.size(r(0.0, 0.0, 10.0, 10.0), &f), Ok(Vec::new()));
    assert_eq!(l.size_query([10.0, 10.0], &f), Ok([0.0, 0.0]));
}
