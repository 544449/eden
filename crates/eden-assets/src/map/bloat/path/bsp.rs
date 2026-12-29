//! The path BSP: each new segment split against every
//! earlier one of its plane, and trimmed where earlier collinear segments
//! already cover it.
//!
//! Precision: IEEE `f64` per operation.
//!
//! The client walks its stack last in, first out; the order cannot reach the
//! output, because the split parameters are sorted and merged afterwards and
//! every slot receives an identical copy of the trimmed segment.

use std::cmp::Ordering;

use super::Segment;

/// One node: a segment and its two sides.
#[derive(Clone, Copy, Debug)]
struct Node {
    s: Segment,
    neg: Option<usize>,
    pos: Option<usize>,
}

/// A child slot a new segment is stored into.
#[derive(Clone, Copy, Debug)]
enum Slot {
    Neg(usize),
    Pos(usize),
}

/// A split parameter along the inserted segment and whether a vertex is
/// added there (a proper crossing, or an end).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Split {
    pub t: f64,
    pub vertex: bool,
}

/// The range union: sorted, disjoint closed ranges.
#[derive(Default)]
struct Ranges {
    list: Vec<(f64, f64)>,
}

impl Ranges {
    /// The range union's add: merged with the first range it
    /// overlaps or touches and any later ones it reaches, else inserted
    /// before the first range above it.
    fn add(&mut self, lo: f64, hi: f64) {
        for i in 0..self.list.len() {
            let Some(&(r_lo, r_hi)) = self.list.get(i) else {
                break;
            };
            if lo <= r_hi {
                if r_lo <= hi {
                    let mut new_hi = if hi <= r_hi { r_hi } else { hi };
                    let new_lo = if r_lo <= lo { r_lo } else { lo };
                    let next = i.saturating_add(1);
                    while let Some(&(n_lo, n_hi)) = self.list.get(next) {
                        if n_lo.partial_cmp(&hi) == Some(Ordering::Greater) || n_lo.is_nan() {
                            break;
                        }
                        new_hi = if n_hi <= hi { hi } else { n_hi };
                        self.list.remove(next);
                    }
                    if let Some(r) = self.list.get_mut(i) {
                        *r = (new_lo, new_hi);
                    }
                    return;
                }
                self.list.insert(i, (lo, hi));
                return;
            }
        }
        self.list.push((lo, hi));
    }

    /// The first range not wholly below `t`: `hi > t` when `strict`, else
    /// `hi >= t` (the client steps past `hi <= t`, resp. `hi < t`).
    #[allow(
        clippy::neg_cmp_op_on_partial_ord,
        reason = "the client's ordered compare: a NaN stops the walk"
    )]
    fn first_reaching(&self, t: f64, strict: bool) -> Option<(f64, f64)> {
        self.list
            .iter()
            .copied()
            .find(|&(_, hi)| if strict { !(hi <= t) } else { !(hi < t) })
    }
}

/// One plane's BSP.
#[derive(Default)]
pub(super) struct Bsp {
    nodes: Vec<Node>,
    root: Option<usize>,
}

/// The two exact-equality tests of points.
#[allow(clippy::float_cmp, reason = "the client's exact double compares")]
fn same(a: [f64; 2], b: [f64; 2]) -> bool {
    a[0] == b[0] && a[1] == b[1]
}

impl Bsp {
    fn slot(&mut self, slot: Slot, s: Segment) {
        let at = self.nodes.len();
        self.nodes.push(Node {
            s,
            neg: None,
            pos: None,
        });
        let parent = match slot {
            Slot::Neg(p) => self.nodes.get_mut(p).map(|n| &mut n.neg),
            Slot::Pos(p) => self.nodes.get_mut(p).map(|n| &mut n.pos),
        };
        if let Some(child) = parent {
            *child = Some(at);
        }
    }

    /// The BSP's segment insert: `s` trimmed, and its split
    /// parameters sorted and merged; `None` when earlier collinear segments
    /// cover it wholly.
    #[allow(
        clippy::float_cmp,
        clippy::too_many_lines,
        clippy::neg_cmp_op_on_partial_ord,
        reason = "the client's exact double compares, NaN through the negated arms; one routine kept whole"
    )]
    pub(super) fn insert(&mut self, s: &Segment) -> Option<(Segment, Vec<Split>)> {
        let Some(root) = self.root else {
            self.root = Some(self.nodes.len());
            self.nodes.push(Node {
                s: *s,
                neg: None,
                pos: None,
            });
            return Some((
                *s,
                vec![
                    Split {
                        t: 0.0,
                        vertex: true,
                    },
                    Split {
                        t: 1.0,
                        vertex: true,
                    },
                ],
            ));
        };
        let mut list = vec![
            Split {
                t: 0.0,
                vertex: true,
            },
            Split {
                t: 1.0,
                vertex: true,
            },
        ];
        let mut ranges = Ranges::default();
        let mut slots = Vec::new();
        let mut stack = vec![root];
        let [sax, say] = s.a;
        let [sbx, sby] = s.b;
        let [sdx, sdy] = s.d;
        while let Some(mut at) = stack.pop() {
            while let Some(n) = self.nodes.get(at).copied() {
                let [nax, nay] = n.s.a;
                let [nbx, nby] = n.s.b;
                let [ndx, ndy] = n.s.d;
                let den = sdx * ndy - sdy * ndx;
                let mut both = false;
                if den == 0.0 {
                    if (nby - say) * sdx == sdy * (nbx - sax) {
                        if (same(n.s.a, s.a) || same(n.s.b, s.a))
                            && let Some(e) = list.get_mut(0)
                        {
                            e.vertex = false;
                        }
                        if (same(s.b, n.s.a) || same(n.s.b, s.b))
                            && let Some(e) = list.get_mut(1)
                        {
                            e.vertex = false;
                        }
                        let (ta, tb) = if sdx.abs() <= sdy.abs() {
                            ((nay - say) / sdy, (nby - say) / sdy)
                        } else {
                            ((nax - sax) / sdx, (nbx - sax) / sdx)
                        };
                        let (lo, hi) = if tb < ta { (tb, ta) } else { (ta, tb) };
                        if 0.0 < lo && lo < 1.0 {
                            list.push(Split {
                                t: lo,
                                vertex: false,
                            });
                        }
                        if 0.0 < hi {
                            if hi < 1.0 {
                                list.push(Split {
                                    t: hi,
                                    vertex: false,
                                });
                            }
                            if lo < 1.0 {
                                ranges.add(lo, hi);
                            }
                        }
                    }
                } else {
                    let t = (ndx * (say - nay) - ndy * (sax - nax)) / den;
                    let u = (sdx * (say - nay) - sdy * (sax - nax)) / den;
                    let end = u == 0.0 || u == 1.0;
                    if t == 0.0 || t == 1.0 {
                        let at_end = usize::from(t == 1.0);
                        if end && let Some(e) = list.get_mut(at_end) {
                            e.vertex = false;
                        }
                    } else if 0.0 < t && t < 1.0 {
                        if end {
                            list.push(Split { t, vertex: false });
                        } else if 0.0 < u && u < 1.0 {
                            list.push(Split { t, vertex: true });
                        }
                        both = true;
                    }
                }
                if !both {
                    let sa = (sax - nax) * ndy - (say - nay) * ndx;
                    let sb = (sbx - nax) * ndy - (sby - nay) * ndx;
                    let side = if !(0.0 <= sa) && !(0.0 <= sb) {
                        Some((n.neg, Slot::Neg(at)))
                    } else if !(sa <= 0.0) && !(sb <= 0.0) {
                        Some((n.pos, Slot::Pos(at)))
                    } else {
                        None
                    };
                    if let Some((child, slot)) = side {
                        if let Some(next) = child {
                            at = next;
                            continue;
                        }
                        slots.push(slot);
                        break;
                    }
                }
                match n.neg {
                    Some(c) => stack.push(c),
                    None => slots.push(Slot::Neg(at)),
                }
                match n.pos {
                    Some(c) => stack.push(c),
                    None => slots.push(Slot::Pos(at)),
                }
                break;
            }
        }
        if let Some((lo, hi)) = ranges.first_reaching(0.0, false)
            && 1.0 <= hi
            && lo <= 0.0
        {
            return None;
        }
        list.sort_by(|a, b| a.t.partial_cmp(&b.t).unwrap_or(Ordering::Equal));
        let mut kept: Vec<Split> = Vec::with_capacity(list.len());
        for e in list {
            if let Some((lo, _)) = ranges.first_reaching(e.t, true)
                && !(e.t <= lo)
            {
                continue;
            }
            match kept.last_mut() {
                Some(prev) if prev.t == e.t => prev.vertex &= e.vertex,
                _ => kept.push(e),
            }
        }
        let (t0, t1) = (kept.first()?.t, kept.last()?.t);
        let a = [sdx * t0 + sax, t0 * sdy + say];
        let b = [sdx * t1 + sax, sdy * t1 + say];
        let trimmed = Segment {
            a,
            b,
            d: [b[0] - a[0], b[1] - a[1]],
            map: s.map,
            portal: s.portal,
        };
        for slot in slots {
            self.slot(slot, trimmed);
        }
        Some((trimmed, kept))
    }
}

#[cfg(test)]
mod tests;
