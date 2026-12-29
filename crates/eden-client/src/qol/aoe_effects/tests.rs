use super::{
    ADJACENT, AoeTracker, EFFECT_ON_AGENT, EFFECT_ON_TARGET, NEARBY, SKILL_ACTIVATED, Side, Sides,
    effect,
};

/// Agent 1 an enemy at (0, 0), 2 one of ours at (1000, 0), 3 neutral.
struct World;

impl Sides for World {
    fn side(&self, agent: u32) -> Side {
        match agent {
            1 => Some(true),
            2 => Some(false),
            _ => None,
        }
    }

    fn pos(&self, agent: u32) -> Option<([f32; 2], u32)> {
        match agent {
            1 => Some(([0.0, 0.0], 0)),
            2 => Some(([1000.0, 0.0], 0)),
            3 => Some(([500.0, 0.0], 0)),
            _ => None,
        }
    }
}

/// A tracked effect on an agent lands at the agent with its side; on a
/// target at the target; a neutral caster or an untracked effect adds
/// nothing; outside an explorable area nothing; it expires. Fails when the
/// expiry is dropped.
#[test]
fn effects_land_where_and_for_whom_they_were_cast() {
    let mut t = AoeTracker::default();
    t.generic_value(0, true, &World, 1, EFFECT_ON_AGENT, effect::MAELSTROM);
    t.generic_value(0, true, &World, 3, EFFECT_ON_AGENT, effect::MAELSTROM);
    t.generic_value(0, true, &World, 1, EFFECT_ON_AGENT, 9999);
    t.generic_value(0, false, &World, 2, EFFECT_ON_AGENT, effect::CHAOS_STORM);
    t.generic_value_target(
        0,
        true,
        &World,
        2,
        1,
        EFFECT_ON_TARGET,
        effect::CHURNING_EARTH,
    );
    let active = t.active(100).to_vec();
    assert_eq!(active.len(), 2);
    assert_eq!((active[0].pos, active[0].from_enemy), ([0.0, 0.0], true));
    assert_eq!(
        (
            active[1].effect,
            active[1].pos,
            active[1].from_enemy,
            active[1].range
        ),
        (effect::CHURNING_EARTH, [0.0, 0.0], false, NEARBY)
    );
    assert_eq!(t.active(6000).len(), 1, "Churning Earth's 5 s over");
    assert!(t.active(10_001).is_empty(), "Maelstrom's 10 s over");
}

/// A caster-less shower takes the nearest recent cast's side (ours here),
/// else an enemy's; a second wave at the same spot refreshes one ring;
/// overcast Lava Font replaces the normal one. Fails when the wave dedup is
/// dropped (two rings).
#[test]
fn showers_waves_and_lava_font() {
    let mut t = AoeTracker::default();
    t.generic_value(0, true, &World, 2, SKILL_ACTIVATED, 0);
    t.play_effect(10, true, &World, 0, effect::METEOR_SHOWER, [1010.0, 0.0], 0);
    t.play_effect(
        2000,
        true,
        &World,
        0,
        effect::METEOR_SHOWER,
        [1020.0, 0.0],
        0,
    );
    t.play_effect(10, true, &World, 0, effect::FIRE_STORM, [5000.0, 0.0], 0);
    let a = t.active(2000).to_vec();
    assert_eq!(a.len(), 2);
    assert!(!a[0].from_enemy, "ours by the pending cast");
    assert_eq!(a[0].start, 2000, "refreshed");
    assert!(a[1].from_enemy, "unknown: an enemy's");
    let mut l = AoeTracker::default();
    l.play_effect(0, true, &World, 1, effect::LAVA_FONT, [0.0, 0.0], 0);
    l.play_effect(
        0,
        true,
        &World,
        1,
        effect::LAVA_FONT_OVERCAST,
        [10.0, 0.0],
        0,
    );
    l.play_effect(0, true, &World, 1, effect::LAVA_FONT, [0.0, 0.0], 0);
    let a = l.active(1).to_vec();
    assert_eq!(a.len(), 1);
    assert_eq!(a[0].effect, effect::LAVA_FONT_OVERCAST);
}

/// A trap is taken from `GenericValue` only; its trigger shortens the
/// nearest one to 2 s at `Nearby`, once per spot. Fails when the trap is taken
/// from `PlayEffect` too.
#[test]
fn traps_and_their_triggers() {
    let mut t = AoeTracker::default();
    t.play_effect(0, true, &World, 2, effect::SPIKE_TRAP, [1000.0, 0.0], 0);
    assert!(t.active(0).is_empty(), "not from PlayEffect");
    t.generic_value(0, true, &World, 2, EFFECT_ON_AGENT, effect::SPIKE_TRAP);
    assert_eq!(t.active(0)[0].range, ADJACENT);
    t.play_effect(
        30_000,
        true,
        &World,
        0,
        effect::SPIKE_TRAP_ACTIVATE,
        [1050.0, 0.0],
        0,
    );
    let a = t.active(30_000)[0];
    assert_eq!((a.start, a.duration_ms, a.range), (30_000, 2000, NEARBY));
    t.play_effect(
        31_000,
        true,
        &World,
        0,
        effect::SPIKE_TRAP_ACTIVATE,
        [1050.0, 0.0],
        0,
    );
    assert_eq!(t.active(31_000)[0].start, 30_000, "once per spot");
    assert_eq!(t.active(32_001), []);
}
