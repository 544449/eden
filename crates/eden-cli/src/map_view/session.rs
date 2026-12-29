//! What the session gives the view and takes from it: the map, the chat, the party, the maps.

use eden_client::skillbar::view::MissionFacts;
use eden_ui::game::screens::loading::LoadingSpec;

use super::MapView;
use super::draw::prop_paint;

/// Whether this frame is `EDEN_OPEN_WORLD_MAP`'s (a frame
/// count; unset or unparsable: never). Counted per call, once a frame.
pub(super) fn env_world_map_due() -> bool {
    use std::sync::atomic::{AtomicU32, Ordering};
    static FRAMES: AtomicU32 = AtomicU32::new(0);
    let Some(at) = env_world_map_at() else {
        return false;
    };
    FRAMES.fetch_add(1, Ordering::Relaxed).saturating_add(1) == at
}

/// `EDEN_OPEN_WORLD_MAP`'s frame count, if set.
pub(super) fn env_world_map_at() -> Option<u32> {
    static AT: std::sync::OnceLock<Option<u32>> = std::sync::OnceLock::new();
    *AT.get_or_init(|| {
        std::env::var("EDEN_OPEN_WORLD_MAP")
            .ok()?
            .trim()
            .parse()
            .ok()
    })
}

impl MapView {
    /// The session's world, for its map changes' agents.
    pub(crate) fn set_session_world(&mut self, world: crate::ui_flow::session_world::SessionWorld) {
        self.session_world = Some(world);
        // The shell opens the viewer on the session's map.
        self.session_file = self.content.as_ref().map(|c| c.file_id);
    }

    /// The drawn map is not the session's ([`Self::session_file`]).
    pub(super) fn foreign_map(&self) -> bool {
        self.session_file
            .is_some_and(|f| self.content.as_ref().map(|c| c.file_id) != Some(f))
    }

    /// The session moved to another instance's map (`StoC 421`): the viewer
    /// stays and loads `entry` in place, under `spec`'s loading screen (the
    /// join's), replacing any load running (`load`).
    pub(crate) fn load_session_map(
        &mut self,
        entry: eden_client::session::flow::MapEntry,
        spec: Option<LoadingSpec>,
    ) {
        // First, so the `set_detached` below asks for no
        // return of its own.
        self.returning = true;
        self.return_asked = false;
        self.session_file = Some(entry.map_file_id);
        self.session_pending = Some((entry, spec));
        // A server map change brings a detached view back
        // to the character (the new map's agent view starts attached).
        self.set_detached(false);
        // A new instance asks again, and an open box goes.
        self.explore_warned = false;
        self.world_ui(|ui, tree, _| ui.explore_confirm_close(tree));
    }

    /// The world's game content, with its tree and resources; `None` without
    /// a layer.
    pub(crate) fn world_ui<R>(
        &mut self,
        f: impl FnOnce(
            &mut crate::world_ui::WorldUi,
            &mut eden_ui::game::Tree,
            &mut eden_ui::game::Resources,
        ) -> R,
    ) -> Option<R> {
        self.overlay.as_mut()?.with_content(f)
    }

    /// The game link's chat since the last frame, into the world's chat
    /// window (`crate::chat_feed`); also shows rows whose strings landed.
    pub(crate) fn world_chat(&mut self, messages: Vec<crate::chat_feed::ChatFeedItem>) {
        if let Some(overlay) = self.overlay.as_mut() {
            overlay.with_content_strings(
                |ui: &mut crate::world_ui::WorldUi, tree, res, service| {
                    ui.pump_chat(messages, tree, res, service);
                },
            );
        }
    }

    /// The game link's party feed since the last frame, into the world's
    /// party window (`crate::party_feed`).
    pub(crate) fn world_party(
        &mut self,
        items: Vec<crate::party_feed::PartyFeedItem>,
        party_size: Option<u32>,
    ) {
        // Another instance (`405`): the old one's `270`s name the old map's
        // props. The explorer view's return is no new instance.
        if items
            .iter()
            .any(|i| matches!(i, crate::party_feed::PartyFeedItem::ServerTime { .. }))
        {
            self.clock.props.clear_server_animations();
        }
        self.maps_hud.pump_party(&items);
        self.world_ui(|ui, tree, _| ui.pump_party(items, party_size, tree));
    }

    /// The player's prebuilt flag: the played character is a `PvP` one
    /// (the world map's port list and tag pass; the equipment templates).
    pub(crate) fn set_prebuilt(&mut self, prebuilt: bool) {
        self.maps_hud.set_prebuilt(prebuilt);
        self.world_ui(|ui, _, _| ui.set_prebuilt(prebuilt));
    }

    /// The session's map, for the compass terrain (`crate::maps_hud`).
    pub(crate) fn set_map_mission(&mut self, mission: Option<u32>, redirect_map: Option<u32>) {
        self.maps_hud.set_mission(mission, redirect_map);
        let mission = self.maps_hud.session_mission();
        // The mission, for the wading footsteps' exception.
        crate::agent_view::api::set_mission(self.content.as_ref(), mission);
        // The instance type, for the Skills window's outpost-only edits.
        let instance = mission.map(|_| self.maps_hud.mission_map());
        // The quest log's mission heading names the map (`0x463`).
        self.world_ui(|ui, _, _| {
            ui.set_mission(mission);
            ui.set_mission_map(instance);
            ui.set_skill_place(MissionFacts::of(
                eden_base::game_tables::map_tables(),
                mission,
            ));
            // `InstanceLoadInfo`.
            ui.door_monitor_map(instance);
        });
    }

    /// The game link's map messages since the last frame, into the map
    /// surfaces (`crate::maps_hud`: the exploration bits).
    pub(crate) fn world_maps(&mut self, messages: Vec<eden_link::game::MapMessage>) {
        // The Door Monitor's buttons, replayed on the props.
        for (tag, kind) in self
            .world_ui(|ui, _, _| ui.take_door_animations())
            .unwrap_or_default()
        {
            self.clock.props.server_animation(
                tag,
                kind,
                eden_client::qol::door_monitor::BUTTON_STAGE,
            );
        }
        // `409`'s observer byte (the observer flag) and seventh field
        // (the shared-elites bit), for the world UI.
        for m in &messages {
            if let eden_link::game::MapMessage::InstanceInfo {
                mission,
                observer,
                tail,
                ..
            } = *m
            {
                self.world_ui(|ui, _, _| {
                    ui.set_instance_observer(u32::from(mission), observer);
                    ui.set_mission_tail(tail);
                });
            }
            // `270`: a prop's sequence, to the map's props; `maps_hud` still
            // sees it.
            if let eden_link::game::MapMessage::PropAnimation { tag, a, b } = *m {
                self.clock.props.server_animation(tag, a, b);
                // The Objective Timer's doors.
                self.world_ui(|ui, _, _| {
                    ui.timers_door(tag, a, b);
                    ui.door_monitor_animation(tag, a, b);
                });
            }
            // `271` / `272`, a prop's colour or team, to the
            // map's props.
            let session_world = self.session_world.as_ref();
            if let Some(paint) = prop_paint(m, &|team| session_world?.team_party(team)) {
                self.paint_prop(paint);
            }
            // `251` (`kVanquishComplete`), the Pcons window's
            // vanquish completion.
            if let eden_link::game::MapMessage::VanquishMission { a, b, .. } = *m {
                self.world_ui(|ui, _, _| {
                    // The reward screen.
                    ui.reward_screen_vanquish(a, b);
                    ui.pcons_completion(eden_client::pcons::Completion::Vanquish);
                    // GWToolbox's auto `/age` (off by default).
                    ui.timers_vanquished();
                });
            }
            // `242`, the player's own team token.
            if let eden_link::game::MapMessage::OwnTeamToken { token } = *m {
                self.world_ui(|ui, _, _| ui.set_own_team_token(token));
            }
            // `52 AssistRequest` (the party table's player assist: the player's
            // called target), for `/target priority`.
            if let eden_link::game::MapMessage::AssistRequest { player, agent } = *m {
                self.world_ui(|ui, _, _| ui.qol_assist(u32::from(player), agent));
            }
        }
        self.maps_hud.pump(messages);
    }

    /// The account's district counts (`AtoC 26`), the current territory,
    /// the home territory and the account's district prefs 4/3, into the
    /// district lists (`crate::maps_hud::district`).
    pub(crate) fn world_districts(
        &mut self,
        reports: Vec<eden_client::maps::world_map::district::counts::CountReport>,
        current: i32,
        home: i32,
        prefs: [u32; 2],
    ) {
        self.maps_hud.set_territories(current, home);
        // The tame-content test reads the home territory: the agents'
        // effects take their tame models there.
        crate::agent_view::api::set_home_territory(self.content.as_ref(), home);
        self.maps_hud.set_district_prefs(prefs);
        if !reports.is_empty() {
            self.maps_hud.district_counts(reports);
        }
    }

    /// The district lists' `CtoA 11` queries since the last call.
    pub(crate) fn take_count_queries(&mut self) -> Vec<crate::maps_hud::district::CountQuery> {
        self.maps_hud.take_count_queries()
    }

    /// The session's instance is an outpost (instance type 0):
    /// the name tags' guild templates read it (`SessionWorld::set_outpost`).
    pub(crate) fn instance_outpost(&self) -> bool {
        self.maps_hud.instance_map() == Some(eden_client::agent_text::filter::MissionMap::Outpost)
    }

    /// The guild table's reads for the world map (its guild-hall tag and
    /// travel).
    pub(crate) fn world_guild(&mut self, guild: crate::ui_flow::session_world::GuildView) {
        self.maps_hud.set_guild(guild);
    }

    /// The session's guild table into the world UI's guild window.
    pub(crate) fn world_guild_table(
        &mut self,
        world: &crate::ui_flow::session_world::SessionWorld,
    ) {
        self.world_ui(|ui, _, _| ui.pump_guild(world));
    }

    /// The session's cinematic messages into the world UI, with the
    /// gameplay camera the script captures (the saved one while a cinematic
    /// holds the view).
    pub(crate) fn world_cinematic(&mut self, messages: Vec<eden_link::game::CinematicMessage>) {
        if messages.is_empty() {
            return;
        }
        let gameplay = self.gameplay_camera();
        self.world_ui(|ui, tree, _| ui.pump_cinematic(tree, messages, gameplay));
    }

    /// The inventory feed's hero and quest messages, read by the map
    /// surfaces before the world UI takes them (the mission map's flags and
    /// quest point).
    pub(crate) fn world_map_items(&mut self, messages: &[eden_link::game::ItemMessage]) {
        self.maps_hud.pump_items(messages);
    }

    /// The bound action `0x8c` (`OpenWorldMap`): the world map opens or
    /// closes (`crate::maps_hud::world`).
    pub(crate) fn toggle_world_map(&mut self) {
        self.with_maps(crate::maps_hud::MapsHud::toggle_world_map);
    }

    /// The bound action `0xb6` (`OpenMissionMap`, U): the mission map window
    /// opens or closes (`crate::maps_hud::mission`).
    pub(crate) fn toggle_mission_map(&mut self) {
        let action = crate::maps_hud::mission::OPEN_MISSION_MAP.0;
        if self.world_ui(|ui, tree, _| ui.menu_closes(tree, action)) == Some(true) {
            return;
        }
        self.with_maps(crate::maps_hud::MapsHud::toggle_mission_map);
    }

    /// Runs one of the maps' toggles with this frame's view and map rect.
    fn with_maps(
        &mut self,
        toggle: fn(
            &mut crate::maps_hud::MapsHud,
            &mut eden_ui::game::Tree,
            Option<&crate::world_ui::TagView>,
            Option<[f32; 4]>,
        ),
    ) {
        let view = crate::agent_view::selection::tag_view(self.content.as_ref());
        let map_rect = crate::agent_view::api::map_rect(self.content.as_ref());
        self.maps_hud.foreign_map = self.foreign_map();
        let maps = &mut self.maps_hud;
        if let Some(overlay) = self.overlay.as_mut() {
            overlay.with_content(|_: &mut crate::world_ui::WorldUi, tree, _| {
                toggle(maps, tree, view.as_ref(), map_rect);
            });
        }
    }

    /// The game link's skill messages since the last frame, into the world's
    /// skillbar (`crate::skill_feed`).
    pub(crate) fn world_skills(&mut self, messages: Vec<eden_link::game::SkillMessage>) {
        self.world_ui(|ui, tree, _| ui.pump_skills(messages, tree));
    }

    /// The game link's buff messages since the last frame, into the world's
    /// effect monitor (`crate::effect_feed`).
    pub(crate) fn world_buffs(&mut self, messages: &[eden_link::game::BuffMessage]) {
        self.world_ui(|ui, tree, _| ui.pump_buffs(messages, tree));
    }

    /// The bound action `0x87` (a key-down on a frame): the logout dialog
    /// over the world, with Character Select (UI state 8).
    pub(crate) fn open_logout_dialog(&mut self) {
        self.world_ui(|ui, tree, res| ui.open_logout(tree, res, true));
    }

    /// A key the walk held (Alt and Control arrive here as keys): the name
    /// filters' holds (`WorldUi::name_key`), unless a game control has the
    /// keyboard (assumed: the focused edit takes it first). Never takes the key.
    /// While egui has the keyboard (no player to walk) the modifiers send no key
    /// events, so no hold reaches the tags. A press the free camera owns
    /// (`agent_view::input::free_camera_owns`: Ctrl) holds nothing; a release always
    /// lets go.
    pub(super) fn name_key(&mut self, event: &eden_platform::GameKeyboard) {
        if let &eden_platform::GameKeyboard::Key {
            ui_key,
            pressed,
            repeat: false,
            ..
        } = event
            && !self.game_holds_keyboard()
            && !crate::agent_view::input::free_camera_owns(self.content.as_ref(), ui_key, pressed)
        {
            self.world_ui(|ui, _, _| ui.name_key(ui_key, pressed));
        }
    }
}
