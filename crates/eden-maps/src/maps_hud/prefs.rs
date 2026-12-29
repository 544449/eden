//! The maps' prefs: [`MapPrefs`], read each frame from the Options window's
//! model (symbols, terrain, quest path, cartography, pings, clicks).

use eden_client::options::PrefId;

use super::{pathing, vanquish, world};

/// The map prefs the Options model holds (see [`super::MapsHud::prefs`]).
#[derive(Clone, Copy, Debug, Default)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "each field mirrors one independent client pref flag"
)]
pub struct MapPrefs {
    /// The map window reopens with the map: its row's visible bit
    /// (`crate::world_ui::reopen::due`, set by the view; `false` here).
    pub mission_open: bool,
    /// flag preference 0x46.
    pub inset: bool,
    /// `EdenPref::CompassFlagLayout`: the client's buttons on the compass,
    /// Eden's row under it or Eden's arc around its rim.
    pub flag_layout: eden_client::maps::compass::flags::FlagLayout,
    /// (on): heroes 4–7's numbered flags on the compass, the mission map and
    /// the cursor.
    pub hero_numbers: bool,
    /// flag preference 0x67 `DialogPinning`: the `U` window keeps its pin.
    pub pinning: bool,
    /// The quest-path mod's settings (a GWToolbox mod; off).
    pub quest_path: eden_client::options::QuestPathPrefs,
    /// `EdenPref::SkillRings*` (the module off).
    pub skill_rings: eden_client::skill_rings::SkillRingPrefs,
    /// `EdenPref::DangerRings*` (the module off).
    pub danger_rings: eden_client::danger_rings::DangerRingPrefs,
    /// `EdenPref::Navmesh*` (the overlay off).
    pub navmesh_overlay: eden_client::navmesh_overlay::NavmeshOverlayPrefs,
    /// The In-game rendering module off (`EdenPref::WorldRendererModule`):
    /// no markers' shapes drawn on the ground (the quest line and the navmesh
    /// overlay read it through their own prefs, `QuestPathPrefs::terrain`,
    /// `NavmeshOverlayPrefs::in_world`).
    pub world_renderer_off: bool,
    /// `EdenPref::LootBeacons*` (the module off).
    pub loot_beacons: eden_client::loot_beacons::LootBeaconPrefs,
    /// `EdenPref::RetryMapTravel` (GWToolbox's
    /// `retry_map_travel`, off).
    pub retry_travel: bool,
    /// `EdenPref::HideCompassPings` (GWToolbox's
    /// `hide_compass_pings`, off).
    pub hide_pings: bool,
    /// The Cartographer's settings, from the Options rows
    /// (`EdenPref::Carto*`); the points and declined squares stay in
    /// `<profile>/cartographer.txt`.
    pub carto: eden_client::maps::cartographer::Settings,
    /// GWToolbox's elite capture locations
    /// (`EdenPref::WorldMapElite*`).
    pub elites: eden_client::maps::world_map::elites::Settings,
    /// flag preference `HdUi`: the markers' skill icons.
    pub hd_ui: bool,
    /// `EdenPref::WorldMapShowAllAreas`.
    pub show_all_areas: bool,
    /// The panel's locked-area and quest-marker settings.
    pub panel: world::PanelPrefs,
    /// `EdenWorldMapWheelZoom` (on).
    pub wheel_zoom: bool,
    /// `EdenPref::PathingMapCompass` (off).
    pub pathing_compass: eden_client::maps::compass::pathing::PathingMode,
    /// `EdenPref::PathingMapMissionMap` (GWToolbox's `draw_pmap`, off).
    pub pathing_mission_map: bool,
    /// `EdenPref::PathingMapWorldMap` (off): the current zone only.
    pub pathing_world_map: bool,
    /// `EdenPref::PathingMapGradient` / `Contours` / `DimBlocked` (off): the
    /// pathing map's look.
    pub pathing_look: pathing::PathingLook,
    /// `EdenPref::Vanquish*` (off).
    pub vanquish: vanquish::VanquishPrefs,
    /// `EdenPref::MissionMapWalk*`, as a Vanquish
    /// overlay on the mission map alone that shades and outlines only.
    pub terrain: vanquish::VanquishPrefs,
    /// The minimap's agents layer on the mission map
    /// (`MissionMapMinimap` and `MissionMapAgents`).
    pub minimap_agents: bool,
    /// …and a press on a dot targets (`MissionMapClickTarget`).
    pub click_target: bool,
    /// The minimap's range rings on the mission map
    /// (`MissionMapMinimap` and `MissionMapRanges`).
    pub mission_ranges: bool,
    /// …and its pings & drawings (`MissionMapMinimap` and `MissionMapPings`).
    pub mission_pings: bool,
    /// The special circles' colours
    /// (`EdenPref::Minimap{Hos, ChainAggro, ResAggro}Colour`).
    pub range_colours: eden_client::maps::compass::ranges::SpecialColours,
    /// The compass click keys and "Target gadgets".
    pub click_keys: eden_client::maps::compass::click_keys::Keys,
    pub target_gadgets: bool,
    /// "Show hidden NPCs" and "Reduce agent ping
    /// spam".
    pub show_hidden_npcs: bool,
    pub reduce_ping_spam: bool,
    /// The hero flag circles' colour and
    /// thickness (tenths of a px), the hero-command row's background and
    /// the map background (`0xAARRGGBB`).
    pub flag_circles: (u32, u32),
    pub flag_controls_background: u32,
    pub map_background: u32,
    /// The shadow-step marker's and lines'
    /// colours and the Recall line's max-range interpolation.
    pub step_colours: eden_client::maps::compass::shadow_step::StepColours,
    /// GWToolbox's mission map "Effects"
    /// (`MissionMapEffects`, off): the AoE circles on it.
    pub mission_effects: bool,
    /// The AoE circles on the compass (`CompassAoe`, off: GWToolbox draws them
    /// on its own minimap).
    pub compass_aoe: bool,
    /// "Draw playbooks on": the minimap (the compass), the mission map, the
    /// game world (`EdenPref::PlaybookDraw*`; the world map's is the panel's).
    pub playbook_draw: [bool; 3],
    /// The range circles on the compass
    /// (`CompassRanges`, off).
    pub compass_ranges: bool,
    /// Its symbols (`MissionMapMinimap` and
    /// `MissionMapSymbols`): the colours and "Draw all quest markers".
    pub mission_symbols: Option<(eden_client::maps::compass::symbols::SymbolColours, bool)>,
    /// The same symbols on the compass
    /// (`EdenPref::MinimapCompassSymbols`, off).
    pub compass_symbols: Option<(eden_client::maps::compass::symbols::SymbolColours, bool)>,
    /// GWToolbox's `hide_compass_quest_marker`
    /// (`EdenPref::MinimapHideQuestMarker`, off): no client quest locator.
    pub hide_quest_locator: bool,
    /// GWToolbox's `hide_compass_agents` and
    /// `hide_compass_drawings` (`EdenPref::MinimapHideCompass*`, off).
    pub hide_compass_agents: bool,
    /// `EdenPref::MinimapAgentAppearance` (off);
    /// on, layer 0's defaults (the window's
    /// defaults block, `qol::agent_appearance::defaults`).
    pub agent_appearance: Option<eden_client::qol::agent_appearance::Defaults>,
    /// `EdenPref::FactionLeaderboardWindow` (off).
    pub faction_leaderboard: bool,
    pub hide_drawings: bool,
    /// GWToolbox's `color_drawings` / `color_pings`
    /// (ARGB, `EdenPref::MinimapDrawingsColour` / `MinimapPingsColour`).
    pub line_colours: [u32; 2],
    /// GWToolbox's `color_custom_markers` (ARGB,
    /// `EdenPref::MinimapMarkerColour`): a marker's colour without alpha.
    pub marker_colour: u32,
}

/// The symbols' colours (the world-map quest tints
/// are GWToolbox's `color_quest` / `color_other_quests`) and "Draw all quest
/// markers".
fn symbol_prefs(
    prefs: &eden_client::options::OptionsPrefs,
) -> (eden_client::maps::compass::symbols::SymbolColours, bool) {
    use eden_client::options::EdenPref as P;
    let get = |p| prefs.get(PrefId::Eden(p));
    (
        eden_client::maps::compass::symbols::SymbolColours {
            quest: get(P::WorldMapQuestActiveColour),
            other: get(P::WorldMapQuestOtherColour),
            north: get(P::MinimapNorthColour),
            modifier: get(P::MinimapSymbolModifier),
        },
        get(P::MinimapAllQuests) != 0,
    )
}

/// "Show walkable terrain" as the Vanquish overlay
/// on the mission map alone: GWToolbox's terrain overlay, the shade outside
/// the walkable ground and its border; no fog, frontier, ring or foes
/// (transparent).
fn terrain_prefs(prefs: &eden_client::options::OptionsPrefs) -> vanquish::VanquishPrefs {
    use eden_client::options::EdenPref as P;
    let get = |p| prefs.get(PrefId::Eden(p));
    vanquish::VanquishPrefs {
        on: get(P::MissionMapWalkable) != 0,
        mission_map: true,
        compass: false,
        world_map: false,
        colours: eden_client::maps::vanquish_overlay::draw::VanquishColours {
            inaccessible: get(P::MissionMapWalkShade),
            fog: 0,
            border: get(P::MissionMapWalkBorder),
            frontier: 0,
            compass: 0,
            alive: 0,
            stale: 0,
            outline: 0,
            marker_size: 0.0,
        },
    }
}

impl MapPrefs {
    /// The prefs out of the model.
    #[expect(clippy::too_many_lines, reason = "one field per map pref")]
    pub fn of(prefs: &eden_client::options::OptionsPrefs) -> Self {
        Self {
            mission_open: false,
            inset: prefs.flag(eden_client::options::flag::MISSION_MAP_INSET),
            flag_layout: eden_client::maps::compass::flags::FlagLayout::from_pref(prefs.get(
                PrefId::Eden(eden_client::options::EdenPref::CompassFlagLayout),
            )),
            hero_numbers: prefs.get(PrefId::Eden(
                eden_client::options::EdenPref::HeroFlagNumbers,
            )) != 0,
            pinning: prefs.flag(eden_client::options::flag::DIALOG_PINNING),
            quest_path: prefs.quest_path(),
            skill_rings: prefs.skill_rings(),
            danger_rings: prefs.danger_rings(),
            navmesh_overlay: prefs.navmesh_overlay(),
            world_renderer_off: prefs.get(PrefId::Eden(
                eden_client::options::EdenPref::WorldRendererModule,
            )) == 0,
            loot_beacons: prefs.loot_beacons(),
            retry_travel: prefs.get(PrefId::Eden(eden_client::options::EdenPref::RetryMapTravel))
                != 0,
            hide_pings: prefs.get(PrefId::Eden(
                eden_client::options::EdenPref::HideCompassPings,
            )) != 0,
            carto: eden_client::maps::cartographer::Settings::from_prefs(|p| {
                prefs.get(PrefId::Eden(p))
            }),
            elites: eden_client::maps::world_map::elites::Settings::from_prefs(|p| {
                prefs.get(PrefId::Eden(p))
            }),
            hd_ui: prefs.flag(eden_client::options::flag::HD_UI),
            show_all_areas: prefs.get(PrefId::Eden(
                eden_client::options::EdenPref::WorldMapShowAllAreas,
            )) != 0,
            panel: {
                use eden_client::options::EdenPref as P;
                let get = |p| prefs.get(PrefId::Eden(p));
                world::PanelPrefs {
                    highlight_locked: get(P::WorldMapHighlightLocked) != 0,
                    locked_colour: get(P::WorldMapLockedColour),
                    quest_path: get(P::QuestPathWorldMap) != 0,
                    all_quests: get(P::WorldMapAllQuests) != 0,
                    quest_colours: get(P::WorldMapQuestColours) != 0,
                    playbooks: get(P::PlaybookDrawWorldMap) != 0,
                    toolbox_lines: get(P::WorldMapToolboxLines) != 0,
                    other_colour: get(P::WorldMapQuestOtherColour),
                    active_colour: get(P::WorldMapQuestActiveColour),
                }
            },
            wheel_zoom: prefs.get(PrefId::Eden(
                eden_client::options::EdenPref::WorldMapWheelZoom,
            )) != 0,
            pathing_compass: eden_client::maps::compass::pathing::PathingMode::from_pref(
                prefs.get(PrefId::Eden(
                    eden_client::options::EdenPref::PathingMapCompass,
                )),
            ),
            pathing_mission_map: prefs.get(PrefId::Eden(
                eden_client::options::EdenPref::PathingMapMissionMap,
            )) != 0,
            pathing_world_map: prefs.get(PrefId::Eden(
                eden_client::options::EdenPref::PathingMapWorldMap,
            )) != 0,
            pathing_look: {
                use eden_client::options::EdenPref as P;
                let on = |p| prefs.get(PrefId::Eden(p)) != 0;
                let get = |p| prefs.get(PrefId::Eden(p));
                pathing::PathingLook {
                    gradient: on(P::PathingMapGradient),
                    contours: on(P::PathingMapGradient) && on(P::PathingMapContours),
                    dim_blocked: on(P::PathingMapDimBlocked),
                    colours: [
                        get(P::PathingMapFillColour),
                        get(P::PathingMapShadowColour),
                        get(P::PathingMapOutlineColour),
                    ],
                    contour_step: get(P::PathingMapContourStep),
                }
            },
            vanquish: {
                use eden_client::options::EdenPref as P;
                let get = |p| prefs.get(PrefId::Eden(p));
                vanquish::VanquishPrefs {
                    on: get(P::VanquishOverlay) != 0,
                    mission_map: get(P::VanquishMissionMap) != 0,
                    compass: get(P::VanquishCompass) != 0,
                    world_map: get(P::VanquishWorldMap) != 0,
                    colours: eden_client::maps::vanquish_overlay::draw::VanquishColours {
                        inaccessible: get(P::VanquishColourInaccessible),
                        fog: get(P::VanquishColourFog),
                        border: get(P::VanquishColourBorder),
                        frontier: get(P::VanquishColourFrontier),
                        compass: get(P::VanquishColourCompass),
                        alive: get(P::VanquishColourAlive),
                        stale: get(P::VanquishColourStale),
                        outline: get(P::VanquishColourOutline),
                        #[allow(clippy::cast_precision_loss, reason = "3..=20")]
                        marker_size: get(P::VanquishMarkerSize) as f32,
                    },
                }
            },
            terrain: terrain_prefs(prefs),
            minimap_agents: {
                use eden_client::options::EdenPref as P;
                prefs.get(PrefId::Eden(P::MissionMapMinimap)) != 0
                    && prefs.get(PrefId::Eden(P::MissionMapAgents)) != 0
            },
            click_target: prefs.get(PrefId::Eden(
                eden_client::options::EdenPref::MissionMapClickTarget,
            )) != 0,
            mission_ranges: {
                use eden_client::options::EdenPref as P;
                prefs.get(PrefId::Eden(P::MissionMapMinimap)) != 0
                    && prefs.get(PrefId::Eden(P::MissionMapRanges)) != 0
            },
            mission_pings: {
                use eden_client::options::EdenPref as P;
                prefs.get(PrefId::Eden(P::MissionMapMinimap)) != 0
                    && prefs.get(PrefId::Eden(P::MissionMapPings)) != 0
            },
            mission_effects: prefs.get(PrefId::Eden(
                eden_client::options::EdenPref::MissionMapEffects,
            )) != 0,
            compass_aoe: prefs.get(PrefId::Eden(eden_client::options::EdenPref::CompassAoe)) != 0,
            playbook_draw: [
                eden_client::options::EdenPref::PlaybookDrawMinimap,
                eden_client::options::EdenPref::PlaybookDrawMissionMap,
                eden_client::options::EdenPref::PlaybookDrawWorld,
            ]
            .map(|p| prefs.get(PrefId::Eden(p)) != 0),
            compass_ranges: prefs.get(PrefId::Eden(eden_client::options::EdenPref::CompassRanges))
                != 0,
            mission_symbols: {
                use eden_client::options::EdenPref as P;
                let get = |p| prefs.get(PrefId::Eden(p));
                (get(P::MissionMapMinimap) != 0 && get(P::MissionMapSymbols) != 0)
                    .then(|| symbol_prefs(prefs))
            },
            compass_symbols: (prefs.get(PrefId::Eden(
                eden_client::options::EdenPref::MinimapCompassSymbols,
            )) != 0)
                .then(|| symbol_prefs(prefs)),
            hide_quest_locator: prefs.get(PrefId::Eden(
                eden_client::options::EdenPref::MinimapHideQuestMarker,
            )) != 0,
            hide_compass_agents: prefs.get(PrefId::Eden(
                eden_client::options::EdenPref::MinimapHideCompassAgents,
            )) != 0,
            agent_appearance: (prefs.get(PrefId::Eden(
                eden_client::options::EdenPref::MinimapAgentAppearance,
            )) != 0)
                .then(|| eden_client::qol::agent_appearance::defaults::from_prefs(prefs)),
            faction_leaderboard: prefs.get(PrefId::Eden(
                eden_client::options::EdenPref::FactionLeaderboardWindow,
            )) != 0,
            hide_drawings: prefs.get(PrefId::Eden(
                eden_client::options::EdenPref::MinimapHideCompassDrawings,
            )) != 0,
            line_colours: [
                prefs.get(PrefId::Eden(
                    eden_client::options::EdenPref::MinimapDrawingsColour,
                )),
                prefs.get(PrefId::Eden(
                    eden_client::options::EdenPref::MinimapPingsColour,
                )),
            ],
            marker_colour: prefs.get(PrefId::Eden(
                eden_client::options::EdenPref::MinimapMarkerColour,
            )),
            range_colours: {
                use eden_client::options::EdenPref as P;
                let get = |p| prefs.get(PrefId::Eden(p));
                eden_client::maps::compass::ranges::SpecialColours {
                    hos: get(P::MinimapHosColour),
                    chain: get(P::MinimapChainAggroColour),
                    res: get(P::MinimapResAggroColour),
                    shadow: get(P::MinimapShadowStepColour),
                }
            },
            click_keys: {
                use eden_client::options::EdenPref as P;
                eden_client::maps::compass::click_keys::Keys {
                    draw: prefs.get(PrefId::Eden(P::MinimapDrawKey)),
                    target: prefs.get(PrefId::Eden(P::MinimapTargetKey)),
                    move_to: prefs.get(PrefId::Eden(P::MinimapMoveToKey)),
                }
            },
            target_gadgets: prefs.get(PrefId::Eden(
                eden_client::options::EdenPref::MinimapTargetGadgets,
            )) != 0,
            show_hidden_npcs: prefs.get(PrefId::Eden(
                eden_client::options::EdenPref::MinimapShowHiddenNpcs,
            )) != 0,
            reduce_ping_spam: prefs.get(PrefId::Eden(
                eden_client::options::EdenPref::MinimapReducePingSpam,
            )) != 0,
            flag_circles: (
                prefs.get(PrefId::Eden(
                    eden_client::options::EdenPref::MinimapHeroFlagColour,
                )),
                prefs.get(PrefId::Eden(
                    eden_client::options::EdenPref::MinimapHeroFlagThickness,
                )),
            ),
            flag_controls_background: prefs.get(PrefId::Eden(
                eden_client::options::EdenPref::MinimapHeroControlsBackground,
            )),
            map_background: prefs.get(PrefId::Eden(
                eden_client::options::EdenPref::MinimapBackgroundColour,
            )),
            // `PingsLinesRenderer`'s settings.
            step_colours: {
                use eden_client::options::EdenPref as P;
                let get = |p| prefs.get(PrefId::Eden(p));
                eden_client::maps::compass::shadow_step::StepColours {
                    mark: get(P::MinimapShadowStepMarkColour),
                    line: get(P::MinimapShadowStepLineColour),
                    line_max: get(P::MinimapShadowStepLineMaxColour),
                    begin: get(P::MinimapMaxRangeBegin),
                    end: get(P::MinimapMaxRangeEnd),
                }
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The mission map rows reach the maps' prefs:
    /// "Show walkable terrain" is a Vanquish overlay on the mission map alone
    /// with GWToolbox's shade and border and nothing else drawn; the agents
    /// layer needs "Show minimap on mission map"; "Click to target" is on by
    /// default. Fails when the terrain's fog is left at the Vanquish default,
    /// or the agents layer shows without the minimap switch.
    #[test]
    fn the_mission_map_rows_reach_the_maps() {
        use eden_client::options::{EdenPref as P, OptionsPrefs};
        let mut prefs = OptionsPrefs::new();
        let m = MapPrefs::of(&prefs);
        assert!(!m.terrain.on && !m.minimap_agents && m.click_target);
        assert!(prefs.set(PrefId::Eden(P::MissionMapWalkable), 1));
        assert!(prefs.set(PrefId::Eden(P::MissionMapMinimap), 1));
        let m = MapPrefs::of(&prefs);
        assert!(m.terrain.on && m.terrain.mission_map);
        assert!(!m.terrain.compass && !m.terrain.world_map);
        let c = m.terrain.colours;
        assert_eq!(c.inaccessible, 0x505A_5A5A, "IM_COL32(90, 90, 90, 80)");
        assert_eq!(c.border, 0x64DC_DCDC, "IM_COL32(220, 220, 220, 100)");
        assert_eq!(
            [c.fog, c.frontier, c.compass, c.alive, c.stale, c.outline],
            [0; 6]
        );
        assert!(m.minimap_agents, "Agents defaults on");
        assert!(prefs.set(PrefId::Eden(P::MissionMapAgents), 0));
        assert!(!MapPrefs::of(&prefs).minimap_agents);
    }
}
