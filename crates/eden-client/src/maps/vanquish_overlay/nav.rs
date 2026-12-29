//! "Navigate to closest enemy": GWToolbox's navigation, with Eden's transient goal.
//!
//! | here | `VanquishMapOverlayWidget.cpp` (`upstream/dev` `9d5777f14`) |
//! |---|---|
//! | [`Navigator::update`]: the tracked foe (alive or stale) nearest the player by straight line | `NavigateToClosestEnemy` `:653-685` |
//! | no foe, or the target within [`HIDE_RANGE`]: no goal (navigation stays on) | `:614-637`, `:674-682` |
//! | the goal moves only when the target moved [`MOVE_RANGE`] from it | `:639` (`MARKER_UPDATE_DIST`) |
//! | [`Navigator::user_marker_changed`]: the user's own marker ends navigation | `OnCustomMarkerChanged` `:830-840` |
//! | leaving the explorable area stops it | `Update` `:977` |
//!
//! **OURS**: the goal is Eden's own, handed to the quest-path
//! planner for the frame - GWToolbox overwrites its single persisted custom
//! marker and Stop clears it; here the saved marker is never written. No
//! movement is sent. GWToolbox's failed world-map conversion
//! (`:641-650`) has no counterpart: the goal stays in the map's game units.
//!
//! Source: rules transcribed from GWToolbox++
//! `Widgets/VanquishMapOverlayWidget.cpp`.

use super::{COMPASS_RANGE, VanquishTracker};

/// The goal is hidden while the target is this close (`HIDE_RANGE_SQ`,
/// half compass range).
pub const HIDE_RANGE: f32 = COMPASS_RANGE * 0.5;
/// The goal follows the target once it is this far from it
/// (`MARKER_UPDATE_DIST`).
pub const MOVE_RANGE: f32 = 500.0;

/// The navigation's state.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Navigator {
    active: bool,
    goal: Option<[f32; 2]>,
}

impl Navigator {
    /// "Navigate to closest enemy".
    pub const fn start(&mut self) {
        self.active = true;
        self.goal = None;
    }

    /// "Stop navigating" (the saved marker untouched).
    pub const fn stop(&mut self) {
        self.active = false;
        self.goal = None;
    }

    /// Navigating.
    #[must_use]
    pub const fn active(&self) -> bool {
        self.active
    }

    /// The user placed or removed their own marker: navigation ends, their
    /// marker stays theirs.
    pub const fn user_marker_changed(&mut self) {
        self.stop();
    }

    /// One tracking update: the goal to show this frame (`None`: none, or
    /// hidden near the target). `explorable` off stops navigation.
    pub fn update(
        &mut self,
        tracker: &VanquishTracker,
        player: Option<[f32; 2]>,
        explorable: bool,
    ) -> Option<[f32; 2]> {
        if !self.active {
            return None;
        }
        if !explorable {
            self.stop();
            return None;
        }
        let Some(p) = player else {
            return self.goal;
        };
        let Some(target) = tracker.nearest(p) else {
            self.goal = None;
            return None;
        };
        if distance_sq(target, p) < HIDE_RANGE * HIDE_RANGE {
            self.goal = None;
            return None;
        }
        if let Some(goal) = self.goal
            && distance_sq(goal, target) < MOVE_RANGE * MOVE_RANGE
        {
            return Some(goal);
        }
        self.goal = Some(target);
        self.goal
    }
}

/// The squared distance from `a` to `b`.
fn distance_sq(a: [f32; 2], b: [f32; 2]) -> f32 {
    let (dx, dy) = (a[0] - b[0], a[1] - b[1]);
    dx * dx + dy * dy
}

#[cfg(test)]
mod tests {
    use super::super::VanquishTracker;
    use super::super::tests::foe;
    use super::Navigator;

    /// Catches: only alive foes considered; nearest by anything but a straight
    /// line.
    #[test]
    fn the_target_is_the_nearest_alive_or_stale_foe() {
        let mut t = VanquishTracker::default();
        let p = [0.0, 0.0];
        t.update(
            1,
            Some(p),
            false,
            &[foe(1, [9000.0, 0.0]), foe(2, [0.0, 3000.0])],
        );
        // Foe 2 despawns within 4500: stale, still the target.
        t.update(1, Some(p), false, &[foe(1, [9000.0, 0.0])]);
        let mut n = Navigator::default();
        assert_eq!(n.update(&t, Some(p), true), None, "not started");
        n.start();
        assert_eq!(n.update(&t, Some(p), true), Some([0.0, 3000.0]));
    }

    /// Catches: the goal kept inside 2500, or moved for every step of the
    /// target.
    #[test]
    fn the_goal_hides_inside_2500_and_moves_past_500() {
        let mut t = VanquishTracker::default();
        let mut n = Navigator::default();
        n.start();
        let p = [0.0, 0.0];
        t.update(1, Some(p), false, &[foe(1, [3000.0, 0.0])]);
        assert_eq!(n.update(&t, Some(p), true), Some([3000.0, 0.0]));
        t.update(1, Some(p), false, &[foe(1, [3400.0, 0.0])]);
        assert_eq!(
            n.update(&t, Some(p), true),
            Some([3000.0, 0.0]),
            "moved 400: kept"
        );
        t.update(1, Some(p), false, &[foe(1, [3600.0, 0.0])]);
        assert_eq!(
            n.update(&t, Some(p), true),
            Some([3600.0, 0.0]),
            "moved 600: follows"
        );
        t.update(1, Some(p), false, &[foe(1, [2400.0, 0.0])]);
        assert_eq!(n.update(&t, Some(p), true), None, "inside 2500: hidden");
        assert!(n.active(), "still navigating");
        t.update(1, Some(p), false, &[foe(1, [2600.0, 0.0])]);
        assert_eq!(
            n.update(&t, Some(p), true),
            Some([2600.0, 0.0]),
            "shown again"
        );
    }

    /// Catches: navigation surviving the user's own marker or leaving the area.
    #[test]
    fn a_user_marker_or_leaving_the_area_ends_it() {
        let mut t = VanquishTracker::default();
        t.update(1, Some([0.0, 0.0]), false, &[foe(1, [3000.0, 0.0])]);
        let mut n = Navigator::default();
        n.start();
        assert!(n.update(&t, Some([0.0, 0.0]), true).is_some());
        n.user_marker_changed();
        assert!(!n.active());
        assert_eq!(n.update(&t, Some([0.0, 0.0]), true), None);
        n.start();
        assert_eq!(n.update(&t, Some([0.0, 0.0]), false), None);
        assert!(!n.active(), "an outpost stops it");
    }
}
