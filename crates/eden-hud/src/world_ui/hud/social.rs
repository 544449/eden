//! The guild, the friends and the whispers.

use eden_ui::game::Tree;

use super::super::WorldUi;
use super::{friends, guild, observer, score_chart};

impl WorldUi {
    /// The session's guild table into the guild window (`guild`), with the
    /// controlled agent for its own-row test.
    pub fn pump_guild(&mut self, world: &eden_session::session_world::SessionWorld) {
        let controlled = self.party_host.controlled();
        self.hud.guild.pump(world, controlled);
        // The chat's guild tabs; open until the first guild message.
        let guildless = world.with_guild(|g| g.generation() != 0 && !g.has_guild());
        self.chat.set_guildless(guildless.unwrap_or(false));
        // The Observer Parties' guild columns.
        self.qol_observer_guilds(world);
        // The Tournament window's title, the NPC's name.
        self.hud
            .auto_tourn
            .name_npc(|agent| world.coded_name(agent));
        // The Feat board's title, likewise.
        self.hud
            .feat_board
            .name_npc(|agent| world.coded_name(agent));
        // The instance's map type for the own-guild-hall test, read
        // again only when the map changed.
        let map = self.alcohol.mission();
        if self.hud.guild.mission_map() != Some(map) {
            let kind = map
                .and_then(|m| u16::try_from(m).ok())
                .and_then(|m| eden_base::game_tables::exe_tables().0.kind_flags(m))
                .map(|(kind, _)| kind);
            // Its world, for the guild-hall travel test.
            let world = map
                .and_then(|m| u16::try_from(m).ok())
                .and_then(|m| eden_base::game_tables::exe_tables().0.continent(m));
            self.hud.guild.set_world(world);
            self.hud.guild.set_mission(map, kind);
            // The Feat board's member tip names the current map.
            self.hud.feat_board.set_mission_name(
                map.and_then(|m| u16::try_from(m).ok())
                    .and_then(|m| eden_base::game_tables::exe_tables().0.name_id(m)),
            );
        }
        // The tabard designer's guild facts (the own record's cape while its
        // level passes the floor).
        let facts = world.with_guild(|g| {
            use eden_client::vendor::guild_tabard::{GuildFacts, guild_tabard};
            GuildFacts {
                in_guild: g.own_index() != 0,
                rank: g.rank(),
                tabard: g.own().and_then(|r| {
                    guild_tabard(
                        r.level,
                        eden_client::agent_model::dress::tabard_from_wire(r.cape),
                    )
                }),
            }
        });
        self.hud.vendor.set_guild_facts(facts.unwrap_or_default());
        // The faction donation page's guild half
        // (the alliance's faction and leader guild).
        let side = world.with_guild(|g| {
            use eden_client::vendor::guild_faction::{
                AllyGuild, GuildSide, alliance_faction, leader_is_first,
            };
            let list = g.roster().alliance();
            // The list's first record missing: the client reads nothing.
            let allies: Option<Vec<AllyGuild>> = list
                .iter()
                .map(|a| {
                    g.record(a.guild).map(|r| AllyGuild {
                        faction: r.faction,
                        points: r.faction_points,
                        rank: a.rank,
                    })
                })
                .collect();
            let own = g.own().map(|r| (r.faction, r.faction_points));
            let alliance = match allies {
                Some(a) => alliance_faction(&a, own),
                None => None,
            };
            let leader = if leader_is_first(list.first().map(|a| a.rank)) {
                list.first().and_then(|a| g.record(a.guild))
            } else {
                g.own()
            };
            let plain =
                |u: &[u16]| -> Vec<u16> { u.iter().copied().take_while(|&c| c != 0).collect() };
            GuildSide {
                in_guild: g.own_index() != 0,
                alliance,
                leader_name: leader.map_or_default(|r| plain(&r.name.0)),
            }
        });
        self.hud.vendor.set_faction_guild(side.unwrap_or_default());
    }

    /// The guild window lays out with its strings measured; the friends
    /// window with the forms file; the observe switch's tab faces stage.
    pub fn guild_layout(&mut self, tree: &mut Tree, res: &mut eden_ui::game::Resources) {
        self.hud.guild.layout(tree, self.forms.as_ref(), res);
        self.hud.friends.layout(tree, self.forms.as_ref());
        self.hud.observer.layout(tree, self.forms.as_ref(), res);
        self.hud.score_chart.layout(tree, self.forms.as_ref());
        self.hud.observe_switch.stage(tree, res);
    }

    /// `AtoC 12` whispers into the chat: the friends-only filter over the friend
    /// table (`friends::whisper::allowed`), then text `0x66d` with params 7 = sender,
    /// 8 = text, on chat channel `14`. The party test is the player table's row by
    /// the sender's name, then that player's membership of the own party; the trade
    /// test, that row being the open trade session's partner. The chat plays the
    /// sound and keeps the reply name; the profanity pass is not built.
    pub fn pump_whispers(
        &mut self,
        whispers: Vec<eden_client::friends::whisper::IncomingWhisper>,
        table: &eden_client::friends::FriendTable,
    ) {
        use eden_client::friends::whisper;
        use eden_feeds::party_feed::client_party::ClientParty;
        let friends_only = self
            .options
            .prefs()
            .flag(eden_client::options::flag::WHISPERS_FRIENDS_ONLY);
        let partner = self.inventory_host.active_trade_partner();
        for w in whispers {
            let player = self.hud.obfuscator.player_named(&w.sender).map(u32::from);
            let cx = whisper::Context {
                friends_only,
                in_party: player.is_some_and(|p| self.party_host.has_player(p)),
                trading: player.is_some() && player == partner,
            };
            if !whisper::allowed(table, &w.sender, cx) {
                continue;
            }
            if let Some(line) = whisper::line(&w) {
                // GWToolbox's friend alias on a whisper.
                let line = self.friend_alias_line(&w.sender, table, line);
                self.chat.push_whisper(&w.sender, line);
            }
        }
    }

    /// Player `slot`'s character is a friend (the last
    /// friend table, `pump_friends`).
    pub(in crate::world_ui) fn qol_friend_player(&self, slot: u32) -> bool {
        u16::try_from(slot).is_ok_and(|s| self.hud.qol.friend_players.contains(&s))
    }

    /// The shell's friend table into the friends window (`friends`), with
    /// the player's coded name (the status's `CharName`) and the toggle's key
    /// for its title.
    pub fn pump_friends(
        &mut self,
        table: &eden_client::friends::FriendTable,
        notices: Vec<eden_client::friends::FriendNotice>,
        world: &eden_session::session_world::SessionWorld,
    ) {
        let own = self
            .party_host
            .controlled()
            .and_then(|a| world.coded_name(a));
        // GWToolbox's friend and player lines (`qol`).
        self.qol_friends(table, &notices);
        // GWToolbox's auto-accept, away and tick (`qol_social`).
        self.qol_social(table, world);
        // Which players' tags are friends'.
        self.hud.qol.friend_players = self
            .hud
            .qol
            .names
            .iter()
            .filter(|(_, n)| {
                table
                    .find_by_character(n)
                    .is_some_and(|f| f.category == eden_client::friends::category::FRIEND)
            })
            .map(|(&slot, _)| slot)
            .collect();
        // GWToolbox's friend alias store.
        self.alias_observe(table);
        // The Obfuscator's friend aliases read this table.
        self.hud.obfuscator.friends = Some(table.clone());
        // The dialog speaker's coded name (`npc::queue`).
        self.dialog_speaker_name(world);
        // Its refused add's notice is its own.
        let mut notices = notices;
        self.offline_whisper_friends(table, &mut notices);
        self.hud.friends.pump(table, notices, own);
        self.chat.set_ignores(table);
        let key = self
            .binds
            .as_ref()
            .and_then(|b| eden_feeds::skills_feed::hotkey_label(b, friends::TOGGLE_FRIENDS));
        self.hud.friends.set_hotkey(key);
        let key = self
            .binds
            .as_ref()
            .and_then(|b| eden_feeds::skills_feed::hotkey_label(b, observer::TOGGLE_OBSERVER));
        self.hud.observer.set_hotkey(key);
        let key = self.binds.as_ref().and_then(|b| {
            eden_feeds::skills_feed::hotkey_label(b, score_chart::TOGGLE_SCORE_CHART)
        });
        self.hud.score_chart.set_hotkey(key);
        // The Guild window's title hotkey, action `0xba` (`OpenGuild`).
        let key = self
            .binds
            .as_ref()
            .and_then(|b| eden_feeds::skills_feed::hotkey_label(b, guild::TOGGLE_GUILD));
        self.hud.guild.set_hotkey(key);
    }
}
