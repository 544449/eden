use super::*;

fn touch(id: u64, phase: TouchPhase, at: [f32; 2]) -> Event {
    Event::Touch {
        device_id: egui::TouchDeviceId(0),
        id: egui::TouchId(id),
        phase,
        pos: Pos2::new(at[0], at[1]),
        force: None,
    }
}

/// What the window library makes of the first finger beside its touch.
fn first(phase: TouchPhase, at: [f32; 2]) -> Vec<Event> {
    let pos = Pos2::new(at[0], at[1]);
    let mut out = vec![touch(1, phase, at)];
    match phase {
        TouchPhase::Start => out.extend([Event::PointerMoved(pos), press(pos, true)]),
        TouchPhase::Move => out.push(Event::PointerMoved(pos)),
        TouchPhase::End => out.extend([press(pos, false), Event::PointerGone]),
        TouchPhase::Cancel => out.push(Event::PointerGone),
    }
    out
}

/// A 1000 x 500 window with a button over (0..50, 400..500) and one over
/// (900..1000, 300..500).
fn run(f: &mut Fingers, events: Vec<Event>, now_ms: f64) -> (Vec<Event>, Moves) {
    run_as(f, events, now_ms, false)
}

/// [`run`], while a flag is being placed when `placing`.
fn run_as(f: &mut Fingers, events: Vec<Event>, now_ms: f64, placing: bool) -> (Vec<Event>, Moves) {
    run_in(f, events, now_ms, placing, false)
}

/// [`run_as`], while the pointer's finger scrolls a list when `swiping`.
fn run_in(
    f: &mut Fingers,
    mut events: Vec<Event>,
    now_ms: f64,
    placing: bool,
    swiping: bool,
) -> (Vec<Event>, Moves) {
    let free = |[x, y]: [f32; 2]| !(x < 50.0 && y > 400.0 || x > 900.0 && y > 300.0);
    let window = Window {
        size: [1000.0, 500.0],
        inch: 100.0,
        unit: 1.0,
        radius: 75.0,
        free: &free,
        placing,
        swiping,
        now_ms,
    };
    let moves = f.feed(&mut events, &window);
    (events, moves)
}

/// The first finger walks and the second presses a button: the walk goes on,
/// the button gets an ordinary press and release, and nothing of the walking
/// finger is left for the world.
///
/// Fails when the library's own pointer events are kept (the world sees the
/// stick's press).
#[test]
fn one_finger_walks_while_another_presses_a_button() {
    use TouchPhase::{End, Move, Start};
    let mut f = Fingers::default();
    let (left, _) = run(&mut f, first(Start, [100.0, 300.0]), 0.0);
    assert!(left.is_empty(), "{left:?}");
    let (left, _) = run(&mut f, first(Move, [100.0, 200.0]), 10.0);
    assert!(left.is_empty(), "{left:?}");
    assert!(f.stick().walk()[1] > 0.99);

    let at = Pos2::new(950.0, 400.0);
    let (left, _) = run(&mut f, vec![touch(2, Start, [950.0, 400.0])], 20.0);
    assert_eq!(left, [Event::PointerMoved(at), press(at, true)]);
    let (left, _) = run(&mut f, vec![touch(2, End, [950.0, 400.0])], 30.0);
    assert_eq!(left, [press(at, false), Event::PointerGone]);
    assert!(f.stick().walk()[1] > 0.99, "still walking");

    let (left, _) = run(&mut f, first(End, [100.0, 200.0]), 40.0);
    assert!(left.is_empty(), "{left:?}");
    assert!(f.stick().shown().is_none());
}

/// One finger walks, the other turns the camera; a tap on the open world is
/// one click there, and a button under the stick's area is still a button.
#[test]
fn the_other_hand_looks_and_taps() {
    use TouchPhase::{End, Move, Start};
    let mut f = Fingers::default();
    run(&mut f, first(Start, [100.0, 300.0]), 0.0);
    let (_, none) = run(
        &mut f,
        vec![
            touch(2, Start, [600.0, 200.0]),
            touch(2, Move, [610.0, 200.0]),
        ],
        10.0,
    );
    assert_eq!(none.look, [0.0, 0.0], "the move that begins it");
    let (left, moves) = run(&mut f, vec![touch(2, Move, [620.0, 200.0])], 20.0);
    // Ten points of a swipe 125 long (a five inch side: 1.0833 inches).
    let want = 10.0 / (100.0 * (0.75 + 0.5 * 2.0 / 3.0)) * 1000.0;
    assert!((moves.look[0] - want).abs() < 0.01, "{:?}", moves.look);
    assert!(left.iter().all(|e| matches!(e, Event::Touch { .. })));
    let (left, _) = run(&mut f, vec![touch(2, End, [620.0, 200.0])], 30.0);
    assert!(
        left.iter().all(|e| matches!(e, Event::Touch { .. })),
        "no click"
    );

    run(&mut f, vec![touch(3, Start, [600.0, 200.0])], 40.0);
    let (left, _) = run(&mut f, vec![touch(3, End, [601.0, 200.0])], 50.0);
    let at = Pos2::new(600.0, 200.0);
    let clicks: Vec<_> = left
        .into_iter()
        .filter(|e| !matches!(e, Event::Touch { .. }))
        .collect();
    assert_eq!(
        clicks,
        [
            Event::PointerMoved(at),
            press(at, true),
            press(at, false),
            Event::PointerGone
        ]
    );

    let mut f = Fingers::default();
    let (left, _) = run(&mut f, first(Start, [20.0, 450.0]), 60.0);
    assert_eq!(left.len(), 2, "the button's: {left:?}");
    assert!(f.stick().shown().is_none());
}

/// A finger held on the open world is the held left button, as a mouse's
/// click-and-hold: still within 8 points (dp on a phone) past the hold, the
/// pointer goes down where the finger is, follows it (the click-hold walk
/// steers by it) and comes up at its lift. One moved past the slop first is
/// the look and never the button.
///
/// Fails when the hold is kept as a swipe (no press).
#[test]
fn a_finger_held_on_the_open_world_is_the_held_left_button() {
    use TouchPhase::{End, Move, Start};
    let pointer = |events: &[Event]| -> Vec<Event> {
        events
            .iter()
            .filter(|e| !matches!(e, Event::Touch { .. }))
            .cloned()
            .collect()
    };
    let mut f = Fingers::default();
    run(&mut f, first(Start, [600.0, 200.0]), 0.0);
    let (left, moves) = run(&mut f, first(Move, [605.0, 203.0]), 100.0);
    assert_eq!(moves.look, [0.0, 0.0]);
    assert!(pointer(&left).is_empty(), "{left:?}");
    // Past the hold, the finger still: a frame with no event.
    let (left, _) = run(&mut f, vec![], 250.0);
    let at = Pos2::new(605.0, 203.0);
    assert_eq!(pointer(&left), [Event::PointerMoved(at), press(at, true)]);
    let to = Pos2::new(700.0, 250.0);
    let (left, moves) = run(&mut f, first(Move, [700.0, 250.0]), 300.0);
    assert_eq!(moves.look, [0.0, 0.0], "no look once held");
    assert_eq!(pointer(&left), [Event::PointerMoved(to)]);
    let (left, _) = run(&mut f, first(End, [700.0, 250.0]), 350.0);
    assert_eq!(pointer(&left), [press(to, false), Event::PointerGone]);

    run(&mut f, first(Start, [600.0, 200.0]), 400.0);
    run(&mut f, first(Move, [609.0, 200.0]), 450.0);
    let (left, moves) = run(&mut f, first(Move, [620.0, 200.0]), 700.0);
    assert!(moves.look[0] > 0.0, "the look: {moves:?}");
    assert!(pointer(&left).is_empty(), "{left:?}");
}

/// Two fingers on the zone are the pinch's: both touches go on, the camera
/// does not turn and nothing clicks.
#[test]
fn two_fingers_on_the_zone_neither_look_nor_click() {
    use TouchPhase::{End, Move, Start};
    let mut f = Fingers::default();
    run(&mut f, first(Start, [500.0, 200.0]), 0.0);
    run(&mut f, vec![touch(2, Start, [700.0, 200.0])], 10.0);
    let (left, moves) = run(
        &mut f,
        vec![
            touch(2, Move, [760.0, 200.0]),
            touch(2, Move, [800.0, 200.0]),
        ],
        20.0,
    );
    assert_eq!(moves, Moves::default());
    assert_eq!(left.len(), 2, "the pinch reads them");
    let mut ends = first(End, [500.0, 200.0]);
    ends.push(touch(2, End, [800.0, 200.0]));
    let (left, _) = run(&mut f, ends, 30.0);
    assert!(
        left.iter().all(|e| matches!(e, Event::Touch { .. })),
        "{left:?}"
    );
}

/// The mouse on the stick's area holds the stick and the world sees no
/// button; right of it the mouse is the world's as ever; a lost focus lets
/// everything go.
#[test]
fn the_mouse_holds_the_stick_and_keeps_the_world() {
    let button = |at: [f32; 2], button, pressed| Event::PointerButton {
        pos: Pos2::new(at[0], at[1]),
        button,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    let left = PointerButton::Primary;
    let mut f = Fingers::default();
    let (rest, _) = run(&mut f, vec![button([100.0, 300.0], left, true)], 0.0);
    assert_eq!(rest.len(), 0);
    let moved = Event::PointerMoved(Pos2::new(600.0, 300.0));
    let (rest, _) = run(&mut f, vec![moved.clone()], 10.0);
    assert_eq!(rest, [moved]);
    assert!(f.stick().walk()[0] > 0.99, "past the area's edge");
    let (rest, _) = run(&mut f, vec![button([600.0, 300.0], left, false)], 20.0);
    assert_eq!(rest.len(), 0);
    assert!(f.stick().shown().is_none());

    for which in [left, PointerButton::Secondary] {
        let presses = vec![
            button([600.0, 200.0], which, true),
            button([600.0, 200.0], which, false),
        ];
        let (remaining, steps) = run(&mut f, presses.clone(), 30.0);
        assert_eq!(remaining, presses);
        assert_eq!(steps, Moves::default());
    }

    run(&mut f, vec![button([100.0, 300.0], left, true)], 40.0);
    assert!(f.stick().shown().is_some());
    run(&mut f, vec![Event::WindowFocused(false)], 50.0);
    assert!(f.stick().shown().is_none());
}

/// While a flag is being placed a tap on the stick's area is one click
/// there, a touch's or the left mouse button's, and its next quick tap is no
/// autorun. A drag still walks and clicks nothing, as does a held finger;
/// without a flag a tap there is nobody's.
///
/// Fails when `tapped` ignores `placing` (the tap with no flag) or leaves its
/// release to the stick (autorun).
#[test]
fn a_tap_on_the_stick_places_a_flag() {
    use TouchPhase::{End, Move, Start};
    let at = [100.0, 300.0];
    let pos = Pos2::new(at[0], at[1]);
    let click = [
        Event::PointerMoved(pos),
        press(pos, true),
        press(pos, false),
    ];
    let button = |which, pressed| Event::PointerButton {
        pos,
        button: which,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };

    let mut f = Fingers::default();
    let (left, _) = run_as(&mut f, first(Start, at), 1000.0, true);
    assert!(left.is_empty(), "{left:?}");
    let (left, moves) = run_as(&mut f, first(End, at), 1050.0, true);
    assert_eq!(left[..3], click);
    assert_eq!(left[3..], [Event::PointerGone]);
    assert_eq!(moves, Moves::default());
    run(&mut f, first(Start, at), 1100.0);
    let (left, moves) = run(&mut f, first(End, at), 1150.0);
    assert!(left.is_empty() && !moves.autorun, "{left:?} {moves:?}");

    // Dragged, then held.
    for (to, up_ms) in [([100.0, 200.0], 2050.0), (at, 2300.0)] {
        let mut f = Fingers::default();
        run_as(&mut f, first(Start, at), 2000.0, true);
        run_as(&mut f, first(Move, to), 2010.0, true);
        #[allow(clippy::float_cmp, reason = "the test's own two points")]
        let dragged = to != at;
        assert_eq!(f.stick().walk()[1] > 0.9, dragged);
        let (left, _) = run_as(&mut f, first(End, to), up_ms, true);
        assert!(left.is_empty(), "{to:?}: {left:?}");
        assert!(f.stick().shown().is_none());
    }

    for which in [PointerButton::Primary, PointerButton::Secondary] {
        let mut f = Fingers::default();
        let events = vec![button(which, true), button(which, false)];
        let (left, _) = run_as(&mut f, events, 3000.0, true);
        if which == PointerButton::Primary {
            assert_eq!(left, click);
        } else {
            assert!(left.is_empty(), "{left:?}");
        }
        assert!(f.stick().shown().is_none());
    }
}

/// While one finger scrolls a list a new one starts neither the stick nor the
/// camera nor a press, all the way to its lift; a stick already held goes on.
/// Fails when `Window::swiping` is not asked.
#[test]
fn a_second_finger_during_a_swipe_starts_nothing() {
    use TouchPhase::{End, Move, Start};
    let mut f = Fingers::default();
    run(&mut f, vec![touch(1, Start, [100.0, 300.0])], 0.0);
    run(&mut f, vec![touch(1, Move, [100.0, 200.0])], 10.0);
    run(&mut f, vec![touch(2, Start, [950.0, 400.0])], 20.0);
    for (id, at) in [(3, [600.0, 200.0]), (4, [200.0, 200.0]), (5, [20.0, 450.0])] {
        let to = [at[0] + 80.0, at[1]];
        for (phase, at) in [(Start, at), (Move, to), (Move, at), (End, at)] {
            let out = run_in(&mut f, vec![touch(id, phase, at)], 30.0, false, true);
            assert_eq!(out, (vec![], Moves::default()), "{id} {phase:?}");
        }
    }
    assert!(f.stick().walk()[1] > 0.99, "still walking");
    let to = Pos2::new(950.0, 380.0);
    let (left, _) = run_in(
        &mut f,
        vec![touch(2, Move, [950.0, 380.0])],
        40.0,
        false,
        true,
    );
    assert_eq!(left, [Event::PointerMoved(to)], "the swipe goes on");
}
