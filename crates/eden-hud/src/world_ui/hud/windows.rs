//! The HUD's windows, opened, filled and closed each frame.

use eden_client::inventory::naming::{ItemTables, NoTables};
use eden_client::ui_strings::{StringKey, StringService};
use eden_ui::game::Tree;
use eden_ui::game::stat_globe::StatView;

use super::super::{TagView, WorldUi};
use super::{friends, heroes, pet, vendor, weapons};

impl WorldUi {
    /// The status, mission, quest and weapon windows' frame; their orders
    /// become requests.
    #[allow(
        clippy::too_many_lines,
        clippy::items_after_statements,
        reason = "one HUD pass, window by window; each import and constant sits with its use"
    )]
    pub(super) fn hud_windows(
        &mut self,
        tree: &mut Tree,
        service: &mut StringService,
        view: Option<&TagView>,
    ) {
        use eden_client::inventory::ItemOrder;
        let now_ms = self.hud.now_ms();
        self.hud.sync_observing();
        // The Options window's clock mode and chat timestamps (the clock's
        // time format serves both).
        let clock = eden_client::options::PrefId::Value(eden_client::options::value::CLOCK_MODE);
        self.hud
            .game_clock
            .set_pref_mode(self.options.prefs().get(clock));
        // GWToolbox's timestamp format (`ChatSettings` 24 h /
        // seconds, `eden_client::qol::clock::StampPrefs`).
        let stamps = self
            .options
            .prefs()
            .flag(eden_client::options::flag::CHAT_TIMESTAMPS)
            .then(|| eden_client::qol::QolPrefs::from_prefs(self.options.prefs()).chat_stamps)
            .map(|s| s.flags());
        self.chat.set_timestamps(tree, stamps);
        // "Open web links from templates" (`ChatSettings.cpp` 594-596).
        let open_links =
            eden_client::options::PrefId::Eden(eden_client::options::EdenPref::ChatOpenLinks);
        self.chat
            .set_open_links(tree, self.options.prefs().get(open_links) != 0);
        // GWToolbox's chat colours, read live; then
        // the token colours as the palette the string service parses with.
        let chat_colours =
            eden_client::qol::chat_colours::ChatColours::from_prefs(self.options.prefs());
        self.chat.set_colours(tree, chat_colours);
        service.set_palette(chat_colours.palette());
        // GWToolbox's chat window font size.
        let font = self.options.prefs().get(eden_client::options::PrefId::Eden(
            eden_client::options::EdenPref::ChatFontSize,
        ));
        self.chat
            .set_font_size(tree, usize::try_from(font).unwrap_or(0));
        // Flag `0x31` and the level-up line (`xp_bar`'s module docs).
        use eden_client::options::{EdenPref, PrefId, flag};
        let prefs = self.options.prefs();
        let level_up = prefs.flag(flag::SHOW_SPEND_ATTRIBUTES);
        let progress = prefs.get(PrefId::Eden(EdenPref::XpProgressLabel)) != 0;
        self.hud.xp_bar.set_prefs(level_up, progress);
        self.hud.xp_bar.frame(tree, self.party_host.controlled());
        self.hud.game_clock.frame(tree);
        let own = self.own_hud_agent();
        self.hud.stats.frame(tree, own, self.party_host.stats());
        if let Some(on) = self.hud.xp_bar.take_flag() {
            let id = PrefId::Flag(flag::SHOW_SPEND_ATTRIBUTES);
            self.options.set_pref(id, u32::from(on));
        }
        for line in self.hud.xp_bar.take_lines() {
            self.chat.push_incoming(line);
        }
        /// chat channel 10, the system notice channel.
        const NOTICE_CHANNEL: u8 = 10;
        for notes in std::mem::take(&mut self.hud.notes) {
            self.chat.system_line(NOTICE_CHANNEL, notes);
        }
        // The hero command panels (`heroes`).
        let party = &self.party_host;
        let rows: Vec<heroes::HeroRow> = party
            .my_hero_records()
            .into_iter()
            .map(|(agent, hero)| {
                // Health and energy as the HUD's own bars read theirs
                // (`stats::StatHost`).
                let stats = party.stats();
                let record = stats.get(agent);
                let dead =
                    record.is_some_and(|h| h.status & eden_client::agent_stats::STATUS_DEAD != 0);
                heroes::HeroRow {
                    agent,
                    hero,
                    tag: party.tag_of(agent),
                    name: party.name_of(agent).unwrap_or(StringKey::Id(0)),
                    health: StatView::health(record),
                    energy: StatView::energy(record.is_some(), stats.energy(agent), dead),
                    probe: heroes::HeroProbe {
                        health_max: record.map(|h| h.max),
                        energy_max: stats.energy(agent).map(|e| e.max),
                        skills: self.skill_host.bar_skills(agent),
                    },
                }
            })
            .collect();
        let by_hero = self
            .options
            .prefs()
            .get(PrefId::Eden(EdenPref::HeroPanelByHero))
            != 0;
        let map = self.skill_host.map();
        let pinning = self
            .options
            .prefs()
            .flag(eden_client::options::flag::DIALOG_PINNING);
        let snap = self
            .options
            .prefs()
            .get(PrefId::Eden(EdenPref::HeroPanelSnap))
            != 0;
        let ready = self.account_layout_settled();
        self.hud
            .heroes
            .frame(tree, &rows, map, (by_hero, pinning, snap), ready);
        self.skill_host.sync_bars(tree, self.hud.heroes.bars_mut());
        // The party window's commander buttons follow the panels.
        let heroes = &self.hud.heroes;
        self.party_host
            .set_commanders_open(tree, &|agent| heroes.is_open(agent));
        // The pet panels (`pet`): the player's pet (slot 0), then each of
        // the player's heroes' pets (slot 1 + the hero's commander slot,
        // assumed to be its place among the player's heroes, as for the hero
        // panels).
        let owners = self
            .party_host
            .controlled()
            .map(|me| (0, me))
            .into_iter()
            .chain(
                self.party_host
                    .my_heroes()
                    .into_iter()
                    .zip(1..)
                    .map(|(h, n)| (n, h)),
            );
        // The Fight tip's names: a character's coded name (none for an
        // agent that is no character in view).
        let coded = |agent: u32| {
            self.agent_types.get(&agent).filter(|t| t.living)?;
            view?.agents.iter().find(|a| a.id == agent)?.name.clone()
        };
        let hostile = self.selected.filter(|&s| {
            use eden_client::agent_text::filter::Relation;
            self.agent_types.get(&s).is_some_and(|t| {
                t.living && matches!(t.ty.relation, Some(Relation::Neutral | Relation::Enemy))
            })
        });
        let pet_rows: Vec<pet::PetRow> = owners
            .filter(|&(slot, _)| slot < eden_ui::game::pet_panel::SLOTS)
            .filter_map(|(slot, owner)| {
                let pet = self.qol_pet_of(owner)?;
                let party = &self.party_host;
                let target = match (pet.target, hostile) {
                    (0, Some(s)) => pet::FightTarget::Selected(coded(s)),
                    (0, None) => pet::FightTarget::Nobody,
                    (t, _) => pet::FightTarget::Own(coded(t)),
                };
                Some(pet::PetRow {
                    pet,
                    slot,
                    name: self.qol_pet_name(pet.agent).map(<[u16]>::to_vec),
                    number: party.pet_number(pet.agent).unwrap_or(1),
                    health: StatView::health(party.stats().get(pet.agent)),
                    fight: pet::FightNames {
                        pet: coded(pet.agent),
                        target,
                    },
                })
            })
            .collect();
        self.hud.pet.frame(tree, service, &pet_rows, ready);
        // The minion list (`minions`): the local party's minions and spirits.
        if self.hud.minions.is_open() {
            let view = eden_ui::game::party_minions::MinionView {
                sections: self.party_host.minion_bars(),
                selected: self.selected,
            };
            self.hud.minions.frame(tree, &view);
        }
        // The open panels' effect rows: the effects on each pet and on each
        // hero.
        let pets = self.hud.pet.open_pets();
        let heroes = self.hud.heroes.open_heroes();
        let rows = self.skill_host.table();
        let watched: Vec<u32> = pets.iter().chain(&heroes).copied().collect();
        self.effect_host.watch(&watched, rows);
        for pet in pets {
            if let Some(list) = self.effect_host.watched(pet) {
                self.hud.pet.set_effects(tree, pet, list, rows);
            }
        }
        for hero in heroes {
            if let Some(list) = self.effect_host.watched(hero) {
                self.hud.heroes.set_effects(tree, hero, list, rows);
            }
        }
        // Their upkeep rows: the buffs each maintains.
        let skills = self.skill_host.data();
        let party = &self.party_host;
        self.hud
            .pet
            .set_upkeeps(tree, self.effect_host.sources(), skills.as_ref(), |agent| {
                party.name_of(agent)
            });
        self.hud
            .heroes
            .set_upkeeps(tree, self.effect_host.sources(), skills.as_ref(), |agent| {
                party.name_of(agent)
            });
        let pets = &self.hud.pet;
        self.party_host
            .set_pets_open(tree, &|agent| pets.is_open(agent));
        self.mission_clock_facts(now_ms);
        self.hud.mission.frame(tree, service, now_ms);
        self.hud.quests.set_tracker_shown(self.options.prefs());
        self.hud.quests.active_shown = self
            .options
            .prefs()
            .get(PrefId::Eden(EdenPref::ActiveQuestWidget))
            != 0;
        let qol = self.options.prefs().quest_path();
        self.hud
            .quests
            .set_qol(qol.keep_current_quest, qol.fetch_missing_info);
        // The fetch waits for the loaded world (`QuestHost::loading`).
        let loading = self.loading.phase().is_some() || self.own_hud_agent().is_none();
        self.hud.quests.set_loading(loading);
        let hud = &mut self.hud;
        hud.quests.relayout(tree);
        hud.quests.frame(tree, service, &mut hud.mission);
        let quests = self.hud.quests.take_commands();
        self.requests.extend(
            quests
                .into_iter()
                .map(|c| super::super::WorldRequest::Item(c.item_order())),
        );
        // A weapon dragged from the bags onto a slot (`weapons`): the set
        // request goes first, the equip after it (the client's order).
        let mut equips = Vec::new();
        for (item, point) in self.inventory_host.take_unclaimed_weapon_drops() {
            if let Some(slot) = self.hud.weapons.slot_under(tree, point)
                && self.hud.weapons.drop_on(slot)
            {
                equips.push(super::super::WorldRequest::Item(ItemOrder::Equip { item }));
            }
        }
        // Each slot's hotkey: the lowest of the first `0x75` key codes bound
        // to `ActivateWeaponSet1..4`.
        let hotkeys: [Option<u8>; eden_client::weapon_bar::SETS] = std::array::from_fn(|i| {
            let action = u16::try_from(i)
                .ok()
                .and_then(|i| weapons::ACTIVATE_SET_FIRST.checked_add(i))?;
            let binds = self.binds.as_ref()?;
            (0..0x75).find(|&code| {
                eden_client::keybinds::KeySlot::new(code)
                    .and_then(|slot| binds.action(slot))
                    .is_some_and(|a| a.0 == action)
            })
        });
        // The weapon sets are flag preference `0xd + n` (`flag::WEAPON_SET_1`):
        // the Weapon Sets dialog writes them, the bar reads them.
        for (set, on) in self.inventory_host.take_weapon_set_changes() {
            if let Some(index) = u8::try_from(set)
                .ok()
                .and_then(|n| flag::WEAPON_SET_1.checked_add(n))
            {
                self.options.set_pref(PrefId::Flag(index), u32::from(on));
            }
        }
        let prefs = self.options.prefs();
        let sets = std::array::from_fn(|n| {
            u8::try_from(n)
                .ok()
                .and_then(|n| flag::WEAPON_SET_1.checked_add(n))
                .is_some_and(|index| prefs.flag(index))
        });
        self.inventory_host.set_weapon_sets(sets);
        let inventory = &self.inventory_host;
        self.hud
            .weapons
            .frame(tree, inventory.weapon_sets(), hotkeys, |id| {
                inventory.slot_item(id)
            });
        self.hud
            .bundle
            .frame(tree, self.party_host.controlled(), |id| {
                inventory.item_type(id)
            });
        self.hud.weapons.set_carrying(self.hud.bundle.shown());
        let bundle = self
            .inventory_host
            .doll_agent(self.party_host.controlled())
            .is_some_and(|agent| {
                let item_type = |id| self.inventory_host.item_type(id);
                self.hud.bundle.holds(agent, item_type)
            });
        self.inventory_host
            .set_bundle(tree, self.forms.as_ref(), bundle);
        // The guild window (`guild`): its sends are the guild messages and the
        // hall travel; its `306` answers go to channel 10.
        self.hud
            .guild
            .set_gold(self.inventory_host.character_gold());
        self.hud.guild.frame(tree, service);
        // The observer window (`observer`): its `143` / `142`, and the
        // leave prompt's redirect (`CtoA 41`).
        self.hud.observer.frame(tree, service);
        // The observer's auto-viewpoint box and its `CtoS 32`s; its idle
        // hide of the interface.
        let observing = self.hud.observer();
        self.hud
            .observe_auto
            .frame(tree, observing, std::time::Instant::now());
        if let Some(hidden) = self.hud.observe_auto.take_interface() {
            self.requests
                .push(super::super::WorldRequest::InterfaceHidden(hidden));
        }
        self.requests.extend(super::super::WorldRequest::games(
            self.hud.observe_auto.take_orders(),
        ));
        // The hair stylist and its one `SetAppearance`.
        self.hud.hair.frame(tree, self.forms.as_ref());
        self.requests.extend(super::super::WorldRequest::games(
            self.hud.hair.take_orders(),
        ));
        // The mercenary roster and its `SetMercenaryHero`s.
        self.hud.merc.frame(tree, self.forms.as_ref());
        self.requests.extend(super::super::WorldRequest::games(
            self.hud.merc.take_orders(),
        ));
        // The Tournament window and its `CtoS 150`s.
        self.hud.auto_tourn.frame(tree, service);
        self.requests.extend(super::super::WorldRequest::games(
            self.hud.auto_tourn.take_orders(),
        ));
        // The Feat board and its `CtoS 141`s.
        self.hud.feat_board.frame(tree, service);
        self.requests.extend(super::super::WorldRequest::games(
            self.hud.feat_board.take_orders(),
        ));
        // The Score Chart (`score_chart`): the keeper into its graph.
        self.hud.score_chart.frame(tree);
        self.requests.extend(super::super::WorldRequest::games(
            self.hud.observer.take_orders(),
        ));
        self.requests.extend(
            self.hud
                .observer
                .take_exits()
                .into_iter()
                .map(super::super::WorldRequest::RedirectMission),
        );
        // GWToolbox's `FriendListWindow` settings for this
        // instance type.
        let (look, hidden) = friends::look_of(
            |p| self.options.pref(eden_client::options::PrefId::Eden(p)),
            self.name_context.map,
        );
        self.hud.friends.set_look(look, hidden);
        // The friends window (`friends`): its status selector's `CtoA 14`.
        self.hud.friends.frame(tree, service);
        self.requests.extend(
            self.hud
                .friends
                .take_statuses()
                .into_iter()
                .map(super::super::WorldRequest::PlayerStatus),
        );
        self.requests.extend(
            self.hud
                .friends
                .take_requests()
                .into_iter()
                .map(super::super::WorldRequest::Friend),
        );
        // The friends window's whisper.
        for name in self.hud.friends.take_whispers() {
            self.chat.start_whisper(tree, &name);
        }
        // The guild window's member menu's whisper.
        for name in self.hud.guild.take_whispers() {
            self.chat.start_whisper(tree, &name);
        }
        // A completed trade's lines.
        for line in self.inventory_host.take_trade_lines() {
            self.chat
                .system_line(eden_client::chat::channel::CommType::Global.wire(), line);
        }
        // A refused friend request's line.
        for line in self.hud.friends.take_lines() {
            self.chat
                .system_line(eden_client::chat::channel::CommType::Warning.wire(), line);
        }
        self.requests.extend(super::super::WorldRequest::games(
            self.hud.guild.take_orders(),
        ));
        for line in self.hud.guild.take_notices() {
            self.chat.system_line(NOTICE_CHANNEL, line);
        }
        // The merchant window (`vendor`): Buy / Sell are real sends. The Sell
        // page's bag selector writes prefs `0x3d` … `0x4f` and reads them
        // back.
        for (pref, on) in self.hud.vendor.take_pref_writes() {
            self.options
                .set_pref(eden_client::options::PrefId::Flag(pref), u32::from(on));
        }
        let bag_prefs = {
            let prefs = self.options.prefs();
            eden_client::vendor::bags::BAG_PREFS.map(|p| prefs.flag(p))
        };
        self.hud.vendor.set_bag_prefs(bag_prefs);
        // The trader's profession preselect reads the controlled agent's
        // primary.
        let primary = self
            .party_host
            .controlled()
            .and_then(|a| self.party_host.professions_of(a))
            .map(|(primary, _)| primary);
        self.hud.vendor.set_primary(primary);
        // The switch, the controlled agent and its primary.
        self.hud.collector = eden_client::qol::collector_dance::CollectorDance {
            on: self
                .options
                .prefs()
                .get(PrefId::Eden(EdenPref::CollectorsEditionEmotes))
                != 0,
            controlled: self.party_host.controlled(),
            primary,
        };
        // The crafter's second cost (character stat 0xd).
        if let Some(stats) = self.hud.player_stats() {
            let stat = stats.get(eden_client::vendor::craft::CRAFT_STAT).copied();
            self.hud
                .vendor
                .set_craft_stat(stat.and_then(|v| u32::try_from(v).ok()).unwrap_or(0));
        }
        // The detail's description looks attributes and skills up in the
        // exe's tables, as the item tip's.
        let skills = self.skill_host.data();
        // The skill unlock page: the table, the Balthazar balance (stat
        // `0xb`) and the primary.
        let balance = self
            .hud
            .player_stats()
            .and_then(|s| {
                s.get(eden_client::vendor::unlock_skill::BALANCE_STAT)
                    .copied()
            })
            .and_then(|v| u32::try_from(v).ok())
            .unwrap_or(0);
        self.hud
            .vendor
            .set_unlock_inputs(skills.clone(), balance, primary);
        // GWToolbox's `hide_known_skills`.
        let qol = eden_client::qol::QolPrefs::from_prefs(self.options.prefs());
        self.hud.vendor.set_unlock_hide_known(qol.hide_known_skills);
        // `SkipGoldSellConfirm`.
        self.hud
            .vendor
            .set_skip_gold_confirm(qol.skip_gold_sell_confirm);
        // GWToolbox's merchant filters (weapon sets,
        // customised items, the per-item list).
        let list_changed = self.qol_merchant_list();
        let sets = self.hud.weapons.set_items();
        self.hud
            .vendor
            .set_merchant_filters(qol.merchant, sets, list_changed);
        // The faction donation page's player half.
        let stats = self.hud.player_stats();
        let stat = |s: usize| {
            stats
                .and_then(|v| v.get(s).copied())
                .map_or(0, |v| u32::try_from(v).unwrap_or(0))
        };
        let name = self
            .party_host
            .controlled()
            .and_then(|a| self.name_context.names.get(&a))
            .and_then(eden_client::vendor::guild_faction::plain_player_name)
            .unwrap_or_default();
        self.hud.vendor.set_faction_player(vendor::FactionPlayer {
            kurzick: stat(eden_client::faction_warn::stat::KURZICK),
            luxon: stat(eden_client::faction_warn::stat::LUXON),
            name,
            skip_name: self.options.prefs().get(eden_client::options::PrefId::Eden(
                eden_client::options::EdenPref::SkipFactionDonateName,
            )) != 0,
        });
        // The account-name page: the last Play's roster, the account's name.
        let roster = self
            .hud
            .reroll
            .roster
            .as_ref()
            .map(|p| std::sync::Arc::clone(&p.roster));
        self.hud
            .vendor
            .set_acct_inputs(roster, self.skills.account_name());
        let tables: &dyn ItemTables = skills.as_ref().map_or(&NoTables, |s| s);
        // The bulk transaction's Ctrl and the Materials queue.
        let ctrl = self.alert_held();
        let busy = self.materials.in_progress();
        self.hud.vendor.set_bulk_inputs(ctrl, busy);
        self.vendor_frame(tree, service, tables);
        for line in self.hud.vendor.take_bulk_lines() {
            self.bulk_line(line);
        }
        // The account name is set (string `0xe591` with the name).
        for units in self.hud.vendor.take_acct_lines() {
            self.chat
                .system_line(eden_client::vendor::acct_name::SUCCESS_CHANNEL, units);
        }
        self.requests.extend(
            self.hud
                .vendor
                .take_orders()
                .into_iter()
                .map(super::super::WorldRequest::Item),
        );
        // The salvage window (`salvage`): its choices are real sends; a
        // `355` of the Salvage All job stays the job's.
        let job = self.inventory_host.job_active();
        self.hud
            .salvage
            .frame(tree, service, &self.inventory_host, job);
        self.hud.salvage.release(service);
        self.requests.extend(
            self.hud
                .salvage
                .take_orders()
                .into_iter()
                .map(super::super::WorldRequest::Item),
        );
        // The upgrade session (`upgrade`): the inventory's component drops,
        // the server's answers, the window's buttons; real sends.
        self.hud
            .upgrade
            .frame(tree, service, &mut self.inventory_host, tables);
        self.hud.upgrade.release(service);
        self.requests.extend(
            self.hud
                .upgrade
                .take_orders()
                .into_iter()
                .map(super::super::WorldRequest::Item),
        );
        /// Chat channel 7 (the salvage start's line).
        const SALVAGE_CHANNEL: u8 = 7;
        for id in self.hud.salvage.take_notices() {
            self.chat
                .system_line(SALVAGE_CHANNEL, eden_client::npc_dialog::string_units(id));
        }
        // The NPC / gadget dialog (`npc`): its replies are real sends.
        self.dialog_shortcuts(service.language());
        let party = &self.party_host;
        self.hud
            .npc
            .frame(tree, self.forms.as_ref(), service, |agent| {
                party.name_of(agent)
            });
        self.npc_skill_images(tree);
        self.requests.extend(super::super::WorldRequest::games(
            self.hud.npc.take_orders(),
        ));
        // A URL option's page, to the view's opener.
        for url in self.hud.npc.take_urls() {
            self.web.open(url);
        }
        // The client's "ask before opening" flags, and
        // the ones the box's tick switched off.
        {
            use eden_client::options::{PrefId, flag};
            for off in self.hud.npc.take_ask_off() {
                self.options.set_pref(PrefId::Flag(off), 0);
            }
            let prefs = self.options.prefs();
            let [page, wiki] = [flag::ASK_URL, flag::ASK_WIKI_URL].map(|f| prefs.flag(f));
            self.hud.npc.set_url_asks(page, wiki);
        }
        let sets = self.hud.weapons.take_requests();
        self.requests.extend(
            sets.into_iter()
                .map(|set| super::super::WorldRequest::Item(ItemOrder::EquipSet { set })),
        );
        self.requests.extend(equips);
        // The weapon bar's calls (`37`, after their set's `50`) and its bundle
        // drop (`46`), the hero
        // panels' `21`/`22` and the bundle button's `46`.
        let calls = self.hud.weapons.take_calls();
        self.requests
            .extend(calls.into_iter().map(super::super::WorldRequest::Item));
        let mut orders = self.hud.heroes.take_orders();
        orders.extend(self.hud.pet.take_orders());
        let bundle = self.hud.bundle.take_orders();
        self.requests.extend(
            orders
                .into_iter()
                .chain(bundle)
                .map(super::super::WorldRequest::Item),
        );
    }
}
