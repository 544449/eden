//! GWToolbox's `/disableheroskill <hero_index (1-7)> <slot (1-8)>
//! [1|0]` (`ChatCommands.cpp` `CmdDisableHeroSkill` 954–970) over GWCA's
//! `PartyMgr::SetHeroSkillDisabled`.
//!
//! The order is `CtoS 25 {hero, slot}` with no state: a toggle. The server's
//! answer is `StoC 100 CommandHotKeyDisableAi` (one slot) / `101 …Bits` (the
//! word), kept by `skillbar::state` (`HotKeyBar::ai_disabled_bits`). GWCA sends
//! the toggle only when the bit differs from the asked state, and nothing
//! without the hero's bar.

/// One parsed command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DisableHeroSkill {
    /// `hero_index`, 1..=7.
    pub hero: u32,
    /// `slot`, 1..=8.
    pub slot: u8,
    /// `1` disable, `0` enable, `None` toggle.
    pub disabled: Option<bool>,
}

/// The words after the command; `None`: the syntax line.
#[must_use]
pub fn parse(args: &[String]) -> Option<DisableHeroSkill> {
    let num = |i: usize| {
        args.get(i)
            .and_then(|a| crate::qol::dialog::parse_uint(a, 10))
    };
    let hero = num(0).filter(|h| (1..=7).contains(h))?;
    let slot = num(1).filter(|s| (1..=8).contains(s))?;
    let disabled = match args.get(2) {
        None => None,
        Some(_) => Some(num(2).filter(|&f| f <= 1)? != 0),
    };
    Some(DisableHeroSkill {
        hero,
        slot: u8::try_from(slot).ok()?,
        disabled,
    })
}

/// Whether `CtoS 25` goes for 1-based `slot` of a bar whose disabled word is
/// `bits` (`None`: no bar): the asked state (or the toggle of the current
/// one; GWToolbox asks "disabled" without a bar) differs from the bit.
#[must_use]
pub fn sends(bits: Option<u32>, slot: u8, disabled: Option<bool>) -> bool {
    let Some(bits) = bits else {
        return false;
    };
    let current = bits.wrapping_shr(u32::from(slot.saturating_sub(1))) & 1 != 0;
    disabled.unwrap_or(!current) != current
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(s: &str) -> Vec<String> {
        s.split_whitespace().map(str::to_owned).collect()
    }

    /// The syntax bounds, the toggle and the differ check. Fails when it sends
    /// while the bit already matches.
    #[test]
    fn disable_hero_skill_parses_and_sends_only_a_change() {
        assert_eq!(
            parse(&words("2 3 1")),
            Some(DisableHeroSkill {
                hero: 2,
                slot: 3,
                disabled: Some(true)
            })
        );
        assert_eq!(parse(&words("2 3")).map(|d| d.disabled), Some(None));
        assert_eq!(parse(&words("8 3")), None);
        assert_eq!(parse(&words("1 9")), None);
        assert_eq!(parse(&words("1 2 5")), None);
        assert_eq!(parse(&words("1")), None);
        assert!(sends(Some(0), 3, Some(true)));
        assert!(!sends(Some(0b100), 3, Some(true)));
        assert!(sends(Some(0b100), 3, None));
        assert!(!sends(None, 3, Some(true)));
    }
}
