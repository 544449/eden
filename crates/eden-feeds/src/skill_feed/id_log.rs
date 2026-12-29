//! An opt-in log of skill ids a bar does not hold: with [`ENV`] set (any
//! value) every skill message and every skill order of the player that names
//! a skill not on the addressed agent's bar is logged with the bar's ids,
//! before the message changes the bar. Off by default; an agent with no bar
//! is not logged.

use std::sync::OnceLock;

use eden_client::skillbar::{HOT_KEYS, HotKeyState, SkillId, SkillbarCommand, SkillbarEvent};
use eden_client::world::AgentId;

/// The switch: set to any value to log.
pub(crate) const ENV: &str = "EDEN_SKILL_ID_LOG";

/// Whether [`ENV`] is set (read once).
fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os(ENV).is_some())
}

/// The agent a message addresses and the skills it names (empty ids left
/// out); `None` for a message that names no skill.
fn named(event: &SkillbarEvent) -> Option<(AgentId, Vec<SkillId>)> {
    let (agent, skills) = match *event {
        SkillbarEvent::HotKeys {
            agent,
            count,
            skills,
            ..
        } => {
            let n = usize::try_from(count).unwrap_or(HOT_KEYS).min(HOT_KEYS);
            (agent, skills.get(..n).unwrap_or_default().to_vec())
        }
        SkillbarEvent::HotKey { agent, skill, .. }
        | SkillbarEvent::Prioritize { agent, skill, .. }
        | SkillbarEvent::AdrenalineSet { agent, skill, .. }
        | SkillbarEvent::AdrenalineSpend { agent, skill, .. }
        | SkillbarEvent::OrderCancel { agent, skill, .. }
        | SkillbarEvent::OrderComplete { agent, skill, .. }
        | SkillbarEvent::OrderIssue { agent, skill, .. }
        | SkillbarEvent::Recharge { agent, skill, .. }
        | SkillbarEvent::RechargeComplete { agent, skill, .. }
        | SkillbarEvent::RechargePerm { agent, skill, .. }
        | SkillbarEvent::RechargeSet { agent, skill, .. } => (agent, vec![skill]),
        SkillbarEvent::ClientFlags { .. }
        | SkillbarEvent::Combo { .. }
        | SkillbarEvent::DisableAi { .. }
        | SkillbarEvent::DisableAiBits { .. }
        | SkillbarEvent::Unprioritize { .. }
        | SkillbarEvent::AdrenalineBoost { .. }
        | SkillbarEvent::AdrenalineClear { .. }
        | SkillbarEvent::Unreport { .. }
        | SkillbarEvent::Disconnect => return None,
    };
    let skills: Vec<SkillId> = skills.into_iter().filter(|s| !s.is_none()).collect();
    Some((agent, skills))
}

/// The skills of `named` that `bar` does not hold, in order.
fn foreign(bar: &[SkillId; HOT_KEYS], named: &[SkillId]) -> Vec<u32> {
    named
        .iter()
        .filter(|s| !bar.contains(s))
        .map(|s| s.0)
        .collect()
}

/// `agent`'s bar ids, when it has a bar.
fn bar_ids(state: &HotKeyState, agent: AgentId) -> Option<[SkillId; HOT_KEYS]> {
    state
        .bar(agent)
        .map(|bar| bar.slots().map(|slot| slot.skill))
}

/// What to log for `event` on `state`: the agent, the foreign ids and the
/// bar's ids; `None` when every id is on the bar.
fn message_line(
    state: &HotKeyState,
    event: &SkillbarEvent,
) -> Option<(u32, Vec<u32>, [u32; HOT_KEYS])> {
    let (agent, skills) = named(event)?;
    let bar = bar_ids(state, agent)?;
    let off = foreign(&bar, &skills);
    (!off.is_empty()).then(|| (agent.0, off, bar.map(|s| s.0)))
}

/// Logs `event` when it names a skill not on its agent's bar ([`ENV`] set).
pub(super) fn message(state: &HotKeyState, event: &SkillbarEvent) {
    if !enabled() {
        return;
    }
    if let Some((agent, off, bar)) = message_line(state, event) {
        tracing::info!(
            agent,
            message = event.name(),
            ?off,
            ?bar,
            "skill id log: a skill message names a skill not on the bar"
        );
    }
}

/// What to log for the player's `command` on `player`'s bar.
fn order_line(
    state: &HotKeyState,
    player: AgentId,
    command: &SkillbarCommand,
) -> Option<(u32, [u32; HOT_KEYS])> {
    let (SkillbarCommand::OrderSkill { skill, .. }
    | SkillbarCommand::OrderAttackSkill { skill, .. }) = *command
    else {
        return None;
    };
    let bar = bar_ids(state, player)?;
    (!bar.contains(&skill)).then(|| (skill.0, bar.map(|s| s.0)))
}

/// Logs the player's skill order when its skill is not on the bar ([`ENV`]
/// set).
pub(super) fn order(state: &HotKeyState, player: Option<AgentId>, command: &SkillbarCommand) {
    if !enabled() {
        return;
    }
    if let Some((skill, bar)) = player.and_then(|p| order_line(state, p, command)) {
        tracing::info!(
            skill,
            ?bar,
            "skill id log: the player's skill order names a skill not on the bar"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eden_client::skillbar::state::ApplyContext;

    const PLAYER: AgentId = AgentId(11);

    /// A state whose player bar holds skills 1..=8.
    fn state() -> HotKeyState {
        let mut state = HotKeyState::new();
        let ctx = ApplyContext {
            now_ms: 0,
            player_agent: Some(PLAYER),
            controlled: Some(PLAYER),
            defer_latch: false,
        };
        let skills = [1, 2, 3, 4, 5, 6, 7, 8].map(SkillId);
        let setup = SkillbarEvent::HotKeys {
            agent: PLAYER,
            count: 8,
            skills,
            copies: [0; HOT_KEYS],
            flag: 1,
        };
        let rows = eden_client::skill::SkillData::default();
        state
            .apply(setup, &ctx, &rows, &mut Vec::new())
            .expect("a bar");
        state
    }

    /// A recharge, a cast complete and a bar setup naming a skill the bar
    /// lacks are logged with the bar's ids; one naming a held skill, or an
    /// agent with no bar, is not. The player's order likewise.
    #[test]
    fn a_skill_not_on_the_bar_is_logged_with_the_bar() {
        let state = state();
        let bar = [1, 2, 3, 4, 5, 6, 7, 8];
        let recharge = |agent, skill| SkillbarEvent::Recharge {
            agent,
            skill: SkillId(skill),
            copy: 0,
            seconds: 4,
        };
        assert_eq!(
            message_line(&state, &recharge(PLAYER, 2885)),
            Some((PLAYER.0, vec![2885], bar))
        );
        assert_eq!(message_line(&state, &recharge(PLAYER, 3)), None);
        assert_eq!(message_line(&state, &recharge(AgentId(99), 2885)), None);
        let complete = SkillbarEvent::OrderComplete {
            agent: PLAYER,
            skill: SkillId(2886),
            copy: 0,
        };
        assert_eq!(
            message_line(&state, &complete),
            Some((PLAYER.0, vec![2886], bar))
        );
        let setup = SkillbarEvent::HotKeys {
            agent: PLAYER,
            count: 8,
            skills: [1, 2, 3, 4, 5, 6, 7, 2887].map(SkillId),
            copies: [0; HOT_KEYS],
            flag: 0,
        };
        assert_eq!(
            message_line(&state, &setup),
            Some((PLAYER.0, vec![2887], bar))
        );
        let order = |skill| SkillbarCommand::OrderSkill {
            skill: SkillId(skill),
            copy: 0,
            target: AgentId(0),
            alert: false,
        };
        assert_eq!(order_line(&state, PLAYER, &order(2888)), Some((2888, bar)));
        assert_eq!(order_line(&state, PLAYER, &order(5)), None);
    }
}
