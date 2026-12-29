use super::*;

/// `122`'s desktop pick: the default text (to its terminator) and image;
/// a hotkey point drops the image; the duration in seconds, 0 = reading
/// time (`len · 0.075 + 1`). Fails when the hotkey range is not read.
#[test]
fn a_hint_takes_the_desktop_text_and_image() {
    let texts = [vec![0x108, 0x107, 0x41, 0x1, 0], vec![0x42], vec![0x43]];
    let h = Hint::from_wire(7, &texts, [1234, 5, 6, 2500], 0);
    assert_eq!(h.text, [0x108, 0x107, 0x41, 0x1]);
    assert_eq!((h.image_file(), h.duration()), (Some(1234), Some(2.5)));
    let badge = Hint::from_wire(7, &texts, [1234, 5, 6, 0], 8);
    assert_eq!((badge.image_file(), badge.duration()), (None, None));
    assert!(!hotkey_badge(5) && hotkey_badge(6) && hotkey_badge(13) && !hotkey_badge(14));
    assert!((reading_time(40) - 4.0).abs() < 1e-6);
    assert_eq!(shown_for(10.0, 2.5), 13.5);
}

/// The queue: one hint at a time, the rest wait in arrival order; an id
/// still there is not added again; a shown hint's end shows the next at
/// once; a cancel fades a shown hint out and drops a waiting one.
/// Fails when the next is not activated on expiry.
#[test]
fn the_window_shows_one_hint_at_a_time() {
    let mut q = HintQueue::default();
    assert_eq!(q.add(1), (true, vec![Step::Show(1)]));
    assert_eq!(q.add(2), (true, vec![]));
    assert_eq!(q.add(3), (true, vec![]));
    assert_eq!(q.add(2), (false, vec![]), "already queued");
    assert_eq!(q.expire(1), [Step::FadeOut(1), Step::Show(2)]);
    assert_eq!(q.add(1), (false, vec![]), "still fading");
    q.gone(1);
    assert_eq!(q.cancel(3), [Step::Remove(3)], "a waiting one goes at once");
    assert_eq!(q.cancel(2), [Step::FadeOut(2)]);
    assert_eq!(q.current(), None);
    assert_eq!(q.cancel(2), [], "already leaving");
    assert_eq!(q.add(1), (true, vec![Step::Show(1)]));
    assert_eq!(q.add(4), (true, vec![]));
    assert_eq!(q.close(1), [Step::Remove(1), Step::Show(4)]);
    assert_eq!(q.ids(), [2, 4]);
}

/// GWToolbox's rule: every new id is recorded; a seen one is dropped only
/// while the switch is on; the file round-trips. Fails when the switch is not
/// read.
#[test]
fn seen_hints_drop_only_while_switched_on() {
    let mut s = SeenHints::default();
    assert!(s.admit(5, false));
    assert!(s.admit(5, false), "switch off: shown again");
    assert!(!s.admit(5, true), "switch on: dropped");
    assert!(s.admit(6, true), "a new one shows");
    assert_eq!(s.len(), 2);
    let text = s.encode();
    assert_eq!(text, "5\n6\n");
    assert_eq!(SeenHints::decode("5\nx\n6\n"), s);
    s.clear();
    assert!(s.is_empty());
}
