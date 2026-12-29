//! Travel from the world map: the map raises a request
//! and closes 0.5 s later. The session layer turns the returned value into
//! `CtoS 177` (sent) / `176` (sent).

use super::view::{CLOSE_AFTER_TRAVEL_SECONDS, WorldInputs, WorldMapView};
use super::zone::{FLAG_LANDMARK, KIND_GUILD_HALL, ZoneMapData, resolve_alias};

/// What a travel attempt raises.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TravelRequest {
    /// A travel to a mission's map: the session sends `CtoS 177 TravelMission`.
    Mission {
        /// The mission, alias resolved.
        mission: u32,
        /// The territory.
        territory: u32,
        /// The language.
        language: u32,
        /// The fourth field, the district: `0` from a double click.
        district: u32,
    },
    /// Travel to the guild hall, for a guild-hall (type 4) zone: `CtoS 176 {Guid, 1}`.
    GuildHall,
    /// The map's Leave Guild Hall button: `CtoS 178 {1}`. No close timer.
    LeaveGuildHall,
}

impl WorldMapView {
    /// A travel from the info panel or the list: the
    /// alias step, then the travel attempt: refused
    /// (`None`, no close) when the resolved zone has `flags & 0x10000`; a
    /// guild hall raises [`TravelRequest::GuildHall`]; otherwise
    /// [`TravelRequest::Mission`]. Either request arms timer 0 for 0.5 s,
    /// whose firing [`WorldMapView::advance`] reports as `close_map`. `None`
    /// also where the client refuses (an alias outside the table) or `mission` is unknown.
    pub fn travel(
        &mut self,
        zones: &[ZoneMapData],
        mission: u32,
        territory: u32,
        language: u32,
        district: u32,
    ) -> Option<TravelRequest> {
        let (m, md) = resolve_alias(zones, mission)?;
        if md.flags & FLAG_LANDMARK != 0 {
            return None;
        }
        let request = if md.kind == KIND_GUILD_HALL {
            TravelRequest::GuildHall
        } else {
            TravelRequest::Mission {
                mission: m,
                territory,
                language,
                district,
            }
        };
        self.set_timer(0, CLOSE_AFTER_TRAVEL_SECONDS);
        Some(request)
    }

    /// A double click on location tag `mission`: only when [`super::mission_tag_flags`] has bit 0;
    /// `territory` and `language` are those of the preferred district type of `m`; the district is
    /// `0`.
    pub fn location_double_click(
        &mut self,
        inputs: &WorldInputs<'_>,
        mission: u32,
        territory: u32,
        language: u32,
    ) -> Option<TravelRequest> {
        let flags = super::tags::mission_tag_flags(inputs.zones, mission, &inputs.tag_context)?;
        if flags & 1 == 0 {
            return None;
        }
        self.travel(inputs.zones, mission, territory, language, 0)
    }
}
