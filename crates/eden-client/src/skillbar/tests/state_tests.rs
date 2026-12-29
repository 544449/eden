//! `StoC` → state, one test per row of the state table, plus
//! malformed messages.

use super::super::state::{
    ApplyContext, HotKeyState, RECHARGE_PERMANENT, RECHARGE_READY, REMAINING_HELD,
    REMAINING_PERMANENT, Slot,
};
use super::super::{NO_PRIORITY, SkillId, SkillRow, SkillbarError, SkillbarEvent, UiEvent};
use super::Table;
use crate::world::AgentId;

pub(super) const ME: AgentId = AgentId(16);
pub(super) const HERO: AgentId = AgentId(40);
pub(super) const NOW: u32 = 100_000;

pub(super) fn ctx(now_ms: u32) -> ApplyContext {
    ApplyContext {
        now_ms,
        player_agent: Some(ME),
        controlled: Some(ME),
        defer_latch: false,
    }
}

pub(super) fn table() -> Table {
    let row = |adrenaline| SkillRow {
        kind: 5,
        adrenaline,
        recharge: 20,
        ..SkillRow::default()
    };
    Table(vec![
        (842, row(0)),
        (223, row(100)),
        (330, row(50)),
        (7, row(0)),
    ])
}

pub(super) fn skills(ids: [u32; 8]) -> [SkillId; 8] {
    ids.map(SkillId)
}

/// A bar created by a full `218` (flag 1).
pub(super) fn state_with(agent: AgentId, ids: [u32; 8]) -> HotKeyState {
    let mut s = HotKeyState::new();
    let mut out = Vec::new();
    s.apply(
        SkillbarEvent::HotKeys {
            agent,
            count: 8,
            skills: skills(ids),
            copies: [0; 8],
            flag: 1,
        },
        &ctx(NOW),
        &table(),
        &mut out,
    )
    .expect("create bar");
    s
}

fn apply(s: &mut HotKeyState, ev: SkillbarEvent, now: u32) -> Vec<UiEvent> {
    let mut out = Vec::new();
    s.apply(ev, &ctx(now), &table(), &mut out).expect("apply");
    out
}

fn slot(s: &HotKeyState, agent: AgentId, i: usize) -> Slot {
    *s.bar(agent).and_then(|b| b.slot(i)).expect("slot")
}

const BAR: [u32; 8] = [842, 223, 330, 0, 0, 0, 0, 7];

#[test]
fn hot_keys_218_without_a_record_and_flag_0_creates_nothing() {
    let mut s = HotKeyState::new();
    let out = apply(
        &mut s,
        SkillbarEvent::HotKeys {
            agent: ME,
            count: 8,
            skills: skills(BAR),
            copies: [0; 8],
            flag: 0,
        },
        NOW,
    );
    assert!(s.bar(ME).is_none());
    assert_eq!(out, []);
}

#[test]
fn hot_keys_218_flag_0_carries_slots_forward_by_skill_and_copy() {
    let mut s = state_with(ME, BAR);
    apply(
        &mut s,
        SkillbarEvent::Recharge {
            agent: ME,
            skill: SkillId(223),
            copy: 0,
            seconds: 10,
        },
        NOW,
    );
    // Swap 223 into slot 5: its recharge travels with it.
    let out = apply(
        &mut s,
        SkillbarEvent::HotKeys {
            agent: ME,
            count: 8,
            skills: skills([842, 0, 330, 0, 0, 223, 0, 7]),
            copies: [0; 8],
            flag: 0,
        },
        NOW,
    );
    assert_eq!(slot(&s, ME, 5).recharge_until_ms, NOW + 10_000);
    assert_eq!(slot(&s, ME, 1), Slot::default());
    assert_eq!(out, vec![UiEvent::HotKeys { agent: ME }]);
}

/// The carry-over takes the lower bound only on an exact
/// `(skill, copy)` match — a skill new to the bar does not inherit the slot
/// that sorts after it (here 330's recharge).
#[test]
fn hot_keys_218_carry_needs_the_exact_skill_and_copy() {
    /// Not on [`BAR`]; sorts just before 330.
    const NEW: u32 = 300;
    let mut s = state_with(ME, BAR);
    apply(
        &mut s,
        SkillbarEvent::Recharge {
            agent: ME,
            skill: SkillId(330),
            copy: 0,
            seconds: 10,
        },
        NOW,
    );
    apply(
        &mut s,
        SkillbarEvent::HotKeys {
            agent: ME,
            count: 8,
            skills: skills([842, 223, NEW, 0, 0, 0, 0, 7]),
            copies: [0; 8],
            flag: 0,
        },
        NOW,
    );
    let fresh = slot(&s, ME, 2);
    assert_eq!(fresh.skill, SkillId(NEW));
    assert_eq!(
        fresh.recharge_until_ms, RECHARGE_READY,
        "330's recharge stays behind"
    );
}

#[test]
fn hot_keys_218_flag_nonzero_resets_and_clamps_the_count() {
    let mut s = state_with(ME, BAR);
    apply(
        &mut s,
        SkillbarEvent::Recharge {
            agent: ME,
            skill: SkillId(223),
            copy: 0,
            seconds: 10,
        },
        NOW,
    );
    apply(
        &mut s,
        SkillbarEvent::HotKeys {
            agent: ME,
            count: 99,
            skills: skills(BAR),
            copies: [0; 8],
            flag: 1,
        },
        NOW,
    );
    assert_eq!(slot(&s, ME, 1).recharge_until_ms, 0);
    assert_eq!(slot(&s, ME, 7).skill, SkillId(7));
}

#[test]
fn hot_keys_218_writes_only_count_slots_and_resets_priority_and_ai() {
    let mut s = state_with(HERO, BAR);
    apply(
        &mut s,
        SkillbarEvent::DisableAiBits {
            agent: HERO,
            bits: 0xFF,
        },
        NOW,
    );
    apply(
        &mut s,
        SkillbarEvent::Prioritize {
            agent: HERO,
            skill: SkillId(842),
            copy: 0,
        },
        NOW,
    );
    apply(
        &mut s,
        SkillbarEvent::HotKeys {
            agent: HERO,
            count: 2,
            skills: skills(BAR),
            copies: [0; 8],
            flag: 0,
        },
        NOW,
    );
    let bar = s.bar(HERO).expect("bar");
    assert_eq!(bar.prioritized(), NO_PRIORITY);
    assert_eq!(bar.ai_disabled_bits(), 0);
    assert_eq!(bar.slot(2).map(|x| x.skill), Some(SkillId::NONE));
}

#[test]
fn hot_key_217_zeroes_the_slot_and_ignores_a_missing_record() {
    let mut s = state_with(ME, BAR);
    apply(
        &mut s,
        SkillbarEvent::Recharge {
            agent: ME,
            skill: SkillId(842),
            copy: 0,
            seconds: 5,
        },
        NOW,
    );
    let out = apply(
        &mut s,
        SkillbarEvent::HotKey {
            agent: ME,
            hot_key: 0,
            skill: SkillId(842),
            copy: 0,
        },
        NOW,
    );
    assert_eq!(slot(&s, ME, 0).recharge_until_ms, 0);
    assert_eq!(out, vec![UiEvent::HotKeys { agent: ME }]);
    let none = apply(
        &mut s,
        SkillbarEvent::HotKey {
            agent: AgentId(99),
            hot_key: 0,
            skill: SkillId(1),
            copy: 0,
        },
        NOW,
    );
    assert_eq!(none, []);
    assert!(s.bar(AgentId(99)).is_none());
}

#[test]
fn hot_key_217_past_slot_7_is_malformed_and_changes_nothing() {
    let mut s = state_with(ME, BAR);
    let before = s.clone();
    let mut out = Vec::new();
    let r = s.apply(
        SkillbarEvent::HotKey {
            agent: ME,
            hot_key: 8,
            skill: SkillId(1),
            copy: 0,
        },
        &ctx(NOW),
        &table(),
        &mut out,
    );
    assert_eq!(r, Err(SkillbarError::Malformed("SkillHotKey")));
    assert_eq!(s, before);
}

#[test]
fn recharge_229_seeds_an_absolute_deadline_and_clears_adrenaline() {
    let mut s = state_with(ME, BAR);
    apply(
        &mut s,
        SkillbarEvent::AdrenalineSet {
            agent: ME,
            skill: SkillId(223),
            copy: 0,
            value: 50,
        },
        NOW,
    );
    let out = apply(
        &mut s,
        SkillbarEvent::Recharge {
            agent: ME,
            skill: SkillId(223),
            copy: 0,
            seconds: 8,
        },
        NOW,
    );
    let sl = slot(&s, ME, 1);
    assert_eq!(sl.recharge_until_ms, NOW + 8000);
    assert_eq!((sl.adrenaline_pending, sl.adrenaline_displayed), (0, 0));
    assert_eq!(
        out,
        vec![
            UiEvent::Adrenaline { agent: ME },
            UiEvent::Recharge {
                agent: ME,
                skill: SkillId(223),
                copy: 0,
                remaining: 8.0,
                total: 8.0
            }
        ]
    );
    assert_eq!(sl.remaining_ms(NOW + 3000), 5000);
}

/// `229` on a hero's bar broadcasts adrenaline for the
/// CONTROLLED agent, not the slot's — and only when the slot had adrenaline
/// displayed.
#[test]
fn recharge_229_names_the_controlled_agent_and_only_when_adrenaline_was_shown() {
    let recharge = |agent| SkillbarEvent::Recharge {
        agent,
        skill: SkillId(223),
        copy: 0,
        seconds: 8,
    };
    let mut s = state_with(HERO, BAR);
    apply(
        &mut s,
        SkillbarEvent::AdrenalineSet {
            agent: HERO,
            skill: SkillId(223),
            copy: 0,
            value: 50,
        },
        NOW,
    );
    let out = apply(&mut s, recharge(HERO), NOW);
    assert!(
        out.contains(&UiEvent::Adrenaline { agent: ME }),
        "the controlled agent: {out:?}"
    );
    assert!(
        !out.contains(&UiEvent::Adrenaline { agent: HERO }),
        "{out:?}"
    );

    // Nothing displayed: no adrenaline broadcast, the recharge still goes out.
    let out = apply(&mut s, recharge(HERO), NOW);
    assert!(
        !out.iter().any(|e| matches!(e, UiEvent::Adrenaline { .. })),
        "{out:?}"
    );
    assert!(out.iter().any(|e| matches!(e, UiEvent::Recharge { .. })));
}

/// `229` with 0 seconds leaves the slot ready — never an armed
/// deadline that would read `REMAINING_HELD` for ever.
#[test]
fn recharge_229_of_zero_seconds_is_ready() {
    let mut s = state_with(ME, BAR);
    apply(
        &mut s,
        SkillbarEvent::Recharge {
            agent: ME,
            skill: SkillId(223),
            copy: 0,
            seconds: 0,
        },
        NOW,
    );
    let sl = slot(&s, ME, 1);
    assert_eq!(sl.recharge_until_ms, RECHARGE_READY);
    assert_eq!(sl.remaining_ms(NOW + 1), 0, "ready, not held");
}

#[test]
fn the_deadline_dodges_both_sentinels() {
    let mut s = state_with(ME, BAR);
    // now + 1000 wraps to exactly 0.
    apply(
        &mut s,
        SkillbarEvent::Recharge {
            agent: ME,
            skill: SkillId(842),
            copy: 0,
            seconds: 1,
        },
        u32::MAX - 999,
    );
    assert_eq!(slot(&s, ME, 0).recharge_until_ms, 1);
    // now + 1000 = u32::MAX: one step on is 0, then 1.
    apply(
        &mut s,
        SkillbarEvent::Recharge {
            agent: ME,
            skill: SkillId(842),
            copy: 0,
            seconds: 1,
        },
        u32::MAX - 1000,
    );
    assert_eq!(slot(&s, ME, 0).recharge_until_ms, 1);
}

#[test]
fn remaining_holds_one_ms_until_230_arrives() {
    let mut s = state_with(ME, BAR);
    apply(
        &mut s,
        SkillbarEvent::Recharge {
            agent: ME,
            skill: SkillId(842),
            copy: 0,
            seconds: 2,
        },
        NOW,
    );
    assert_eq!(slot(&s, ME, 0).remaining_ms(NOW + 2000), REMAINING_HELD);
    assert_eq!(slot(&s, ME, 0).remaining_ms(NOW + 9000), REMAINING_HELD);
    let out = apply(
        &mut s,
        SkillbarEvent::RechargeComplete {
            agent: ME,
            skill: SkillId(842),
            copy: 0,
        },
        NOW,
    );
    assert!(out.is_empty(), "230 sends no UI message");
    assert_eq!(slot(&s, ME, 0).remaining_ms(NOW + 9000), 0);
}

#[test]
fn recharge_perm_231_is_permanent_with_an_infinite_pair() {
    let mut s = state_with(ME, BAR);
    let out = apply(
        &mut s,
        SkillbarEvent::RechargePerm {
            agent: ME,
            skill: SkillId(330),
            copy: 0,
        },
        NOW,
    );
    assert_eq!(slot(&s, ME, 2).recharge_until_ms, RECHARGE_PERMANENT);
    assert_eq!(slot(&s, ME, 2).remaining_ms(NOW), REMAINING_PERMANENT);
    assert_eq!(
        out,
        vec![UiEvent::Recharge {
            agent: ME,
            skill: SkillId(330),
            copy: 0,
            remaining: f32::INFINITY,
            total: f32::INFINITY
        }]
    );
}

#[test]
fn recharge_set_232_rounds_and_zero_remaining_is_ready() {
    let mut s = state_with(ME, BAR);
    apply(
        &mut s,
        SkillbarEvent::RechargeSet {
            agent: ME,
            skill: SkillId(842),
            copy: 0,
            total_seconds: 20,
            remaining_seconds: 2.5005,
        },
        NOW,
    );
    // 2.5005 * 1000 = 2500.5 (f32) → roundf half away → 2501.
    assert_eq!(slot(&s, ME, 0).recharge_until_ms, NOW + 2501);
    apply(
        &mut s,
        SkillbarEvent::RechargeSet {
            agent: ME,
            skill: SkillId(842),
            copy: 0,
            total_seconds: 20,
            remaining_seconds: 0.0,
        },
        NOW,
    );
    assert_eq!(slot(&s, ME, 0).recharge_until_ms, 0);
}

#[test]
fn recharge_set_232_negative_or_nan_is_malformed() {
    for bad in [-1.0_f32, f32::NAN] {
        let mut s = state_with(ME, BAR);
        let mut out = Vec::new();
        let r = s.apply(
            SkillbarEvent::RechargeSet {
                agent: ME,
                skill: SkillId(842),
                copy: 0,
                total_seconds: 20,
                remaining_seconds: bad,
            },
            &ctx(NOW),
            &table(),
            &mut out,
        );
        assert_eq!(r, Err(SkillbarError::Malformed("SkillRechargeSet")));
        assert_eq!(slot(&s, ME, 0).recharge_until_ms, 0);
    }
}

#[test]
fn adrenaline_boost_207_fills_ready_slots_capped_and_latches() {
    let mut s = state_with(ME, BAR);
    apply(
        &mut s,
        SkillbarEvent::Recharge {
            agent: ME,
            skill: SkillId(330),
            copy: 0,
            seconds: 5,
        },
        NOW,
    );
    let out = apply(
        &mut s,
        SkillbarEvent::AdrenalineBoost {
            agent: ME,
            amount: 75,
        },
        NOW,
    );
    assert_eq!(
        slot(&s, ME, 1).adrenaline_displayed,
        75,
        "under the 100 cap"
    );
    assert_eq!(
        slot(&s, ME, 2).adrenaline_pending,
        0,
        "recharging: untouched"
    );
    assert_eq!(slot(&s, ME, 0).adrenaline_pending, 0, "no cost: untouched");
    apply(
        &mut s,
        SkillbarEvent::AdrenalineBoost {
            agent: ME,
            amount: 75,
        },
        NOW,
    );
    assert_eq!(
        slot(&s, ME, 1).adrenaline_displayed,
        100,
        "capped at the cost"
    );
    assert_eq!(
        out,
        vec![
            UiEvent::AdrenalineTimer {
                agent: ME,
                seconds: 25.0
            },
            UiEvent::Adrenaline { agent: ME }
        ]
    );
}

#[test]
fn a_deferred_latch_waits_for_the_sequence_point() {
    let mut s = state_with(ME, BAR);
    let mut c = ctx(NOW);
    c.defer_latch = true;
    let mut out = Vec::new();
    s.apply(
        SkillbarEvent::AdrenalineBoost {
            agent: ME,
            amount: 25,
        },
        &c,
        &table(),
        &mut out,
    )
    .expect("boost");
    assert_eq!(slot(&s, ME, 1).adrenaline_pending, 25);
    assert_eq!(slot(&s, ME, 1).adrenaline_displayed, 0);
    assert_eq!(s.queued_latches(), 1);
    s.sequence_point(&mut out);
    assert_eq!(slot(&s, ME, 1).adrenaline_displayed, 25);
    assert_eq!(s.queued_latches(), 0);
}

#[test]
fn adrenaline_spend_210_empties_the_skill_and_drains_a_strike_elsewhere() {
    let mut s = state_with(ME, BAR);
    apply(
        &mut s,
        SkillbarEvent::AdrenalineBoost {
            agent: ME,
            amount: 40,
        },
        NOW,
    );
    apply(
        &mut s,
        SkillbarEvent::AdrenalineSpend {
            agent: ME,
            skill: SkillId(223),
            copy: 0,
        },
        NOW,
    );
    assert_eq!(slot(&s, ME, 1).adrenaline_displayed, 0);
    assert_eq!(slot(&s, ME, 2).adrenaline_displayed, 15);
    // The pending word loses the same strike as the shown one.
    assert_eq!(slot(&s, ME, 2).adrenaline_pending, 15);
    apply(
        &mut s,
        SkillbarEvent::AdrenalineSpend {
            agent: ME,
            skill: SkillId(223),
            copy: 0,
        },
        NOW,
    );
    assert_eq!(slot(&s, ME, 2).adrenaline_displayed, 0, "saturates at 0");
}

#[test]
fn adrenaline_set_and_spend_with_skill_0_are_malformed() {
    let mut s = state_with(ME, BAR);
    let mut out = Vec::new();
    let set = s.apply(
        SkillbarEvent::AdrenalineSet {
            agent: ME,
            skill: SkillId::NONE,
            copy: 0,
            value: 1,
        },
        &ctx(NOW),
        &table(),
        &mut out,
    );
    let spend = s.apply(
        SkillbarEvent::AdrenalineSpend {
            agent: ME,
            skill: SkillId::NONE,
            copy: 0,
        },
        &ctx(NOW),
        &table(),
        &mut out,
    );
    assert!(matches!(set, Err(SkillbarError::Malformed(_))));
    assert!(matches!(spend, Err(SkillbarError::Malformed(_))));
}

#[test]
fn adrenaline_clear_208_zeroes_every_slot() {
    let mut s = state_with(ME, BAR);
    apply(
        &mut s,
        SkillbarEvent::AdrenalineBoost {
            agent: ME,
            amount: 40,
        },
        NOW,
    );
    apply(&mut s, SkillbarEvent::AdrenalineClear { agent: ME }, NOW);
    assert!(
        s.bar(ME)
            .expect("bar")
            .slots()
            .iter()
            .all(|x| x.adrenaline_displayed == 0)
    );
}

#[test]
fn order_issue_228_is_ignored_for_the_own_agent_and_counted_for_others() {
    let mut s = state_with(ME, BAR);
    let mut hero = state_with(HERO, BAR);
    let issue = |agent| SkillbarEvent::OrderIssue {
        agent,
        skill: SkillId(842),
        copy: 0,
    };
    assert_eq!(apply(&mut s, issue(ME), NOW), []);
    assert!(!s.bar(ME).expect("bar").is_pending(0));
    let first = apply(&mut hero, issue(HERO), NOW);
    let second = apply(&mut hero, issue(HERO), NOW);
    assert_eq!(first.len(), 1, "broadcast on insert");
    assert!(second.is_empty(), "silent count-up");
    assert_eq!(
        hero.bar(HERO).expect("bar").pending_count(SkillId(842), 0),
        2
    );
}

#[test]
fn order_cancel_226_and_complete_227_each_count_down_once() {
    let mut s = state_with(HERO, BAR);
    let issue = SkillbarEvent::OrderIssue {
        agent: HERO,
        skill: SkillId(842),
        copy: 0,
    };
    apply(&mut s, issue, NOW);
    apply(&mut s, issue, NOW);
    let a = apply(
        &mut s,
        SkillbarEvent::OrderCancel {
            agent: HERO,
            skill: SkillId(842),
            copy: 0,
        },
        NOW,
    );
    assert_eq!(a, []);
    let b = apply(
        &mut s,
        SkillbarEvent::OrderComplete {
            agent: HERO,
            skill: SkillId(842),
            copy: 0,
        },
        NOW,
    );
    assert_eq!(
        b,
        vec![UiEvent::Pending {
            agent: HERO,
            skill: SkillId(842),
            copy: 0,
            pending: false
        }]
    );
    // An absent key: nothing.
    let c = apply(
        &mut s,
        SkillbarEvent::OrderComplete {
            agent: HERO,
            skill: SkillId(842),
            copy: 0,
        },
        NOW,
    );
    assert_eq!(c, []);
}

#[test]
fn disable_ai_100_and_bits_101_broadcast_per_changed_slot() {
    let mut s = state_with(HERO, BAR);
    let one = apply(
        &mut s,
        SkillbarEvent::DisableAi {
            agent: HERO,
            hot_key: 3,
            disabled: 1,
        },
        NOW,
    );
    assert_eq!(one.len(), 1);
    assert!(s.bar(HERO).expect("bar").ai_disabled(3));
    let bits = apply(
        &mut s,
        SkillbarEvent::DisableAiBits {
            agent: HERO,
            bits: 0b0001_0001,
        },
        NOW,
    );
    // bit 0 turned on, bit 3 turned off, bit 4 turned on.
    assert_eq!(bits.len(), 3);
}

#[test]
fn prioritize_104_by_skill_and_unprioritize_105() {
    let mut s = state_with(HERO, BAR);
    let p = |skill| SkillbarEvent::Prioritize {
        agent: HERO,
        skill: SkillId(skill),
        copy: 0,
    };
    assert_eq!(apply(&mut s, p(223), NOW).len(), 1);
    assert_eq!(s.bar(HERO).expect("bar").prioritized(), 1);
    assert!(apply(&mut s, p(223), NOW).is_empty(), "same slot: nothing");
    assert_eq!(apply(&mut s, p(842), NOW).len(), 2, "old off, new on");
    assert!(apply(&mut s, p(999), NOW).is_empty(), "not on the bar");
    assert_eq!(
        apply(&mut s, SkillbarEvent::Unprioritize { agent: HERO }, NOW).len(),
        1
    );
    assert_eq!(
        apply(&mut s, SkillbarEvent::Unprioritize { agent: HERO }, NOW),
        []
    );
}

#[test]
fn combo_92_only_for_the_own_caster() {
    let mut s = HotKeyState::new();
    let target = AgentId(77);
    let other = apply(
        &mut s,
        SkillbarEvent::Combo {
            caster: AgentId(5),
            target,
            state: 1,
        },
        NOW,
    );
    assert_eq!(other, []);
    apply(
        &mut s,
        SkillbarEvent::Combo {
            caster: ME,
            target,
            state: 2,
        },
        NOW,
    );
    assert_eq!(s.combo_state(target), 2);
    apply(
        &mut s,
        SkillbarEvent::Combo {
            caster: ME,
            target,
            state: 0,
        },
        NOW,
    );
    assert_eq!(s.combo_state(target), 0);
}

#[test]
fn unreport_drops_the_bar_and_disconnect_drops_everything() {
    let mut s = state_with(ME, BAR);
    apply(&mut s, SkillbarEvent::ClientFlags { flags: 2 }, NOW);
    apply(&mut s, SkillbarEvent::Unreport { agent: ME }, NOW);
    assert!(s.bar(ME).is_none());
    let mut s = state_with(ME, BAR);
    apply(&mut s, SkillbarEvent::ClientFlags { flags: 2 }, NOW);
    apply(&mut s, SkillbarEvent::Disconnect, NOW);
    assert!(s.is_empty());
    assert_eq!(s.client_flags(), 0);
}

#[test]
fn messages_for_an_unknown_agent_change_nothing() {
    let mut s = state_with(ME, BAR);
    let before = s.clone();
    let x = AgentId(1234);
    for ev in [
        SkillbarEvent::Recharge {
            agent: x,
            skill: SkillId(842),
            copy: 0,
            seconds: 3,
        },
        SkillbarEvent::AdrenalineBoost {
            agent: x,
            amount: 25,
        },
        SkillbarEvent::AdrenalineClear { agent: x },
        SkillbarEvent::OrderCancel {
            agent: x,
            skill: SkillId(842),
            copy: 0,
        },
        SkillbarEvent::DisableAi {
            agent: x,
            hot_key: 1,
            disabled: 1,
        },
    ] {
        assert_eq!(apply(&mut s, ev, NOW), []);
    }
    assert_eq!(s, before);
}

/// `214` on the bar: the slot of the signet's captured copy becomes the target
/// at copy 0 with nothing else kept; a later copy of the signet steps down; an
/// earlier copy and other skills stay. Fails when the later copies are not
/// stepped down.
#[test]
fn a_capture_puts_the_target_in_the_signets_slot() {
    const SIGNET: u32 = 3;
    const TARGET: u32 = 1234;
    let mut s = HotKeyState::new();
    let mut out = Vec::new();
    s.apply(
        SkillbarEvent::HotKeys {
            agent: ME,
            count: 8,
            skills: skills([SIGNET, SIGNET, SIGNET, 842, 0, 0, 0, 0]),
            copies: [0, 1, 2, 0, 0, 0, 0, 0],
            flag: 1,
        },
        &ctx(NOW),
        &table(),
        &mut out,
    )
    .expect("create bar");
    let mut out = Vec::new();
    s.on_skill_capture_complete(ME, (SkillId(TARGET), SkillId(SIGNET), 1), &mut out);
    assert_eq!(out, [UiEvent::HotKeys { agent: ME }]);
    let at = |i| {
        let x = slot(&s, ME, i);
        (x.skill.0, x.copy)
    };
    assert_eq!(at(0), (SIGNET, 0), "an earlier copy stays");
    assert_eq!(at(1), (TARGET, 0));
    assert_eq!(slot(&s, ME, 1).recharge_until_ms, RECHARGE_READY);
    assert_eq!(at(2), (SIGNET, 1), "a later copy steps down");
    assert_eq!(at(3), (842, 0));
    let mut none = Vec::new();
    s.on_skill_capture_complete(HERO, (SkillId(TARGET), SkillId(SIGNET), 0), &mut none);
    assert_eq!(none, [], "no bar");
}
