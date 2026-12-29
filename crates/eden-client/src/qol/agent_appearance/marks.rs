//! GWToolbox's marked targets (`AgentAppearanceWindow.cpp` `CmdMarkTarget`,
//! `CmdClearMarkTarget`, `OnAgentAdded`, `ResetAppearanceCache`): `/marktarget`
//! marks the current target, `/marktarget clear|remove` unmarks it,
//! `/marktarget clearall` and `/clearmarktarget` unmark all; a map load
//! clears them. A mark holds what its agent was (`MarkedTarget`: type,
//! identifier, encoded name), and an agent id that no longer matches it
//! loses the mark. A marked agent's key carries `flag::MARKED`.

use std::collections::BTreeMap;

/// `/marktarget`'s and `/clearmarktarget`'s action.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarkAction {
    /// Mark the current target.
    Mark,
    /// `clear` / `remove`: unmark the current target.
    Remove,
    /// `clearall`, and `/clearmarktarget`: unmark every agent.
    ClearAll,
}

/// `/marktarget`'s first argument (case as typed, as GWToolbox's `wcscmp`).
#[must_use]
pub fn parse(first: Option<&str>) -> MarkAction {
    match first {
        Some("clearall") => MarkAction::ClearAll,
        Some("clear" | "remove") => MarkAction::Remove,
        _ => MarkAction::Mark,
    }
}

/// What a marked agent was (`MarkedTarget`): its type (`None` a living
/// agent, else its object type word), identifier and encoded name hash.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mark {
    /// The object type word (`None`: living).
    pub object: Option<u32>,
    /// The rule identifier (`MarkIdentifier`).
    pub identifier: u32,
    /// The encoded name's hash (0: none).
    pub enc_name: u64,
}

/// The marked agents, and a count of changes (a change re-sends the tags).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MarkedTargets {
    marks: BTreeMap<u32, Mark>,
    generation: u64,
}

impl MarkedTargets {
    /// No marks.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            marks: BTreeMap::new(),
            generation: 0,
        }
    }

    /// `action` on `target` (the current target and what it is; `None`: no
    /// target, so only `ClearAll` acts).
    pub fn apply(&mut self, action: MarkAction, target: Option<(u32, Mark)>) {
        let changed = match (action, target) {
            (MarkAction::ClearAll, _) => {
                let had = !self.marks.is_empty();
                self.marks.clear();
                had
            }
            (_, None) => false,
            (MarkAction::Remove, Some((id, _))) => self.marks.remove(&id).is_some(),
            // `try_emplace`: an existing mark is kept as it was.
            (MarkAction::Mark, Some((id, mark))) => {
                let new = !self.marks.contains_key(&id);
                self.marks.entry(id).or_insert(mark);
                new
            }
        };
        if changed {
            self.generation = self.generation.wrapping_add(1);
        }
    }

    /// A map load (`ResetAppearanceCache`): no marks.
    pub fn clear(&mut self) {
        self.apply(MarkAction::ClearAll, None);
    }

    /// `agent` is marked as `now` is; a mark it no longer matches (the id
    /// now names another agent, `OnAgentAdded`) is dropped.
    pub fn is_marked(&mut self, agent: u32, now: Mark) -> bool {
        match self.marks.get(&agent) {
            Some(&mark) if mark == now => true,
            Some(_) => {
                self.marks.remove(&agent);
                self.generation = self.generation.wrapping_add(1);
                false
            }
            None => false,
        }
    }

    /// The count of changes.
    #[must_use]
    pub const fn generation(&self) -> u64 {
        self.generation
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CHEST: Mark = Mark {
        object: Some(0x200),
        identifier: 8141,
        enc_name: 77,
    };

    /// `/marktarget` marks once (`try_emplace`), `clear`/`remove` unmark the
    /// target, `clearall` and a map load unmark all, no target marks
    /// nothing; an id whose agent changed loses its mark. **Fails if** a
    /// stale mark survives, a re-mark replaces the first, or a change does
    /// not count.
    #[test]
    fn marks_follow_the_commands_and_their_agents() {
        assert_eq!(parse(None), MarkAction::Mark);
        assert_eq!(parse(Some("remove")), MarkAction::Remove);
        assert_eq!(parse(Some("clear")), MarkAction::Remove);
        assert_eq!(parse(Some("clearall")), MarkAction::ClearAll);
        let mut m = MarkedTargets::default();
        m.apply(MarkAction::Mark, None);
        assert_eq!(m.generation(), 0, "no target");
        m.apply(MarkAction::Mark, Some((5, CHEST)));
        m.apply(
            MarkAction::Mark,
            Some((
                5,
                Mark {
                    identifier: 1,
                    ..CHEST
                },
            )),
        );
        assert_eq!(m.generation(), 1, "marked once");
        assert!(m.is_marked(5, CHEST));
        assert!(!m.is_marked(6, CHEST));
        m.apply(MarkAction::Remove, Some((5, CHEST)));
        assert!(!m.is_marked(5, CHEST));
        m.apply(MarkAction::Mark, Some((5, CHEST)));
        m.apply(MarkAction::Mark, Some((6, CHEST)));
        let before = m.generation();
        assert!(
            !m.is_marked(
                5,
                Mark {
                    enc_name: 1,
                    ..CHEST
                }
            ),
            "another agent"
        );
        assert!(!m.is_marked(5, CHEST), "the stale mark is gone");
        assert!(m.generation() > before);
        m.clear();
        assert!(!m.is_marked(6, CHEST), "a map load");
    }
}
