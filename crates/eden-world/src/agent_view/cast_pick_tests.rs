use super::BTreeMap;
use super::offline_set::{DebugCast, DebugCastKind};

fn cast(random: Option<(Vec<u32>, u64)>) -> DebugCast {
    DebugCast {
        delay: 0,
        duration: 3.0,
        effect: 9,
        aura: None,
        kind: DebugCastKind::Spell,
        issued: false,
        seen: BTreeMap::new(),
        frames: 0,
        every: 1,
        random,
    }
}

/// **`EDEN_CAST`'s `random` effect is a seeded pick from the
/// pool, the same for an agent on every run, and varied across agents**;
/// with no pool (no exe) or no `random`, the one effect. Fails when the pick is
/// keyed on nothing (every agent the same effect) or not on the seed.
#[test]
fn a_random_effect_is_a_seeded_pick_per_agent() {
    let pool: Vec<u32> = (1..=40).collect();
    let a = cast(Some((pool.clone(), 7)));
    let b = cast(Some((pool.clone(), 8)));
    let picks: Vec<u32> = (1..=100).map(|agent| a.effect_for(agent)).collect();
    assert!(picks.iter().all(|p| pool.contains(p)));
    assert_eq!(
        picks,
        (1..=100)
            .map(|agent| a.effect_for(agent))
            .collect::<Vec<_>>()
    );
    let distinct: std::collections::BTreeSet<u32> = picks.iter().copied().collect();
    assert!(distinct.len() > 20, "{} distinct", distinct.len());
    let other: Vec<u32> = (1..=100).map(|agent| b.effect_for(agent)).collect();
    assert_ne!(picks, other, "the seed changes the picks");
    assert_eq!(cast(Some((Vec::new(), 7))).effect_for(3), 9);
    assert_eq!(cast(None).effect_for(3), 9);
}
