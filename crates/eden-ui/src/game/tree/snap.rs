//! Snap groups (**OURS**; the client and GWToolbox snap no window): a
//! caption drag of a group member puts it flush against another visible
//! member's top or bottom edge, left edges aligned, once it comes within
//! [`SNAP_REACH`]; with no member in reach, onto the screen's edges in
//! reach ([`snap_screen`]). A member flush under another of the same width is
//! [`joined`] to it. A drag of a stack's top member carries the members
//! joined under it; a drag of a lower member pulls it out alone.

use super::{FrameId, Notify, Rect, Tree, Unit, spec::KEEP_WINDOWS_IN_VIEW, spec::keep_in_view};

/// How near (frame units) an edge pulls a dragged member flush.
pub const SNAP_REACH: Unit = 12.0;
/// The slack two edges still count as flush in (a saved place's rounding).
const FLUSH: Unit = 0.5;

/// `lower` sits flush under `upper`, the same left edge and width.
#[must_use]
pub fn joined(upper: Rect, lower: Rect) -> bool {
    (lower.y - upper.bottom()).abs() < FLUSH
        && (lower.x - upper.x).abs() < FLUSH
        && (lower.w - upper.w).abs() < FLUSH
}

/// `rect` moved flush under or over the nearest of `others` in reach, its
/// left edge on theirs; as it is when none is, or every place in reach
/// already holds another of `others` (a member merely overlapping it does
/// not count).
#[must_use]
pub fn snap_rect(rect: Rect, others: &[Rect]) -> Rect {
    let free = |r: Rect| {
        !others
            .iter()
            .any(|o| (o.x - r.x).abs() < FLUSH && (o.y - r.y).abs() < FLUSH)
    };
    let mut best: Option<(Unit, Rect)> = None;
    for o in others {
        let dx = (rect.x - o.x).abs();
        if dx > SNAP_REACH {
            continue;
        }
        for y in [o.bottom(), o.y - rect.h] {
            let dy = (rect.y - y).abs();
            let at = Rect::new(o.x, y, rect.w, rect.h);
            if dy <= SNAP_REACH && best.is_none_or(|(d, _)| dx + dy < d) && free(at) {
                best = Some((dx + dy, at));
            }
        }
    }
    best.map_or(rect, |(_, r)| r)
}

/// `rect` with each edge in reach of the `screen`'s same edge put on it
/// (`h` the height that has to fit: a stack's).
#[must_use]
pub fn snap_screen(rect: Rect, h: Unit, screen: [Unit; 2]) -> Rect {
    let near = |v: Unit, to: Unit| (v - to).abs() <= SNAP_REACH;
    let x = if near(rect.x, 0.0) {
        0.0
    } else if near(rect.right(), screen[0]) {
        screen[0] - rect.w
    } else {
        rect.x
    };
    let y = if near(rect.y, 0.0) {
        0.0
    } else if near(rect.y + h, screen[1]) {
        screen[1] - h
    } else {
        rect.y
    };
    Rect::new(x, y, rect.w, rect.h)
}

impl Tree {
    /// Puts `id` in snap group `group`, or out of any with `None`.
    pub fn set_snap_group(&mut self, id: FrameId, group: Option<u8>) {
        match group {
            Some(g) => {
                self.snap_groups.insert(id, g);
            }
            None => {
                self.snap_groups.remove(&id);
            }
        }
    }

    /// Whether a visible member of `id`'s group is [`joined`] over it and
    /// under it; `[false; 2]` outside a group.
    #[must_use]
    pub fn snap_joins(&self, id: FrameId) -> [bool; 2] {
        let Some(r) = self.rect(id).filter(|_| self.visible(id)) else {
            return [false; 2];
        };
        let others = self.members(id);
        [
            others.iter().any(|&(_, o)| joined(o, r)),
            others.iter().any(|&(_, o)| joined(r, o)),
        ]
    }

    /// `id`'s stack of joined members raised, top member first, so each lower
    /// member draws over the one above it: its caption cap (the rounded top
    /// corners) is never under the upper member's body, focused or not.
    pub(super) fn raise_stack(&mut self, id: FrameId) {
        let mut top = id;
        let mut seen = vec![id];
        while let Some(r) = self.rect(top)
            && let Some((m, _)) = self
                .members(top)
                .into_iter()
                .find(|&(m, o)| joined(o, r) && !seen.contains(&m))
        {
            seen.push(m);
            top = m;
        }
        let mut order = vec![top];
        let mut at = top;
        while let Some(r) = self.rect(at)
            && let Some((m, _)) = self
                .members(at)
                .into_iter()
                .find(|&(m, o)| joined(r, o) && !order.contains(&m))
        {
            order.push(m);
            at = m;
        }
        if order.len() < 2 {
            return;
        }
        for m in order {
            let Some(root) = self.node_mut(super::ROOT) else {
                return;
            };
            if root.children.contains(&m) {
                root.children.retain(|c| *c != m);
                self.link(super::ROOT, m);
            }
        }
    }

    /// The other visible members of `id`'s group and their rects.
    fn members(&self, id: FrameId) -> Vec<(FrameId, Rect)> {
        let Some(&group) = self.snap_groups.get(&id) else {
            return Vec::new();
        };
        self.snap_groups
            .iter()
            .filter(|&(&m, &g)| g == group && m != id && self.visible(m))
            .filter_map(|(&m, _)| Some((m, self.rect(m)?)))
            .collect()
    }

    /// A caption press on `window`: a stack's top member takes the members
    /// joined under it along.
    pub(super) fn stack_start(&mut self, window: FrameId) {
        self.stack.clear();
        let Some(mut at) = self.rect(window) else {
            return;
        };
        let members = self.members(window);
        if members.iter().any(|&(_, o)| joined(o, at)) {
            return;
        }
        while let Some(&(m, r)) = members
            .iter()
            .find(|&&(m, r)| joined(at, r) && self.stack.iter().all(|&(s, _)| s != m))
        {
            self.stack.push((m, r));
            at = r;
        }
    }

    /// `window` dragged to `moved` (from `start`): snapped, its stack kept
    /// in view as one, the stack moved with it. Its own new rect.
    pub(super) fn stack_drag(&mut self, window: FrameId, start: Rect, moved: Rect) -> Rect {
        let others: Vec<Rect> = self
            .members(window)
            .into_iter()
            .filter(|&(m, _)| self.stack.iter().all(|&(s, _)| s != m))
            .map(|(_, r)| r)
            .collect();
        // The stack's height under the dragged member's top.
        let h = self
            .stack
            .iter()
            .map(|&(_, r)| r.bottom() - start.y)
            .fold(moved.h, Unit::max);
        let mut rect = snap_rect(moved, &others);
        if rect == moved && self.is_top_level(window) {
            rect = snap_screen(moved, h, self.scale.screen);
        }
        if KEEP_WINDOWS_IN_VIEW && self.is_top_level(window) {
            let all = Rect::new(rect.x, rect.y, rect.w, h);
            let kept = keep_in_view(all, self.scale.screen);
            rect = Rect::new(kept.x, kept.y, rect.w, rect.h);
        }
        let d = [rect.x - start.x, rect.y - start.y];
        for (m, r) in self.stack.clone() {
            if let Some(n) = self.node_mut(m) {
                n.rect = r.translate(d);
            }
        }
        rect
    }

    /// The drop: each carried member is Moved and saved too.
    pub(super) fn stack_drop(&mut self, out: &mut Vec<Notify>) {
        for (m, _) in std::mem::take(&mut self.stack) {
            out.push(Notify::Moved(m));
            self.save_placement(m);
        }
    }
}
