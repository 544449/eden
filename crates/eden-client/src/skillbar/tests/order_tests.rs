//! What refuses a skill order, how its target is chosen, and which targets
//! each target type takes.

use super::super::data::flag;
use super::super::order::{
    OrderContext, Refusal, Selection, TargetFacts, activate, check_target_type, is_fast_boost,
    order_skill,
};
use super::super::{MapKind, SkillId, SkillRow, SkillbarCommand, SkillbarEvent, UiEvent};
use super::Table;
use super::state_tests::{ME, NOW, ctx, state_with};
use crate::world::AgentId;

fn octx() -> OrderContext {
    OrderContext {
        map: MapKind::Explorable,
        now_ms: NOW,
        player_present: true,
        player_dead: false,
        mission_unrestricted: false,
        chapter_mask: 0b11,
    }
}

/// 842 spell (campaign 1), 223 attack, 330 type 0x11, 7 type 0, 500 campaign 4,
/// 600 type 0x12 (above 0x11: accepted), 700 stance (fast boost), 800 keeps movement.
fn rows() -> Table {
    let r = |kind, campaign, flags| SkillRow {
        kind,
        campaign,
        flags,
        target: 1,
        ..SkillRow::default()
    };
    Table(vec![
        (842, r(5, 1, 0)),
        (223, r(0x0E, 0, 0)),
        (330, r(0x11, 0, 0)),
        (7, r(0, 0, 0)),
        (500, r(5, 4, 0)),
        (600, r(0x12, 0, 0)),
        (700, r(3, 0, 0)),
        (800, r(5, 0, flag::KEEPS_MOVEMENT)),
    ])
}

const BAR: [u32; 8] = [842, 223, 330, 7, 500, 600, 700, 800];
const TARGET: AgentId = AgentId(99);

fn order(
    s: &mut super::super::HotKeyState,
    c: &OrderContext,
    hot_key: u8,
) -> Result<super::super::order::Ordered, Refusal> {
    let mut out = Vec::new();
    order_skill(s, c, &rows(), ME, hot_key, TARGET, false, &mut out)
}

#[test]
fn a_ready_spell_is_sent_as_0x46_and_marked_pending_first() {
    let mut s = state_with(ME, BAR);
    let mut out = Vec::new();
    let o = order_skill(&mut s, &octx(), &rows(), ME, 0, TARGET, true, &mut out).expect("sent");
    assert_eq!(
        o.command,
        SkillbarCommand::OrderSkill {
            skill: SkillId(842),
            copy: 0,
            target: TARGET,
            alert: true
        }
    );
    assert!(o.stop_client_control);
    assert_eq!(
        out,
        vec![UiEvent::Pending {
            agent: ME,
            skill: SkillId(842),
            copy: 0,
            pending: true
        }]
    );
}

#[test]
fn an_attack_is_sent_as_0x27() {
    let mut s = state_with(ME, BAR);
    let o = order(&mut s, &octx(), 1).expect("sent");
    assert!(matches!(
        o.command,
        SkillbarCommand::OrderAttackSkill { .. }
    ));
}

#[test]
fn each_gate_refuses_in_the_clients_order() {
    let mut s = state_with(ME, BAR);
    let mut c = octx();
    assert_eq!(order(&mut s, &c, 8), Err(Refusal::HotKeyRange));
    c.map = MapKind::Outpost;
    assert_eq!(order(&mut s, &c, 0), Err(Refusal::NotExplorable));
    c.map = MapKind::Other(2);
    assert_eq!(order(&mut s, &c, 0), Err(Refusal::NotExplorable));
    c = octx();
    c.player_present = false;
    assert_eq!(order(&mut s, &c, 0), Err(Refusal::NoPlayer));
    c = octx();
    c.player_dead = true;
    assert_eq!(order(&mut s, &c, 0), Err(Refusal::Dead));
    assert_eq!(
        order(&mut s, &octx(), 2),
        Err(Refusal::SkillType),
        "type 0x11"
    );
    assert_eq!(order(&mut s, &octx(), 3), Err(Refusal::SkillType), "type 0");
    assert_eq!(order(&mut s, &octx(), 4), Err(Refusal::Campaign));
    let mut free = octx();
    free.mission_unrestricted = true;
    assert!(
        order(&mut s, &free, 4).is_ok(),
        "template/sealed: no campaign gate"
    );
    assert!(order(&mut s, &octx(), 5).is_ok(), "type 0x12 is accepted");
}

#[test]
fn an_empty_slot_and_a_missing_bar_send_nothing() {
    let mut s = state_with(ME, [842, 0, 0, 0, 0, 0, 0, 0]);
    assert_eq!(order(&mut s, &octx(), 1), Err(Refusal::EmptySlot));
    let mut none = super::super::HotKeyState::new();
    assert_eq!(order(&mut none, &octx(), 0), Err(Refusal::EmptySlot));
}

#[test]
fn a_recharging_skill_sends_nothing_including_the_held_millisecond() {
    let mut s = state_with(ME, BAR);
    let mut out = Vec::new();
    s.apply(
        SkillbarEvent::Recharge {
            agent: ME,
            skill: SkillId(842),
            copy: 0,
            seconds: 1,
        },
        &ctx(NOW),
        &rows(),
        &mut out,
    )
    .expect("recharge");
    assert_eq!(order(&mut s, &octx(), 0), Err(Refusal::Recharging));
    let mut later = octx();
    later.now_ms = NOW + 60_000;
    assert_eq!(
        order(&mut s, &later, 0),
        Err(Refusal::Recharging),
        "1 ms hold"
    );
}

#[test]
fn no_energy_range_or_adrenaline_gate_exists() {
    // An adrenal skill with nothing charged is still sent: the server refuses.
    let mut s = state_with(ME, BAR);
    let r = Table(vec![(
        842,
        SkillRow {
            kind: 0x0E,
            adrenaline: 200,
            target: 1,
            ..SkillRow::default()
        },
    )]);
    let mut out = Vec::new();
    assert!(order_skill(&mut s, &octx(), &r, ME, 0, TARGET, false, &mut out).is_ok());
}

#[test]
fn fast_boost_and_flag_0x800000_keep_client_movement() {
    for t in [3, 0xF, 0x10, 0x14] {
        assert!(is_fast_boost(t), "{t:#x}");
    }
    for t in [0, 1, 5, 0xE, 0x11, 0x13, 0x15, 31, 32, 0xFFFF_FFFF] {
        assert!(!is_fast_boost(t), "{t:#x}");
    }
    let mut s = state_with(ME, BAR);
    assert!(
        !order(&mut s, &octx(), 6)
            .expect("stance")
            .stop_client_control
    );
    assert!(!order(&mut s, &octx(), 7).expect("flag").stop_client_control);
}

#[test]
fn two_presses_count_pending_twice_with_one_broadcast() {
    let mut s = state_with(ME, BAR);
    let mut out = Vec::new();
    order_skill(&mut s, &octx(), &rows(), ME, 0, TARGET, false, &mut out).expect("1");
    order_skill(&mut s, &octx(), &rows(), ME, 0, TARGET, false, &mut out).expect("2");
    assert_eq!(out.len(), 1);
    assert_eq!(s.bar(ME).expect("bar").pending_count(SkillId(842), 0), 2);
}

fn act(sel: Selection, ok: &[AgentId]) -> super::super::order::Activation {
    let mut s = state_with(ME, BAR);
    let mut out = Vec::new();
    let check = |_: u8, a: AgentId| ok.contains(&a);
    activate(
        &mut s,
        &octx(),
        &rows(),
        ME,
        0,
        sel,
        false,
        &check,
        &mut out,
    )
}

fn sent_to(a: &super::super::order::Activation) -> Option<AgentId> {
    match a.order {
        Ok(o) => match o.command {
            SkillbarCommand::OrderSkill { target, .. }
            | SkillbarCommand::OrderAttackSkill { target, .. } => Some(target),
            _ => None,
        },
        Err(_) => None,
    }
}

#[test]
fn target_choice_preferred_then_self_then_other_then_anyway() {
    let (manual, auto) = (AgentId(10), AgentId(11));
    let sel = Selection {
        manual: Some(manual),
        auto: Some(auto),
        auto_intent: false,
    };
    // 1. the manual target passes.
    assert_eq!(sent_to(&act(sel, &[manual, auto, ME])), Some(manual));
    // auto intent prefers the auto target.
    let intent = Selection {
        auto_intent: true,
        ..sel
    };
    assert_eq!(sent_to(&act(intent, &[manual, auto])), Some(auto));
    // 2. preferred fails: self.
    assert_eq!(sent_to(&act(sel, &[ME, auto])), Some(ME));
    // 3. the other target, which becomes the manual selection.
    let third = act(sel, &[auto]);
    assert_eq!(sent_to(&third), Some(auto));
    assert_eq!(third.select_manual, Some(auto));
    // 4. nothing passes: the preferred target anyway.
    assert_eq!(sent_to(&act(sel, &[])), Some(manual));
    // Nothing selected at all: target 0.
    assert_eq!(sent_to(&act(Selection::default(), &[])), Some(AgentId(0)));
}

#[test]
fn an_untargeted_skill_is_sent_with_target_0() {
    let mut s = state_with(ME, BAR);
    let r = Table(vec![(
        842,
        SkillRow {
            kind: 5,
            target: 0,
            ..SkillRow::default()
        },
    )]);
    let mut out = Vec::new();
    let sel = Selection {
        manual: Some(AgentId(10)),
        ..Selection::default()
    };
    let a = activate(
        &mut s,
        &octx(),
        &r,
        ME,
        0,
        sel,
        false,
        &|_, _| true,
        &mut out,
    );
    assert_eq!(sent_to(&a), Some(AgentId(0)));
}

fn foe() -> TargetFacts {
    TargetFacts {
        is_character: true,
        relation: 3,
        ..TargetFacts::default()
    }
}

#[test]
fn target_types_per_row() {
    let me = TargetFacts {
        is_character: true,
        is_self: true,
        is_player: true,
        relation: 2,
        ..TargetFacts::default()
    };
    let ally = TargetFacts {
        relation: 1,
        ..foe()
    };
    let dead_ally = TargetFacts { dead: true, ..ally };
    assert!(check_target_type(0, &me) && !check_target_type(0, &foe()));
    assert!(check_target_type(1, &foe()));
    assert!(!check_target_type(2, &me) && check_target_type(2, &foe()));
    assert!(check_target_type(3, &ally) && !check_target_type(3, &foe()));
    assert!(!check_target_type(4, &me) && check_target_type(4, &ally));
    assert!(
        check_target_type(5, &foe())
            && check_target_type(0x10, &foe())
            && !check_target_type(5, &ally)
    );
    assert!(!check_target_type(6, &dead_ally));
    assert!(check_target_type(
        6,
        &TargetFacts {
            in_party: true,
            ..dead_ally
        }
    ));
    // A dead party member that is the player is not a target.
    assert!(!check_target_type(
        6,
        &TargetFacts {
            in_party: true,
            is_self: true,
            ..dead_ally
        }
    ));
    assert!(check_target_type(
        7,
        &TargetFacts {
            own_pet: true,
            dead: true,
            ..foe()
        }
    ));
    assert!(!check_target_type(8, &foe()) && !check_target_type(0xA, &foe()));
    assert!(check_target_type(
        0xC,
        &TargetFacts {
            is_player: true,
            ..foe()
        }
    ));
    assert!(!check_target_type(0xD, &me));
    assert!(check_target_type(0xF, &dead_ally));
    assert!(check_target_type(
        0xE,
        &TargetFacts {
            def_flags: 1 << 8,
            ..ally
        }
    ));
    assert!(check_target_type(
        0x13,
        &TargetFacts {
            def_flags: 1 << 14,
            ..foe()
        }
    ));
    assert!(check_target_type(
        0xB,
        &TargetFacts {
            def_flags: 1 << 3,
            dead: true,
            ..foe()
        }
    ));
    assert!(
        !check_target_type(0x11, &foe()) && !check_target_type(0x14, &foe()),
        "no valid case"
    );
    assert!(
        !check_target_type(1, &TargetFacts::default()),
        "not a character"
    );
}
