//! When the compass's quest stars start and whether they sound
//! (`eden_client::maps::compass::quest_effect` is their look).
//!
//! | What sets the point | Stars | Sound |
//! |---|---|---|
//! | The server adds or selects a quest, or moves the active one's point | Yes | Yes |
//! | A quest chosen by hand whose point is known | Yes, at once | Yes |
//! | A quest Eden chooses itself ("keep the current quest"), and the server's answer | Yes | No |
//! | The custom marker is placed | Yes | No |
//! | Anything while the map loads | No | No |
//!
//! The stars belong to the goal they were started for: once the locator shows
//! another one (the custom marker's turn starts or ends, another quest is
//! chosen), they end, and a point set for a goal that is not shown starts
//! none. Only the client's compass has them: the symbols' star and the
//! mission map's marker run on their own clocks.
//!
//! Source: the silent cases and [`QUIET_S`] are GWToolbox++'s
//! (`Modules/QuestModule.cpp`, `BlockQuestSound`).

use eden_client::maps::compass::quest_effect::QuestEffect;

/// How long a point Eden sets itself keeps the sound quiet, seconds.
const QUIET_S: f32 = 1.0;

/// The stars' state between frames.
#[derive(Debug, Default)]
pub(super) struct QuestStars {
    /// The goal whose point was set since the last frame.
    set: Option<u32>,
    /// A point set since the last frame sounds: an accepted quest's does,
    /// though "keep the current quest" takes the selection back at once.
    sound: bool,
    /// The running stars and their goal.
    running: Option<(u32, QuestEffect)>,
    /// The sound stays off this long, seconds.
    quiet: f32,
}

impl QuestStars {
    /// `goal`'s point was set.
    pub(super) fn set(&mut self, goal: u32, point: [f32; 2]) {
        self.set = point.iter().all(|v| v.is_finite()).then_some(goal);
        self.sound |= self.set.is_some() && self.quiet <= 0.0;
    }

    /// The points set in the next second make no sound.
    pub(super) const fn hush(&mut self) {
        self.quiet = QUIET_S;
    }

    /// One frame with the locator on `shown` (`None`: no locator, or the map
    /// loads): whether the sound plays.
    pub(super) fn frame(&mut self, shown: Option<u32>, dt: f32) -> bool {
        let sound = std::mem::take(&mut self.sound);
        self.quiet = (self.quiet - dt).max(0.0);
        let started = self.set.take().is_some_and(|g| Some(g) == shown);
        self.running = match shown {
            Some(goal) if started => Some((goal, QuestEffect::default())),
            _ => self
                .running
                .filter(|&(goal, _)| Some(goal) == shown)
                .and_then(|(goal, e)| Some((goal, e.advance(dt)?))),
        };
        started && sound
    }

    /// The running stars.
    pub(super) fn effect(&self) -> Option<QuestEffect> {
        self.running.map(|(_, e)| e)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AT: [f32; 2] = [1.0, 2.0];
    const DT: f32 = 1.0 / 60.0;

    /// **Fails if** a set point of the shown goal does not start the stars
    /// with their sound, each time it is set, or they outlive their second.
    #[test]
    fn a_set_point_starts_the_stars_every_time() {
        let mut s = QuestStars::default();
        assert!(!s.frame(Some(1), DT));
        assert!(s.effect().is_none());
        s.set(1, AT);
        assert!(s.frame(Some(1), DT));
        assert!(s.effect().is_some());
        assert!(!s.frame(Some(1), DT), "once per set");
        s.set(1, AT);
        assert!(s.frame(Some(1), DT), "the same point again");
        for _ in 0..62 {
            assert!(!s.frame(Some(1), DT));
        }
        assert!(s.effect().is_none());
    }

    /// **Fails if** the stars show on a goal they were not started for, or a
    /// point set while nothing is shown waits for the locator.
    #[test]
    fn the_stars_stay_with_their_own_goal() {
        let mut s = QuestStars::default();
        s.set(1, AT);
        assert!(!s.frame(Some(9), DT), "the custom marker is shown");
        assert!(s.effect().is_none());
        s.set(1, AT);
        assert!(s.frame(Some(1), DT));
        assert!(!s.frame(Some(9), DT));
        assert!(s.effect().is_none(), "the marker took the locator");
        s.set(1, AT);
        assert!(!s.frame(None, DT), "the map loads");
        assert!(!s.frame(Some(1), DT));
        assert!(s.effect().is_none());
        s.set(1, [f32::INFINITY; 2]);
        assert!(!s.frame(Some(1), DT), "no point");
    }

    /// **Fails if** a point Eden sets itself sounds, or keeps later ones quiet.
    #[test]
    fn edens_own_choice_is_silent_for_a_second() {
        let mut s = QuestStars::default();
        s.hush();
        s.set(1, AT);
        assert!(!s.frame(Some(1), 0.5));
        assert!(s.effect().is_some(), "stars without the sound");
        s.set(1, AT);
        assert!(!s.frame(Some(1), 0.5), "the server's answer");
        s.set(1, AT);
        assert!(s.frame(Some(1), 0.5));
    }

    /// **Fails if** an accepted quest loses its sound because the quest
    /// before it is selected again in the same frame.
    #[test]
    fn an_accepted_quest_sounds_though_the_old_one_stays() {
        let mut s = QuestStars::default();
        s.set(2, AT);
        s.hush();
        s.set(1, AT);
        assert!(s.frame(Some(1), DT));
        s.set(1, AT);
        assert!(!s.frame(Some(1), DT), "the server's answer");
    }
}
