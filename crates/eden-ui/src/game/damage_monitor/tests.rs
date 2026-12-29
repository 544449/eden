use super::*;

/// Left side, text height 16 (rows 40): the icon at the row's top left, the
/// count 25 wide after half a text height, the name a text height on.
/// Fails when the count's 25 floor is dropped.
#[test]
fn a_row_puts_icon_count_and_name_from_its_side() {
    let p = row_parts([50.0, 200.0], 300.0, 1, 16.0, 12.0, false);
    assert_eq!(p.icon, Rect::new(50.0, 240.0, 32.0, 32.0));
    assert_eq!(p.count, Rect::new(90.0, 240.0, 25.0, 32.0));
    assert_eq!(p.name, Some(Rect::new(131.0, 240.0, 219.0, 32.0)));
    // Right side: mirrored.
    let p = row_parts([0.0, 0.0], 300.0, 0, 16.0, 30.0, true);
    assert_eq!(p.icon, Rect::new(268.0, 0.0, 32.0, 32.0));
    assert_eq!(p.count, Rect::new(230.0, 0.0, 30.0, 32.0));
    assert_eq!(p.name, Some(Rect::new(0.0, 0.0, 214.0, 32.0)));
}

/// The icon's tip hangs down on the side away from the icon: icon left,
/// anchor `0xc` (its top-right) and pivot `0xa` (the tip's top-left); icon
/// right, the reverse; no offset. Fails when the sides are swapped.
#[test]
fn the_icon_tip_goes_on_the_other_side() {
    let left = tip_placement(false);
    assert_eq!(
        (left.anchor, left.pivot, left.offset),
        (0xc, 0xa, [0.0, 0.0])
    );
    let right = tip_placement(true);
    assert_eq!((right.anchor, right.pivot), (0xa, 0xc));
}

/// Under 100 left for it, the name hides.
#[test]
fn a_narrow_monitor_hides_the_name() {
    let p = row_parts([0.0, 0.0], 180.0, 0, 16.0, 0.0, false);
    assert_eq!(p.name, None);
    let p = row_parts([0.0, 0.0], 181.0, 0, 16.0, 0.0, false);
    assert!(p.name.is_some());
}
