//! The Help window's two "recent" stores: the skills met and the maps
//! visited, newest first. In memory only, for the session.
//!
//! A map of type [`UNMARKED_KIND`] is not kept.

use crate::help_guide::Location;

/// The skills the store keeps.
const SKILLS_KEPT: usize = 18;
/// The skills the window shows of them.
pub const SKILLS_SHOWN: usize = 10;
/// The locations the store keeps; the window shows them all.
const LOCATIONS_KEPT: usize = 5;
/// The last skill id the store takes.
const LAST_SKILL: u32 = 0xd72;
/// The mission type whose maps are not kept.
const UNMARKED_KIND: u32 = 14;

/// The two stores.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Recent {
    skills: Vec<u32>,
    locations: Vec<Location>,
}

/// Puts `entry` first; a full list of `keep` drops its oldest.
fn mark<T: PartialEq>(list: &mut Vec<T>, entry: T, keep: usize) {
    list.retain(|e| *e != entry);
    list.insert(0, entry);
    list.truncate(keep);
}

impl Recent {
    /// A skill was met; 0 and an unknown id are no skill.
    pub fn mark_skill(&mut self, skill: u32) {
        if (1..=LAST_SKILL).contains(&skill) {
            mark(&mut self.skills, skill, SKILLS_KEPT);
        }
    }

    /// The player came to a map.
    pub fn mark_location(&mut self, place: Location) {
        if place.kind != UNMARKED_KIND && self.locations.first() != Some(&place) {
            mark(&mut self.locations, place, LOCATIONS_KEPT);
        }
    }

    /// The skills the window shows: those not on the player's `bar`.
    pub fn shown_skills(&self, bar: &[u32]) -> impl Iterator<Item = u32> {
        self.skills
            .iter()
            .copied()
            .filter(|id| !bar.contains(id))
            .take(SKILLS_SHOWN)
    }

    /// The locations.
    #[must_use]
    pub fn locations(&self) -> &[Location] {
        &self.locations
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 18 skills are kept and ten shown, newest first, the bar's own left
    /// out before the ten are counted; a known one moves to the front.
    /// **Fails if** the bar's skills use up shown rows, a known skill is
    /// kept twice, or the newest is dropped instead of the oldest.
    #[test]
    fn the_recent_skills_are_the_newest_off_the_bar() {
        let mut recent = Recent::default();
        for id in (0..=20).chain([LAST_SKILL + 1]) {
            recent.mark_skill(id);
        }
        assert_eq!(recent.skills, (3..=20).rev().collect::<Vec<_>>());
        recent.mark_skill(5);
        assert_eq!(recent.skills.len(), SKILLS_KEPT);
        let shown: Vec<u32> = recent.shown_skills(&[20, 18]).collect();
        assert_eq!(shown, [5, 19, 17, 16, 15, 14, 13, 12, 11, 10]);
    }

    /// Five maps are kept; the two sides of one map are two entries, a
    /// known one moves to the front, the unmarked type is left out.
    /// **Fails if** the side is not part of the entry or a sixth is kept.
    #[test]
    fn the_recent_locations_keep_five() {
        let place = |mission, outpost| Location {
            mission,
            name: 1,
            kind: 5,
            outpost,
        };
        let mut recent = Recent::default();
        recent.mark_location(place(1, true));
        recent.mark_location(place(1, false));
        recent.mark_location(place(1, true));
        assert_eq!(recent.locations(), [place(1, true), place(1, false)]);
        recent.mark_location(Location {
            kind: UNMARKED_KIND,
            ..place(9, true)
        });
        for mission in 2..=5 {
            recent.mark_location(place(mission, true));
        }
        let kept: Vec<u32> = recent.locations().iter().map(|l| l.mission).collect();
        assert_eq!(kept, [5, 4, 3, 2, 1]);
        assert_eq!(recent.locations().last(), Some(&place(1, true)));
    }
}
