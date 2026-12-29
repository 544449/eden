//! GWToolbox's "Hide GW compass pings" (`Minimap.cpp`
//! `hide_compass_pings`, default off; `a23b7d85a`, the final rule
//! `57a67e3c9` / `d3c368680`, `upstream/dev` `e49e6ad6f`). GWToolbox
//! blocks these:
//!
//! | message | here | blocked when |
//! |---|---|---|
//! | `kCompassPing` (`StoC 146`) | [`CompassPings::hides_ping`] | the switch is on |
//! | `kCompassDraw` (`StoC 145`) with one point that does not continue a drawing session seen in the last 5 s | [`CompassPings::hides_draw`] | the switch is on |
//! | `kCompassDraw` with more points, or continuing a session (the session's time is then renewed) | [`CompassPings::hides_draw`] | `hide_compass_drawings` |
//!
//! The agent ping of a call (`StoC 52`) and the player's own compass click
//! are not these messages and stay. GWToolbox packs the
//! session key as `player << 16 | session` (both asserted under `0xffff`);
//! Eden keys on the pair, the same key for those bounds.
//!
//! Source: transcribed from GWToolbox++ `Minimap.cpp`
//! `OnCompassFrame_UICallback`.

/// A drawing session continues while its last draw is at most this old
/// (`TIMER_DIFF(found->second) <= 5000`), ms.
pub const SESSION_MS: u64 = 5000;

/// The drawing sessions GWToolbox remembers (`compass_drawing_sessions`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CompassPings {
    /// `(player, session)` and its last draw, ms.
    sessions: Vec<((u32, u32), u64)>,
}

impl CompassPings {
    /// `kCompassPing` (`StoC 146`): hidden while `hide` is on.
    #[must_use]
    pub const fn hides_ping(hide: bool) -> bool {
        hide
    }

    /// `kCompassDraw` (`StoC 145`) of `points` knots for `(player,
    /// session)` at `now_ms`: a lone point that continues no session is a
    /// ping, hidden while `hide` is on; anything else is a drawing (its
    /// session renewed), hidden while `hide_drawings` is on.
    pub fn hides_draw(
        &mut self,
        player: u32,
        session: u32,
        points: usize,
        now_ms: u64,
        (hide, hide_drawings): (bool, bool),
    ) -> bool {
        let key = (player, session);
        // Sessions past the window can no longer continue: dropped.
        self.sessions
            .retain(|&(_, at)| now_ms.saturating_sub(at) <= SESSION_MS);
        let continuing = self.sessions.iter().any(|&(k, _)| k == key);
        if points != 1 || continuing {
            self.sessions.retain(|&(k, _)| k != key);
            self.sessions.push((key, now_ms));
            hide_drawings
        } else {
            hide
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{CompassPings, SESSION_MS};

    /// A lone point is a ping (hidden with the switch on, kept with it
    /// off); a stroke of more points is a drawing and is kept, and a lone
    /// point continuing it within 5 s is part of it. Fails when the session is
    /// not read, or the window is `<` 5000.
    #[test]
    fn a_lone_point_is_a_ping_unless_it_continues_a_drawing() {
        let mut f = CompassPings::default();
        assert!(f.hides_draw(1, 7, 1, 0, (true, false)), "a ping");
        assert!(!f.hides_draw(1, 7, 1, 0, (false, false)), "switch off");
        assert!(!f.hides_draw(1, 8, 3, 100, (true, false)), "a drawing");
        assert!(
            !f.hides_draw(1, 8, 1, 100 + SESSION_MS, (true, false)),
            "continues it"
        );
        assert!(
            f.hides_draw(1, 8, 1, 100 + 2 * SESSION_MS + 1, (true, false)),
            "the session lapsed: a ping again"
        );
        assert!(
            f.hides_draw(2, 8, 1, 200, (true, false)),
            "another player's session"
        );
        assert!(
            f.hides_draw(3, 9, 4, 300, (false, true)),
            "a drawing hidden"
        );
        assert!(
            f.hides_draw(3, 9, 1, 400, (false, true)),
            "its continuation hidden"
        );
        assert!(!f.hides_draw(4, 9, 1, 400, (false, true)), "a ping kept");
        assert!(CompassPings::hides_ping(true));
        assert!(!CompassPings::hides_ping(false));
    }
}
