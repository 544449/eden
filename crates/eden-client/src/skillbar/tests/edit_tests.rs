//! Bar edits and drag and drop.

use super::super::edit::{
    DragSkill, FROM_SKILL_LIST, SlotDrop, drop_accepts, drop_on_slot, drop_on_world, set_hot_key,
    set_hot_keys, swap_hot_keys,
};
use super::super::{MapKind, SkillId, SkillbarCommand, SkillbarEvent, UiEvent};
use super::state_tests::{HERO, ME, NOW, ctx, state_with, table};
use crate::world::AgentId;

const BAR: [u32; 8] = [842, 223, 0, 0, 0, 0, 0, 7];

#[test]
fn set_hot_key_sends_0x5c_and_writes_optimistically_in_an_outpost() {
    let mut s = state_with(ME, BAR);
    let mut out = Vec::new();
    let c = set_hot_key(&mut s, MapKind::Outpost, ME, 5, SkillId(842), 1, &mut out);
    assert_eq!(
        c,
        Some(SkillbarCommand::SetHotKey {
            agent: ME,
            hot_key: 5,
            skill: SkillId(842),
            copy: 1
        })
    );
    assert_eq!(
        s.bar(ME).and_then(|b| b.slot(5)).map(|x| x.skill),
        Some(SkillId(842))
    );
    assert_eq!(out, vec![UiEvent::HotKeys { agent: ME }]);
}

#[test]
fn the_edit_gate_refuses_outside_an_outpost_unless_client_flag_2() {
    let mut s = state_with(ME, BAR);
    let mut out = Vec::new();
    assert_eq!(
        set_hot_key(
            &mut s,
            MapKind::Explorable,
            ME,
            5,
            SkillId(842),
            1,
            &mut out
        ),
        None
    );
    assert_eq!(
        set_hot_keys(&mut s, MapKind::Explorable, ME, &[SkillId(1)], &mut out),
        None
    );
    assert_eq!(out, []);
    s.apply(
        SkillbarEvent::ClientFlags { flags: 2 },
        &ctx(NOW),
        &table(),
        &mut out,
    )
    .expect("flags");
    assert!(
        set_hot_key(
            &mut s,
            MapKind::Explorable,
            ME,
            5,
            SkillId(842),
            1,
            &mut out
        )
        .is_some()
    );
}

#[test]
fn set_hot_keys_numbers_duplicate_copies_and_clears_the_rest() {
    let mut s = state_with(ME, BAR);
    let mut out = Vec::new();
    let ids = [SkillId(9), SkillId(9), SkillId(4), SkillId(9)];
    let c = set_hot_keys(&mut s, MapKind::Outpost, ME, &ids, &mut out).expect("sent");
    let SkillbarCommand::SetHotKeys { count, .. } = c else {
        panic!("not 0x5D");
    };
    assert_eq!(count, 4);
    let bar = s.bar(ME).expect("bar");
    let copies: Vec<u32> = (0..4).filter_map(|i| bar.slot(i)).map(|x| x.copy).collect();
    assert_eq!(copies, [0, 1, 0, 2]);
    assert_eq!(bar.slot(7).map(|x| x.skill), Some(SkillId::NONE));
}

#[test]
fn swap_picks_0x5e_or_0x5f_and_has_no_gate() {
    let mut s = state_with(ME, BAR);
    let mut out = Vec::new();
    let both = swap_hot_keys(&mut s, ME, 0, 1, &mut out);
    assert!(matches!(both, Some(SkillbarCommand::SwapHotKeys { .. })));
    let one = swap_hot_keys(&mut s, ME, 0, 3, &mut out);
    assert_eq!(
        one,
        Some(SkillbarCommand::SwapHotKeysBlank {
            agent: ME,
            skill: SkillId(223),
            copy: 0,
            empty_hot_key: 3
        })
    );
    assert_eq!(
        s.bar(ME).and_then(|b| b.slot(3)).map(|x| x.skill),
        Some(SkillId(223))
    );
    assert_eq!(
        swap_hot_keys(&mut s, ME, 4, 5, &mut out),
        None,
        "both empty"
    );
}

#[test]
fn swap_carries_the_ai_disabled_bits() {
    let mut s = state_with(HERO, BAR);
    let mut out = Vec::new();
    s.apply(
        SkillbarEvent::DisableAiBits {
            agent: HERO,
            bits: 0b01,
        },
        &ctx(NOW),
        &table(),
        &mut out,
    )
    .expect("bits");
    swap_hot_keys(&mut s, HERO, 0, 7, &mut out);
    assert_eq!(s.bar(HERO).expect("bar").ai_disabled_bits(), 0b1000_0000);
}

#[test]
fn a_skill_never_crosses_bars_and_a_list_drag_only_lands_in_an_outpost() {
    let slot_drag = DragSkill {
        skill: SkillId(842),
        agent: ME,
        hot_key_index: 0,
    };
    assert!(drop_accepts(
        ME,
        SkillId(223),
        slot_drag,
        MapKind::Explorable
    ));
    assert!(
        !drop_accepts(HERO, SkillId(223), slot_drag, MapKind::Outpost),
        "other bar"
    );
    assert!(
        !drop_accepts(ME, SkillId(842), slot_drag, MapKind::Outpost),
        "same skill"
    );
    let list = DragSkill {
        hot_key_index: FROM_SKILL_LIST,
        ..slot_drag
    };
    assert!(drop_accepts(ME, SkillId(223), list, MapKind::Outpost));
    assert!(!drop_accepts(ME, SkillId(223), list, MapKind::Explorable));
}

#[test]
fn a_slot_drop_swaps_only_if_the_source_still_holds_the_skill() {
    let s = state_with(ME, BAR);
    let drag = DragSkill {
        skill: SkillId(842),
        agent: ME,
        hot_key_index: 0,
    };
    assert_eq!(drop_on_slot(&s, 4, drag), SlotDrop::Swap { from: 0, to: 4 });
    let stale = DragSkill {
        skill: SkillId(5),
        ..drag
    };
    assert_eq!(drop_on_slot(&s, 4, stale), SlotDrop::Nothing);
    let list = DragSkill {
        hot_key_index: FROM_SKILL_LIST,
        ..drag
    };
    assert_eq!(drop_on_slot(&s, 4, list), SlotDrop::Acquire(SkillId(842)));
    let bad = DragSkill {
        hot_key_index: 9,
        ..drag
    };
    assert_eq!(
        drop_on_slot(&s, 4, bad),
        SlotDrop::Nothing,
        "malformed payload"
    );
}

#[test]
fn a_slot_dropped_on_the_world_is_removed_only_in_an_outpost() {
    let mut s = state_with(ME, BAR);
    let mut out = Vec::new();
    let drag = DragSkill {
        skill: SkillId(223),
        agent: ME,
        hot_key_index: 1,
    };
    assert_eq!(
        drop_on_world(&mut s, MapKind::Explorable, drag, &mut out),
        None
    );
    let removed = drop_on_world(&mut s, MapKind::Outpost, drag, &mut out);
    assert_eq!(
        removed,
        Some(SkillbarCommand::SetHotKey {
            agent: ME,
            hot_key: 1,
            skill: SkillId::NONE,
            copy: 0
        })
    );
    assert_eq!(
        drop_on_world(
            &mut s,
            MapKind::Outpost,
            DragSkill {
                hot_key_index: FROM_SKILL_LIST,
                ..drag
            },
            &mut out
        ),
        None
    );
    assert_eq!(s.bar(AgentId(1)), None);
}
