use super::*;

fn tree() -> (Tree, Resources) {
    let res = crate::game::test_support::stepped_resources();
    let t = crate::game::test_support::stepped_tree([1280, 800]);
    (t, res)
}

fn host(t: &mut Tree) -> FrameId {
    let root = t.root();
    t.add(
        root,
        FrameSpec::new(
            Rect::new(540.0, 190.0, SIZE[0], SIZE[1]),
            Box::new(ScrollView::new(0.0)),
        ),
    )
}

const ITEMS: [MotdItem; 2] = [
    MotdItem {
        header: 0x186e9,
        text: 0x186ea,
    },
    MotdItem {
        header: 0x186d9,
        text: 0x186da,
    },
];

/// A 14-high header and a 40-high body make an 84-high item expanded (14 + 20 +
/// 40 + 10) and 34 collapsed; the expander at (0, 7), the header at (20, 10), the
/// body under it at (20, 34). Fails when the body's 10 is dropped.
#[test]
fn an_item_lays_out_as_the_client() {
    let open = entry_layout([200.0, 14.0], [300.0, 40.0], true);
    assert_eq!(open.height, 84.0);
    assert_eq!(open.expander, Rect::new(0.0, 7.0, 16.0, 16.0));
    assert_eq!(open.header, Rect::new(20.0, 10.0, 200.0, 14.0));
    assert_eq!(open.body, Rect::new(20.0, 34.0, 300.0, 40.0));
    let shut = entry_layout([200.0, 14.0], [300.0, 40.0], false);
    assert_eq!(shut.height, 34.0);
    assert_eq!(shut.body.h, 0.0);
}

/// An empty list leaves the frame at opacity 0 (it draws nothing) with no fade;
/// a non-empty one fades in from 0, the first item expanded and the rest
/// collapsed. Fails when an empty list starts the fade.
#[test]
fn an_empty_motd_stays_invisible_and_a_full_one_fades_in() {
    let (mut t, mut res) = tree();
    let frame = host(&mut t);
    let empty = Motd::show(&mut t, &mut res, frame, &[], &[]);
    assert_eq!(empty.entries, []);
    assert_eq!(t.opacity(frame), 0.0);
    assert!(!t.is_fading(frame));
    let full = Motd::show(&mut t, &mut res, frame, &[], &ITEMS);
    assert_eq!(t.opacity(frame), 0.0);
    assert!(t.is_fading(frame));
    let expanded: Vec<bool> = full
        .entries
        .iter()
        .map(|&e| t.control_mut::<MotdEntry>(e).expect("item").expanded)
        .collect();
    assert_eq!(expanded, [true, false]);
    assert_eq!(t.name(full.announce), Some("Announce"));
    assert_eq!(t.name(full.list), Some("List"));
}

/// A click on an item toggles its body and the items below move. Fails when the
/// toggle does not re-lay the list.
#[test]
fn a_click_toggles_an_item_and_the_list_follows() {
    let (mut t, mut res) = tree();
    let frame = host(&mut t);
    let motd = Motd::show(&mut t, &mut res, frame, &[], &ITEMS);
    let [first, second] = [motd.entries[0], motd.entries[1]];
    let below = t.rect(second).expect("second").y;
    assert!(motd.toggle(&mut t, &mut res, Notify::Activated(first)));
    assert!(!t.control_mut::<MotdEntry>(first).expect("item").expanded);
    assert!(t.rect(second).expect("second").y < below, "moved up");
    assert!(!motd.toggle(&mut t, &mut res, Notify::Activated(frame)));
}

/// The motd's client border: the children sit 16 in from every edge
/// (`Announce` at the content's top-left, `List` 20 under it), and the
/// frame draws backdrop 192406 behind them. Fails with a `BORDER` of 0.
#[test]
fn the_children_sit_inside_the_client_border() {
    let (mut t, mut res) = tree();
    let frame = host(&mut t);
    let motd = Motd::show(&mut t, &mut res, frame, &[], &ITEMS);
    let outer = t.abs_rect(frame).expect("frame");
    let announce = t.abs_rect(motd.announce).expect("announce");
    let list = t.abs_rect(motd.list).expect("list");
    assert_eq!([announce.x - outer.x, announce.y - outer.y], [16.0, 16.0]);
    assert_eq!(list.y - outer.y, 16.0 + LIST_Y);
    assert_eq!(list.w, outer.w - 32.0);
    assert_eq!(BACKDROP, 192_406);
}

/// The MOTD file's items come first, the first of
/// them expanded; a file alone fades the frame in too.
#[test]
fn the_file_items_list_first() {
    use eden_client::login_motd::FileItem;
    let (mut t, mut res) = tree();
    let frame = host(&mut t);
    let file = [FileItem {
        header: "Synthetic".into(),
        text: "Body".into(),
    }];
    let motd = Motd::show(&mut t, &mut res, frame, &file, &ITEMS);
    let expanded: Vec<bool> = motd
        .entries
        .iter()
        .map(|&e| t.control_mut::<MotdEntry>(e).expect("item").expanded)
        .collect();
    assert_eq!(expanded, [true, false, false]);
    let first = t.control_mut::<MotdEntry>(motd.entries[0]).expect("item");
    assert!(matches!(first.header, LabelText::Authored(_)));
    let alone = Motd::show(&mut t, &mut res, frame, &file, &[]);
    assert_eq!(alone.entries.len(), 1);
    assert!(t.is_fading(frame));
}
