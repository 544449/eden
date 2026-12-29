//! GWToolbox's name tag colours (`GameSettings.cpp` `OnAgentNameTag`, on
//! `kShowAgentNameTag` and `kSetAgentNameTagAttribs`): a tag takes the
//! text colour of the first Agent Appearance rule matching its agent that
//! sets one (`AgentAppearanceWindow::ApplyNameTagColor`, the rule's
//! `override_text_color`); no such rule leaves the client's colour.
//!
//! GWToolbox's earlier per-category picks (`nametag_color_*`) and its
//! friend tag colour (`friend_name_tag_*`) are gone; its default rules set
//! no text colour, so out of the box every tag keeps the client's colour.
//! Eden's old keys are dropped unread, as GWToolbox erases its own
//! (`crate::options` `ERASED_KEYS`).
//!
//! Source: GWToolbox++ `GameSettings.cpp`, `AgentAppearanceWindow.cpp`
//! (`origin/dev` `f94bbb64e`).

use crate::agent_text::{NameEvent, NameMessage};
use crate::qol::agent_appearance::Rule;

/// `ApplyNameTagColor`: the first of `matches` (in rule order) with a text
/// colour, its colour.
#[must_use]
pub fn tag_colour(matches: &[&Rule]) -> Option<u32> {
    matches
        .iter()
        .find(|r| r.override_text_color)
        .map(|r| r.color_text)
}

/// A show or update message in `colour(agent)` where that answers; a hide,
/// and a tag no rule colours, pass unchanged.
#[must_use]
pub fn recolour_event(event: NameEvent, colour: impl Fn(u32) -> Option<u32>) -> NameEvent {
    let on = |m: NameMessage| NameMessage {
        colour: colour(m.agent).unwrap_or(m.colour),
        ..m
    };
    match event {
        NameEvent::Show(m) => NameEvent::Show(on(m)),
        NameEvent::Update(m) => NameEvent::Update(on(m)),
        NameEvent::Hide(agent) => NameEvent::Hide(agent),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent_text::TagState;
    use crate::qol::agent_appearance::{AgentType, MatchKey, Rules, default_rules, relation};
    use crate::ui_strings::WireText;

    fn message(agent: u32, colour: u32) -> NameMessage {
        NameMessage {
            agent,
            backing: true,
            clickable: true,
            name: WireText::from_wire(vec![0x8102]),
            state: TagState::of(0),
            colour,
            style: 0,
            effects: 0,
        }
    }

    fn colour_of(rules: &Rules, key: &MatchKey) -> Option<u32> {
        tag_colour(&rules.matches(key))
    }

    /// GWToolbox's seeded rules colour no tag: every category keeps the
    /// client's colour. **Fails if** a default rule gains a text colour.
    #[test]
    fn the_default_rules_colour_no_tag() {
        let rules = Rules::compile(default_rules(100.0), 0, false);
        for kind in [
            AgentType::Npc,
            AgentType::Player,
            AgentType::Gadget,
            AgentType::Item,
        ] {
            for allegiance in [None, Some(1), Some(3), Some(4), Some(6)] {
                for relations in [0, relation::ME, relation::FRIEND] {
                    let key = MatchKey {
                        kind,
                        allegiance,
                        relations,
                        ..MatchKey::default()
                    };
                    assert_eq!(colour_of(&rules, &key), None, "{key:?}");
                }
            }
        }
    }

    /// The first matching rule with a text colour wins; a rule for friends
    /// colours a friend's tag only (GWToolbox's replacement of the friend
    /// tag colour); a hide passes. **Fails if** a later rule overrides an
    /// earlier one, a rule without the override colours, or the relation is
    /// ignored.
    #[test]
    fn the_first_matching_rule_with_a_text_colour_wins() {
        use crate::qol::agent_appearance::{Relation, allegiance_bit, type_bit};
        let mut rules = default_rules(100.0);
        let friends = Rule {
            override_text_color: true,
            color_text: 0xff60_60ff,
            relation: Relation::Friend,
            agent_types: type_bit(AgentType::Player),
            ..Rule::default()
        };
        let unset = Rule {
            override_text_color: false,
            color_text: 0xff11_1111,
            ..Rule::default()
        };
        let enemies = Rule {
            override_text_color: true,
            color_text: 0xffff_00ff,
            allegiances: allegiance_bit(3),
            agent_types: type_bit(AgentType::Npc),
            ..Rule::default()
        };
        let later = Rule {
            color_text: 0xff00_ffff,
            ..enemies.clone()
        };
        rules.splice(0..0, [unset, friends, enemies, later]);
        let rules = Rules::compile(rules, 0, false);
        let friend = MatchKey {
            kind: AgentType::Player,
            relations: relation::FRIEND,
            ..MatchKey::default()
        };
        let stranger = MatchKey {
            relations: 0,
            ..friend
        };
        let enemy = MatchKey {
            kind: AgentType::Npc,
            allegiance: Some(3),
            ..MatchKey::default()
        };
        assert_eq!(colour_of(&rules, &friend), Some(0xff60_60ff));
        assert_eq!(colour_of(&rules, &enemy), Some(0xffff_00ff));
        assert_eq!(
            colour_of(&rules, &stranger),
            None,
            "players only by relation"
        );
        let colour = |a: u32| (a == 7).then_some(0xff60_60ff);
        assert_eq!(
            recolour_event(NameEvent::Show(message(7, 1)), colour),
            NameEvent::Show(message(7, 0xff60_60ff))
        );
        assert_eq!(
            recolour_event(NameEvent::Update(message(8, 1)), colour),
            NameEvent::Update(message(8, 1))
        );
        assert_eq!(
            recolour_event(NameEvent::Hide(7), colour),
            NameEvent::Hide(7)
        );
    }
}
