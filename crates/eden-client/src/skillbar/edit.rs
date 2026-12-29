//! Changing a bar: the three hot-key state writers the player drives,
//! and the drag-and-drop rules that call them.
//!
//! Each writer **sends, then writes the state optimistically**; the server echoes every accepted edit as a
//! `217`, which [`super::HotKeyState::apply`] takes as a re-write. The edit
//! gate (outside an outpost: silent, nothing sent)
//! guards set and set-all, **not** swap.

use super::state::{HotKeyState, Slot};
use super::{HOT_KEYS, HOT_KEYS_U8, MapKind, SkillId, SkillbarCommand, UiEvent};
use crate::world::AgentId;

/// `clientFlags & 2`: the bit that lets a bar edit through outside an
/// outpost.
pub const CLIENT_FLAG_EDIT_ANYWHERE: u32 = 2;

/// The drag payload's `hotKeyIndex` for a drag from the skills-window list.
pub const FROM_SKILL_LIST: u8 = HOT_KEYS_U8;

/// The edit gate for setting one slot or all.
#[must_use]
pub const fn edit_allowed(map: MapKind, client_flags: u32) -> bool {
    matches!(map, MapKind::Outpost) || client_flags & CLIENT_FLAG_EDIT_ANYWHERE != 0
}

/// Sets one slot: send `0x5C`, zero the slot, set skill and copy, clear its AI
/// bit. `None` — no bar, a hotkey past 7, or the gate — sends nothing.
pub fn set_hot_key(
    state: &mut HotKeyState,
    map: MapKind,
    agent: AgentId,
    hot_key: u8,
    skill: SkillId,
    copy: u32,
    out: &mut Vec<UiEvent>,
) -> Option<SkillbarCommand> {
    let gate = edit_allowed(map, state.client_flags());
    let bar = state.bar_mut(agent)?;
    if hot_key >= HOT_KEYS_U8 || !gate {
        return None;
    }
    *bar.slot_mut(usize::from(hot_key))? = Slot {
        skill,
        copy,
        ..Slot::default()
    };
    bar.set_ai_disabled_bits(bar.ai_disabled_bits() & !1u32.wrapping_shl(u32::from(hot_key)));
    out.push(UiEvent::HotKeys { agent });
    Some(SkillbarCommand::SetHotKey {
        agent,
        hot_key,
        skill,
        copy,
    })
}

/// Sets all slots `(agent, n, skills)`: send `0x5D` with `count = min(n, 8)`,
/// zero all eight slots, write the first `count` with copy = how many earlier
/// entries hold the same id, clear the AI bits (the priority is kept). `None` —
/// no bar or the gate.
pub fn set_hot_keys(
    state: &mut HotKeyState,
    map: MapKind,
    agent: AgentId,
    skills: &[SkillId],
    out: &mut Vec<UiEvent>,
) -> Option<SkillbarCommand> {
    let gate = edit_allowed(map, state.client_flags());
    let bar = state.bar_mut(agent)?;
    if !gate {
        return None;
    }
    let count = skills.len().min(HOT_KEYS);
    let mut wire = [SkillId::NONE; HOT_KEYS];
    for (i, (dst, &skill)) in wire.iter_mut().zip(skills).enumerate() {
        *dst = skill;
        let earlier = skills
            .get(..i)
            .map_or(0, |s| s.iter().filter(|&&e| e == skill).count());
        if let Some(slot) = bar.slot_mut(i) {
            *slot = Slot {
                skill,
                copy: u32::try_from(earlier).unwrap_or(0),
                ..Slot::default()
            };
        }
    }
    for i in count..HOT_KEYS {
        if let Some(slot) = bar.slot_mut(i) {
            *slot = Slot::default();
        }
    }
    bar.set_ai_disabled_bits(0);
    out.push(UiEvent::HotKeys { agent });
    Some(SkillbarCommand::SetHotKeys {
        agent,
        count: u8::try_from(count).unwrap_or(HOT_KEYS_U8),
        skills: wire,
    })
}

/// Swaps two slots `(agent, a, b)`: both filled → `0x5E`; one empty → `0x5F`
/// with the filled side and the empty hotkey; then swap the records and AI
/// bits. **No gate.** ⚠ Both empty: nothing is sent and, in Eden, nothing
/// changes (two zeroed records swap to themselves).
pub fn swap_hot_keys(
    state: &mut HotKeyState,
    agent: AgentId,
    a: u8,
    b: u8,
    out: &mut Vec<UiEvent>,
) -> Option<SkillbarCommand> {
    let bar = state.bar_mut(agent)?;
    let (ia, ib) = (usize::from(a), usize::from(b));
    let sa = *bar.slot(ia)?;
    let sb = *bar.slot(ib)?;
    let command = match (sa.skill.is_none(), sb.skill.is_none()) {
        (false, false) => SkillbarCommand::SwapHotKeys {
            agent,
            skill_a: sa.skill,
            copy_a: sa.copy,
            skill_b: sb.skill,
            copy_b: sb.copy,
        },
        (false, true) => SkillbarCommand::SwapHotKeysBlank {
            agent,
            skill: sa.skill,
            copy: sa.copy,
            empty_hot_key: b,
        },
        (true, false) => SkillbarCommand::SwapHotKeysBlank {
            agent,
            skill: sb.skill,
            copy: sb.copy,
            empty_hot_key: a,
        },
        (true, true) => return None,
    };
    bar.swap(ia, ib);
    out.push(UiEvent::HotKeys { agent });
    Some(command)
}

/// The drag payload.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DragSkill {
    /// The skill dragged.
    pub skill: SkillId,
    /// The source bar's agent (the window's agent for a list drag).
    pub agent: AgentId,
    /// `0..=7` for a slot, [`FROM_SKILL_LIST`] for the skills list.
    pub hot_key_index: u8,
}

/// A slot accepts a drag of another skill **of its own agent** (a skill never
/// crosses bars), and a list drag only in an outpost. Accept = the drop
/// highlight.
#[must_use]
pub fn drop_accepts(
    slot_agent: AgentId,
    slot_skill: SkillId,
    drag: DragSkill,
    map: MapKind,
) -> bool {
    let accept = slot_agent.0 != 0 && drag.agent == slot_agent && drag.skill != slot_skill;
    accept && (drag.hot_key_index != FROM_SKILL_LIST || matches!(map, MapKind::Outpost))
}

/// What a drop on a slot does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlotDrop {
    /// From the list: acquire the skill.
    Acquire(SkillId),
    /// Slot → slot: always a swap.
    Swap {
        /// The source slot.
        from: u8,
        /// The target slot.
        to: u8,
    },
    /// The source slot changed meanwhile, or the payload is malformed.
    Nothing,
}

/// A list drop acquires; a slot drop swaps only if the source still holds the
/// dragged skill.
#[must_use]
pub fn drop_on_slot(state: &HotKeyState, target_hot_key: u8, drag: DragSkill) -> SlotDrop {
    if drag.skill.is_none() || drag.agent.0 == 0 || drag.hot_key_index > FROM_SKILL_LIST {
        return SlotDrop::Nothing;
    }
    if drag.hot_key_index == FROM_SKILL_LIST {
        return SlotDrop::Acquire(drag.skill);
    }
    let still_there = state
        .bar(drag.agent)
        .and_then(|b| b.slot(usize::from(drag.hot_key_index)))
        .is_some_and(|s| s.skill == drag.skill);
    if still_there {
        SlotDrop::Swap {
            from: drag.hot_key_index,
            to: target_hot_key,
        }
    } else {
        SlotDrop::Nothing
    }
}

/// The game world takes a slot drag (to remove it) only in an outpost and never
/// a list drag.
#[must_use]
pub const fn world_takes_drop(drag: DragSkill, map: MapKind) -> bool {
    drag.hot_key_index != FROM_SKILL_LIST && matches!(map, MapKind::Outpost)
}

/// A slot dropped on the world in an outpost: `SetHotKey(agent, hotKey, 0,
/// 0)`.
pub fn drop_on_world(
    state: &mut HotKeyState,
    map: MapKind,
    drag: DragSkill,
    out: &mut Vec<UiEvent>,
) -> Option<SkillbarCommand> {
    if !world_takes_drop(drag, map) {
        return None;
    }
    set_hot_key(
        state,
        map,
        drag.agent,
        drag.hot_key_index,
        SkillId::NONE,
        0,
        out,
    )
}
