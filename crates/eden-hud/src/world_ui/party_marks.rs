//! Who has a mark over their head in an outpost
//! (`eden_ui::game::agent_text::party_mark`): the client's rule. Another player
//! who leads their party (`177`'s party is their own player number) and whose
//! party info (`176`) came: its size, or alone their professions and level.
//! None in pre-Searing Ascalon, in a city, in the marketplace, and in a map
//! with one of [`NO_MARK_FLAGS`].

use std::collections::BTreeMap;

use eden_client::agent_text::filter::MissionMap;
use eden_client::agent_text::place;
use eden_client::floaters::line_lift;
use eden_ui::game::Tree;
use eden_ui::game::agent_text::party_mark::PartyMark;

use super::{TagAgent, TagView, WorldUi};

/// The mission data's world of pre-Searing Ascalon.
const PRESEARING_WORLD: u32 = 1;
/// The map kinds without marks: a city, the marketplace.
const NO_MARK_KINDS: [u32; 2] = [0xd, 0x13];
/// The mission flags without marks.
const NO_MARK_FLAGS: u32 = 0x8_0010;

/// Whether a map shows marks: `mission` its kind and flags, `world` its
/// mission data's world.
fn map_has_marks(map: Option<MissionMap>, mission: Option<(u32, u32)>, world: Option<u32>) -> bool {
    map == Some(MissionMap::Outpost)
        && world != Some(PRESEARING_WORLD)
        && mission.is_some_and(|(kind, flags)| {
            !NO_MARK_KINDS.contains(&kind) && flags & NO_MARK_FLAGS == 0
        })
}

/// A leader's mark: `size` their party's; `None` while a player alone has no
/// known profession or level (unlike the client, which writes what it has).
fn mark(size: u32, professions: Option<(u8, u8)>, level: u32) -> Option<PartyMark> {
    if size > 1 {
        return Some(PartyMark::Party(size));
    }
    let (primary, secondary) = professions?;
    (level > 0).then_some(PartyMark::Alone(primary, secondary, level))
}

impl WorldUi {
    /// The drawn players' marks this frame, before the tags are placed:
    /// each with its anchor over the head. None while a cinematic plays, as
    /// the tags.
    pub(super) fn party_marks(&mut self, tree: &mut Tree, view: &TagView, agents: &[TagAgent]) {
        let shown = map_has_marks(
            self.name_context.map,
            self.party_host.mission_row(),
            self.hud.guild.world(),
        ) && !self.cinematic_playing();
        let controlled = self.party_host.controlled();
        let marks: BTreeMap<u32, _> = agents
            .iter()
            .filter(|a| shown && a.player && Some(a.id) != controlled)
            .filter_map(|a| {
                let size = self.party_host.led_party_size(a.id)?;
                let level = self.party_host.stats().get(a.id).map_or(0, |h| h.level);
                let mark = mark(size, self.party_host.professions_of(a.id), level)?;
                let [x, y, z] = a.position;
                let anchor = [x, y, z - line_lift(a.height)];
                Some((a.id, (mark, place::project_point(&view.camera, anchor))))
            })
            .collect();
        self.names.set_marks(tree, marks);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Where the client shows marks. Fails when `map_has_marks` has no kind
    /// test (the city).
    #[test]
    fn outposts_show_marks_but_cities_and_presearing_do_not() {
        let outpost = Some(MissionMap::Outpost);
        assert!(map_has_marks(outpost, Some((10, 0)), Some(0)));
        assert!(map_has_marks(outpost, Some((12, 0x40)), None));
        assert!(!map_has_marks(outpost, Some((13, 0)), Some(0)), "a city");
        assert!(!map_has_marks(outpost, Some((19, 0)), Some(0)));
        assert!(!map_has_marks(outpost, Some((10, 0)), Some(1)));
        assert!(!map_has_marks(outpost, Some((10, 0x10)), Some(0)));
        assert!(!map_has_marks(outpost, Some((10, 0x8_0000)), Some(0)));
        assert!(!map_has_marks(outpost, None, Some(0)), "not known yet");
        let field = Some(MissionMap::Explorable);
        assert!(!map_has_marks(field, Some((2, 0)), Some(0)));
    }

    #[test]
    fn a_party_shows_its_size_and_a_player_alone_their_class() {
        assert_eq!(mark(6, None, 0), Some(PartyMark::Party(6)));
        assert_eq!(mark(1, Some((3, 7)), 20), Some(PartyMark::Alone(3, 7, 20)));
        assert_eq!(mark(1, None, 20), None);
        assert_eq!(mark(1, Some((3, 7)), 0), None, "the level is not known");
    }
}
