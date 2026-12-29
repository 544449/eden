//! The tree's identity and lookup tests: name hashes, codes, names and siblings.

use super::*;

#[test]
fn name_hash_matches_known_values() {
    assert_eq!(frame_name_hash(""), 0x325d_1eae, "the seed");
    // By hand: h1 = (0xe2c15c9d << 3) ^ 0x41 = 0x160ae4a9; h2 = 0x2170a28a +
    // TABLE[9] = 0x53544368; state = 0x325d1eae ^ (h1 + h2) = 0x5b0236bf.
    assert_eq!(frame_name_hash("A"), 0x5b02_36bf);
    assert_eq!(frame_name_hash("a"), frame_name_hash("A"), "a..z fold");
    assert_eq!(
        frame_name_hash("gmview-DIALOG"),
        frame_name_hash("GmView-Dialog")
    );
    assert_ne!(
        frame_name_hash("é"),
        frame_name_hash("É"),
        "only ASCII folds"
    );
}

#[test]
#[allow(clippy::many_single_char_names)]
fn child_codes_names_and_siblings() {
    let mut t = tree();
    let w = t.add(
        ROOT,
        FrameSpec::new(Rect::new(0.0, 0.0, 300.0, 300.0), probe(1)),
    );
    let a = t.add(w, FrameSpec::new(Rect::new(0.0, 0.0, 10.0, 10.0), probe(1)));
    let b = t.add(
        w,
        FrameSpec::new(Rect::new(20.0, 0.0, 10.0, 10.0), probe(1)),
    );
    let c = t.add(
        w,
        FrameSpec::new(Rect::new(40.0, 0.0, 10.0, 10.0), probe(1)),
    );
    let deep = t.add(a, FrameSpec::new(Rect::new(0.0, 0.0, 5.0, 5.0), probe(1)));
    t.set_identity(w, Some(0x13), Some("Options"));
    t.set_identity(a, Some(0x2711), Some("Tabs"));
    t.set_identity(b, Some(0x2710), Some("Ok"));
    t.set_identity(c, None, None);
    t.set_identity(deep, Some(3), Some("Deep"));
    // Codes are authored ids, not positions.
    assert_eq!(t.child(w, 0x2710), Some(b));
    assert_eq!(t.child(w, 0x2711), Some(a));
    assert_eq!(t.child(w, 1), None);
    assert_eq!(t.child(w, 3), None, "direct children only");
    // Names: case-insensitive, direct children only.
    assert_eq!(t.find_child_by_name(w, "OK"), Some(b));
    assert_eq!(t.find_child_by_name(ROOT, "options"), Some(w));
    assert_eq!(t.find_child_by_name(w, "Deep"), None);
    assert_eq!(t.find_child_by_name(a, "Deep"), Some(deep));
    assert_eq!(t.find_child_by_hash(w, frame_name_hash("tabs")), Some(a));
    // Relatives.
    assert_eq!(t.parent(deep), Some(a));
    assert_eq!(t.children(w), &[a, b, c]);
    assert_eq!((t.next_sibling(a), t.prev_sibling(a)), (Some(b), None));
    assert_eq!((t.next_sibling(c), t.prev_sibling(c)), (None, Some(b)));
    assert_eq!(t.parent(ROOT), None);
    // The probe shows the authored name and code.
    let row = crate::game::inspect::snapshot(&t)
        .rows
        .into_iter()
        .find(|r| r.id == b);
    assert_eq!(
        row.map(|r| (r.name, r.code)),
        Some((Some("Ok"), Some(0x2710)))
    );
}

/// The work of painting is told by the windows' names, in paint order, and a
/// notify's by the name of the window its frame is in. Catches a part for each
/// name tag, and a frame inside a window named in the window's place.
#[test]
fn the_windows_name_their_work() {
    use crate::game::work;
    let mut t = tree();
    let mut res = crate::game::test_support::resources();
    let mut add = |parent, name| {
        let spec = FrameSpec::new(Rect::new(0.0, 0.0, 50.0, 50.0), probe(1));
        let id = t.add(parent, spec);
        t.set_identity(id, None, name);
        id
    };
    let options = add(ROOT, Some("Options"));
    let ok = add(options, Some("Ok"));
    add(ROOT, None);
    let tag = add(ROOT, None);
    add(ROOT, Some("Chat"));
    let list = t.open_popup(ok, [50.0, 50.0], probe(1)).unwrap();
    work::take();
    t.frame(&mut res);
    assert_eq!(
        work::names(),
        [
            "frame layout",
            "Options",
            "frames without a name",
            "Chat",
            "a popup",
            "tips"
        ]
    );
    for (notify, window) in [
        (Notify::Activated(ok), Some("Options")),
        (Notify::CloseClicked(options), Some("Options")),
        (Notify::Activated(tag), None),
        (Notify::Activated(list), None),
        (Notify::SelectAgent { agent: 1 }, None),
    ] {
        assert_eq!(t.notify_window(notify), window, "{notify:?}");
    }
}
