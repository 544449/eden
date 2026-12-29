//! The interaction list: the agents near the viewpoint a pad (or the mobile
//! interface) can act on with one button, and which of them is selected.
//!
//! | Rule | Item |
//! |---|---|
//! | Each update enumerates the agents in the square `±156` around the viewpoint and drops those farther than 156 (distance squared over 24336) | [`KEEP_RANGE`] |
//! | An agent already listed stays while it is a candidate; a new one joins only within 138 (19044) and when its default world action is Interact (2), Pickup (3) or Use (5) | [`ADD_RANGE`], [`ProximityList::update`] |
//! | Listed agents no longer candidates leave; the new ones are appended, the candidates walked last to first | [`ProximityList::update`] |
//! | The first entry added to a list with no selection is selected | [`ProximityList::update`] |
//! | Removing entry `i`: a selection after it moves down one; the selection itself moves to `min(i, count − 1)` (none when empty) | [`ProximityList::update`] |
//! | "Next" (`0x138`) selects `(selection + 1) mod count`; "Activate" (`0x137`) acts on the selection | [`ProximityList::next`], [`ProximityList::selected`] |
//! | Observing: no update | the host |

use crate::world_action::WorldAction;

/// A candidate's farthest distance.
pub const KEEP_RANGE: f32 = 156.0;
/// A new entry's farthest distance.
pub const ADD_RANGE: f32 = 138.0;

/// One agent near the viewpoint.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Candidate {
    /// The agent.
    pub agent: u32,
    /// Its distance to the viewpoint, squared.
    pub distance_sq: f32,
    /// Its default world action (`None`: none).
    pub action: Option<WorldAction>,
}

/// One listed interaction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry {
    /// The agent.
    pub agent: u32,
    /// The action it was listed with.
    pub action: WorldAction,
}

/// The list and its selection.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProximityList {
    entries: Vec<Entry>,
    selection: Option<usize>,
}

/// The actions an entry is listed for.
const fn listed(action: WorldAction) -> bool {
    matches!(
        action,
        WorldAction::Interact | WorldAction::Pickup | WorldAction::Use
    )
}

impl ProximityList {
    /// One update from this frame's `candidates` (in enumeration order).
    pub fn update(&mut self, candidates: &[Candidate]) {
        let keep_sq = KEEP_RANGE * KEEP_RANGE;
        let add_sq = ADD_RANGE * ADD_RANGE;
        let near: Vec<&Candidate> = candidates
            .iter()
            .filter(|c| c.distance_sq <= keep_sq)
            .collect();
        let mut added = Vec::new();
        for c in near.iter().rev() {
            if self.entries.iter().any(|e| e.agent == c.agent) {
                continue;
            }
            if let Some(action) = c.action
                && c.distance_sq <= add_sq
                && listed(action)
            {
                added.push(Entry {
                    agent: c.agent,
                    action,
                });
            }
        }
        for i in (0..self.entries.len()).rev() {
            let agent = self.entries.get(i).map_or(0, |e| e.agent);
            if !near.iter().any(|c| c.agent == agent) {
                self.remove(i);
            }
        }
        for entry in added {
            self.entries.push(entry);
            if self.selection.is_none() {
                self.selection = Some(0);
            }
        }
    }

    /// Removes entry `i`, moving the selection as the client does.
    fn remove(&mut self, i: usize) {
        if i >= self.entries.len() {
            return;
        }
        self.entries.remove(i);
        self.selection = match self.selection {
            Some(s) if i < s => s.checked_sub(1),
            Some(s) if s == i => self.entries.len().checked_sub(1).map(|last| i.min(last)),
            other => other,
        };
    }

    /// "Next": the following entry, wrapping.
    pub fn next(&mut self) {
        let count = self.entries.len();
        if let Some(s) = self.selection
            && count > 0
        {
            self.selection = s.saturating_add(1).checked_rem(count);
        }
    }

    /// The selected entry.
    #[must_use]
    pub fn selected(&self) -> Option<Entry> {
        self.entries.get(self.selection?).copied()
    }

    /// The selection's index.
    #[must_use]
    pub const fn selection(&self) -> Option<usize> {
        self.selection
    }

    /// The entries, in list order.
    #[must_use]
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// Empties the list (the frame's destruction).
    pub fn clear(&mut self) {
        self.entries.clear();
        self.selection = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(agent: u32, distance: f32, action: WorldAction) -> Candidate {
        Candidate {
            agent,
            distance_sq: distance * distance,
            action: Some(action),
        }
    }

    #[test]
    fn the_list_adds_near_actionable_agents_and_keeps_them_to_156() {
        let mut list = ProximityList::default();
        list.update(&[
            c(1, 100.0, WorldAction::Interact),
            c(2, 137.0, WorldAction::Pickup),
            c(3, 140.0, WorldAction::Use),
            c(4, 50.0, WorldAction::Attack),
            c(5, 50.0, WorldAction::Follow),
        ]);
        let agents: Vec<u32> = list.entries().iter().map(|e| e.agent).collect();
        assert_eq!(
            agents,
            [2, 1],
            "walked last to first; 3 too far, 4 and 5 not listed"
        );
        assert_eq!(list.selected().map(|e| e.agent), Some(2));
        list.update(&[
            c(1, 150.0, WorldAction::Interact),
            c(2, 137.0, WorldAction::Pickup),
        ]);
        assert_eq!(list.entries().len(), 2, "kept up to 156");
        list.next();
        assert_eq!(list.selected().map(|e| e.agent), Some(1));
        list.next();
        assert_eq!(list.selected().map(|e| e.agent), Some(2), "wraps");
        // The selected entry leaves: the selection stays at its index,
        // clamped to the new end.
        list.update(&[c(1, 150.0, WorldAction::Interact)]);
        assert_eq!(list.selected().map(|e| e.agent), Some(1));
        list.update(&[c(1, 157.0, WorldAction::Interact)]);
        assert_eq!(list.entries(), []);
        assert_eq!(list.selection(), None);
        list.update(&[c(9, 10.0, WorldAction::Use)]);
        assert_eq!(list.selection(), Some(0), "a new first entry is selected");
    }

    #[test]
    fn removing_an_entry_before_the_selection_keeps_the_selected_agent() {
        let mut list = ProximityList::default();
        list.update(&[
            c(3, 1.0, WorldAction::Use),
            c(2, 1.0, WorldAction::Use),
            c(1, 1.0, WorldAction::Use),
        ]);
        list.next();
        list.next();
        assert_eq!(list.selected().map(|e| e.agent), Some(3));
        list.update(&[c(3, 1.0, WorldAction::Use), c(2, 1.0, WorldAction::Use)]);
        assert_eq!(list.selected().map(|e| e.agent), Some(3));
    }
}
