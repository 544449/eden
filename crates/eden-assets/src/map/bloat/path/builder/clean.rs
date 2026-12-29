//! The map builder's build passes after the segments: sliver pruning, flood marking,
//! query-node pruning and the portals.
//!
//! Precision: `double` compares only (no float arithmetic beyond
//! the `near` test and `min`/`max`).

use std::cmp::Ordering;

use super::{
    Builder, FLAG_FLOODED, FLAG_PRUNE_VISIT, FLAG_REMOVABLE, FLAG_REMOVAL_VISIT, Kind, Portal,
    PortalExtent, near, normalise,
};
use crate::map::bloat::path::{NO_PORTAL, PathBloatError};

/// The portal connect's side code meaning "both halves of a split singleton".
const SIDE_SPLIT: u8 = 4;
/// The two side bits of a portal.
const SIDE_MASK: u8 = 3;
/// A portal extent's key: `map << 16 | id`.
const KEY_MAP_SHIFT: u32 = 16;

/// A build that cannot go on, and why.
const fn bad(reason: &'static str) -> PathBloatError {
    PathBloatError::Build { reason }
}

impl Builder<'_> {
    /// The sliver test: zero height, no right neighbours, no portal edge.
    #[allow(clippy::float_cmp, reason = "the client's exact double compare")]
    fn sliver(&self, t: usize) -> Result<bool, PathBloatError> {
        let tr = *self.trap(t)?;
        let plain = |s: Option<usize>| -> Result<bool, PathBloatError> {
            Ok(match s {
                Some(s) => self.seg(s)?.portal == NO_PORTAL,
                None => true,
            })
        };
        Ok(tr.top[1] == tr.bottom[1]
            && tr.lo[1].is_none()
            && tr.up[1].is_none()
            && plain(tr.left)?
            && plain(tr.right)?)
    }

    /// The sink `n` if it is a sliver's.
    fn sliver_sink(&self, n: usize) -> Result<Option<usize>, PathBloatError> {
        let node = self.nodes.get(n).ok_or(bad("a query node is missing"))?;
        if let Kind::Sink { trap } = node.kind
            && self.sliver(trap)?
        {
            return Ok(Some(trap));
        }
        Ok(None)
    }

    /// The first non-sliver along `t`'s `loL` (`down`) or `upL` chain.
    fn first_kept(&self, t: usize, down: bool) -> Result<Option<usize>, PathBloatError> {
        let step = |b: &Self, t: usize| -> Result<Option<usize>, PathBloatError> {
            let tr = b.trap(t)?;
            Ok(if down { tr.lo[0] } else { tr.up[0] })
        };
        let mut at = step(self, t)?;
        while let Some(n) = at {
            if !self.sliver(n)? {
                return Ok(Some(self.trap(n)?.sink));
            }
            at = step(self, n)?;
        }
        Ok(None)
    }

    fn mark_removed(&mut self, n: usize, removed: &mut Vec<usize>) {
        if let Some(node) = self.nodes.get_mut(n)
            && node.flags & FLAG_PRUNE_VISIT == 0
        {
            node.flags |= FLAG_PRUNE_VISIT;
            removed.push(n);
        }
    }

    /// The sliver prune: `true` when a sliver was removed.
    pub(in crate::map::bloat::path) fn prune_slivers(&mut self) -> Result<bool, PathBloatError> {
        let mut removed = Vec::new();
        let mut visited = Vec::new();
        let mut stack = vec![self.root];
        while let Some(n) = stack.pop() {
            let node = *self.nodes.get(n).ok_or(bad("a query node is missing"))?;
            if node.flags & FLAG_PRUNE_VISIT != 0 {
                continue;
            }
            let kind = match node.kind {
                Kind::Sink { .. } => continue,
                Kind::X { seg, left, right } => {
                    let mut out = [left, right];
                    for child in &mut out {
                        if let Some(c) = *child {
                            if self.sliver_sink(c)?.is_some() {
                                self.mark_removed(c, &mut removed);
                                *child = None;
                            } else {
                                stack.push(c);
                            }
                        }
                    }
                    Kind::X {
                        seg,
                        left: out[0],
                        right: out[1],
                    }
                }
                Kind::Y { p, above, below } => {
                    let mut out = [above, below];
                    for (i, child) in out.iter_mut().enumerate() {
                        if let Some(c) = *child {
                            if let Some(t) = self.sliver_sink(c)? {
                                self.mark_removed(c, &mut removed);
                                *child = self.first_kept(t, i == 0)?;
                            } else {
                                stack.push(c);
                            }
                        }
                    }
                    Kind::Y {
                        p,
                        above: out[0],
                        below: out[1],
                    }
                }
            };
            if let Some(node) = self.nodes.get_mut(n) {
                node.kind = kind;
                node.flags |= FLAG_PRUNE_VISIT;
            }
            visited.push(n);
        }
        if removed.is_empty() {
            return Ok(false);
        }
        for n in visited {
            if let Some(node) = self.nodes.get_mut(n) {
                node.flags &= !FLAG_PRUNE_VISIT;
            }
        }
        for c in removed {
            if c == self.root {
                continue;
            }
            let Some(Kind::Sink { trap: t }) = self.nodes.get(c).map(|n| n.kind) else {
                continue;
            };
            let tr = *self.trap(t)?;
            if let Some(u) = tr.up[0] {
                let ut = self.trap_mut(u)?;
                for slot in &mut ut.lo {
                    if *slot == Some(t) {
                        *slot = tr.lo[0];
                    }
                }
                normalise(&mut ut.lo);
            }
            if let Some(l) = tr.lo[0] {
                let lt = self.trap_mut(l)?;
                for slot in &mut lt.up {
                    if *slot == Some(t) {
                        *slot = tr.up[0];
                    }
                }
                normalise(&mut lt.up);
            }
            self.delete_trap(t);
            if let Some(node) = self.nodes.get_mut(c) {
                node.alive = false;
            }
        }
        Ok(true)
    }

    /// The trapezoid mark: every trapezoid connected to a flood
    /// point gets [`FLAG_FLOODED`] on its sink.
    pub(in crate::map::bloat::path) fn mark_trapezoids(&mut self) -> Result<(), PathBloatError> {
        for p in self.floods.clone() {
            let Some(t) = self.locate(p)? else {
                continue;
            };
            let mut stack = vec![t];
            while let Some(t) = stack.pop() {
                let tr = *self.trap(t)?;
                let node = self
                    .nodes
                    .get_mut(tr.sink)
                    .ok_or(bad("a trapezoid's sink node is missing"))?;
                if node.flags & FLAG_FLOODED != 0 {
                    continue;
                }
                node.flags |= FLAG_FLOODED;
                stack.extend(tr.up.into_iter().chain(tr.lo).flatten());
            }
        }
        Ok(())
    }

    /// The query-node mark (recursive in the client; an explicit
    /// post-order here): [`FLAG_REMOVABLE`] on every node whose whole
    /// subtree is unflooded. Both children are always evaluated, so a
    /// removable right subtree is marked even when the left one is not. A
    /// node's answer cannot change between two visits of the DAG, so it is
    /// computed once.
    pub(in crate::map::bloat::path) fn mark_query_nodes(&mut self) -> Result<(), PathBloatError> {
        let mut answer: Vec<Option<bool>> = vec![None; self.nodes.len()];
        let mut stack = vec![(self.root, false)];
        let known = |answer: &[Option<bool>], c: Option<usize>| -> Option<bool> {
            match c {
                None => Some(true),
                Some(c) => answer.get(c).copied().flatten(),
            }
        };
        while let Some((n, expanded)) = stack.pop() {
            if answer.get(n).copied().flatten().is_some() {
                continue;
            }
            let node = *self.nodes.get(n).ok_or(bad("a query node is missing"))?;
            let result = if node.flags & FLAG_REMOVABLE != 0 {
                true
            } else {
                let children = match node.kind {
                    Kind::Sink { .. } => None,
                    Kind::X { left, right, .. } => Some([left, right]),
                    Kind::Y { above, below, .. } => Some([above, below]),
                };
                match children {
                    None => node.flags & FLAG_FLOODED == 0,
                    Some(pair) => {
                        if !expanded {
                            stack.push((n, true));
                            stack.extend(pair.iter().rev().flatten().map(|&c| (c, false)));
                            continue;
                        }
                        let [a, b] = pair.map(|c| known(&answer, c).unwrap_or(false));
                        a && b
                    }
                }
            };
            if result && let Some(m) = self.nodes.get_mut(n) {
                m.flags |= FLAG_REMOVABLE;
            }
            if let Some(slot) = answer.get_mut(n) {
                *slot = Some(result);
            }
        }
        Ok(())
    }

    fn removable(&self, n: usize) -> bool {
        self.nodes
            .get(n)
            .is_some_and(|m| m.flags & FLAG_REMOVABLE != 0)
    }

    /// The marked-node prune: every removable node unlinked and
    /// freed, a removable sink's trapezoid with it (no neighbour fix-up).
    pub(in crate::map::bloat::path) fn prune_marked_nodes(&mut self) -> Result<(), PathBloatError> {
        let mut listed = Vec::new();
        let mut stack = vec![self.root];
        // The client marks only removable nodes visited, so it walks a shared
        // kept subtree once per parent; a second walk changes nothing (the
        // removable ones are listed once, the child clears are idempotent),
        // so each node is walked once here.
        let mut walked = vec![false; self.nodes.len()];
        while let Some(n) = stack.pop() {
            let node = *self.nodes.get(n).ok_or(bad("a query node is missing"))?;
            if node.flags & FLAG_REMOVAL_VISIT != 0 || walked.get(n).copied().unwrap_or(true) {
                continue;
            }
            if let Some(w) = walked.get_mut(n) {
                *w = true;
            }
            if node.flags & FLAG_REMOVABLE != 0 {
                if let Some(m) = self.nodes.get_mut(n) {
                    m.flags |= FLAG_REMOVAL_VISIT;
                }
                listed.push(n);
            }
            let kind = match node.kind {
                Kind::Sink { .. } => continue,
                Kind::X { seg, left, right } => {
                    let mut out = [left, right];
                    for child in &mut out {
                        if let Some(c) = *child {
                            stack.push(c);
                            if self.removable(c) {
                                *child = None;
                            }
                        }
                    }
                    Kind::X {
                        seg,
                        left: out[0],
                        right: out[1],
                    }
                }
                Kind::Y { p, above, below } => {
                    let mut out = [above, below];
                    for child in &mut out {
                        if let Some(c) = *child {
                            stack.push(c);
                            if self.removable(c) {
                                *child = None;
                            }
                        }
                    }
                    Kind::Y {
                        p,
                        above: out[0],
                        below: out[1],
                    }
                }
            };
            if let Some(m) = self.nodes.get_mut(n) {
                m.kind = kind;
            }
        }
        for n in listed {
            if let Some(Kind::Sink { trap }) = self.nodes.get(n).map(|m| m.kind) {
                self.delete_trap(trap);
            }
            if let Some(m) = self.nodes.get_mut(n) {
                m.alive = false;
            }
        }
        Ok(())
    }

    /// The live trapezoids in list order.
    pub(super) fn live_traps(&self) -> Vec<usize> {
        (0..self.traps.len())
            .filter(|&t| self.traps.get(t).is_some_and(|tr| tr.alive))
            .collect()
    }

    /// The portal connect.
    pub(in crate::map::bloat::path) fn connect_portals(&mut self) -> Result<(), PathBloatError> {
        if self.map != 0 {
            let mut t = 0;
            while t < self.traps.len() {
                if self.trap(t)?.alive {
                    let mut cur = t;
                    if let Some(l) = self.trap(cur)?.left {
                        let portal = self.seg(l)?.portal;
                        if portal != NO_PORTAL {
                            cur = self.copy_portal_traps(portal, false, cur)?;
                        }
                    }
                    if let Some(r) = self.trap(cur)?.right {
                        let portal = self.seg(r)?.portal;
                        if portal != NO_PORTAL {
                            self.copy_portal_traps(portal, true, cur)?;
                        }
                    }
                }
                t = t.saturating_add(1);
            }
        }
        for t in self.live_traps() {
            let tr = *self.trap(t)?;
            let portal_of = |b: &Self, s: Option<usize>| -> Result<u16, PathBloatError> {
                Ok(match s {
                    Some(s) => b.seg(s)?.portal,
                    None => NO_PORTAL,
                })
            };
            let lp = portal_of(self, tr.left)?;
            let rp = portal_of(self, tr.right)?;
            {
                let tm = self.trap_mut(t)?;
                tm.left_portal = lp;
                tm.right_portal = rp;
            }
            if lp != NO_PORTAL {
                let p = self
                    .portals
                    .get_mut(usize::from(lp))
                    .ok_or(bad("a portal is missing"))?;
                p.lists[1].insert(0, t);
            }
            if rp != NO_PORTAL {
                let p = self
                    .portals
                    .get_mut(usize::from(rp))
                    .ok_or(bad("a portal is missing"))?;
                p.lists[0].insert(0, t);
            }
        }
        let mut i = 0;
        while i < self.portals.len() {
            let p = self.portals.get(i).cloned().unwrap_or_default();
            if self.failed {
                if let Some(p) = self.portals.get_mut(i) {
                    p.lists = [Vec::new(), Vec::new()];
                    p.n = [0; 2];
                }
            } else {
                match (p.lists[0].is_empty(), p.lists[1].is_empty()) {
                    (true, true) => {}
                    (true, false) => self.validate_portal(i, 1)?,
                    (false, true) => self.validate_portal(i, 0)?,
                    (false, false) => {
                        if p.target == self.map {
                            let k = u16::try_from(self.portals.len())
                                .map_err(|_| bad("too many portals"))?;
                            let mut copy = p.clone();
                            copy.lists[0].clear();
                            let side = p.side & SIDE_MASK;
                            let mut p_side = p.side;
                            if side != 0 && side != SIDE_MASK {
                                if side & 1 != 0 {
                                    copy.side = SIDE_SPLIT;
                                }
                                if side & 2 != 0 {
                                    p_side = SIDE_SPLIT;
                                }
                            }
                            for &t in &copy.lists[1] {
                                self.trap_mut(t)?.left_portal = k;
                            }
                            self.portals.push(copy);
                            if let Some(pm) = self.portals.get_mut(i) {
                                pm.lists[1].clear();
                                pm.side = p_side;
                            }
                            continue;
                        }
                        self.failed = true;
                        continue;
                    }
                }
            }
            i = i.saturating_add(1);
        }
        Ok(())
    }

    /// The portal validate: the side's trapezoids appended to the
    /// portal-trapezoid list, sorted top-down, cut to the leading
    /// contiguous run; a portal to another plane records its extent.
    fn validate_portal(&mut self, i: usize, side: usize) -> Result<(), PathBloatError> {
        let list = self
            .portals
            .get_mut(i)
            .and_then(|p| p.lists.get_mut(side))
            .map(std::mem::take)
            .ok_or(bad("a portal side has no list"))?;
        if list.is_empty() {
            return Err(bad("a portal side has no trapezoids"));
        }
        let start = self.portal_traps.len();
        let mut run = list;
        let traps = &self.traps;
        let key = |at: &usize| traps.get(*at).map_or([0.0; 2], |tr| tr.top);
        // Top-down: `top.y` descending, then `top.x` descending.
        run.sort_by(|one, two| {
            let (k1, k2) = (key(one), key(two));
            k2[1]
                .partial_cmp(&k1[1])
                .unwrap_or(Ordering::Equal)
                .then(k2[0].partial_cmp(&k1[0]).unwrap_or(Ordering::Equal))
        });
        let mut kept = 1_usize;
        while let (Some(&prev), Some(&cur)) = (run.get(kept.wrapping_sub(1)), run.get(kept)) {
            if !near(self.trap(cur)?.top[1], self.trap(prev)?.bottom[1]) {
                break;
            }
            kept = kept.saturating_add(1);
        }
        run.truncate(kept);
        let (head, tail) = (
            *run.first().ok_or(bad("a portal run is empty"))?,
            *run.last().ok_or(bad("a portal run is empty"))?,
        );
        self.portal_traps.extend(&run);
        let (ft, lt) = (*self.trap(head)?, *self.trap(tail)?);
        let map = self.map;
        let p = self.portals.get_mut(i).ok_or(bad("a portal is missing"))?;
        if let (Some(n), Some(s)) = (p.n.get_mut(side), p.start.get_mut(side)) {
            *n = u32::try_from(kept).unwrap_or(u32::MAX);
            *s = u32::try_from(start).unwrap_or(u32::MAX);
        }
        if p.target != map {
            let k = (u32::from(map) << KEY_MAP_SHIFT) | u32::from(p.id);
            let (tx, bx) = if side == 1 {
                (ft.top_x[0], lt.bot_x[0])
            } else {
                (ft.top_x[1], lt.bot_x[1])
            };
            self.state.records.entry(k).or_insert(PortalExtent {
                top: [tx, ft.top[1]],
                bottom: [bx, lt.bottom[1]],
            });
        }
        Ok(())
    }

    /// The portal-trapezoid copy: `t` cut to the extent the
    /// target plane recorded for the portal; returns the trapezoid the walk
    /// continues with.
    fn copy_portal_traps(
        &mut self,
        portal: u16,
        right: bool,
        t: usize,
    ) -> Result<usize, PathBloatError> {
        let p = self
            .portals
            .get(usize::from(portal))
            .ok_or(bad("a portal is missing"))?;
        let k = (u32::from(p.target) << KEY_MAP_SHIFT) | u32::from(p.id);
        let Some(rec) = self.state.records.get(&k).copied() else {
            return Ok(t);
        };
        let tr = *self.trap(t)?;
        let hi = if tr.top[1] <= rec.top[1] {
            tr.top[1]
        } else {
            rec.top[1]
        };
        let lo = if rec.bottom[1] <= tr.bottom[1] {
            tr.bottom[1]
        } else {
            rec.bottom[1]
        };
        let lose = |b: &mut Self, t: usize| -> Result<(), PathBloatError> {
            let tm = b.trap_mut(t)?;
            if right {
                tm.right = None;
            } else {
                tm.left = None;
            }
            Ok(())
        };
        if hi < lo {
            lose(self, t)?;
            return Ok(t);
        }
        let mut cur = t;
        #[allow(clippy::float_cmp, reason = "the client's exact double compare")]
        if hi != tr.top[1] {
            let u = self.split(rec.top, t)?;
            self.verts.add(rec.top);
            let ut = *self.trap(u)?;
            if ut.lo[1].is_some() {
                return Err(bad("a portal split left two lower trapezoids"));
            }
            cur = ut.lo[0].ok_or(bad("a portal split left no lower trapezoid"))?;
            lose(self, u)?;
        }
        #[allow(clippy::float_cmp, reason = "the client's exact double compare")]
        if self.trap(cur)?.bottom[1] != lo {
            let u2 = self.split(rec.bottom, cur)?;
            self.verts.add(rec.bottom);
            let ut = *self.trap(u2)?;
            if ut.lo[1].is_some() {
                return Err(bad("a portal split left two lower trapezoids"));
            }
            let below = ut.lo[0].ok_or(bad("a portal split left no lower trapezoid"))?;
            lose(self, below)?;
            return Ok(u2);
        }
        Ok(cur)
    }
}

/// A portal record as the map build hands it to a plane.
pub(in crate::map::bloat::path) fn new_portal(target: u16, id: u16, side: u8) -> Portal {
    Portal {
        target,
        id,
        side,
        ..Portal::default()
    }
}
