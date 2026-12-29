//! When the Android session service runs: the decision, apart from JNI, so
//! it is tested on every platform (`session_service` carries it out).
//!
//! Eden-original; no reference-project provenance.

/// What to do with the session service.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ServiceStep {
    /// Start it.
    Start,
    /// Stop it.
    Stop,
    /// Leave it as it is.
    Keep,
}

/// The service runs while the app is `away` (suspended, or out of focus) and
/// a session is `live`; `running` is whether it runs now.
pub(crate) const fn service_step(running: bool, away: bool, live: bool) -> ServiceStep {
    match (running, away && live) {
        (false, true) => ServiceStep::Start,
        (true, false) => ServiceStep::Stop,
        _ => ServiceStep::Keep,
    }
}

#[cfg(test)]
mod tests {
    use super::{ServiceStep, service_step};

    /// Away with a live session starts it; back (or the session ended) stops
    /// it; nothing else moves it.
    #[test]
    fn the_service_runs_only_while_away_with_a_live_session() {
        assert_eq!(service_step(false, true, true), ServiceStep::Start);
        assert_eq!(service_step(true, true, true), ServiceStep::Keep);
        assert_eq!(
            service_step(true, false, true),
            ServiceStep::Stop,
            "back in front"
        );
        assert_eq!(
            service_step(true, true, false),
            ServiceStep::Stop,
            "the session ended"
        );
        assert_eq!(
            service_step(false, true, false),
            ServiceStep::Keep,
            "no session"
        );
        assert_eq!(
            service_step(false, false, true),
            ServiceStep::Keep,
            "in front"
        );
    }
}
