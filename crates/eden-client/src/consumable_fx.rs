//! GWToolbox's "Disable animation and sound from consumables" — tonics,
//! sweets, bottle rockets, party poppers, snowman summoners and fireworks
//! (`GameSettings.cpp` 1974-1988, `origin/dev` `090f4ef59`). A blocked effect
//! is never queued, so neither its model nor its sound plays.
//!
//! | GWToolbox | Here |
//! |---|---|
//! | `ShouldBlockEffect(effect_id)` (`:870-893`): 1292-1303 and 1685-1687 fireworks; 905 snowman summoner; 1688 bottle rocket; 1689 party popper; 758, 2063, 1176 sweets; 1491 tonic | [`blocked`] |
//! | `OnAgentEffect` (`:2233-2238`): a `GenericValue` id 21 (`0x15`, `(agent, agent, value)`) for any agent but your own | [`drops_notify`] |
//! | `OnPlayEffect` (`:895-898`): `StoC 161` (`PlayEffect`, Eden's `NotifyEffectPoint`), any agent | [`drops_effect_point`] |
//! | Defaults all `false` (`GameSettings.h:125-130`) | [`FxRules`] |
//!
//! GWToolbox's help text says "Only applies to other players" for tonics,
//! sweets, rockets and snowmen; that is `OnAgentEffect`'s own-agent test, and
//! `OnPlayEffect` has none, so a point effect of yours is blocked too: as
//! GWToolbox does. Its `case 11:` falls through into `OnAgentEffect` (a
//! missing `break`); Eden does not port the fall-through (an `0x0B` value is an
//! NPC bang, not an effect).
//!
//! Source: rules and ids transcribed from GWToolbox++ (MIT).

/// Character notify `0x15`: an effect, `(agent, agent, value)`.
pub const NOTIFY_EFFECT_SELF: u32 = 0x15;

/// The six switches.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "GWToolbox's own independent switches"
)]
pub struct FxRules {
    /// `block_transmogrify_effect`: tonics.
    pub tonics: bool,
    /// `block_sugar_rush_effect`: sweets.
    pub sweets: bool,
    /// `block_bottle_rockets`.
    pub bottle_rockets: bool,
    /// `block_party_poppers`.
    pub party_poppers: bool,
    /// `block_snowman_summoner`.
    pub snowmen: bool,
    /// `block_fireworks`.
    pub fireworks: bool,
}

/// `ShouldBlockEffect(effect)`.
#[must_use]
pub const fn blocked(rules: &FxRules, effect: u32) -> bool {
    match effect {
        1292..=1303 | 1685..=1687 => rules.fireworks,
        905 => rules.snowmen,
        1688 => rules.bottle_rockets,
        1689 => rules.party_poppers,
        // Chocolate bunny; fruitcake, sugary blue drink; delicious cake.
        758 | 2063 | 1176 => rules.sweets,
        1491 => rules.tonics,
        _ => false,
    }
}

/// `OnAgentEffect`: whether the notify `id` for `agent` with `value`
/// is dropped (`controlled`: your own agent, never dropped).
#[must_use]
pub fn drops_notify(
    rules: &FxRules,
    id: u32,
    agent: u32,
    value: u32,
    controlled: Option<u32>,
) -> bool {
    id == NOTIFY_EFFECT_SELF && Some(agent) != controlled && blocked(rules, value)
}

/// `OnPlayEffect`: whether `161`'s `effect` is dropped.
#[must_use]
pub const fn drops_effect_point(rules: &FxRules, effect: u32) -> bool {
    blocked(rules, effect)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all() -> FxRules {
        FxRules {
            tonics: true,
            sweets: true,
            bottle_rockets: true,
            party_poppers: true,
            snowmen: true,
            fireworks: true,
        }
    }

    /// `ShouldBlockEffect`: each id under its own switch; off (the default)
    /// nothing. **Fails if** an id moves or a range end is lost.
    #[test]
    fn each_consumable_effect_is_under_its_switch() {
        /// Turns one switch on.
        type Switch = fn(&mut FxRules);
        let off = FxRules::default();
        let cases: [(u32, Switch); 11] = [
            (1292, |r| r.fireworks = true),
            (1303, |r| r.fireworks = true),
            (1685, |r| r.fireworks = true),
            (1687, |r| r.fireworks = true),
            (905, |r| r.snowmen = true),
            (1688, |r| r.bottle_rockets = true),
            (1689, |r| r.party_poppers = true),
            (758, |r| r.sweets = true),
            (2063, |r| r.sweets = true),
            (1176, |r| r.sweets = true),
            (1491, |r| r.tonics = true),
        ];
        for (effect, on) in cases {
            assert!(!blocked(&off, effect), "{effect}: off");
            let mut rules = off;
            on(&mut rules);
            assert!(blocked(&rules, effect), "{effect}: its switch");
        }
        for effect in [1291, 1304, 1684, 1690, 904, 151] {
            assert!(!blocked(&all(), effect), "{effect}: not a consumable");
        }
    }

    /// `OnAgentEffect` drops another agent's `0x15` only; `OnPlayEffect`
    /// drops a point effect whoever's. **Fails if** your own effect is
    /// dropped or another notify id is.
    #[test]
    fn other_agents_effects_and_point_effects_are_dropped() {
        let rules = all();
        let me = Some(7);
        assert!(drops_notify(&rules, NOTIFY_EFFECT_SELF, 9, 1491, me));
        assert!(
            !drops_notify(&rules, NOTIFY_EFFECT_SELF, 7, 1491, me),
            "yours"
        );
        assert!(
            !drops_notify(&rules, 0x14, 9, 1491, me),
            "0x14 is not hooked"
        );
        assert!(!drops_notify(
            &FxRules::default(),
            NOTIFY_EFFECT_SELF,
            9,
            1491,
            me
        ));
        assert!(drops_effect_point(&rules, 1689));
        assert!(!drops_effect_point(&rules, 151));
    }
}
