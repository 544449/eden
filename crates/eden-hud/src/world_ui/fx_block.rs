//! GWToolbox's consumable effect blocks
//! (`eden_client::consumable_fx`) on the link's stat messages, before the
//! party bars and the HUD's cast feed see them: a dropped `0x15` notify or
//! `161` point effect is never queued, so its model and sound never play.
//! Wiring only.
//!
//! Your own `241` status word without the weapon spell
//! skin bit (`eden_client::agent_model::weapon_skin::strip_own`).
//!
//! Your own drunk emotes (`0x16`) played as nothing
//! (`eden_client::pcons::suppress::drunk_emote`).

use eden_client::agent_model::weapon_skin::strip_own;
use eden_client::consumable_fx::{FxRules, drops_effect_point, drops_notify};
use eden_client::options::{EdenPref, PrefId};
use eden_link::game::ItemMessage;

/// [`filter`] and [`strip_skin`] with the world UI's controlled agent and
/// Options prefs.
pub(super) fn for_ui(messages: Vec<ItemMessage>, ui: &super::WorldUi) -> Vec<ItemMessage> {
    let prefs = ui.options.prefs();
    let controlled = ui.party_host.controlled();
    let no_skin = prefs.on(PrefId::Eden(EdenPref::BlockWeaponSkin));
    let no_drunk = prefs.on(PrefId::Eden(EdenPref::PconsHideDrunkEmotes));
    let messages = strip_skin(
        filter(messages, controlled, prefs.fx_rules()),
        controlled,
        no_skin,
    );
    sober(messages, controlled, no_drunk)
}

/// Each dword notify through
/// [`eden_client::pcons::suppress::drunk_emote`].
fn sober(mut messages: Vec<ItemMessage>, controlled: Option<u32>, on: bool) -> Vec<ItemMessage> {
    if !on {
        return messages;
    }
    for m in &mut messages {
        if let ItemMessage::AgentNotify {
            id,
            agent,
            value,
            float: false,
            ..
        } = m
        {
            *value = eden_client::pcons::suppress::drunk_emote(*id, *agent, *value, controlled, on);
        }
    }
    messages
}

/// Each `241` (not `240`: GWToolbox hooks `AgentState` only) for
/// `controlled` with the skin bit cleared while `on`.
fn strip_skin(
    mut messages: Vec<ItemMessage>,
    controlled: Option<u32>,
    on: bool,
) -> Vec<ItemMessage> {
    if !on {
        return messages;
    }
    for m in &mut messages {
        if let ItemMessage::AgentStatus {
            agent,
            status,
            init: false,
        } = m
        {
            *status = strip_own(*status, *agent, controlled, on);
        }
    }
    messages
}

/// `messages` less the effects `rules` block (`controlled`: your agent).
fn filter(messages: Vec<ItemMessage>, controlled: Option<u32>, rules: FxRules) -> Vec<ItemMessage> {
    if rules == FxRules::default() {
        return messages;
    }
    messages
        .into_iter()
        .filter(|m| match *m {
            ItemMessage::AgentNotify {
                id,
                agent,
                value,
                float: false,
                ..
            } => !drops_notify(&rules, id, agent, value, controlled),
            ItemMessage::EffectPoint { effect, .. } => {
                !drops_effect_point(&rules, u32::from(effect))
            }
            _ => true,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn notify(agent: u32, value: u32) -> ItemMessage {
        ItemMessage::AgentNotify {
            id: eden_client::consumable_fx::NOTIFY_EFFECT_SELF,
            agent,
            src: 0,
            value,
            float: false,
        }
    }

    /// The effect blocks off (GWToolbox's default): everything passes; on, another
    /// player's tonic notify goes and yours stays. **Fails if** the
    /// filter is not applied or ignores the switch.
    #[test]
    fn a_blocked_consumable_effect_never_reaches_the_cast_feed() {
        let me = Some(7);
        let off = filter(
            vec![notify(9, 1491), notify(7, 1491)],
            me,
            FxRules::default(),
        );
        assert_eq!(off.len(), 2);
        let on = FxRules {
            tonics: true,
            ..FxRules::default()
        };
        let kept = filter(
            vec![notify(9, 1491), notify(7, 1491), notify(9, 12)],
            me,
            on,
        );
        assert_eq!(kept, vec![notify(7, 1491), notify(9, 12)]);
    }

    /// On, your own `241` loses bit `0x8000`; a `240`, another agent's
    /// word, or the switch off keep it. **Fails if** the strip is not
    /// applied, or touches a `240` or another agent.
    #[test]
    fn your_own_status_update_loses_the_weapon_skin_bit() {
        let status = |agent, init| ItemMessage::AgentStatus {
            agent,
            status: 0x8010,
            init,
        };
        let messages = vec![status(7, false), status(7, true), status(9, false)];
        let off = strip_skin(messages.clone(), Some(7), false);
        assert_eq!(off, messages);
        let on = strip_skin(messages, Some(7), true);
        assert_eq!(
            on,
            vec![
                ItemMessage::AgentStatus {
                    agent: 7,
                    status: 0x10,
                    init: false,
                },
                status(7, true),
                status(9, false),
            ]
        );
    }

    /// On, your own drunk kneel (`0x16`) reaches the cast
    /// feed as emote 0; another agent's keeps it, and nothing changes with
    /// the switch off. Fails when `sober` ignores `on`.
    #[test]
    fn your_drunk_emote_is_played_as_nothing() {
        let emote = |agent| ItemMessage::AgentNotify {
            id: eden_client::casting::notify::EMOTE,
            agent,
            src: 0,
            value: eden_client::pcons::suppress::DRUNK_EMOTES[0],
            float: false,
        };
        let messages = vec![emote(7), emote(9)];
        assert_eq!(sober(messages.clone(), Some(7), false), messages);
        let on = sober(messages, Some(7), true);
        assert!(matches!(
            on.first(),
            Some(ItemMessage::AgentNotify { value: 0, .. })
        ));
        assert_eq!(on.get(1), Some(&emote(9)));
    }
}
