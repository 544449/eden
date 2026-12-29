use super::{Beat, Reporter};

const fn inside(at: u64, callback: &'static str, step: &'static str) -> Beat {
    Beat {
        inside: Some((at, callback)),
        step,
        due_ms: None,
    }
}

#[test]
fn a_callback_not_back_names_its_step_then_doubles_then_ends() {
    let mut reporter = Reporter::default();
    let beat = inside(1_000, "new_events", "shell tick: updates");
    assert_eq!(reporter.look(beat, 2_900), None);
    assert_eq!(
        reporter.look(beat, 3_100).as_deref(),
        Some("event loop: not back for 2 s, in \"new_events\" at step \"shell tick: updates\"")
    );
    // Quiet until the stall doubles.
    assert_eq!(reporter.look(beat, 4_000), None);
    assert!(reporter.look(beat, 5_300).is_some());
    let back = Beat {
        inside: None,
        due_ms: None,
        ..beat
    };
    assert_eq!(
        reporter.look(back, 5_400).as_deref(),
        Some("event loop: moving again (last step \"shell tick: updates\")")
    );
    assert_eq!(reporter.look(back, 9_000), None);
}

#[test]
fn a_loop_past_its_wake_is_reported_and_a_plain_wait_never_is() {
    let mut reporter = Reporter::default();
    let waiting = Beat {
        inside: None,
        step: "suspended: service",
        due_ms: None,
    };
    assert_eq!(reporter.look(waiting, 60_000), None);
    let due = Beat {
        due_ms: Some(10_000),
        ..waiting
    };
    assert_eq!(reporter.look(due, 11_000), None);
    assert_eq!(
        reporter.look(due, 12_500).as_deref(),
        Some("event loop: no wake for 2 s past its deadline (last step \"suspended: service\")")
    );
}
