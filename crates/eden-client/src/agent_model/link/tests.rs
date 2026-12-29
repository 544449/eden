use eden_assets::model::collision::BoundingCylinder;

use super::{
    CHILD_AT_PARENT_ORIGIN, CHILD_IN_PARENT_FRAME, LINK_0, LINK_1, LINK_2, LINK_3, LinkedItem,
    child_frame, figure_links, item_links, link_scale, link_sequence, links_of,
};
use crate::agent_model::Placement;
use crate::agent_model::dress::ITEM_FLAG_COMPOSITE;
use crate::agent_model::wield::item_type as t;
use crate::inventory::ItemData;

/// An item of `item_type` and `file_id`, no flags.
fn item(item_type: u8, file_id: u32) -> ItemData {
    ItemData {
        file_id,
        item_type,
        material: 0,
        color: 0,
        value: 0,
        flags: 0,
    }
}

/// **EVERY ARM OF THE ITEM-LINK LOOKUP**. Fails on the shield on link 1,
/// daggers on one link or a chestpiece linked.
#[test]
fn the_item_type_picks_the_link() {
    let cases: [(u8, &[usize]); 17] = [
        (t::TYPE_1, &[LINK_1]),
        (t::AXE, &[LINK_1]),
        (t::BOW, &[LINK_0]),
        (t::BUNDLE, &[LINK_1]),
        (t::OFFHAND, &[LINK_0]),
        (t::HAMMER, &[LINK_0]),
        (t::HEADPIECE, &[LINK_2]),
        (t::WAND, &[LINK_1]),
        (t::SHIELD, &[LINK_3]),
        (t::STAFF, &[LINK_1]),
        (t::SWORD, &[LINK_1]),
        (t::TYPE_28, &[LINK_1]),
        (t::DAGGERS, &[LINK_0, LINK_1]),
        (t::SCYTHE, &[LINK_0]),
        (t::SPEAR, &[LINK_1]),
        (t::TYPE_42, &[LINK_1]),
        (7, &[]),
    ];
    for (item_type, links) in cases {
        assert_eq!(item_links(item_type), links, "type {item_type}");
    }
    let refused = [
        0, 3, 4, 8, 9, 10, 11, 13, 14, 17, 18, 19, 20, 21, 23, 25, 29, 30, 31, 33, 34, 37, 43, 44,
        45, 0x2e,
    ];
    for item_type in refused {
        assert!(item_links(item_type).is_empty(), "type {item_type}");
    }
}

/// **A SWORD AND A SHIELD HANG ON LINKS 1 AND 3**; a composite piece, a
/// costume slot and an empty file are not linked; daggers fill links 0 and
/// 1; a later slot wins a shared link. Fails if the composite bit is ignored,
/// the costume slots are linked or the first slot wins.
#[test]
fn the_slots_fill_the_links() {
    const SWORD: u32 = 0x2_4ecd;
    const SHIELD: u32 = 0x3c59;
    let mut slots = [None; 9];
    slots[0] = Some(item(t::SWORD, SWORD | 0x8000_0000));
    slots[1] = Some(item(t::SHIELD, SHIELD));
    let links = links_of(&slots);
    assert_eq!(
        links[LINK_1],
        Some(LinkedItem {
            slot: 0,
            file_id: SWORD,
            item_type: t::SWORD,
            // `item`'s `ItemData::default` dye fields.
            dye: crate::agent_model::ground_item::ItemDye {
                color: 0,
                flags: 0,
                material: 0,
            },
        })
    );
    assert_eq!(
        links[LINK_3],
        Some(LinkedItem {
            slot: 1,
            file_id: SHIELD,
            item_type: t::SHIELD,
            // `item`'s `ItemData::default` dye fields.
            dye: crate::agent_model::ground_item::ItemDye {
                color: 0,
                flags: 0,
                material: 0,
            },
        })
    );
    assert_eq!((links[LINK_0], links[LINK_2]), (None, None));

    let mut composite = [None; 9];
    composite[4] = Some(ItemData {
        flags: ITEM_FLAG_COMPOSITE,
        ..item(t::HEADPIECE, 0x100)
    });
    composite[7] = Some(item(t::SWORD, 0x200));
    composite[8] = Some(item(t::HEADPIECE, 0x300));
    composite[1] = Some(item(t::SHIELD, 0));
    assert_eq!(links_of(&composite), [None; 4]);

    let mut daggers = [None; 9];
    daggers[0] = Some(item(t::DAGGERS, 0x400));
    daggers[1] = Some(item(t::OFFHAND, 0x500));
    let links = links_of(&daggers);
    assert_eq!(links[LINK_1].map(|l| l.file_id), Some(0x400));
    assert_eq!(links[LINK_0].map(|l| l.file_id), Some(0x500));
}

fn cylinder(height: f32) -> BoundingCylinder {
    BoundingCylinder {
        radius: 20.0,
        top: height,
        bottom: 0.0,
    }
}

/// **`Update`'S LINK SCALE**: a preferred scale wins; otherwise 1 inside
/// 48..=96 and `h/72` clamped to 0.8..=1.2 outside, the agent's scale in
/// `h`; a NaN height keeps 1. Fails if the band is ignored, the clamp is
/// missing or the agent scale is left out.
#[test]
fn the_link_scale_follows_the_agents_height() {
    assert!((link_scale(1.5, 1.0, cylinder(40.0)) - 1.5).abs() < f32::EPSILON);
    assert!((link_scale(0.0, 1.0, cylinder(80.0)) - 1.0).abs() < f32::EPSILON);
    assert!((link_scale(1.0, 1.0, cylinder(48.0)) - 1.0).abs() < f32::EPSILON);
    assert!((link_scale(1.0, 1.0, cylinder(96.0)) - 1.0).abs() < f32::EPSILON);
    assert!((link_scale(1.0, 1.0, cylinder(40.0)) - 0.8).abs() < f32::EPSILON);
    assert!((link_scale(1.0, 1.0, cylinder(97.2)) - 1.2).abs() < 1e-6);
    assert!((link_scale(1.0, 1.0, cylinder(200.0)) - 1.2).abs() < f32::EPSILON);
    // The agent's scale is in `h`: 2 x 50 is past the band.
    assert!((link_scale(1.0, 2.0, cylinder(50.0)) - 1.2).abs() < f32::EPSILON);
    assert!((link_scale(1.0, 1.0, cylinder(f32::NAN)) - 1.0).abs() < f32::EPSILON);
}

/// **THE MODEL ANIMATE'S LINKED-CHILD PLACEMENT**: no flag
/// keeps the point frame; `0x40` is upright at the parent's position;
/// `0x80` (winning over `0x40`) is the parent's facing at its position,
/// without its scale. Fails if an effect is drawn under its point's bone frame
/// whatever its flags (a ring above the head), or the parent's scale is kept.
#[test]
fn a_linked_childs_skeleton_flags_pick_its_frame() {
    let parent = Placement {
        position: [100.0, 200.0, -5.0],
        facing: [1.0, 0.0],
        scale: 1.5,
    };
    let point = [
        [0.0, 0.0, 1.0, 110.0],
        [1.0, 0.0, 0.0, 205.0],
        [0.0, 1.0, 0.0, -90.0],
    ];
    assert_eq!(child_frame(0, point, &parent), point);
    let upright = [
        [1.0, 0.0, 0.0, 100.0],
        [0.0, 1.0, 0.0, 200.0],
        [0.0, 0.0, 1.0, -5.0],
    ];
    assert_eq!(child_frame(CHILD_AT_PARENT_ORIGIN, point, &parent), upright);
    let facing = Placement {
        scale: 1.0,
        ..parent
    }
    .root()
    .rows;
    assert_eq!(child_frame(CHILD_IN_PARENT_FRAME, point, &parent), facing);
    assert_eq!(
        child_frame(
            CHILD_IN_PARENT_FRAME | CHILD_AT_PARENT_ORIGIN,
            point,
            &parent
        ),
        facing
    );
    assert_ne!(facing, upright, "the facing turns it");
}

/// **A SEQUENCE SET `(id)` ON A LINKED CHILD**: the parent's id
/// when the child's table holds it, else the table's first; nothing for a
/// child without sequences. Fails if a miss keeps the rest pose, or the
/// parent's index is used as the child's.
#[test]
fn a_linked_child_plays_the_parents_sequence_or_its_first() {
    // The carried flag (file 94192): its three ids; a carrier's idle misses.
    let flag = [0x0000_0000, 0x303e_5306, 0x358f_7a68];
    assert_eq!(link_sequence(&flag, Some(0x358f_7a68)), Some(2));
    assert_eq!(link_sequence(&flag, Some(0x8985_fc33)), Some(0));
    assert_eq!(link_sequence(&flag, None), Some(0));
    assert_eq!(link_sequence(&[], Some(0x358f_7a68)), None);
}

/// **A LINKED CHILD WITHOUT ITS PARENT'S ID TAKES THE MODEL-LEVEL FALLBACK ID
/// ONCE**: a missing parent id whose key the table holds
/// plays the child's sequence with the fallback id; a fallback the child
/// lacks, a `-1` fallback, or a key the table lacks play the first. One
/// step only: the fallback's own fallback is never tried.
///
/// Fails if the fallback is not consulted (the first case plays 0) or a second
/// step is taken (the last case plays 2).
#[test]
fn a_linked_child_takes_the_fallback_id_once() {
    use super::link_sequence_with;
    const PARENT: u32 = 0x8985_fc33;
    const FALLBACK: u32 = 0x9f04_883f;
    const SECOND: u32 = 0x1234_5678;
    let child = [0x0000_0000, FALLBACK, SECOND];
    let table = |id: u32| match id {
        PARENT => Some(FALLBACK),
        0x1111_1111 => Some(u32::MAX),
        0x2222_2222 => Some(0x3333_3333),
        0x3333_3333 => Some(SECOND),
        _ => None,
    };
    assert_eq!(link_sequence_with(&child, Some(PARENT), table), Some(1));
    assert_eq!(
        link_sequence_with(&child, Some(0x1111_1111), table),
        Some(0)
    );
    assert_eq!(
        link_sequence_with(&child, Some(0x4444_4444), table),
        Some(0)
    );
    assert_eq!(
        link_sequence_with(&child, Some(0x2222_2222), table),
        Some(0)
    );
    assert_eq!(link_sequence_with(&child, Some(SECOND), table), Some(2));
}

/// A bone-less skeleton chunk with one local sequence `id`, ticks `0..end`.
#[allow(clippy::indexing_slicing, reason = "a fixed-size header")]
fn one_sequence(id: u32, end: i32) -> Vec<u8> {
    use eden_assets::model::{SKELETON_HEADER_LEN, SKELETON_VERSION};
    let mut c = vec![0u8; SKELETON_HEADER_LEN];
    c[..4].copy_from_slice(&SKELETON_VERSION.to_le_bytes());
    c[0x18..][..4].copy_from_slice(&1u32.to_le_bytes());
    c.push(0);
    c.extend_from_slice(&id.to_le_bytes());
    c.extend_from_slice(&0i32.to_le_bytes());
    c.extend_from_slice(&end.to_le_bytes());
    c.extend_from_slice(&[0, 0]);
    c.extend_from_slice(&0u32.to_le_bytes());
    c.extend_from_slice(&0.0f32.to_le_bytes());
    c
}

/// A held item's clock hands out sound windows that cover its looping clip
/// once per pass: a window `[from, to)` per frame, split at the wrap, so a
/// placed sound at any tick is reached exactly once a pass.
#[test]
#[allow(clippy::unwrap_used, reason = "a fixture that parses")]
fn a_link_clocks_sound_windows_cover_each_pass_once() {
    use super::LinkClock;
    const ID: u32 = 0x1234_5678;
    const END: i32 = 10_000;
    const STEP: i32 = 700;
    let bytes = one_sequence(ID, END);
    let skeleton = eden_assets::model::Skeleton::parse(&bytes).unwrap();
    let fallback = |_: u32| None;
    let mut clock = LinkClock::default();
    // A placed sound at tick 4321: how often each pass reaches it.
    let mut hits = 0;
    let mut covered = 0;
    for _ in 0..(3 * END).div_euclid(STEP) {
        clock.advance(Some(&skeleton), (Some(ID), &fallback), STEP);
        for &(sequence, from, to) in clock.sound_windows() {
            assert_eq!(sequence, 0);
            covered += to - from;
            if (from..to).contains(&4321) {
                hits += 1;
            }
        }
    }
    assert_eq!(
        covered,
        (3 * END).div_euclid(STEP) * STEP,
        "every tick once"
    );
    assert_eq!(hits, 3, "each of the three passes reaches tick 4321 once");
    // Not handed a clip (no skeleton): no window.
    let mut bare = LinkClock::default();
    bare.advance(None, (Some(ID), &fallback), STEP);
    assert_eq!(bare.sound_windows(), []);
}

/// A real bow's attack clip, played as a held item's clip (its parent's
/// attack handed down): its placed sound is reached once per pass.
///
/// ```text
/// EDEN_GAME_DAT=<archive> cargo test -p eden-client --lib -- --ignored a_held_bow_sounds
/// ```
#[test]
#[ignore = "requires the real Gw.dat (4.2 GB)"]
#[allow(clippy::unwrap_used, reason = "a retail fixture")]
fn a_held_bow_sounds_once_per_pass_of_its_attack_clip() {
    use super::LinkClock;
    use crate::agent_model::{AgentKind, AgentLoader};
    /// A labelled bow's model file.
    const BOW: u32 = 9380;
    /// One frame at 60 fps, in ticks.
    const STEP: i32 = 1_667;
    const PASSES: i32 = 3;
    let Some(path) = crate::retail_dat::game_dat() else {
        return;
    };
    let loader = AgentLoader::open_legacy_archive(std::path::Path::new(&path)).unwrap();
    let model = loader.load(&AgentKind::Npc { model_file_id: BOW }).unwrap();
    let skeleton = model.skeleton().unwrap();
    // The bow's clip with a placed sound.
    let (index, seq) = (0..skeleton.sequence_count())
        .filter_map(|i| Some((i, *skeleton.sequence(i)?)))
        .find(|&(i, _)| !skeleton.placed_sounds(i, i32::MIN, i32::MAX).is_empty())
        .expect("a clip with a placed sound");
    let fallback = |_: u32| None;
    let mut clock = LinkClock::default();
    let length = seq.end() - seq.start();
    assert_eq!(seq.loop_point(), seq.start(), "a whole-clip loop");
    let mut sounds = 0;
    for _ in 0..(PASSES * length).div_euclid(STEP) {
        clock.advance(Some(&skeleton), (Some(seq.id()), &fallback), STEP);
        for &(sequence, from, to) in clock.sound_windows() {
            assert_eq!(sequence, index);
            sounds += model.placed_sounds(sequence, from, to).len();
        }
    }
    println!("bow {BOW}: clip {index} ({length} ticks), {sounds} sounds in {PASSES} passes");
    assert_eq!(sounds, usize::try_from(PASSES).unwrap(), "once a pass");
}

/// A window's figure holds what is in use: a staff without the shield behind
/// it, a sword with it, a lone shield, and nothing while a bundle is carried.
/// **Fails if** the shield is held under a staff, or a bundle is shown.
#[test]
fn a_figure_holds_only_what_is_in_use() {
    let held_item = |item_type, flags| {
        Some(ItemData {
            flags,
            ..item(item_type, 100)
        })
    };
    let two = crate::inventory::ITEM_FLAG_TWO_HANDED;
    let shield = held_item(t::SHIELD, 0);
    let held = |lead, off| figure_links(&[lead, off]).map(|link| link.map(|item| item.item_type));
    let staff = held_item(t::STAFF, two);
    assert_eq!(held(staff, shield), [None, Some(t::STAFF), None, None]);
    assert_eq!(
        held(held_item(t::BOW, two), shield),
        [Some(t::BOW), None, None, None]
    );
    assert_eq!(
        held(held_item(t::SWORD, 0), shield),
        [None, Some(t::SWORD), None, Some(t::SHIELD)]
    );
    assert_eq!(held(None, shield), [None, None, None, Some(t::SHIELD)]);
    assert_eq!(held(held_item(t::BUNDLE, 0), shield), [None; 4]);
}
