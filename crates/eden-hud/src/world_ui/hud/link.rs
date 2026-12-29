//! What the link's messages change in the HUD.

use eden_link::game::ItemMessage;
use eden_ui::game::Tree;

use super::HudHost;

impl HudHost {
    /// Another instance (`405`): every host here that keeps something of the
    /// last one. A new host with agents, a session or an NPC's window goes in
    /// this list; one that keeps items goes in [`Self::new_items`].
    fn instance_changed(&mut self) {
        self.quests.map_loaded();
        self.mission.reset();
        self.casts.clear();
        self.monitors.clear();
        self.warmup.clear();
        self.damage.clear();
        self.notify_text.map_loaded();
        self.bundle.reset();
        self.npc.reset();
        self.party_search.reset();
        self.vendor.reset();
        self.observed.reset();
        self.score_chart.reset();
        self.qol.map_loaded();
        self.drop_tracker.map_loaded();
        self.feat_board.map_loaded();
        self.reward_screen.map_loaded();
        self.auto_tourn.map_loaded();
        self.hair.map_loaded();
        self.merc.map_loaded();
        self.heroes.map_loaded();
        self.skill_history.map_loaded();
        self.allies.map_loaded();
    }

    /// Another instance's items follow (`380`, before its inventory and long
    /// before its `405`): the hosts that keep items or a session on one.
    pub fn new_items(&mut self) {
        self.weapons.new_instance();
        self.upgrade.new_instance();
        self.salvage.new_instance();
    }

    /// The party feed's items: `405`'s server time for the clock, and the
    /// map load's instance reset.
    pub fn pump_party(&mut self, items: &[eden_feeds::party_feed::PartyFeedItem]) {
        use eden_feeds::party_feed::PartyFeedItem as P;
        for item in items {
            match *item {
                P::ServerTime { filetime } => {
                    self.game_clock.server_time(filetime);
                    self.instance_changed();
                }
                P::HeldItem { agent, item } => self.bundle.held(agent, item),
                _ => {}
            }
        }
    }

    /// Every item-feed message, before the feed is split: the hero panels'
    /// `114`/`117` (the inventory's too) and `98`/`99`.
    pub fn pump_heroes(&mut self, messages: &[ItemMessage]) {
        for m in messages {
            self.heroes.pump(m);
        }
    }

    /// The inventory's messages (the feed's rest after [`Self::pump`]'s): an
    /// open merchant window re-reads its Sell list and gold.
    pub fn pump_inventory(&mut self, messages: &[ItemMessage]) {
        for m in messages {
            self.vendor.pump(m);
        }
    }

    /// The skill feed's `224` / `225` to the merchant window's skill page.
    pub fn pump_vendor_skills(&mut self, messages: &[eden_link::game::SkillMessage]) {
        self.vendor.pump_skills(messages);
    }

    /// The link's agent notifies (the cast ids into the feed), the player's
    /// stats and the mission HUD's messages.
    #[allow(
        clippy::too_many_lines,
        reason = "one arm per link message the HUD consumes, in wire order"
    )]
    pub fn pump(&mut self, tree: &mut Tree, messages: &[ItemMessage]) {
        let now_ms = self.now_ms();
        self.auto_tourn.set_now(now_ms);
        for m in messages {
            self.xp_bar.pump(m);
            self.weapons.pump(m);
            self.npc.pump(m);
            // An invitation to the player's party; the name is not logged.
            self.notes.extend(self.party_search.pump(m));
            self.auto_tourn.pump(m);
            self.feat_board.pump(m);
            self.hair.pump(m);
            self.merc.pump(m);
            self.observer.pump(m);
            self.observed.pump(m);
            self.vendor.pump(m);
            self.salvage.pump(m);
            self.upgrade.pump(m);
            self.score_chart.pump(m);
            match m {
                ItemMessage::Mission(
                    eden_link::game::MissionMessage::MissionReward { .. }
                    | eden_link::game::MissionMessage::MedalList { .. }
                    | eden_link::game::MissionMessage::MedalFinalize { .. },
                ) => {} // the reward screen's (`reward_screen_item`)
                ItemMessage::Mission(
                    m @ eden_link::game::MissionMessage::MissionComplete { .. },
                ) => {
                    tracing::info!(?m, "mission complete");
                }
                ItemMessage::Mission(
                    m @ (eden_link::game::MissionMessage::ErrorRedirect { .. }
                    | eden_link::game::MissionMessage::LaunchError { .. }),
                ) => {
                    // `401`'s mission redirect is the session
                    // flow's (`Flow::error_redirect`); `404`'s effect is not
                    // built.
                    tracing::warn!(?m, "mission launch / redirect error");
                }
                ItemMessage::Mission(mission) => self.mission.pump(mission, now_ms),
                ItemMessage::Quest(quest) => self.quests.pump(tree, quest),
                _ => {}
            }
            if let ItemMessage::AgentNotify {
                id,
                agent,
                src,
                value,
                float,
            } = *m
            {
                // (`GameSettings.cpp` 2273–2299): your looping
                // emote's flags latch first.
                if let Some(flags) = self.collector.latch(id, agent, src, value, float) {
                    let latch = eden_client::casting::notify::EMOTE_FLAGS;
                    self.casts.notify_src(latch, agent, 0, flags, false);
                }
                self.casts.notify_src(id, agent, src, value, float);
            }
            if let ItemMessage::AgentStatus {
                agent,
                status,
                init,
            } = *m
            {
                self.casts.status(agent, status, init);
            }
            if let ItemMessage::AttackInterval {
                agent,
                bits: [interval, modifier],
            } = *m
            {
                self.casts.set_attack_interval(
                    agent,
                    f32::from_bits(interval),
                    f32::from_bits(modifier),
                );
            }
            // `164`: a projectile, parked on the launcher's execute
            // (`CastFeed::missile_execute`).
            if let ItemMessage::LaunchPoint {
                agent,
                bits: [x, y, flight],
                plane,
                effect,
                word,
                ..
            } = *m
            {
                self.casts.missile_execute(
                    agent,
                    eden_client::casting::Missile {
                        at: [f32::from_bits(x), f32::from_bits(y)],
                        plane,
                        flight: f32::from_bits(flight),
                        effect,
                        word,
                    },
                );
            }
            // `167`: the landing, the action a hit's contact sound links
            // through (`CastFeed::missile_land`).
            if let ItemMessage::ProjectileLand { agent, damage, .. } = *m {
                self.casts.missile_land(agent, damage);
            }
            // `161`: an effect at a world point (`CastFeed::effect_point`).
            if let ItemMessage::EffectPoint {
                bits: [x, y],
                plane,
                agent,
                effect,
                byte_18,
                ..
            } = *m
            {
                self.casts.effect_point(
                    agent,
                    [f32::from_bits(x), f32::from_bits(y)],
                    plane,
                    u32::from(effect),
                    byte_18,
                );
            }
        }
    }
}
