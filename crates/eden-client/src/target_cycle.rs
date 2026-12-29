//! The targeting actions: nearest, next and previous foe / ally / item, self and
//! clear.
//!
//! | Here | What it does |
//! |---|---|
//! | [`target_action`] | The actions `0x93`, `0x95`, `0x9e`, `0xa0`, `0xbc`, `0xc3`–`0xc5`, `0xe3`; Shift swaps next and previous |
//! | [`find`] | The type masks of the searches |
//! | [`score`] | A candidate's score `750·w + (10/π)·Δθ + d`, kept at ≤ 4500 |
//! | [`Selector`] | Nearest, next, previous: the visited list and the current agent |
//! | [`char_weight`] | A character's weight under a mask |
//!
//! The selector's origin is the controlled agent: its position and facing,
//! re-read on every call. A result of none clears the selection.
//!
//! Source: GWCA names, as labels only.

use std::collections::VecDeque;
use std::f32::consts::{PI, TAU};

use crate::agent_text::filter::{CharType, MissionMap, Relation, char_test_type, status};

/// The action ids.
pub mod action {
    /// The target nearest enemy (C, Backslash).
    pub const NEAREST_FOE: u16 = 0x93;
    /// The target next enemy (Tab, `]`).
    pub const NEXT_FOE: u16 = 0x95;
    /// The target previous enemy (`[`).
    pub const PREV_FOE: u16 = 0x9e;
    /// The target self (F, Quote).
    pub const SELF: u16 = 0xa0;
    /// The target ally nearest (V).
    pub const NEAREST_ALLY: u16 = 0xbc;
    /// The target nearest item (Semicolon).
    pub const NEAREST_ITEM: u16 = 0xc3;
    /// The target next item.
    pub const NEXT_ITEM: u16 = 0xc4;
    /// The target previous item.
    pub const PREV_ITEM: u16 = 0xc5;
    /// The clear target.
    pub const CLEAR: u16 = 0xe3;
}

/// The type masks of the searches.
pub mod find {
    /// Foes on an explorable map.
    pub const FOES_EXPLORABLE: u32 = 0x0000_2008;
    /// Foes elsewhere.
    pub const FOES_ELSEWHERE: u32 = 0x0200_0001;
    /// Allies on an explorable map.
    pub const ALLIES_EXPLORABLE: u32 = 0x0A00_0093;
    /// Allies on an explorable map while observing.
    pub const ALLIES_EXPLORABLE_OBSERVER: u32 = 0x0800_0093;
    /// Allies elsewhere.
    pub const ALLIES_ELSEWHERE: u32 = 0x0000_00A0;
    /// Items (and gadgets): `0x400 | 0x200`, `0x1000000` skips one reserved
    /// for another agent.
    pub const ITEMS: u32 = 0x0100_0600;
}

/// Agent type words the masks test (item `0x400`, gadget `0x200`).
pub mod type_word {
    /// An item on the ground.
    pub const ITEM: u32 = 0x400;
    /// A gadget.
    pub const GADGET: u32 = 0x200;
}

/// The mask bits that set the weight to 1.
mod weight_bit {
    /// A dead character.
    pub(super) const DEAD: u32 = 0x400_0000;
    /// An NPC (relation 6).
    pub(super) const NPC: u32 = 0x800_0000;
}

/// The score bound: a farther candidate is not one.
pub const MAX_SCORE: f32 = 4500.0;
/// The weight's scale.
const WEIGHT_SCALE: f32 = 750.0;
/// The bearing's scale, `10/π` (`3.1830988`).
const ANGLE_SCALE: f32 = 10.0 / PI;

/// Which search.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// The nearest.
    Nearest,
    /// The next.
    Next,
    /// The previous.
    Prev,
}

/// What a targeting action does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TargetAction {
    /// A search over `mask`.
    Find {
        /// The type mask.
        mask: u32,
        /// Which search.
        step: Step,
    },
    /// Target self: the controlled agent.
    SelfTarget,
    /// Clear the target.
    Clear,
}

/// What `action` does; `shift` swaps next and previous.
#[must_use]
pub fn target_action(
    action: u16,
    shift: bool,
    map: MissionMap,
    observer: bool,
) -> Option<TargetAction> {
    let explorable = matches!(map, MissionMap::Explorable);
    let foes = if explorable {
        find::FOES_EXPLORABLE
    } else {
        find::FOES_ELSEWHERE
    };
    let (next, prev) = if shift {
        (Step::Prev, Step::Next)
    } else {
        (Step::Next, Step::Prev)
    };
    let found = |mask, step| Some(TargetAction::Find { mask, step });
    match action {
        action::NEAREST_FOE => found(foes, Step::Nearest),
        action::NEXT_FOE => found(foes, next),
        action::PREV_FOE => found(foes, prev),
        action::NEAREST_ALLY => {
            let mask = match (explorable, observer) {
                (true, true) => find::ALLIES_EXPLORABLE_OBSERVER,
                (true, false) => find::ALLIES_EXPLORABLE,
                (false, _) => find::ALLIES_ELSEWHERE,
            };
            found(mask, Step::Nearest)
        }
        action::NEAREST_ITEM => found(find::ITEMS, Step::Nearest),
        action::NEXT_ITEM => found(find::ITEMS, next),
        action::PREV_ITEM => found(find::ITEMS, prev),
        action::SELF => Some(TargetAction::SelfTarget),
        action::CLEAR => Some(TargetAction::Clear),
        _ => None,
    }
}

/// A character's test against `mask`: `None` when it fails, else the weight — 1
/// for a dead character under `0x4000000` or an NPC under `0x8000000`, else 0.
#[must_use]
pub fn char_weight(mask: u32, c: &CharType) -> Option<f32> {
    if !char_test_type(mask, c) {
        return None;
    }
    let dead = c.status & status::DEAD != 0 && mask & weight_bit::DEAD != 0;
    let npc = c.relation == Some(Relation::Npc) && mask & weight_bit::NPC != 0;
    Some(if dead || npc { 1.0 } else { 0.0 })
}

/// Whether a ground item or gadget passes `mask`, by its type word. **Eden's**:
/// no item is hidden or reserved for another agent, and every gadget is
/// selectable: Eden reads none of the three.
#[must_use]
pub const fn object_test(mask: u32, word: u32) -> bool {
    mask & word != 0
}

/// One agent that passed the mask.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Candidate {
    /// The agent.
    pub id: u32,
    /// Where it stands, game `x, y`.
    pub position: [f32; 2],
    /// Its weight.
    pub weight: f32,
}

/// The controlled agent: where the scores are measured from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Origin {
    /// Its position, `x, y`.
    pub position: [f32; 2],
    /// Its facing vector (need not be unit).
    pub facing: [f32; 2],
}

/// `atan2` folded into `[0, 2π)`.
fn turn(y: f32, x: f32) -> f32 {
    let a = y.atan2(x);
    if a < 0.0 { a + TAU } else { a }
}

/// The candidate's score from `origin`, or `None` past [`MAX_SCORE`].
#[must_use]
pub fn score(origin: &Origin, c: &Candidate) -> Option<f32> {
    let facing = turn(origin.facing[1], origin.facing[0]);
    let dx = c.position[0] - origin.position[0];
    let dy = c.position[1] - origin.position[1];
    let mut delta = facing - turn(dy, dx);
    if delta < 0.0 {
        delta += TAU;
    }
    if delta > PI {
        delta = TAU - delta;
    }
    let s = c.weight * WEIGHT_SCALE + delta * ANGLE_SCALE + dx.hypot(dy);
    (s <= MAX_SCORE).then_some(s)
}

/// The selector: the current agent, the mask it was found
/// under, and the visited list (head = oldest).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Selector {
    current: Option<u32>,
    mask: u32,
    visited: VecDeque<u32>,
}

impl Selector {
    /// The current agent.
    #[must_use]
    pub const fn current(&self) -> Option<u32> {
        self.current
    }

    /// Cycles through the agents on screen (`mask`, forward or back).
    /// A new mask resets the current and the list. From the
    /// current's screen x (`current_x`: `x / w` through the view and the
    /// projection, `0` with `w < 0` or no current), over `candidates` that
    /// pass the [`score`] bound and whose `screen` is on it (`w > 0`,
    /// `|x/w| <= 1`, `|y/w| <= 1`): with `d = ±1` (forward / back), the one
    /// nearest beyond (`d·(x − cx) > 0`, the least `d·x`, strict, the first
    /// of equals), else the far end (the least `d·x` among the rest). The
    /// found one goes to the visited list's tail and becomes the current;
    /// none found answers the current (the caller selects it, or clears).
    pub fn find_in_frustum(
        &mut self,
        forward: bool,
        mask: u32,
        origin: &Origin,
        candidates: &[Candidate],
        screen: impl Fn(u32) -> Option<[f32; 2]>,
        current_x: f32,
    ) -> Option<u32> {
        if mask != self.mask {
            self.mask = mask;
            self.current = None;
            self.visited.clear();
        }
        let d = if forward { 1.0 } else { -1.0 };
        let (mut ahead, mut ahead_x) = (None, d);
        let (mut wrap, mut wrap_x) = (None, d);
        for c in candidates {
            if Some(c.id) == self.current || score(origin, c).is_none() {
                continue;
            }
            let Some([x, _]) = screen(c.id) else {
                continue;
            };
            if d * (x - current_x) > 0.0 {
                if d * (x - ahead_x) < 0.0 {
                    ahead = Some(c.id);
                    ahead_x = x;
                }
            } else if d * (x - wrap_x) < 0.0 {
                wrap = Some(c.id);
                wrap_x = x;
            }
        }
        let Some(found) = ahead.or(wrap) else {
            return self.current;
        };
        self.visited.retain(|&v| v != found);
        self.visited.push_back(found);
        self.current = Some(found);
        Some(found)
    }

    /// One call over `candidates` (the agents that passed `mask`, in agent
    /// array order); the agent to select, `None` to clear.
    pub fn find(
        &mut self,
        step: Step,
        mask: u32,
        origin: &Origin,
        candidates: &[Candidate],
    ) -> Option<u32> {
        let scored: Vec<(u32, Option<f32>)> = candidates
            .iter()
            .map(|c| (c.id, score(origin, c)))
            .collect();
        let qualifies = |id: u32| scored.iter().any(|&(i, s)| i == id && s.is_some());
        if step == Step::Nearest || mask != self.mask {
            self.mask = mask;
            self.current = None;
            self.visited.clear();
        }
        let found = match step {
            Step::Nearest => self.nearest(&scored),
            Step::Next => self.next(&scored, qualifies),
            Step::Prev => self.prev(&scored, qualifies),
        };
        self.current = found;
        found
    }

    /// `Nearest`: the lowest score (`<`, the first of equals), linked at the
    /// tail.
    fn nearest(&mut self, scored: &[(u32, Option<f32>)]) -> Option<u32> {
        let mut best: Option<(u32, f32)> = None;
        for &(id, s) in scored {
            if let Some(s) = s
                && best.is_none_or(|(_, b)| s < b)
            {
                best = Some((id, s));
            }
        }
        let (id, _) = best?;
        self.visited.push_back(id);
        Some(id)
    }

    /// `Next`: forward through the visited list from the current (dropping
    /// those that no longer pass); else the lowest-scored unvisited (`<=`,
    /// the last of equals) at the tail; else the oldest visited that still
    /// passes, moved to the tail.
    fn next(
        &mut self,
        scored: &[(u32, Option<f32>)],
        qualifies: impl Fn(u32) -> bool,
    ) -> Option<u32> {
        if let Some(at) = self
            .current
            .and_then(|c| self.visited.iter().position(|&v| v == c))
        {
            // A dropped node shifts the next one into `i`.
            let i = at.saturating_add(1);
            while let Some(&id) = self.visited.get(i) {
                if qualifies(id) {
                    return Some(id);
                }
                self.visited.remove(i);
            }
        }
        let mut best: Option<(u32, f32)> = None;
        for &(id, s) in scored {
            if let Some(s) = s
                && !self.visited.contains(&id)
                && best.is_none_or(|(_, b)| s <= b)
            {
                best = Some((id, s));
            }
        }
        if let Some((id, _)) = best {
            self.visited.push_back(id);
            return Some(id);
        }
        while let Some(id) = self.visited.pop_front() {
            if qualifies(id) {
                self.visited.push_back(id);
                return Some(id);
            }
        }
        None
    }

    /// `Prev`: [`Self::next`] mirrored — backward from the current; the
    /// highest-scored unvisited at the head; else the newest visited that
    /// still passes, moved to the head.
    fn prev(
        &mut self,
        scored: &[(u32, Option<f32>)],
        qualifies: impl Fn(u32) -> bool,
    ) -> Option<u32> {
        if let Some(at) = self
            .current
            .and_then(|c| self.visited.iter().position(|&v| v == c))
        {
            let mut i = at;
            while i > 0 {
                i = i.saturating_sub(1);
                let Some(&id) = self.visited.get(i) else {
                    break;
                };
                if qualifies(id) {
                    return Some(id);
                }
                self.visited.remove(i);
            }
        }
        let mut best: Option<(u32, f32)> = None;
        for &(id, s) in scored {
            if let Some(s) = s
                && !self.visited.contains(&id)
                && best.is_none_or(|(_, b)| b <= s)
            {
                best = Some((id, s));
            }
        }
        if let Some((id, _)) = best {
            self.visited.push_front(id);
            return Some(id);
        }
        while let Some(id) = self.visited.pop_back() {
            if qualifies(id) {
                self.visited.push_front(id);
                return Some(id);
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::{Candidate, Origin, Selector};

    /// On-screen cycling: forward takes the nearest on-screen agent right of the
    /// current, then wraps to the leftmost; back mirrors it; an off-screen agent
    /// is never taken.
    /// Fails when the wrap arm is dropped: the third forward call clears.
    #[test]
    fn the_on_screen_cycle_steps_right_and_wraps() {
        let origin = Origin {
            position: [0.0, 0.0],
            facing: [1.0, 0.0],
        };
        let c = |id, x| Candidate {
            id,
            position: [x, 0.0],
            weight: 0.0,
        };
        let candidates = [c(1, 100.0), c(2, 200.0), c(3, 300.0), c(4, 400.0)];
        // Screen x per agent; 4 is off screen.
        let screen = |id: u32| match id {
            1 => Some([-0.5, 0.0]),
            2 => Some([0.1, 0.0]),
            3 => Some([0.6, 0.0]),
            _ => None,
        };
        let x_of = |id: Option<u32>| match id {
            Some(1) => -0.5,
            Some(2) => 0.1,
            Some(3) => 0.6,
            _ => 0.0,
        };
        let mut s = Selector::default();
        let step = |s: &mut Selector, forward| {
            let cx = x_of(s.current());
            s.find_in_frustum(forward, 0x2008, &origin, &candidates, screen, cx)
        };
        assert_eq!(step(&mut s, true), Some(2), "right of the centre");
        assert_eq!(step(&mut s, true), Some(3));
        assert_eq!(step(&mut s, true), Some(1), "wraps to the leftmost");
        assert_eq!(
            step(&mut s, false),
            Some(3),
            "back from the leftmost wraps right"
        );
    }
}
