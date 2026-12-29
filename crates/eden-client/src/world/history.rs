//! How the drawn copy follows the server copy: the agent tracker's movement
//! history and its playback.
//!
//! The movement orders `41`/`42`/`43` reach only the server copy of an agent.
//! Every time the server copy begins a leg,
//! stops or is placed, the tracker's update records its motion
//! ([`History::update`]). Each
//! frame, before the drawn copy's clock moves, the tracker's advance
//! looks that record up at the drawn copy's time
//! ([`History::lookup`]) and
//! corrects the drawn copy: placed on the recorded path when it is more than
//! 25 units off, and sent on toward the recorded leg's end when its own
//! destination differs.
//!
//! A drawn agent whose agent flags have bit `0x10000` is skipped: neither
//! corrected nor refreshed.
//!
//! A client-controlled agent (the local player's click-to-move,
//! the tracker's client-controlled flag) runs the tracker the other way round: the record is
//! the drawn copy's, and the server copy is tested against it
//! ([`super::control`]).

// The float-to-unsigned conversion: Eden's one copy.
use eden_compat::table_math::f32_to_u32 as float_to_unsigned_round;
use eden_pathing::MapPoint;

use super::agent::{AgentMotion, Bounds};

/// How far, in ms, the playback may look either side of the drawn copy's
/// time.
pub const LOOK_MS: i32 = 250;

/// A record older than this is replaced even if nothing changed.
pub const RECORD_REFRESH_MS: i32 = 2500;

/// With the newest record older than this, the tracker's advance refreshes the
/// history from the server copy.
pub const STALE_MS: i32 = 3333;

/// The squared distance within which a recorded point counts as "here"
/// (25 units).
pub const NEAR_SQ: f32 = 625.0;

/// Eden's bound on records per agent, the oldest dropped first. The client's
/// pool is shared, in 256-record blocks recycled by age
/// (5000 ms), with no count bound. Each lookup already drops everything older
/// than its match.
pub const MAX_RECORDS: usize = 256;

/// One recorded moment of the server copy's motion.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Record {
    /// Server ms the record was taken at.
    pub time: u32,
    /// Where the server copy was then.
    pub point: MapPoint,
    /// Its velocity then, units per second.
    pub velocity: [f32; 2],
    /// Its max speed.
    pub max_speed: f32,
    /// Its move speed.
    pub move_speed: f32,
    /// Its facing mode.
    pub facing: u32,
}

impl Record {
    fn is_still(&self) -> bool {
        is_zero(self.velocity)
    }

    /// Where this record's motion puts the agent at
    /// `t`, the leg ending at `end` at `end_time`. The elapsed time is the
    /// **unsigned** difference, as `f32`, times `0.001f` — the leg evaluation
    /// here uses the `float` constant, not the point at time's double one.
    fn point_at(&self, end: MapPoint, end_time: u32, t: u32) -> MapPoint {
        if end_time != 0 && t == end_time {
            return end;
        }
        let dt = u32_as_f32(t.wrapping_sub(self.time)) * 0.001;
        MapPoint::new(
            self.velocity[0] * dt + self.point.x,
            dt * self.velocity[1] + self.point.y,
            self.point.plane,
        )
    }
}

/// What the playback decided for one agent at one time.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lookup {
    /// Where the drawn copy should be.
    pub point: MapPoint,
    /// The end of the leg it should be walking, or `None` for standing.
    pub dest: Option<MapPoint>,
    /// The record the answer came from: its move speed and facing go with
    /// `dest`.
    pub record: Option<Record>,
}

/// One agent's tracker state.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct History {
    /// Oldest first; the client's list runs newest first.
    records: Vec<Record>,
    /// Where the server copy's current motion ends.
    end: Option<MapPoint>,
    /// When it gets there.
    end_time: u32,
}

impl History {
    /// Whether anything has been recorded.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }

    /// The newest record's time.
    #[must_use]
    pub fn newest_time(&self) -> Option<u32> {
        self.records.last().map(|r| r.time)
    }

    /// The records, oldest first.
    #[must_use]
    pub fn records(&self) -> &[Record] {
        &self.records
    }

    /// Forgets everything (as the control give-back and the client-controlled
    /// set do).
    pub fn clear(&mut self) {
        self.records.clear();
    }

    /// The track-behind test's walk:
    /// each record's point to the next newer one (the newest to the state's
    /// end) is a segment; the **oldest** segment `check` accepts is kept with
    /// everything newer, older records are unlinked. `false` when none does.
    pub(super) fn track_segments(&mut self, check: impl Fn(MapPoint, MapPoint) -> bool) -> bool {
        let mut newer = self.end;
        let mut found = None;
        for (i, r) in self.records.iter().enumerate().rev() {
            if let Some(b) = newer.filter(|b| !b.is_unset())
                && check(r.point, b)
            {
                found = Some(i);
            }
            newer = Some(r.point);
        }
        match found {
            Some(i) => {
                self.records.drain(..i);
                true
            }
            None => false,
        }
    }

    /// Updates the history with `(state, agent)` at the server copy's time
    /// `now`.
    #[allow(clippy::float_cmp, reason = "the client compares the floats exactly")]
    pub fn update(&mut self, m: &AgentMotion, now: u32, bounds: Option<Bounds>) {
        if m.point.is_unset() {
            return;
        }
        let p = m.point_or_leg_end(now, bounds);
        let (end, end_time) = if m.stop_movement == 0 {
            (p, now)
        } else {
            (m.segment.unwrap_or(p), m.stop_movement)
        };
        let changed = match self.records.last() {
            None => true,
            Some(head) => {
                signed(now.wrapping_sub(head.time)) > RECORD_REFRESH_MS
                    || self.end.is_none_or(|e| !same_point(e, end))
                    || head.velocity != m.velocity
                    || head.max_speed != m.max_speed
                    || head.move_speed != m.move_speed
                    || head.facing != m.facing
            }
        };
        if changed {
            self.end = Some(end);
            self.end_time = end_time;
            if self.records.len() >= MAX_RECORDS {
                self.records.remove(0);
            }
            self.records.push(Record {
                time: now,
                point: p,
                velocity: m.velocity,
                max_speed: m.max_speed,
                move_speed: m.move_speed,
                facing: m.facing,
            });
        } else if m.stop_movement == 0 {
            // Standing and unchanged: the standing stretch just gets longer.
            self.end = Some(p);
            self.end_time = now;
        }
    }

    /// A lookup `(t, here, velocity)`: where the drawn copy, at `here` and
    /// moving at `velocity` at its time `t`, should be, and where it should be
    /// going. Records older than the match are dropped, as the client unlinks
    /// them. `None` where the client asserts (no match).
    pub fn lookup(&mut self, t: u32, here: MapPoint, velocity: [f32; 2]) -> Option<Lookup> {
        let newest = self.records.len().checked_sub(1)?;
        let mut end = self.end;
        let mut end_time = self.end_time;
        if signed(t.wrapping_sub(end_time)) > LOOK_MS {
            // Past the end of everything recorded: stand at the end.
            let point = end
                .filter(|e| !e.is_unset())
                .or_else(|| self.records.last().map(|r| r.point))?;
            return Some(Lookup {
                point,
                dest: None,
                record: None,
            });
        }
        // Skip records that start more than 250 ms after `t`.
        let mut i = newest;
        loop {
            let r = *self.records.get(i)?;
            if signed(r.time.wrapping_sub(t)) <= LOOK_MS {
                break;
            }
            if i == 0 {
                return Some(Lookup {
                    point: r.point,
                    dest: None,
                    record: Some(r),
                });
            }
            end = Some(r.point);
            end_time = r.time;
            i = i.saturating_sub(1);
        }
        let mut best: Option<(usize, Lookup)> = None;
        let mut best_d2 = NEAR_SQ;
        loop {
            let r = *self.records.get(i)?;
            let tt = if signed(t.wrapping_sub(r.time)) < 0 {
                r.time
            } else if end_time != 0 && t != end_time && signed(t.wrapping_sub(end_time)) >= 0 {
                end_time
            } else {
                t
            };
            let ahead = signed(tt.wrapping_sub(t)) >= 0;
            if best_d2.to_bits() == NEAR_SQ.to_bits() && (best.is_none() || ahead) {
                let point = match end {
                    Some(e) if !e.is_unset() => r.point_at(e, end_time, tt),
                    _ => r.point,
                };
                let dest = if r.is_still() { None } else { end };
                best = Some((
                    i,
                    Lookup {
                        point,
                        dest,
                        record: Some(r),
                    },
                ));
            }
            if r.is_still() {
                let d2 = dist_sq(here, r.point);
                if d2 <= best_d2 {
                    best_d2 = d2;
                    best = Some((
                        i,
                        Lookup {
                            point: r.point,
                            dest: None,
                            record: Some(r),
                        },
                    ));
                }
            } else if let Some(e) = end
                && let Some((q, d2)) = r.nearest_on_leg(e, end_time, t, here)
                && d2 <= best_d2
            {
                best_d2 = d2;
                best = Some((
                    i,
                    Lookup {
                        point: q,
                        dest: Some(e),
                        record: Some(r),
                    },
                ));
            }
            let settled = is_zero(velocity) && best_d2.to_bits() != NEAR_SQ.to_bits();
            if settled || signed(t.wrapping_sub(r.time)) > LOOK_MS || i == 0 {
                break;
            }
            end = Some(r.point);
            end_time = r.time;
            i = i.saturating_sub(1);
        }
        let (index, found) = best?;
        self.records.drain(..index);
        Some(found)
    }
}

impl Record {
    /// The point of this record's leg nearest `here` in time, within 250 ms of
    /// `t`, and its squared distance: project
    /// `here` onto the leg, turn the fraction into a time with
    /// the float-to-unsigned conversion, clamp to `t ± 250`, and evaluate.
    fn nearest_on_leg(
        &self,
        end: MapPoint,
        end_time: u32,
        t: u32,
        here: MapPoint,
    ) -> Option<(MapPoint, f32)> {
        let span = dist_sq(self.point, end);
        let frac = if span >= 1.0 {
            project(here, self.point, end)
        } else {
            0.0
        };
        let duration = u32_as_f32(end_time.wrapping_sub(self.time));
        let mut tp = float_to_unsigned_round(duration * frac).wrapping_add(self.time);
        if signed(tp.wrapping_sub(t)) > LOOK_MS {
            tp = t.wrapping_add(LOOK_MS.cast_unsigned());
        } else if signed(t.wrapping_sub(tp)) > LOOK_MS {
            tp = t.wrapping_sub(LOOK_MS.cast_unsigned());
        }
        if signed(tp.wrapping_sub(self.time)) < 0 || signed(end_time.wrapping_sub(tp)) < 0 {
            return None;
        }
        let q = self.point_at(end, end_time, tp);
        Some((q, dist_sq(here, q)))
    }
}

/// The projection: the fraction along `a → b` of `p`'s projection,
/// clamped to `[0, 1]` by ordered compares (NaN stays NaN). Every operation
/// in `f32`.
fn project(p: MapPoint, a: MapPoint, b: MapPoint) -> f32 {
    segment_dist_sq(p, a, b).1
}

/// The squared distance from `p` to its projection on `a → b`, and the clamped
/// fraction: `d = (p − a) − (b − a)·t`, each operation in `f32`.
pub(super) fn segment_dist_sq(p: MapPoint, a: MapPoint, b: MapPoint) -> (f32, f32) {
    let (px, py) = (p.x - a.x, p.y - a.y);
    let (bx, by) = (b.x - a.x, b.y - a.y);
    let num = px * bx + py * by;
    let den = bx * bx + by * by;
    // `clamp` keeps NaN, as the client's ordered compares do.
    let t = (num / den).clamp(0.0, 1.0);
    let dx = px - bx * t;
    let dy = py - by * t;
    (dx * dx + dy * dy, t)
}

/// A velocity of exactly zero, the client's "standing" test.
#[allow(clippy::float_cmp, reason = "the client compares the floats exactly")]
fn is_zero(v: [f32; 2]) -> bool {
    v[0] == 0.0 && v[1] == 0.0
}

/// `|a − b|²`, every operation in `f32`.
fn dist_sq(a: MapPoint, b: MapPoint) -> f32 {
    let dx = a.x - b.x;
    let dy = a.y - b.y;
    dy * dy + dx * dx
}

/// Point equality as the client tests it: `x`, `y` and the plane.
#[allow(clippy::float_cmp, reason = "the client compares the floats exactly")]
fn same_point(a: MapPoint, b: MapPoint) -> bool {
    a.x == b.x && a.y == b.y && a.plane == b.plane
}

/// An unsigned ms count as `f32`.
#[allow(
    clippy::cast_precision_loss,
    reason = "the client's unsigned-to-float conversion"
)]
const fn u32_as_f32(v: u32) -> f32 {
    v as f32
}

#[allow(clippy::cast_possible_wrap, reason = "the client's signed reading")]
const fn signed(v: u32) -> i32 {
    v as i32
}

#[cfg(test)]
mod tests {
    #![allow(clippy::float_cmp)] // recorded points are copied, not computed

    use super::{History, MAX_RECORDS, Record, project};
    use crate::world::agent::still as standing;
    use eden_pathing::MapPoint;

    const ORIGIN: MapPoint = MapPoint::new(0.0, 0.0, 0);

    #[test]
    fn a_standing_stretch_extends_and_a_change_or_2500_ms_makes_a_record() {
        let mut h = History::default();
        let m = standing(1000);
        h.update(&m, 1000, None);
        h.update(&m, 1500, None);
        assert_eq!(h.records().len(), 1, "unchanged: the stretch grows");
        assert_eq!(h.end_time, 1500);
        h.update(&m, 3501, None);
        assert_eq!(h.records().len(), 2, "over 2500 ms since the last record");
        let mut moving = m;
        moving.update_movement(MapPoint::new(288.0, 0.0, 0), 0, None, 3600, None);
        h.update(&moving, 3600, None);
        assert_eq!(h.records().len(), 3);
        assert_eq!(h.end, Some(MapPoint::new(288.0, 0.0, 0)));
        assert_eq!(h.end_time, 4600);
    }

    #[test]
    fn past_the_recorded_end_the_drawn_copy_stands_at_it() {
        let mut h = History::default();
        let mut m = standing(1000);
        m.update_movement(MapPoint::new(288.0, 0.0, 0), 0, None, 1000, None);
        h.update(&m, 1000, None);
        // The leg ends at 2000; 251 ms later there is nothing to follow.
        let look = h
            .lookup(2251, MapPoint::new(100.0, 0.0, 0), [0.0, 0.0])
            .expect("a record");
        assert_eq!(look.point, MapPoint::new(288.0, 0.0, 0));
        assert_eq!(look.dest, None);
        // Within 250 ms of the end, the leg itself answers.
        let look = h
            .lookup(1500, MapPoint::new(144.0, 0.0, 0), [288.0, 0.0])
            .expect("a record");
        assert!((look.point.x - 144.0).abs() < 1e-3, "{look:?}");
        assert_eq!(look.dest, Some(MapPoint::new(288.0, 0.0, 0)));
    }

    /// Eden's bound: with no lookup draining it, the oldest record goes.
    #[test]
    fn the_history_keeps_at_most_max_records_dropping_the_oldest() {
        let mut h = History::default();
        let m = standing(0);
        let extra = 44_u32;
        let count = u32::try_from(MAX_RECORDS).expect("small") + extra;
        for i in 0..count {
            h.update(&m, i * 2501, None);
        }
        assert_eq!(h.records().len(), MAX_RECORDS);
        assert_eq!(h.records().first().map(|r| r.time), Some(extra * 2501));
        assert_eq!(h.newest_time(), Some((count - 1) * 2501));
        // The module docs' worst case: `MAX_AGENTS × MAX_RECORDS` of these.
        assert_eq!(std::mem::size_of::<Record>(), 36);
    }

    /// A lookup unlinks every record older than its match.
    #[test]
    fn a_lookup_drops_the_records_older_than_its_match() {
        let mut h = History::default();
        let m = standing(1000);
        h.update(&m, 1000, None);
        h.update(&m, 3501, None);
        assert_eq!(h.records().len(), 2);
        let look = h.lookup(3600, ORIGIN, [0.0, 0.0]).expect("a record");
        assert_eq!(look.record.map(|r| r.time), Some(3501));
        assert_eq!(h.records().len(), 1, "the 1000 record is gone");
        assert_eq!(h.records().first().map(|r| r.time), Some(3501));
    }

    /// The track-behind test's segment walk: the OLDEST
    /// matching segment wins and every record older than it is unlinked; no
    /// match leaves the records alone.
    ///
    /// Fails if the match does not unlink, or the newest match wins.
    #[test]
    fn a_track_match_unlinks_the_records_older_than_the_oldest_match() {
        let (first, second, third) = (
            MapPoint::new(0.0, 0.0, 0),
            MapPoint::new(500.0, 0.0, 0),
            MapPoint::new(500.0, 500.0, 0),
        );
        let history = || {
            let mut h = History::default();
            for (point, time) in [(first, 1000), (second, 3600), (third, 6200)] {
                let mut m = standing(time);
                m.point = point;
                h.update(&m, time, None);
            }
            assert_eq!(h.records().len(), 3);
            h
        };
        let points = |h: &History| h.records().iter().map(|r| r.point).collect::<Vec<_>>();

        let mut h = history();
        assert!(h.track_segments(|older, _| older == second));
        assert_eq!(
            points(&h),
            [second, third],
            "the record before the match is gone"
        );

        let mut h = history();
        assert!(h.track_segments(|older, _| older == first || older == second));
        assert_eq!(points(&h), [first, second, third], "the oldest match wins");

        let mut h = history();
        assert!(!h.track_segments(|_, _| false));
        assert_eq!(points(&h), [first, second, third]);
    }

    #[test]
    fn a_record_more_than_250_ms_ahead_is_skipped() {
        let mut h = History::default();
        let mut m = standing(1000);
        h.update(&m, 1000, None);
        m.update_movement(MapPoint::new(1000.0, 0.0, 0), 0, None, 2000, None);
        h.update(&m, 2000, None);
        // At 1500 the order that starts at 2000 is still in the future.
        let look = h.lookup(1500, ORIGIN, [0.0, 0.0]).expect("a record");
        assert_eq!(look.point, ORIGIN);
        assert_eq!(look.dest, None);
    }

    /// Eden's own regression vectors for a record's point: record time,
    /// point x/y, velocity x/y, leg end x/y (`f32` bits), end time, `t`,
    /// expected x/y bits. Rewrite them from Eden's output with
    /// `EDEN_BLESS=1` and `bless_record_point_rows`.
    #[rustfmt::skip]
    #[allow(
        clippy::unreadable_literal,
        clippy::type_complexity,
        reason = "one row per line: f32 bit patterns and ms, as printed"
    )]
    const RECORD_POINT_ROWS: [(u32, u32, u32, u32, u32, u32, u32, u32, u32, u32, u32); 7] = [
        (1000, 0x00000000, 0x00000000, 0x43900000, 0x00000000, 0x447a0000, 0x00000000, 4472, 1000, 0x00000000, 0x00000000),
        (1000, 0x00000000, 0x00000000, 0x43900000, 0x00000000, 0x447a0000, 0x00000000, 4472, 2000, 0x43900000, 0x00000000),
        (1000, 0x00000000, 0x00000000, 0x43900000, 0x00000000, 0x447a0000, 0x00000000, 4472, 4471, 0x4479e97a, 0x00000000),
        (494312, 0xc6022729, 0x4662a385, 0x434ba591, 0xc34ba591, 0xc5dac000, 0x464b2000, 500000, 495311, 0xc5fdf2c6, 0x465f75bf),
        (494312, 0xc6022729, 0x4662a385, 0x434ba591, 0xc34ba591, 0xc5dac000, 0x464b2000, 0, 497784, 0xc5ee35d4, 0x46579746),
        (494312, 0x449a522b, 0xc476e9db, 0xc18a0000, 0x4395bffd, 0x00000000, 0x00000000, 0, 494329, 0x449a48c9, 0xc475a400),
        (4294967040, 0x3dcccccd, 0x3e4ccccd, 0x3e99999a, 0x3f333333, 0x41100000, 0x41100000, 0, 256, 0x3e81d7dc, 0x3f0ef34e),
    ];

    /// Eden's own regression vectors for the projection: point, leg start,
    /// leg end (`f32` bits), expected fraction bits. Row 5 is the one where
    /// precision matters: `…7f` in `f32`, `…7d` with double intermediates.
    /// Rewrite them from Eden's output with `EDEN_BLESS=1` and
    /// `bless_project_rows`.
    #[rustfmt::skip]
    #[allow(
        clippy::unreadable_literal,
        clippy::type_complexity,
        reason = "one row per line: f32 bit patterns, as printed"
    )]
    const PROJECT_ROWS: [(u32, u32, u32, u32, u32, u32, u32); 7] = [
        (0x43100000, 0x00000000, 0x00000000, 0x00000000, 0x43900000, 0x00000000, 0x3f000000),
        (0x42480000, 0x41f00000, 0x00000000, 0x00000000, 0x42c80000, 0x00000000, 0x3f000000),
        (0xc0a00000, 0x3f800000, 0x00000000, 0x00000000, 0x42c80000, 0x00000000, 0x00000000),
        (0x43fa0000, 0x3f800000, 0x00000000, 0x00000000, 0x42c80000, 0x00000000, 0x3f800000),
        (0xc5fa00fc, 0x465ac1d3, 0xc6022729, 0x4662a385, 0xc5dac000, 0x464b2000, 0x3e980612),
        (0x3f800000, 0x40000000, 0x40533333, 0x408ccccd, 0x40b00000, 0xc0d33333, 0x3e2da67f),
        (0x3dcccccd, 0x3dcccccd, 0x00000000, 0x00000000, 0x3e99999a, 0x3f333333, 0x3e308d3e),
    ];

    fn pt(x: u32, y: u32) -> MapPoint {
        MapPoint::new(f32::from_bits(x), f32::from_bits(y), 0)
    }

    type RecordPointRow = (u32, u32, u32, u32, u32, u32, u32, u32, u32, u32, u32);

    /// Eden's point for one [`RECORD_POINT_ROWS`] row's inputs, as `f32` bits.
    fn record_point_row(row: &RecordPointRow) -> (u32, u32) {
        let &(time, px, py, vx, vy, ex, ey, end_time, t, _, _) = row;
        let r = Record {
            time,
            point: pt(px, py),
            velocity: [f32::from_bits(vx), f32::from_bits(vy)],
            max_speed: 288.0,
            move_speed: 1.0,
            facing: 1,
        };
        let p = r.point_at(pt(ex, ey), end_time, t);
        (p.x.to_bits(), p.y.to_bits())
    }

    #[test]
    fn a_records_point_keeps_its_expected_bits() {
        for (i, row) in RECORD_POINT_ROWS.iter().enumerate() {
            assert_eq!(record_point_row(row), (row.9, row.10), "row {i}");
        }
    }

    /// With `EDEN_BLESS` set, rewrites [`RECORD_POINT_ROWS`] from Eden's output.
    #[test]
    fn bless_record_point_rows() {
        let rows: Vec<String> = RECORD_POINT_ROWS
            .iter()
            .map(|row| {
                let (x, y) = record_point_row(row);
                let &(time, px, py, vx, vy, ex, ey, end_time, t, _, _) = row;
                format!(
                    "({time}, 0x{px:08x}, 0x{py:08x}, 0x{vx:08x}, 0x{vy:08x}, 0x{ex:08x}, \
                     0x{ey:08x}, {end_time}, {t}, 0x{x:08x}, 0x{y:08x})"
                )
            })
            .collect();
        crate::world::tests::bless_rows("world/history.rs", "RECORD_POINT_ROWS", &rows);
    }

    /// Eden's projection fraction for one row's inputs, as `f32` bits.
    fn project_row(px: u32, py: u32, ax: u32, ay: u32, ex: u32, ey: u32) -> u32 {
        project(pt(px, py), pt(ax, ay), pt(ex, ey)).to_bits()
    }

    #[test]
    fn the_projection_keeps_its_expected_bits() {
        for (i, &(px, py, ax, ay, ex, ey, want)) in PROJECT_ROWS.iter().enumerate() {
            assert_eq!(project_row(px, py, ax, ay, ex, ey), want, "row {i}");
        }
    }

    /// With `EDEN_BLESS` set, rewrites [`PROJECT_ROWS`] from Eden's output.
    #[test]
    fn bless_project_rows() {
        let rows: Vec<String> = PROJECT_ROWS
            .iter()
            .map(|&(px, py, ax, ay, ex, ey, _)| {
                let f = project_row(px, py, ax, ay, ex, ey);
                format!(
                    "(0x{px:08x}, 0x{py:08x}, 0x{ax:08x}, 0x{ay:08x}, 0x{ex:08x}, 0x{ey:08x}, \
                     0x{f:08x})"
                )
            })
            .collect();
        crate::world::tests::bless_rows("world/history.rs", "PROJECT_ROWS", &rows);
    }
}
