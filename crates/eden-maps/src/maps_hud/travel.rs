//! Travel and districts: the map travels (nearest outpost, the quest menu
//! and log), what the travel windows read about here, the guild hall, the
//! travel retry and the district counts and prefs.

use eden_client::maps::world_map::PlayerSample;
use eden_client::maps::world_map::tables::MapTables;
use eden_client::qol::travel::Refusal;

use super::{MapsHud, district, map_tables, world};

impl MapsHud {
    /// GWToolbox's `TravelWindow::TravelNearest(map_to)`: the
    /// nearest unlocked outpost (`eden_client::maps::world_map::nearest`), sent as
    /// the world map's own travel (`TravelRequest::Mission`, `CtoS 177`).
    /// `outpost_only`: the quest log's double click travels only from an
    /// outpost (`QuestModule.cpp:72`). Nothing when no outpost is found or it
    /// is the current map. `true` when a travel was queued.
    fn travel_nearest_in(&mut self, tables: &MapTables, map_to: u32, outpost_only: bool) -> bool {
        use eden_client::maps::world_map::nearest::{Adjacency, Outposts};
        let Some(here) = self.instance else {
            return false;
        };
        if outpost_only && !here.is_outpost() {
            return false;
        }
        let world = &self.world;
        let unlocked = |m: u32| world.is_unlocked(m);
        let outposts = Outposts {
            tables,
            unlocked: &unlocked,
            adjacency: Adjacency::builtin(),
        };
        let Some(outpost) = outposts.nearest(map_to) else {
            tracing::info!(map_to, "quest travel: no unlocked outpost near the map");
            self.travel_refusals.push((Refusal::NoOutpost, map_to));
            return false;
        };
        if outpost == here.mission {
            tracing::info!(outpost, "quest travel: already in the outpost");
            self.travel_refusals.push((Refusal::AlreadyThere, map_to));
            return false;
        }
        let (territory, language) =
            world::info::preferred_district(tables, outpost, self.world.preferred);
        tracing::info!(map_to, outpost, "quest travel: CtoS 177 queued");
        self.world
            .travel
            .push(eden_client::maps::world_map::TravelRequest::Mission {
                mission: outpost,
                territory: world::info::territory_word(territory),
                language,
                district: 0,
            });
        true
    }

    /// The quest travels refused since the last call, for their chat lines
    /// (`crate::world_ui::WorldUi::travels_refused`).
    pub fn take_travel_refusals(&mut self) -> Vec<(Refusal, u32)> {
        std::mem::take(&mut self.travel_refusals)
    }

    /// The "Travel to nearest outpost" picks (from anywhere, as GWToolbox's
    /// menu calls `TravelNearest`).
    pub(super) fn quest_menu_travels(&mut self, tables: &MapTables) {
        for map_to in std::mem::take(&mut self.world.quest_travels) {
            self.travel_nearest_in(tables, map_to, false);
        }
    }

    /// The quest log's double-clicked quests' `mapTo`
    /// (`crate::world_ui::WorldUi::take_quest_travels`): the nearest
    /// outpost's travel, only from an outpost and with the option on.
    pub fn quest_log_travels(&mut self, maps: Vec<u32>) {
        self.quest_log_travels_in(map_tables(), maps);
    }

    /// [`Self::quest_log_travels`] on `tables`.
    pub(super) fn quest_log_travels_in(&mut self, tables: &MapTables, maps: Vec<u32>) {
        if !self.prefs.quest_path.double_click_travel {
            return;
        }
        for map_to in maps {
            self.travel_nearest_in(tables, map_to, true);
        }
    }

    /// Where the player is, for the Travel window's rules
    /// (`eden_client::qol::travel::Here`): the instance and the current
    /// territory and language (`409`'s session inputs; Eden's district
    /// without them).
    /// The instance id (the district number, the
    /// instance's `MapMessage::InstanceInfo`), once known.
    pub fn district_number(&self) -> Option<u32> {
        self.district.instance().map(|(i, _)| i.district)
    }

    /// The session map's rect (the map rect query), once drawn.
    pub fn map_bounds(&self) -> Option<[f32; 4]> {
        self.quest_route.map_rect(self.shown_mission()?)
    }

    pub fn travel_here(&self) -> Option<eden_client::qol::travel::Here> {
        let here = self.instance?;
        let district = self
            .world
            .preferred
            .map_or(eden_client::maps::world_map::district::EDEN_DISTRICT, |p| {
                (p.current, p.mission_language)
            });
        Some(eden_client::qol::travel::Here {
            mission: here.mission,
            outpost: here.is_outpost(),
            district,
        })
    }

    /// The map label's inputs (the mission label): the
    /// mission, an outpost (the instance type is 0), its displayed type
    /// (`world_map::icons::displayed_type`).
    pub fn label_here(&self) -> Option<(u32, bool, u32)> {
        let here = self.instance?;
        let m = here.mission;
        let md = map_tables()
            .zones
            .get(usize::try_from(m).ok()?)
            .copied()
            .unwrap_or_default();
        let shown = eden_client::maps::world_map::icons::displayed_type(m, &md, self.world.bits());
        Some((m, here.is_outpost(), shown))
    }

    /// Whether the server refused a party search since the last call.
    pub fn take_search_refused(&mut self) -> bool {
        std::mem::take(&mut self.search_refused)
    }

    /// Where the player is for the Party Search window's rows
    /// (GWCA's `GetRegion`, `GetLanguage`, `GetDistrict`); the party cap is the
    /// world UI's.
    pub fn party_search_here(&self) -> Option<eden_client::qol::party_search::Here> {
        let (info, region) = self.district.instance()?;
        Some(eden_client::qol::party_search::Here {
            region,
            language: u8::try_from(info.language).unwrap_or(u8::MAX),
            district: u16::try_from(info.district).unwrap_or(u16::MAX),
            max_party_size: 0,
        })
    }

    /// The completed-mission prompt's inputs for the current map: its id, its
    /// four mission bits and its vanquish bit (`StoC 148` / `250`).
    pub fn mission_bits_here(
        &self,
    ) -> Option<(u32, eden_client::timers::enter_prompt::Bits, bool)> {
        use eden_client::maps::world_map::icons::bit;
        let m = self.instance?.mission;
        let b = self.world.bits();
        let bits = eden_client::timers::enter_prompt::Bits {
            completed: bit(&b.primary, m),
            bonus: bit(&b.secondary, m),
            completed_hm: bit(&b.hard_primary, m),
            bonus_hm: bit(&b.hard_secondary, m),
        };
        Some((m, bits, bit(&b.vanquish, m)))
    }

    /// What hard mode has to be done on the current map, for its icon among
    /// the effects.
    pub fn hard_mode_task(&self) -> eden_client::effects::HardModeTask {
        self.instance
            .and_then(|here| Some((here.mission, map_tables().zone(here.mission)?)))
            .map_or_default(|(m, md)| {
                eden_client::effects::HardModeTask::of(m, md, self.world.bits())
            })
    }

    /// `GetIsMapUnlocked(m)` for the Travel window.
    pub fn travel_unlocked(&self, mission: u32) -> bool {
        self.world.is_unlocked(mission)
    }

    /// The player through the client's transform (the world-map position,
    /// `eden_client::maps::transform::game_to_world_map`) on the zone's rect.
    pub(super) fn player_world_pos(&self, player: &PlayerSample) -> Option<[f32; 2]> {
        let here = self.instance?;
        let md = map_tables().zone(here.mission)?;
        eden_client::qol::travel::player_on_world_map(
            md,
            self.mission_map(),
            player.map_rect,
            player.agent?.pos,
        )
    }

    /// `/tp gh` (`TravelWindow.cpp` 418–425): in the
    /// player's guild hall `LeaveGH` (the map's Leave Guild Hall, `CtoS
    /// 178`), else `TravelGH` (the map's guild-hall travel, `CtoS 176`).
    /// "In it" is the client's own-guild-hall test (instance type 4 and
    /// not a guest of the hall:
    /// `eden_link::guild::GuildTable::in_my_guild_hall`, the guest bit from
    /// the player's `289` record). GWToolbox's `IsInGH` compares GWCA's
    /// `GetPlayerGuild()` with `GetCurrentGH()` (the first guild of the
    /// array in a guild hall); the client's own test is taken.
    pub fn tp_guild_hall(&mut self) {
        use eden_client::maps::world_map::TravelRequest;
        let in_hall = self.instance.is_some_and(|i| {
            map_tables()
                .zone(i.mission)
                .is_some_and(|z| z.kind == eden_client::qol::travel::KIND_GUILD_HALL)
                && !self.world.guild.guest
        });
        tracing::info!(in_hall, "/tp gh");
        self.world.travel.push(if in_hall {
            TravelRequest::LeaveGuildHall
        } else {
            TravelRequest::GuildHall
        });
    }

    /// `kTravel` — the travels this frame sent, the last
    /// kept for the district-full retry (`TravelWindow.cpp` 248–253).
    pub fn note_travels(&mut self, sent: &[eden_client::inventory::ItemOrder]) {
        use eden_client::game_order::GameOrder;
        use eden_client::inventory::ItemOrder;
        if let Some(t) = sent
            .iter()
            .rev()
            .find(|c| matches!(c, ItemOrder::Game(GameOrder::TravelMission { .. })))
        {
            self.travel_retry.sent(*t);
        }
    }

    /// `/tp stop` (`TravelWindow.cpp` 413–416).
    pub fn stop_travel_retry(&mut self) {
        self.travel_retry.stop();
    }

    /// The account's district counts (`AtoC 26`, `FlowUpdate::DistrictCounts`).
    pub fn district_counts(
        &mut self,
        reports: Vec<eden_client::maps::world_map::district::counts::CountReport>,
    ) {
        self.district.report(reports);
    }

    /// The current territory and the home territory,
    /// for the district lists.
    pub fn set_territories(&mut self, current: i32, home: i32) {
        self.district.set_territories(current, home);
    }

    /// The account blob's pref values 4 and 3 (`[territory, language]`, 0 when
    /// absent), for the preferred district type.
    pub fn set_district_prefs(&mut self, prefs: [u32; 2]) {
        self.district.set_prefs(prefs);
    }

    /// The district lists' `CtoA 11` queries since the last call.
    pub fn take_count_queries(&mut self) -> Vec<district::CountQuery> {
        self.district.take_queries()
    }
}
