//! The slide half of walk-and-slide: the slide and the barrier
//! cycle.
//!
//!
//! Once a walk hits a wall, the walker follows the wall polyline, spending the
//! **whole** remaining distance along it at 1:1 (no `cos θ`), cycling round
//! each cell's boundary for the next wall segment, until travel points away
//! from the wall (it leaves and walks on), it is pressed straight into the
//! wall (it stops), the wall changes plane (it walks on from there), or the
//! distance runs out. A point is emitted where the wall turns.
//!
//! Two plane crossings differ from the walk's: sliding crosses a side only
//! when standing within `0.01` of the side's end point, picks the far cell by
//! its `YB`, and emits nothing there.
//!
//! Precision and sources: as [`super::walk`].

use std::cmp::Ordering;

use super::map::TrapId;
use super::search::{max_of, min_of};
use super::walk::{
    Barrier, CORNER_EPS, Edge, NEXT_BARRIER_CALLS, Side, WALK_CAP, WALK_WORK_CAP, Walker,
};

/// `1e-4f` widened: a barrier shorter than this (squared) takes
/// no leave-or-stop decision.
const MIN_BARRIER_LEN_SQ: f32 = f32::from_bits(0x38D1_B717);

impl Walker<'_> {
    /// The slide. `false` = bail.
    #[allow(clippy::float_cmp, reason = "the client compares the floats exactly")]
    pub(super) fn slide(&mut self) -> bool {
        self.slide_to_end();
        let mut advances = 0_u32;
        loop {
            if self.dist == 0.0 {
                self.emit();
                return true;
            }
            let Some(bar) = self.bar else {
                return false;
            };
            let old = bar.d;
            let mut degenerate = 0_u32;
            let nb = loop {
                let Some(nb) = self.next_barrier() else {
                    return false;
                };
                if nb.d[0] != 0.0 || nb.d[1] != 0.0 {
                    break nb;
                }
                self.bar = Some(nb);
                if degenerate >= WALK_CAP {
                    return false;
                }
                degenerate = degenerate.saturating_add(1);
            };
            let len_sq = nb.d[0] * nb.d[0] + nb.d[1] * nb.d[1];
            // Only an ordered `len² < 1e-4` skips the decisions; a NaN takes
            // them.
            if len_sq.partial_cmp(&MIN_BARRIER_LEN_SQ) != Some(Ordering::Less) {
                let len = len_sq.sqrt();
                let u = [nb.d[0] / len, nb.d[1] / len];
                let away = self.dir[1] * u[0] - self.dir[0] * u[1];
                // `!(c >= 0)`: travel points away from the wall (or NaN) —
                // leave it and walk on.
                if away < 0.0 || away.is_nan() {
                    return self.leave(nb, false);
                }
                let mut along = u[0] * self.dir[0] + u[1] * self.dir[1];
                if nb.side == Side::Against {
                    along = -along;
                }
                // `!(t >= 0)`: pressed into the wall — stop.
                if along < 0.0 || along.is_nan() {
                    return self.leave(nb, true);
                }
                if nb.plane != self.plane {
                    return self.leave(nb, false);
                }
            }
            if nb.d[1] * old[0] != old[1] * nb.d[0] {
                // The wall turns: a corner waypoint.
                self.plane = nb.plane;
                self.trap = nb.trap;
                self.emit();
            }
            self.bar = Some(nb);
            if advances >= WALK_CAP {
                return false;
            }
            advances = advances.saturating_add(1);
            self.slide_to_end();
        }
    }

    /// The slide's three exits: take the barrier's cell and plane, emit, and
    /// either stop or reload the cell's edges to walk on.
    fn leave(&mut self, nb: Barrier, stop: bool) -> bool {
        self.plane = nb.plane;
        self.trap = nb.trap;
        self.emit();
        if stop {
            self.dist = 0.0;
            true
        } else {
            self.load_edges()
        }
    }

    /// The edge the barrier continues on from `edge`.
    #[allow(clippy::float_cmp, reason = "the client compares the floats exactly")]
    fn next_edge(&self, bar: &Barrier) -> Option<Edge> {
        let t = *self.cell(bar.trap)?;
        let against = bar.side == Side::Against;
        Some(match bar.edge {
            Edge::Top => {
                if against {
                    Edge::Left
                } else {
                    Edge::Right
                }
            }
            Edge::Bottom => {
                if against {
                    Edge::Right
                } else {
                    Edge::Left
                }
            }
            Edge::Right if !against => {
                if t.below()[0].is_some() || t.x_bottom_right != t.x_bottom_left {
                    Edge::Bottom
                } else {
                    Edge::Left
                }
            }
            Edge::Right => {
                if t.above()[0].is_none() && t.x_top_right == t.x_top_left {
                    Edge::Left
                } else {
                    Edge::Top
                }
            }
            Edge::Left if !against => {
                if t.above()[0].is_none() && t.x_top_right == t.x_top_left {
                    Edge::Right
                } else {
                    Edge::Top
                }
            }
            Edge::Left => {
                if t.below()[0].is_none() && t.x_bottom_right == t.x_bottom_left {
                    Edge::Right
                } else {
                    Edge::Bottom
                }
            }
        })
    }

    /// The next barrier: the next wall segment after the current barrier, by up
    /// to [`NEXT_BARRIER_CALLS`] barrier steps. `None` = bail.
    fn next_barrier(&mut self) -> Option<Barrier> {
        let mut nb = self.bar?;
        nb.edge = self.next_edge(&nb)?;
        for _ in 0..NEXT_BARRIER_CALLS {
            self.work = self.work.saturating_add(1);
            if self.work > WALK_WORK_CAP {
                return None;
            }
            let found = match nb.edge {
                Edge::Top | Edge::Bottom => self.cycle_horizontal(&mut nb)?,
                Edge::Left | Edge::Right => self.slide_side(&mut nb)?,
            };
            if found {
                nb.d = [nb.p1[0] - nb.p0[0], nb.p1[1] - nb.p0[1]];
                return Some(nb);
            }
        }
        None
    }

    /// The barrier cycle above / below:
    /// the wall segment of the barrier cell's top (bottom)
    /// edge at the walker's `x` (`Some(true)`), or a step into the neighbour
    /// that covers it with the edge cycled (`Some(false)`).
    #[allow(clippy::float_cmp, reason = "the client compares the floats exactly")]
    fn cycle_horizontal(&self, nb: &mut Barrier) -> Option<bool> {
        let t = *self.cell(nb.trap)?;
        let top = nb.edge == Edge::Top;
        let (links, xl, xr, y) = if top {
            (t.above(), t.x_top_left, t.x_top_right, t.y_top)
        } else {
            (t.below(), t.x_bottom_left, t.x_bottom_right, t.y_bottom)
        };
        let neighbour = |i: Option<u32>| i.and_then(|i| self.map.trap_id(nb.plane, i));
        let span = |id: TrapId| -> Option<(f32, f32)> {
            let n = self.cell(id)?;
            Some(if top {
                (max_of(n.x_bottom_left, xl), min_of(n.x_bottom_right, xr))
            } else {
                (max_of(n.x_top_left, xl), min_of(n.x_top_right, xr))
            })
        };
        // BOTTOM swaps the side each tie belongs to and winds right→left.
        let (lo_side, hi_side) = if top {
            (Side::Against, Side::Along)
        } else {
            (Side::Along, Side::Against)
        };
        let px = self.pos[0];
        let seg = |nb: &mut Barrier, from: f32, to: f32| {
            let (a, b) = if top { (from, to) } else { (to, from) };
            nb.p0 = [a, y];
            nb.p1 = [b, y];
            Some(true)
        };
        let step = |nb: &mut Barrier, into: TrapId| {
            nb.trap = into;
            nb.edge = nb.edge.cycle(nb.side);
            Some(false)
        };
        let Some(a) = neighbour(links[0]) else {
            return seg(nb, xl, xr);
        };
        let (lo1, hi1) = span(a)?;
        let (lo_end, hi_end) = match neighbour(links[1]) {
            None => (lo1, hi1),
            Some(b) => (lo1, span(b)?.1),
        };
        if px < lo_end || (px == lo_end && nb.side == lo_side && xl < lo_end) {
            return seg(nb, xl, lo_end);
        }
        if hi_end < px || (hi_end == px && nb.side == hi_side && hi_end < xr) {
            return seg(nb, hi_end, xr);
        }
        let Some(b) = neighbour(links[1]) else {
            return step(nb, a);
        };
        let (lo2, _) = span(b)?;
        if px < hi1 || (px == hi1 && nb.side == lo_side) {
            return step(nb, a);
        }
        if lo2 < px || (px == lo2 && nb.side == hi_side) {
            return step(nb, b);
        }
        seg(nb, hi1, lo2)
    }

    /// The slide's side steps (LEFT,
    /// RIGHT): only standing within `0.01` (per axis, strict) of one of the
    /// side's end points does the side count; then its portal is crossed —
    /// unless the neighbour plane is blocked — into the partner cell the
    /// walker's `y` picks (no point emitted), or the side is the wall.
    fn slide_side(&self, nb: &mut Barrier) -> Option<bool> {
        let t = *self.cell(nb.trap)?;
        let left = nb.edge == Edge::Left;
        let (top, bottom) = if left {
            ([t.x_top_left, t.y_top], [t.x_bottom_left, t.y_bottom])
        } else {
            ([t.x_top_right, t.y_top], [t.x_bottom_right, t.y_bottom])
        };
        let near = |c: [f32; 2]| {
            (c[0] - self.pos[0]).abs() < CORNER_EPS && (c[1] - self.pos[1]).abs() < CORNER_EPS
        };
        if !near(top) && !near(bottom) {
            nb.edge = nb.edge.cycle(nb.side);
            return Some(false);
        }
        let portal = if left {
            t.left_portal()
        } else {
            t.right_portal()
        };
        if let Some(pid) = portal
            && let Some((record, Some(pair))) = self.map.portal(nb.plane, pid)
            && !self.blocked.contains(u32::from(record.neighbour_plane))
        {
            // LEFT takes form A on side 1, RIGHT on side 0.
            let form_a = if left {
                nb.side == Side::Against
            } else {
                nb.side == Side::Along
            };
            let py = self.pos[1];
            let mut pick: Option<TrapId> = None;
            let mut last_level: Option<TrapId> = None;
            for c in self.map.portal_trapezoids(pair) {
                let Some(n) = self.cell(c) else {
                    continue;
                };
                if form_a {
                    if n.y_bottom <= py {
                        pick = Some(c);
                        break;
                    }
                } else if n.y_bottom < py {
                    pick = Some(c);
                    break;
                } else if n.y_bottom <= py {
                    last_level = Some(c);
                }
            }
            if let Some(c) = pick.or(last_level) {
                nb.trap = c;
                nb.plane = u32::from(pair.plane);
                return Some(false);
            }
        }
        let (p0, p1) = if left { (bottom, top) } else { (top, bottom) };
        nb.p0 = p0;
        nb.p1 = p1;
        Some(true)
    }

    /// The slide to the end of the barrier: spend the distance
    /// along the barrier towards its far end (`p1` on side 0, `p0` on side
    /// 1), at 1:1.
    pub(super) fn slide_to_end(&mut self) {
        let Some(bar) = self.bar else {
            return;
        };
        let end = if bar.side == Side::Along {
            bar.p1
        } else {
            bar.p0
        };
        if matches!(bar.edge, Edge::Top | Edge::Bottom) {
            let v = self.pos[0] - end[0];
            // Only an ordered `dist < |v|` stops short; NaN reaches the end.
            if self.dist < v.abs() {
                // Side 0 tests `0 < end − pos`, side 1
                // `pos − end < 0`; they differ at zero only.
                let forward = if bar.side == Side::Along {
                    v.partial_cmp(&0.0) != Some(Ordering::Greater)
                } else {
                    v < 0.0
                };
                self.pos[0] = if forward {
                    self.pos[0] + self.dist
                } else {
                    self.pos[0] - self.dist
                };
                self.dist = 0.0;
            } else {
                self.pos[0] = end[0];
                self.dist -= v.abs();
            }
        } else {
            let v = [self.pos[0] - end[0], self.pos[1] - end[1]];
            let len = (v[0] * v[0] + v[1] * v[1]).sqrt();
            if self.dist < len {
                let u = [v[0] / len, v[1] / len];
                self.pos = [
                    self.pos[0] - u[0] * self.dist,
                    self.pos[1] - u[1] * self.dist,
                ];
                self.dist = 0.0;
            } else {
                self.pos = end;
                self.dist -= len;
            }
        }
    }
}
