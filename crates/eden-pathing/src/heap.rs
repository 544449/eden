//! The search's priority queue, as the client implements it: an
//! intrusive priority queue of path nodes keyed by a `float`.
//!
//! An intrusive binary **max**-heap on the node's priority, which
//! the node insert stores **negated** (`-estimate`), so the cheapest estimate is
//! on top. Each node is queued at most once and knows its slot; an update
//! removes and re-enqueues it. The tie rules are the client's and they reach
//! the waypoints, because they pick which of two equally good trapezoids is
//! expanded first:
//!
//! - Enqueue stops rising at a parent whose priority is **`>=`** its own;
//! - Remove `i` fills slot `i` with the last entry; if that entry beats slot
//!   `i`'s parent it rises (then the entry now at `i` is sifted down), else it
//!   sinks, taking the **right** child only when the left is strictly lower,
//!   and stopping only at a child strictly lower than itself.
//!
//! `OpenTyria`'s `GmPathHeap.c` breaks both kinds of tie the other way and is
//! not the source here.
//!
//! Bounded by the caller: [`PathQueue::enqueue`] refuses past the capacity it
//! was built with.

use std::cmp::Ordering;
#[cfg(test)]
use std::collections::HashMap;

use super::search::{Node, NodeTable};

/// The nodes the queue orders, by trapezoid id: the search's
/// [`NodeTable`], and a plain map in the queue's own tests.
pub(super) trait Nodes {
    /// Node `id`, if it has one.
    fn node(&self, id: u32) -> Option<&Node>;
    /// Node `id`, mutably.
    fn node_mut(&mut self, id: u32) -> Option<&mut Node>;
}

impl Nodes for NodeTable {
    fn node(&self, id: u32) -> Option<&Node> {
        self.get(id)
    }

    fn node_mut(&mut self, id: u32) -> Option<&mut Node> {
        self.get_mut(id)
    }
}

#[cfg(test)]
impl Nodes for HashMap<u32, Node> {
    fn node(&self, id: u32) -> Option<&Node> {
        self.get(&id)
    }

    fn node_mut(&mut self, id: u32) -> Option<&mut Node> {
        self.get_mut(&id)
    }
}

/// The open list: trapezoid ids, heap-ordered on their nodes' priorities.
#[derive(Debug)]
pub(super) struct PathQueue {
    items: Vec<u32>,
    cap: usize,
}

impl PathQueue {
    /// An empty queue refusing more than `cap` entries at once.
    pub(super) fn new(cap: usize) -> Self {
        Self {
            items: Vec::new(),
            cap,
        }
    }

    /// How many nodes are queued.
    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.items.len()
    }

    /// The top node's id.
    pub(super) fn top(&self) -> Option<u32> {
        self.items.first().copied()
    }

    /// `Enqueue`. `false` when full (Eden's bound).
    #[allow(
        clippy::arithmetic_side_effects,
        reason = "`i - 1` runs only for `i != 0`"
    )]
    pub(super) fn enqueue(&mut self, nodes: &mut impl Nodes, id: u32) -> bool {
        if self.items.len() >= self.cap {
            return false;
        }
        let p = prio(nodes, id);
        let mut i = self.items.len();
        self.items.push(id);
        while i != 0 {
            let parent = (i - 1) >> 1;
            let above = self.items.get(parent).copied().unwrap_or(id);
            // Rises only on an ordered `parent < p`; NaN stops.
            if prio(nodes, above).partial_cmp(&p) != Some(Ordering::Less) {
                break;
            }
            self.place(nodes, i, above);
            i = parent;
        }
        self.place(nodes, i, id);
        true
    }

    /// `Remove(i)`: takes slot `i` out; the removed node is unlinked.
    #[allow(
        clippy::arithmetic_side_effects,
        clippy::indexing_slicing,
        reason = "every index is a parent or child of a slot below `count`, \
                  which is below `items.len()`"
    )]
    pub(super) fn remove(&mut self, nodes: &mut impl Nodes, i: usize) {
        let Some(&gone) = self.items.get(i) else {
            return;
        };
        if let Some(n) = nodes.node_mut(gone) {
            n.slot = None;
        }
        let Some(last) = self.items.pop() else {
            return;
        };
        let count = self.items.len();
        if count == i {
            return;
        }
        let mut moved = last;
        let mut at = i;
        let p_last = prio(nodes, last);
        if at != 0 && prio(nodes, self.items[(at - 1) >> 1]) < p_last {
            // Rise from `i`, then sift down whatever parent landed in `i`.
            let mut hole = at;
            loop {
                let parent = (hole - 1) >> 1;
                let up = self.items[parent];
                self.place(nodes, hole, up);
                hole = parent;
                if hole == 0 {
                    break;
                }
                let above = prio(nodes, self.items[(hole - 1) >> 1]);
                if above.partial_cmp(&p_last) != Some(Ordering::Less) {
                    break;
                }
            }
            self.place(nodes, hole, last);
            moved = self.items[i];
        }
        let p_moved = prio(nodes, moved);
        loop {
            let left = at * 2 + 1;
            if count <= left {
                break;
            }
            let right = left + 1;
            let mut child = left;
            if right < count && prio(nodes, self.items[left]) < prio(nodes, self.items[right]) {
                child = right;
            }
            let c = self.items[child];
            if prio(nodes, c) < p_moved {
                break;
            }
            self.place(nodes, at, c);
            at = child;
        }
        self.place(nodes, at, moved);
    }

    fn place(&mut self, nodes: &mut impl Nodes, i: usize, id: u32) {
        if let Some(slot) = self.items.get_mut(i) {
            *slot = id;
        }
        if let Some(n) = nodes.node_mut(id) {
            n.slot = Some(i);
        }
    }
}

fn prio(nodes: &impl Nodes, id: u32) -> f32 {
    nodes.node(id).map_or(f32::NAN, |n| n.prio)
}
