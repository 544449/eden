//! GWToolbox's `/disableheroskill` (`CmdDisableHeroSkill`,
//! `eden_client::qol::hero_skill_cmd`) on the world UI: the hero by
//! `GetHeroAgentID(hero_index)` (the player's heroes in party order, as
//! `/hero`), its bar's disabled word from the skill feed (`100` / `101`),
//! and `CtoS 25` only when it changes the slot.

use eden_client::eden_text::EdenText;
use eden_client::game_order::GameOrder;
use eden_client::qol::hero_skill_cmd::{self, DisableHeroSkill};

use super::{WorldRequest, WorldUi};

impl WorldUi {
    /// `CmdDisableHeroSkill`.
    pub(super) fn cmd_disable_hero_skill(&mut self, order: Option<DisableHeroSkill>) {
        let Some(order) = order else {
            self.cmd_line(EdenText::CmdDisableHeroSkillSyntax);
            return;
        };
        let heroes = self.party_host.my_heroes();
        let Some(&agent) = usize::try_from(order.hero.saturating_sub(1))
            .ok()
            .and_then(|i| heroes.get(i))
        else {
            self.cmd_line(EdenText::CmdDisableHeroSkillSyntax);
            return;
        };
        let bits = self.skill_host.ai_disabled_bits(agent);
        if !hero_skill_cmd::sends(bits, order.slot, order.disabled) {
            tracing::info!(agent, slot = order.slot, "/disableheroskill: no change");
            return;
        }
        tracing::info!(
            agent,
            slot = order.slot,
            "/disableheroskill: CtoS 25 toggle sent"
        );
        self.requests
            .push(WorldRequest::game(GameOrder::HeroDisableAi {
                agent,
                slot: u32::from(order.slot.saturating_sub(1)),
            }));
    }

    /// `52 AssistRequest {player, agent}` into the party's called
    /// targets (`/target priority`).
    pub fn qol_assist(&mut self, player: u32, agent: u32) {
        let before = self.qol_called_target(player);
        self.hud.qol_allies_called(player, agent);
        // GWToolbox's "Automatically lock heroes and pets onto your
        // called target" (`automatically_flag_pet_to_fight_called_target`,
        // `GameSettings.cpp` 437–447 `kCalledTargetChange`, source = me):
        // the pet to Fight (`SetPetBehavior`), each of my heroes locked on
        // the target (`SetHeroTarget`). **Sends**, behind its switch (off
        // here; GWToolbox on). Not checked: a hero carrying a bundle (GWToolbox
        // skips it).
        let me = self
            .party_host
            .controlled()
            .and_then(|a| self.party_host.player_of(a));
        let on = self.options.pref(eden_client::options::PrefId::Eden(
            eden_client::options::EdenPref::LockAlliesOnCall,
        )) != 0;
        if !on || me != Some(player) || agent == 0 || agent == before {
            return;
        }
        if let Some(pet) = self
            .party_host
            .controlled()
            .and_then(|c| self.qol_pet_of(c))
            .filter(|p| p.mode != eden_client::qol::pet_hotkey::FIGHT)
        {
            tracing::info!(pet = pet.agent, "pet to Fight (CtoS 21) sent");
            self.requests
                .push(WorldRequest::game(GameOrder::CommandAiMode {
                    agent: pet.agent,
                    mode: eden_client::qol::pet_hotkey::FIGHT,
                }));
        }
        for hero in self.party_host.my_heroes() {
            tracing::info!(
                hero,
                agent,
                "hero locked on the called target (CtoS 22) sent"
            );
            self.requests
                .push(WorldRequest::game(GameOrder::CommandAiPriorityTarget {
                    agent: hero,
                    target: agent,
                }));
        }
    }
}

#[cfg(test)]
mod tests {
    use eden_client::game_order::GameOrder;
    use eden_client::inventory::ItemOrder;
    use eden_client::options::{EdenPref, PrefId};
    use eden_client::session::flow::mock::{MOCK_PLAYER_AGENT, MOCK_PLAYER_ID};
    use eden_ui::game::{ScaleInputs, Tree, UiScale, UiScaleLevel};

    use super::super::{WorldRequest, WorldUi};

    /// With "Automatically lock heroes and pets onto your called
    /// target" on, my call locks each of my heroes on the target (`CtoS
    /// 22`); off, or another player's call, or the same target again:
    /// nothing. Fails when the switch or the caller test is dropped.
    #[test]
    fn my_call_locks_my_heroes_on_the_target_with_the_switch() {
        let res = eden_ui::game::test_support::resources();
        let mut tree = Tree::new(UiScale::new(
            ScaleInputs::desktop(UiScaleLevel::Normal),
            &res.heights(0),
            [1280, 800],
        ));
        let mut ui = WorldUi::default();
        ui.party_host.pump(
            &mut tree,
            eden_feeds::party_feed::mock_party(MOCK_PLAYER_AGENT.0),
        );
        let heroes = ui.party_host.my_heroes();
        assert!(!heroes.is_empty(), "the mock party has heroes");
        let locks = |ui: &mut WorldUi| -> Vec<(u32, u32)> {
            ui.take_requests()
                .into_iter()
                .filter_map(|r| match r {
                    WorldRequest::Item(ItemOrder::Game(GameOrder::CommandAiPriorityTarget {
                        agent,
                        target,
                    })) => Some((agent, target)),
                    _ => None,
                })
                .collect()
        };
        assert_ne!(
            ui.options.pref(PrefId::Eden(EdenPref::LockAlliesOnCall)),
            0,
            "on by default (GWToolbox's default)"
        );
        ui.options
            .set_pref(PrefId::Eden(EdenPref::LockAlliesOnCall), 0);
        ui.qol_assist(MOCK_PLAYER_ID, 900);
        assert!(locks(&mut ui).is_empty(), "off");
        ui.options
            .set_pref(PrefId::Eden(EdenPref::LockAlliesOnCall), 1);
        ui.qol_assist(MOCK_PLAYER_ID, 901);
        let want: Vec<(u32, u32)> = heroes.iter().map(|&h| (h, 901)).collect();
        assert_eq!(locks(&mut ui), want);
        ui.qol_assist(MOCK_PLAYER_ID, 901);
        assert!(locks(&mut ui).is_empty(), "the same target");
        ui.qol_assist(MOCK_PLAYER_ID.wrapping_add(1), 902);
        assert!(locks(&mut ui).is_empty(), "another player's call");
    }
}
