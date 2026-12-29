//! The world flags on made-up points and a made-up height field.

#![allow(
    clippy::float_cmp,
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::cast_precision_loss,
    reason = "test fixtures with exact expected values"
)]

use eden_assets::model::{SKELETON_HEADER_LEN, SKELETON_VERSION, Skeleton};

use super::{
    FLAG_SLOTS, FlagModelLoad, HERO_1_FLAG_MODEL, HERO_2_FLAG_MODEL, HERO_3_FLAG_MODEL,
    PARTY_FLAG_MODEL, WorldFlags,
};
use crate::agent_model::ghost::{GHOST_SEQUENCE_LOOP, GhostList};

/// A made-up height: the map rises with `x`.
fn height(p: [f32; 2]) -> f32 {
    p[0] * 0.25 - 7.0
}

/// A bone-less skeleton chunk with one local sequence `0..end`.
fn one_sequence(end: i32) -> Vec<u8> {
    let mut c = vec![0u8; SKELETON_HEADER_LEN];
    c[..4].copy_from_slice(&SKELETON_VERSION.to_le_bytes());
    c[0x18..][..4].copy_from_slice(&1u32.to_le_bytes());
    c.push(0);
    c.extend_from_slice(&0x1234_5678_u32.to_le_bytes());
    c.extend_from_slice(&0i32.to_le_bytes());
    c.extend_from_slice(&end.to_le_bytes());
    c.extend_from_slice(&[0, 0]);
    c.extend_from_slice(&0u32.to_le_bytes());
    c.extend_from_slice(&0.0f32.to_le_bytes());
    c
}

/// Every flag model loaded, with a 1 s sequence.
fn loaded(_: u32) -> FlagModelLoad {
    let bytes = one_sequence(100_000);
    let skeleton = Skeleton::parse(&bytes).unwrap();
    FlagModelLoad::Loaded {
        sequence: skeleton.sequence(0).copied(),
        length: 1.0,
    }
}

fn sync(flags: &mut WorldFlags, ghosts: &mut GhostList, points: &[Option<[f32; 2]>; FLAG_SLOTS]) {
    flags.sync(ghosts, points, height, loaded);
}

/// Each placed slot stands one looping, never-ending ghost of its slot's
/// model at the map's height; heroes 4 to 7 wear hero 1's flag.
#[test]
fn each_placed_flag_is_one_ghost_of_its_slots_model_at_the_maps_height() {
    let mut ghosts = GhostList::default();
    let mut flags = WorldFlags::default();
    let points: [Option<[f32; 2]>; FLAG_SLOTS] =
        std::array::from_fn(|slot| Some([100.0 * slot as f32, -50.0]));
    sync(&mut flags, &mut ghosts, &points);
    assert_eq!(ghosts.len(), FLAG_SLOTS);
    let models = [
        PARTY_FLAG_MODEL,
        HERO_1_FLAG_MODEL,
        HERO_2_FLAG_MODEL,
        HERO_3_FLAG_MODEL,
        HERO_1_FLAG_MODEL,
        HERO_1_FLAG_MODEL,
        HERO_1_FLAG_MODEL,
        HERO_1_FLAG_MODEL,
    ];
    for (slot, model) in models.into_iter().enumerate() {
        let ghost = ghosts.get(flags.ghost(slot).unwrap()).unwrap();
        let x = 100.0 * slot as f32;
        assert_eq!(ghost.model_file_id, model, "slot {slot}");
        assert_eq!(ghost.position, [x, -50.0, height([x, -50.0])]);
        assert_eq!(ghost.destroy_at(), None);
        assert_eq!(ghost.sequence_flags, GHOST_SEQUENCE_LOOP);
        assert!(ghost.sequence().is_some());
    }
    // It stands: a long wait takes nothing away.
    assert_eq!(ghosts.advance(3600.0), []);
    assert_eq!(ghosts.len(), FLAG_SLOTS);
}

/// A move replaces the slot's ghost with one at the new place; the same
/// point again changes nothing.
#[test]
fn a_moved_flag_gets_a_new_ghost_at_the_new_place() {
    let mut ghosts = GhostList::default();
    let mut flags = WorldFlags::default();
    let mut points = [None; FLAG_SLOTS];
    points[2] = Some([10.0, 20.0]);
    sync(&mut flags, &mut ghosts, &points);
    let first = flags.ghost(2).unwrap();
    sync(&mut flags, &mut ghosts, &points);
    assert_eq!(
        flags.ghost(2),
        Some(first),
        "an unchanged point keeps its ghost"
    );
    points[2] = Some([400.0, 20.0]);
    sync(&mut flags, &mut ghosts, &points);
    let second = flags.ghost(2).unwrap();
    assert_ne!(second, first);
    assert!(ghosts.get(first).is_none(), "the old ghost is destroyed");
    assert_eq!(ghosts.len(), 1);
    assert_eq!(
        ghosts.get(second).unwrap().position,
        [400.0, 20.0, height([400.0, 20.0])]
    );
}

/// A cleared flag (the compass shows none: the `(+inf, +inf)` message)
/// loses its ghost.
#[test]
fn a_cleared_flag_loses_its_ghost() {
    let mut ghosts = GhostList::default();
    let mut flags = WorldFlags::default();
    let mut points = [None; FLAG_SLOTS];
    points[0] = Some([1.0, 2.0]);
    sync(&mut flags, &mut ghosts, &points);
    assert_eq!(ghosts.len(), 1);
    points[0] = None;
    sync(&mut flags, &mut ghosts, &points);
    assert!(ghosts.is_empty());
    assert_eq!(flags.ghost(0), None);
}

/// Moving or clearing one slot leaves the other seven alone.
#[test]
fn eight_slots_do_not_disturb_each_other() {
    let mut ghosts = GhostList::default();
    let mut flags = WorldFlags::default();
    let mut points: [Option<[f32; 2]>; FLAG_SLOTS] =
        std::array::from_fn(|slot| Some([slot as f32, 0.0]));
    sync(&mut flags, &mut ghosts, &points);
    let before: Vec<_> = (0..FLAG_SLOTS).map(|s| flags.ghost(s)).collect();
    points[3] = Some([99.0, 99.0]);
    points[6] = None;
    sync(&mut flags, &mut ghosts, &points);
    for (slot, &was) in before.iter().enumerate() {
        match slot {
            3 => assert_ne!(flags.ghost(slot), was),
            6 => assert_eq!(flags.ghost(slot), None),
            _ => assert_eq!(flags.ghost(slot), was, "slot {slot}"),
        }
    }
    assert_eq!(ghosts.len(), FLAG_SLOTS - 1);
}

/// A new instance takes every flag's ghost away.
#[test]
fn an_instance_change_clears_every_flag() {
    let mut ghosts = GhostList::default();
    let mut flags = WorldFlags::default();
    let points: [Option<[f32; 2]>; FLAG_SLOTS] =
        std::array::from_fn(|slot| Some([slot as f32, 1.0]));
    sync(&mut flags, &mut ghosts, &points);
    let walk_marker = ghosts.create(9097, [0.0; 3], 0.0, None, 0.0);
    flags.clear(&mut ghosts);
    assert!((0..FLAG_SLOTS).all(|s| flags.ghost(s).is_none()));
    assert_eq!(ghosts.len(), 1, "only the flags go");
    assert!(ghosts.get(walk_marker).is_some());
    // Placed again after the clear, they come back.
    sync(&mut flags, &mut ghosts, &points);
    assert_eq!(ghosts.len(), FLAG_SLOTS + 1);
}

/// A model still loading leaves the slot to the next sync; a refused one
/// stands with no ghost and is not asked for again.
#[test]
fn a_loading_model_waits_and_a_refused_one_stands_without_a_ghost() {
    let mut ghosts = GhostList::default();
    let mut flags = WorldFlags::default();
    let mut points = [None; FLAG_SLOTS];
    points[1] = Some([5.0, 5.0]);
    flags.sync(&mut ghosts, &points, height, |_| FlagModelLoad::Loading);
    assert!(ghosts.is_empty());
    sync(&mut flags, &mut ghosts, &points);
    assert!(flags.ghost(1).is_some());
    points[1] = Some([6.0, 6.0]);
    let mut asked = 0;
    let mut refuse = |_| {
        asked += 1;
        FlagModelLoad::Refused
    };
    flags.sync(&mut ghosts, &points, height, &mut refuse);
    flags.sync(&mut ghosts, &points, height, &mut refuse);
    assert_eq!(asked, 1);
    assert!(ghosts.is_empty());
}
