//! The location info panel and the travel tuple: the preferred district, the
//! panel's view and ports, the mission thumbnail.

use eden_client::maps::world_map::district::{self, EDEN_DISTRICT, INTERNATIONAL};
use eden_client::maps::world_map::tables::MapTables;
use eden_client::ui_missions::MissionNames;
use eden_client::ui_strings::StringKey;
use eden_ui::game::world_map_info::{MapInfo, MapInfoPort, MapInfoView, form_name};
use eden_ui::game::{FrameId, Tree};

use super::{WorldMapHost, ports};

/// The preferred district type `(m)` (
/// `district::preferred_district`) on the session's inputs: the account's
/// prefs 4/3, the current and home territories, `409`'s language, `m`'s
/// kind. Without session inputs (the shots), Eden's territory 0 and its
/// outpost language, or international for a type-`0x13` zone (OURS).
pub fn preferred_district(
    tables: &MapTables,
    mission: u32,
    session: Option<district::PreferredInputs>,
) -> (i32, u32) {
    let kind = tables.zone(mission).map(|z| z.kind);
    match session {
        Some(inputs) => district::preferred_district(district::PreferredInputs { kind, ..inputs }),
        None if kind == Some(KIND_INTERNATIONAL) => (INTERNATIONAL, EDEN_DISTRICT.1),
        None => EDEN_DISTRICT,
    }
}

/// `mission` with its alias resolved (the panel's update sends the district
/// list the resolved mission); itself when the tables cannot resolve it.
pub(super) fn resolved(tables: &MapTables, mission: u32) -> u32 {
    eden_client::maps::world_map::resolve_alias(&tables.zones, mission).map_or(mission, |(m, _)| m)
}

impl WorldMapHost {
    /// The open info panel's district list and its seed `{resolved
    /// mission, the preferred district type (m), 0}` (the panel's creation
    /// and update); `None` without one.
    pub fn info_district(&self, tables: &MapTables) -> Option<(FrameId, district::District)> {
        let (info, _) = self.open.as_ref()?.info.as_ref()?;
        let bar = info.district()?;
        let (territory, language) = preferred_district(tables, info.mission, self.preferred);
        Some((
            bar,
            district::District {
                mission: resolved(tables, info.mission),
                territory,
                language,
                district: 0,
            },
        ))
    }
}

/// A territory as the travel tuple's `u32` (`-2` is `0xfffffffe`).
pub fn territory_word(territory: i32) -> u32 {
    territory.cast_unsigned()
}

/// What the panel's update shows for `mission` (`world_map_info`'s table).
/// The capture text with a capture record is not built (`StoC 282` is not
/// decoded): a capturable zone shows the no-capture text, `0x2b5`, `7`, its
/// description (assumed for a zone some guild holds).
pub(super) fn info_view(
    tables: &MapTables,
    names: &MissionNames,
    mission: u32,
    session: Option<district::PreferredInputs>,
) -> MapInfoView {
    let m = u16::try_from(mission).ok();
    let zone = tables.zone(mission);
    let guild_hall = zone.is_some_and(|z| z.kind == KIND_GUILD_HALL);
    let port_list = zone.is_some_and(|z| z.flags & FLAG_LANDMARK != 0);
    let description = m.and_then(|m| {
        names.desc_id(m).map(StringKey::Id).or_else(|| {
            let desc = names.capture_desc_id(m)?;
            StringKey::joined(&[CAPTURE_NONE, CAPTURE_GAP, desc])
        })
    });
    let (territory, language) = preferred_district(tables, mission, session);
    MapInfoView {
        mission,
        title: m.and_then(|m| names.name_id(m)),
        description,
        thumbnail: mission_thumbnail(tables, mission),
        district: (!guild_hall)
            .then(|| district::first_entry(territory, language))
            .flatten(),
        guild_hall,
        port_list,
    }
}

/// The ports a landmark's panel lists:
/// the port list without the landmark's own world's ports, so a port travels to
/// another continent; none for any other zone (and for a zone the tables lack).
pub(super) fn panel_ports(
    tables: &MapTables,
    mission: u32,
    unlocked: &[bool],
    prebuilt: bool,
) -> Vec<u32> {
    let Some(zone) = tables
        .zone(mission)
        .filter(|z| z.flags & FLAG_LANDMARK != 0)
    else {
        return Vec::new();
    };
    ports(tables, zone.world, unlocked, prebuilt)
        .into_iter()
        .filter(|&p| tables.zone(p).is_some_and(|z| z.world != zone.world))
        .collect()
}

/// Child 5 for `mission`, its tag's icon at `icon` (map-local, y up); with
/// its port list on a landmark.
#[allow(clippy::too_many_arguments, reason = "the panel's inputs, each named")]
pub fn open_info(
    tree: &mut Tree,
    map: FrameId,
    tables: &MapTables,
    names: &MissionNames,
    (unlocked, prebuilt): (&[bool], bool),
    mission: u32,
    icon: [f32; 2],
    session: Option<district::PreferredInputs>,
) -> Option<(MapInfo, Vec<u32>)> {
    let forms = super::super::map_forms()?;
    let zone = tables.zone(mission)?;
    let ports = panel_ports(tables, mission, unlocked, prebuilt);
    let shown = ports.first().copied().unwrap_or(mission);
    let rows: Vec<MapInfoPort> = ports
        .iter()
        .map(|&p| MapInfoPort {
            mission: p,
            name: u16::try_from(p).ok().and_then(|p| names.name_id(p)),
        })
        .collect();
    // The form follows the clicked location's data, not the shown port's.
    let view = MapInfoView {
        guild_hall: zone.kind == KIND_GUILD_HALL,
        port_list: zone.flags & FLAG_LANDMARK != 0,
        ..info_view(tables, names, shown, session)
    };
    let mut info = MapInfo::open(tree, map, forms, &view, &rows, icon);
    if let Some(i) = info.as_mut() {
        i.tag = mission;
    }
    if info.is_none() {
        tracing::warn!(
            form = form_name(view.guild_hall, view.port_list),
            "world map: no info panel form"
        );
    }
    info.map(|i| (i, ports))
}

/// The zone kind of a guild hall.
const KIND_GUILD_HALL: u32 = 4;

/// The zone kind whose preferred district is international.
const KIND_INTERNATIONAL: u32 = 0x13;

/// The zone flags' landmark bit (the port list).
pub const FLAG_LANDMARK: u32 = 0x1_0000;

/// The panel's text for a capturable zone with no capture record.
const CAPTURE_NONE: u32 = 0x2b5;

/// The string the panel's update appends between the capture text and the
/// description (a text join with string 7).
const CAPTURE_GAP: u32 = 7;

/// The thumbnail frame's file for mission 0.
const THUMBNAIL_MISSION_0: u32 = 0x2_8283;

/// The thumbnail frame's file for `0x56 {mission}`: the zone's thumbnail, file
/// 164483 for mission 0 (also the observer card's mission image).
pub fn mission_thumbnail(tables: &MapTables, mission: u32) -> u32 {
    if mission == 0 {
        THUMBNAIL_MISSION_0
    } else {
        tables.thumbnail(mission)
    }
}
