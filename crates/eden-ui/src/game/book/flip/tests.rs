use super::*;

/// One page on: the fold runs from the right edge to the left, settles in
/// well under a second, and plays the page sound once. **Fails if** the
/// spring overshoots or never settles.
#[test]
fn a_page_on_sweeps_right_to_left_and_settles() {
    let (mut f, sound) = Flip::turn(1, 2).expect("turn");
    assert_eq!(sound, SOUND_TURN);
    assert_eq!(f.x(), 512.0);
    assert_eq!(f.fold().still, [0.0, 512.0]);
    assert_eq!(f.fold().faces, None, "no width yet");
    let mut last = f.x();
    let mut frames = 0;
    while !f.done() {
        assert_eq!(f.advance(1.0 / 60.0), None);
        assert!(f.x() <= last && f.x() >= 0.0, "monotone to the left");
        last = f.x();
        frames += 1;
        assert!(frames < 60, "settles inside a second");
    }
    assert_eq!(f.x(), 0.0);
    assert_eq!(f.fold().still, [0.0, 0.0]);
    assert_eq!(f.fold().shadows, None, "at rest");
}

/// Back turns the other way; two pages play the page sound at each page;
/// three or more pages show three and riffle once. **Fails if** a long
/// turn shows every page or a short one plays the riffle.
#[test]
fn long_turns_show_three_pages_and_riffle_once() {
    let (b, _) = Flip::turn(3, 2).expect("back");
    assert_eq!((b.x(), b.fold().still), (0.0, [0.0, 512.0]));
    assert!(Flip::turn(4, 4).is_none());
    let count = |from, to| {
        let (mut f, first) = Flip::turn(from, to).expect("turn");
        let mut sounds = vec![first];
        let mut pages = 1;
        while !f.done() {
            let at_edge = f.settled();
            if let Some(s) = f.advance(0.05) {
                sounds.push(s);
            }
            if at_edge && !f.done() {
                pages += 1;
            }
        }
        (pages, sounds)
    };
    assert_eq!(count(0, 2), (2, vec![SOUND_TURN, SOUND_TURN]));
    assert_eq!(count(0, 9), (3, vec![SOUND_RIFFLE]));
    assert_eq!(count(9, 0), (3, vec![SOUND_RIFFLE]));
}

/// Mid-turn: on, the right sheet with its corner at 312 folds at 412, its
/// faces 100 across; back, the left sheet with its corner at 200 folds at
/// 100; the strips are `min(a, 128)` across and fade at the edges.
/// **Fails if** the fold leaves the corner/edge midpoint or a strip outgrows
/// 128.
#[test]
fn the_fold_sits_midway_between_the_corner_and_the_edge() {
    let (mut on, _) = Flip::turn(1, 2).expect("on");
    on.x = 312.0;
    let f = on.fold();
    assert_eq!(f.still, [0.0, 312.0]);
    assert_eq!(f.faces, Some([312.0, 412.0, 100.0]));
    let s = f.shadows.expect("moving");
    assert_eq!(
        (s.fold, s.w, s.opacity, s.mirrored),
        (412.0, 100.0, 1.0, true)
    );
    on.x = 100.0;
    assert_eq!(on.fold().shadows.expect("moving").w, 128.0);
    let (mut back, _) = Flip::turn(2, 1).expect("back");
    back.x = 200.0;
    let f = back.fold();
    assert_eq!(f.still, [200.0, 512.0]);
    assert_eq!(f.faces, Some([0.0, 100.0, 100.0]));
    assert!(!f.shadows.expect("moving").mirrored);
    assert_eq!(shadow_opacity(20.0), 0.0);
    assert_eq!(shadow_opacity(52.0), 0.5);
    assert_eq!(shadow_opacity(84.0), 1.0);
    assert_eq!(shadow_opacity(460.0), 0.5);
    assert_eq!(shadow_opacity(492.0), 0.0);
    // Held: it stays put and keeps its shading.
    back.hold(200.0);
    assert_eq!((back.advance(1.0), back.done()), (None, false));
    assert!(back.fold().shadows.is_some());
}
