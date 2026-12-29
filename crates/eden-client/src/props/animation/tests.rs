//! Unit tests for the per-frame prop pose, and the retail checks
//! (`#[ignore]`, `EDEN_GAME_DAT`) on 113021, 292251 and 33665.

#![allow(
    clippy::float_cmp,
    clippy::cast_precision_loss,
    clippy::too_many_lines,
    clippy::arithmetic_side_effects,
    reason = "test scaffolding over literal fixtures and census counters"
)]

use std::collections::{BTreeMap, BTreeSet};

use eden_assets::map::PropInstance;
use eden_assets::model::PoseMatrix;
use eden_assets::model::billboard::ViewBases;

use super::{
    Action, AnimatedInstance, Bounds, FrameStep, PropAnimation, frame_ticks, group_boxes_in,
    instance_root, next_view, posed_box, schedule,
};
use crate::map_content::geometry::{MapProps, PropPolicy, load_props};

/// The headless prime's catch-up counts its 60 Hz frames: 2^20 s is
/// 62,914,560 of them, and 1.5 s is 90 whole frames (an f32 remainder stops
/// shrinking past 2^19 s and the loop never ends).
#[test]
fn the_prime_counts_its_frames_past_2_to_the_19_seconds() {
    assert_eq!(super::prime_steps(1_048_576.0).len(), 62_914_560);
    let steps: Vec<f32> = super::prime_steps(1.5).collect();
    assert_eq!(steps.len(), 90);
    assert!(steps.iter().all(|&dt| (dt - 1.0 / 60.0).abs() < 1e-9));
    assert_eq!(super::prime_steps(0.0).len(), 0);
}

fn prop(position: [f32; 3], basis: [[f32; 3]; 2], scale: f32) -> PropInstance {
    PropInstance {
        filename_index: 0,
        position,
        basis,
        scale,
        unknown_2a: 0.0,
        flags_2e: 0,
        footprint: Vec::new(),
    }
}

/// **THE ROOT PLACES A VERTEX WHERE THE BAKE DOES.** `bake_instance` writes
/// `position + scale * (c v.x + b v.y - a v.z)` (`prop_rotation`'s columns
/// `(c, b, -a)`); a yaw of 90 degrees: `a = (0,0,-1)`, `b = (-1,0,0)`,
/// `c = a x b = (0,1,0)`. `v = (1,2,3)`, scale 2, at `(10,20,30)`:
/// `R v = (-2, 1, 3)`, world `(6, 22, 36)`.
///
/// Fails on a transposed root (`R^T v = (2, -1, 3)`, world `(14, 18, 36)`), a
/// scale left off the rotation, a translation in the wrong slot.
#[test]
fn the_instance_root_places_a_vertex_where_the_bake_does() {
    let placed = prop(
        [10.0, 20.0, 30.0],
        [[0.0, 0.0, -1.0], [-1.0, 0.0, 0.0]],
        2.0,
    );
    let root = instance_root(&placed);
    assert_eq!(root.transform_point([1.0, 2.0, 3.0]), [6.0, 22.0, 36.0]);
    // At rest (a = up, b = +y) the root is `scale * I + position`.
    let rest = instance_root(&prop(
        [1.0, 2.0, 3.0],
        [[0.0, 0.0, -1.0], [0.0, 1.0, 0.0]],
        1.0,
    ));
    assert_eq!(rest.transform_point([0.0; 3]), [1.0, 2.0, 3.0]);
    assert_eq!(rest.transform_point([1.0, 0.0, 0.0]), [2.0, 2.0, 3.0]);
}

/// Vertices `(position, u32 group)`, stride 16.
fn vertices(list: &[([f32; 3], u32)]) -> Vec<u8> {
    let mut out = Vec::new();
    for (p, g) in list {
        for v in p {
            out.extend_from_slice(&v.to_le_bytes());
        }
        out.extend_from_slice(&g.to_le_bytes());
    }
    out
}

/// **EACH GROUP'S BOX IS ITS OWN VERTICES', AND A GROUP PAST THE COUNT IS
/// CLAMPED TO THE LAST** (`mesh.vert`'s clamp).
///
/// Fails on one box for the whole part (a moving group would leave it); the
/// group read at the wrong offset; an out-of-range group dropped instead of
/// clamped.
#[test]
fn each_group_gets_its_own_box_and_a_stray_index_clamps_to_the_last() {
    let bytes = vertices(&[
        ([0.0, 0.0, 0.0], 0),
        ([1.0, 1.0, 1.0], 0),
        ([10.0, 0.0, 0.0], 1),
        ([20.0, 5.0, 0.0], 7),
    ]);
    let boxes = group_boxes_in((16, 0, Some(12)), &bytes, 2);
    assert_eq!(boxes.len(), 2);
    assert_eq!(boxes[0], Some(([0.0; 3], [1.0; 3])));
    assert_eq!(boxes[1], Some(([10.0, 0.0, 0.0], [20.0, 5.0, 0.0])));
    // No group field: every vertex is group 0.
    let flat = group_boxes_in((16, 0, None), &bytes, 1);
    assert_eq!(flat, vec![Some(([0.0; 3], [20.0, 5.0, 1.0]))]);
}

/// **A POSED PART'S BOX FOLLOWS EACH GROUP'S MATRIX.**
///
/// Fails on one matrix applied to every group; the box left at load time (a
/// moved part is culled where it no longer is).
#[test]
fn a_posed_box_moves_each_group_by_its_own_matrix() {
    let boxes = vec![Some(([0.0; 3], [1.0; 3])), Some(([0.0; 3], [1.0; 3]))];
    let lift = |z: f32| PoseMatrix::IDENTITY.translate([0.0, 0.0, z]).rows;
    let posed = posed_box(&boxes, &[lift(0.0), lift(100.0)]).expect("two boxes");
    assert_eq!(posed, ([0.0; 3], [1.0, 1.0, 101.0]));
}

/// **A CULLED INSTANCE PAUSES, A STILL ONE IS POSED ONCE, A BILLBOARD FOLLOWS
/// THE VIEW**.
///
/// Fails on: Advancing a culled prop (the client pauses it); re-posing a still
/// prop every frame; not re-posing a billboard whose clock is still when the
/// camera turns.
#[test]
fn the_schedule_pauses_culled_props_and_turns_billboards_with_the_view() {
    // Never posed: pose now, even culled and still.
    assert_eq!(schedule(false, false, false), Action::Pose);
    // Posed and still (not moving, no billboard turn): kept.
    assert_eq!(schedule(true, false, true), Action::Keep);
    assert_eq!(schedule(true, false, false), Action::Keep);
    // Changing and visible: posed. Changing and culled: paused.
    assert_eq!(schedule(true, true, true), Action::Pose);
    assert_eq!(schedule(true, true, false), Action::Pause);
}

/// **A CAMERA LOOKING STRAIGHT DOWN KEEPS THE PREVIOUS BASES**.
///
/// Fails on: Dropping the view to `None` (billboards snap to their authored
/// rotation) or reporting a change.
#[test]
fn a_vertical_camera_keeps_the_previous_view() {
    let first = ViewBases::from_direction([1.0, 0.0, 0.5]);
    let (view, changed) = next_view(None, Some([1.0, 0.0, 0.5]));
    assert_eq!(view, first);
    assert!(changed);
    let (kept, changed) = next_view(view, Some([0.0, 0.0, 1.0]));
    assert_eq!(kept, first);
    assert!(!changed);
    let (same, changed) = next_view(view, Some([1.0, 0.0, 0.5]));
    assert_eq!(same, first);
    assert!(!changed);
    let (turned, changed) = next_view(view, Some([0.0, 1.0, 0.5]));
    assert_ne!(turned, first);
    assert!(changed);
}

/// **THE CLOCK STEP IS THE JITTERED, TRUNCATED TICK COUNT.** Frame 0, prop 0
/// takes `PROP_JITTER[0] = 1.00`: `0.25 * 100000 = 25000`; prop 1 takes 1.04,
/// about 26000 (truncated in `f32`).
///
/// Fails on no jitter (25000 for prop 1), seconds not ticks, an index that does
/// not roll with the frame.
#[test]
fn the_frame_step_is_jittered_and_truncated() {
    assert_eq!(frame_ticks(0.25, 0, 0), 25_000);
    let jittered = frame_ticks(0.25, 0, 1);
    assert!((25_999..=26_000).contains(&jittered), "{jittered}");
    // The index rolls with the frame: frame 1, prop 0 is entry 1.
    assert_eq!(frame_ticks(0.25, 1, 0), jittered);
    assert_eq!(frame_ticks(0.0, 3, 5), 0);
}

// ---------------------------------------------------------------- retail

const REQUIRE_ENV: &str = "EDEN_REQUIRE_GAME_DAT";
const MAPS: [u32; 3] = [113_021, 292_251, 33_665];

pub(crate) fn archive_source() -> Option<eden_store::LegacyArchiveSource> {
    let path = crate::retail_dat::game_dat()?;
    match eden_store::LegacyArchiveSource::open(&path) {
        Ok(source) => Some(source),
        Err(error) => {
            let required = std::env::var(REQUIRE_ENV).as_deref() == Ok("1");
            assert!(
                !required,
                "{REQUIRE_ENV}=1 and the archive would not open: {error}"
            );
            println!("SKIPPED -- NOT A PASS: {error}");
            None
        }
    }
}

fn finite(b: Bounds) -> bool {
    b.0.iter().chain(&b.1).all(|v| v.is_finite())
}

/// Every instance's palettes: one per part, one matrix per group of that
/// part's table, all finite.
fn check_palettes(anim: &PropAnimation, map: u32) {
    for (i, instance) in anim.instances.iter().enumerate() {
        let model = &anim.models[instance.model];
        assert_eq!(
            instance.palettes.len(),
            model.parts.len(),
            "map {map} inst {i}"
        );
        for (k, part) in model.parts.iter().enumerate() {
            let (palette, bounds) = anim.part_pose(i, k).expect("a part");
            assert_eq!(
                palette.len(),
                usize::try_from(part.groups.group_count()).unwrap(),
                "map {map} model {} part {k}: palette size != group count",
                model.model_id
            );
            assert!(
                palette.iter().flatten().flatten().all(|v| v.is_finite()),
                "map {map} model {} part {k}: non-finite palette",
                model.model_id
            );
            assert!(finite(bounds), "map {map} inst {i} part {k}: {bounds:?}");
        }
    }
}

/// **RETAIL: palette sizes match the group counts, poses stay finite over 3
/// seconds of frames under a turning camera, and the group index reaches the
/// template's vertex bytes (a GWToolbox++ fix).**
///
/// Fails on a palette built per transform instead of per group, a template
/// whose group field was stripped or rewritten (every vertex at group 0), or a
/// NaN from a billboard under a degenerate view.
#[test]
#[ignore = "requires the real Gw.dat (4.2 GB); set EDEN_REQUIRE_GAME_DAT=1 to make a skip a failure"]
fn retail_animated_props_pose_finite_with_one_matrix_per_group() {
    let Some(source) = archive_source() else {
        return;
    };
    let mut grouped_templates = 0_usize;
    for map in MAPS {
        let props = load_props(&source, map, PropPolicy::default());
        let mut anim = props.animation().clone();
        let (moving, billboard) = anim.census();
        println!(
            "map {map}: {} animated models, {} instances ({moving} moving, {billboard} billboard), \
             {} parts total",
            anim.model_count(),
            anim.instance_count(),
            props.len()
        );
        assert!(anim.instance_count() > 0, "map {map}: nothing animated");
        check_palettes(&anim, map);

        for model in &anim.models {
            for k in 0..model.parts.len() {
                let (desc, bytes, ..) = props.part(model.first_template + k).expect("template");
                let Some(at) = desc.group_offset else {
                    continue;
                };
                let stride = usize::from(desc.stride.get());
                let at = usize::from(at.get());
                if bytes
                    .chunks_exact(stride)
                    .any(|v| u32::from_le_bytes(v[at..at + 4].try_into().unwrap()) > 0)
                {
                    grouped_templates += 1;
                }
            }
        }

        for frame in 0..180_u32 {
            let yaw = frame as f32 * 0.05;
            let dir = if frame == 90 {
                [0.0, 0.0, 1.0] // straight down: keeps the last view
            } else {
                [yaw.cos(), yaw.sin(), 0.4]
            };
            anim.update(
                FrameStep {
                    dt: 1.0 / 60.0,
                    view_direction: Some(dir),
                },
                |_| true,
                |_, _, palette, bounds| {
                    assert!(palette.iter().flatten().flatten().all(|v| v.is_finite()));
                    assert!(finite(bounds));
                },
            );
        }
        check_palettes(&anim, map);
    }
    println!("templates whose vertices select a group > 0: {grouped_templates}");
    assert!(
        grouped_templates > 0,
        "no animated template carries a per-vertex group > 0: the group index did \
         not reach the vertex bytes (a GWToolbox++ fix)"
    );
}

/// Parts keyed by origin `(model, instance, geoset)`, with their index.
fn baked_by_origin(props: &MapProps, skip: &BTreeSet<usize>) -> BTreeMap<(u32, usize, u32), usize> {
    let mut out = BTreeMap::new();
    let mut i = 0;
    while let Some(origin) = props.part_origin(i) {
        if !skip.contains(&i) {
            out.insert((origin.model_id, origin.instance, origin.geoset), i);
        }
        i += 1;
    }
    out
}

/// **RETAIL: A STATIC PROP IS BYTE-IDENTICAL TO TODAY'S BAKE**, and the only
/// instances missing from the bake are the ones posed per frame. A posed
/// instance whose model shows no geoset at rest (the bake strips the default-hidden
/// ones; 10 on 113021) is in neither bake.
///
/// Fails on a change to `bake_instance` or to which instances bake; an animated
/// instance ALSO baked (drawn twice) or neither; the bake keeping the
/// default-hidden geosets (the hidden-at-rest instances bake with `animate`
/// off).
#[test]
#[ignore = "requires the real Gw.dat (4.2 GB); set EDEN_REQUIRE_GAME_DAT=1 to make a skip a failure"]
fn retail_static_props_bake_byte_identically() {
    let Some(source) = archive_source() else {
        return;
    };
    for map in MAPS {
        let on = load_props(&source, map, PropPolicy::default());
        let off = load_props(
            &source,
            map,
            PropPolicy {
                animate: false,
                ..PropPolicy::default()
            },
        );
        assert!(off.animation().is_empty());
        let templates: BTreeSet<usize> = on
            .animation()
            .models
            .iter()
            .flat_map(|m| m.first_template..m.first_template + m.parts.len())
            .collect();
        let on_baked = baked_by_origin(&on, &templates);
        let off_baked = baked_by_origin(&off, &BTreeSet::new());
        let mut identical = 0_usize;
        for (key, &i) in &on_baked {
            let j = off_baked[key];
            let (a, b) = (on.part(i).unwrap(), off.part(j).unwrap());
            assert!(
                a.0 == b.0 && a.1 == b.1 && a.2 == b.2 && a.3 == b.3 && a.4 == b.4,
                "map {map} {key:?}: a static prop's bake changed"
            );
            identical += 1;
        }
        let on_instances: BTreeSet<usize> = on_baked.keys().map(|k| k.1).collect();
        let off_instances: BTreeSet<usize> = off_baked.keys().map(|k| k.1).collect();
        // A bake strips the geosets the default state hides, so a posed
        // instance whose model shows none of its geosets at rest bakes to
        // nothing with `animate` off too: posed, in neither bake.
        let animation = on.animation();
        let hidden_at_rest = |instance: &&AnimatedInstance| {
            let model = &animation.models[instance.model];
            model
                .parts
                .iter()
                .all(|part| model.default_hidden.contains(&part.geoset))
        };
        let posed: BTreeSet<usize> = animation.instances.iter().map(|i| i.prop_index).collect();
        let posed_hidden: BTreeSet<usize> = animation
            .instances
            .iter()
            .filter(hidden_at_rest)
            .map(|i| i.prop_index)
            .collect();
        let posed_shown: BTreeSet<usize> = posed.difference(&posed_hidden).copied().collect();
        let missing: BTreeSet<usize> = off_instances.difference(&on_instances).copied().collect();
        println!(
            "map {map}: {identical} static parts identical; {} instances posed per frame ({} hidden at rest)",
            posed.len(),
            posed_hidden.len()
        );
        assert_eq!(
            missing, posed_shown,
            "map {map}: posed set (shown at rest) != instances missing from the bake"
        );
        assert!(
            off_instances.is_disjoint(&posed_hidden),
            "map {map}: an instance hidden at rest baked with animate off"
        );
        assert!(
            on_instances.is_disjoint(&posed),
            "map {map}: an instance drawn twice"
        );
    }
}

/// **RETAIL: THINGS MOVE, AND BILLBOARDS TURN WITH THE CAMERA.** On 113021,
/// 1.5 s of clock changes a moving instance's palette; a billboard instance's
/// palette differs between two yaws and not between two identical views.
///
/// Fails on a clock that never advances, a `prime` that forgets to re-pose, or
/// a view that never reaches the pose.
#[test]
#[ignore = "requires the real Gw.dat (4.2 GB); set EDEN_REQUIRE_GAME_DAT=1 to make a skip a failure"]
fn retail_props_move_and_billboards_face_the_view() {
    let Some(source) = archive_source() else {
        return;
    };
    let props = load_props(&source, 113_021, PropPolicy::default());
    let mut owned = props.animation().clone();
    let anim = &mut owned;
    let pose = |anim: &mut PropAnimation, dir: [f32; 3]| {
        anim.update(
            FrameStep {
                dt: 0.0,
                view_direction: Some(dir),
            },
            |_| true,
            |_, _, _, _| {},
        );
        anim.instances
            .iter()
            .map(|i| i.palettes.clone())
            .collect::<Vec<_>>()
    };
    let t0 = pose(anim, [1.0, 0.0, 0.3]);
    anim.prime(1.5);
    let t1 = pose(anim, [1.0, 0.0, 0.3]);
    let moved = anim
        .instances
        .iter()
        .enumerate()
        .filter(|(i, inst)| anim.models[inst.model].moves && t0[*i] != t1[*i])
        .count();
    let moving = anim.census().0;
    println!("113021: {moved} of {moving} moving instances changed after 1.5 s");
    assert!(moved > 0);

    let a = pose(anim, [1.0, 0.0, 0.3]);
    // The same view again is no change: only MOVING instances are re-posed.
    let still: BTreeSet<usize> = anim
        .instances
        .iter()
        .enumerate()
        .filter(|(_, inst)| !anim.models[inst.model].moves)
        .map(|(i, _)| i)
        .collect();
    let mut reposed_still = 0;
    anim.update(
        FrameStep {
            dt: 0.0,
            view_direction: Some([1.0, 0.0, 0.3]),
        },
        |_| true,
        |i, _, _, _| reposed_still += usize::from(still.contains(&i)),
    );
    assert_eq!(reposed_still, 0, "a still view re-posed a still billboard");
    let b = pose(anim, [0.0, 1.0, 0.3]);
    let mut turned = 0;
    let mut billboards = 0;
    for (i, inst) in anim.instances.iter().enumerate() {
        if anim.models[inst.model].billboard {
            billboards += 1;
            if a[i] != b[i] {
                turned += 1;
            }
        }
    }
    println!("113021: {turned} of {billboards} billboard instances turned with a 90-degree yaw");
    assert!(billboards > 0);
    assert_eq!(turned, billboards, "a billboard did not follow the view");
}

/// **RETAIL COST: one frame's CPU for every animated and billboard instance,
/// nothing culled** (the worst case; the window pauses culled ones). Budget
/// 2 ms. Printed, and asserted only against 20 ms so a
/// debug build or a loaded machine cannot redden it.
#[test]
#[ignore = "requires the real Gw.dat (4.2 GB); set EDEN_REQUIRE_GAME_DAT=1 to make a skip a failure"]
fn retail_per_frame_cost() {
    let Some(source) = archive_source() else {
        return;
    };
    for map in [113_021_u32, 292_251] {
        let props = load_props(&source, map, PropPolicy::default());
        let mut anim = props.animation().clone();
        let mut times = Vec::new();
        let mut parts = 0;
        for frame in 0..300_u32 {
            let yaw = frame as f32 * 0.01;
            let started = std::time::Instant::now();
            let stats = anim.update(
                FrameStep {
                    dt: 1.0 / 60.0,
                    view_direction: Some([yaw.cos(), yaw.sin(), 0.4]),
                },
                |_| true,
                |_, _, palette, _| {
                    std::hint::black_box(palette);
                },
            );
            times.push(started.elapsed().as_secs_f64() * 1e6);
            parts = stats.parts;
        }
        times.sort_by(f64::total_cmp);
        let mean = times.iter().sum::<f64>() / times.len() as f64;
        println!(
            "map {map}: {} instances, {parts} parts/frame: mean {mean:.0} us, median {:.0} us, \
             p99 {:.0} us, max {:.0} us",
            anim.instance_count(),
            times[times.len().div_euclid(2)],
            times[(times.len() * 99).div_euclid(100)],
            times[times.len() - 1]
        );
        assert!(mean < 20_000.0, "map {map}: {mean} us per frame");
    }
}

/// **`270`'S WIRE IS THE CLIENT'S**: `anim` indexes the 26-entry id table (1
/// and 9 are the gadget's activated and deactivated clips), and `b`'s bit 0 is
/// start-at-end plus no cross-fade (`3`), bit 1 one-shot (`4`). Fails on a
/// shifted table or the flag bits swapped.
#[test]
fn the_wire_animation_names_a_sequence_and_its_flags() {
    use super::{PROP_ANIMATIONS, prop_animation_flags};
    use crate::agent_model::gadget::{SEQUENCE_ACTIVATED, SEQUENCE_DEACTIVATED};
    assert_eq!(PROP_ANIMATIONS.first(), Some(&0));
    assert_eq!(PROP_ANIMATIONS.get(1), Some(&SEQUENCE_ACTIVATED));
    assert_eq!(PROP_ANIMATIONS.get(9), Some(&SEQUENCE_DEACTIVATED));
    assert_eq!(PROP_ANIMATIONS.last(), Some(&0x4312_f307));
    assert_eq!(
        [0, 1, 2, 3].map(prop_animation_flags),
        [0, 3, 4, 7],
        "-(b & 1) & 3 | (b & 2) << 1"
    );
}

/// **A TAGGED PROP TAKES THE SERVER'S SEQUENCE**: on map 165811 a section-4 tag
/// names a posed instance; `set_animation` with its model's activated clip from
/// the end moves its palette; an unknown tag sets nothing. Fails if tagged
/// models are baked, the tag never reaches the instance, or the new clip is not
/// posed.
#[test]
#[ignore = "requires the real Gw.dat (4.2 GB); set EDEN_REQUIRE_GAME_DAT=1 to make a skip a failure"]
fn retail_a_tagged_prop_takes_the_servers_sequence() {
    use super::{PROP_ANIMATIONS, prop_animation_flags};
    const MAP: u32 = 165_811;
    const ACTIVATED: usize = 1;
    // `b` 3: from the end AND one-shot (`prop_animation_flags(3) == 7`). With
    // `b` 1 alone the clip loops, and `SequencePlayback::advance` wraps a time
    // at `end` to the loop point on the very next update, before the pose, as
    // the client does; so the end of a LOOPING clip is never drawn and "its end
    // is posed" needs the one-shot clamp.
    const AT_END_HELD: u32 = 3;
    let Some(source) = archive_source() else {
        return;
    };
    let props = load_props(&source, MAP, PropPolicy::default());
    let mut anim = props.animation().clone();
    let id = PROP_ANIMATIONS[ACTIVATED];
    let Some((tag, at)) = anim
        .tagged()
        .into_iter()
        .find(|&(_, at)| anim.sequence_ids(at).contains(&id))
    else {
        println!("SKIPPED -- NOT A PASS: map {MAP} has no tagged prop with {id:#x}");
        return;
    };
    let palette = |anim: &mut PropAnimation| {
        anim.update(
            FrameStep {
                dt: 0.0,
                view_direction: Some([1.0, 0.0, 0.3]),
            },
            |_| true,
            |_, _, _, _| {},
        );
        // Every part, not part 0: on 165801 (tag 6059) part 0 hangs on a bone
        // neither clip moves (parts 7 and 8 move).
        (0..)
            .map_while(|part| anim.part_pose(at, part).map(|(p, _)| p.to_vec()))
            .collect::<Vec<_>>()
    };
    let before = palette(&mut anim);
    let unknown = (0..=u16::MAX)
        .find(|t| anim.tagged().iter().all(|&(held, _)| held != *t))
        .expect("a tag no prop holds");
    assert!(
        !anim.set_animation(unknown, id, 0),
        "an unknown tag sets nothing"
    );
    assert!(anim.set_animation(tag, id, prop_animation_flags(AT_END_HELD)));
    let after = palette(&mut anim);
    assert!(!before.is_empty(), "the prop poses before the change");
    let moved: Vec<usize> = (0..before.len())
        .filter(|&p| before.get(p) != after.get(p))
        .collect();
    println!("tag {tag}: parts moved {moved:?} of {}", before.len());
    assert_ne!(
        before, after,
        "tag {tag}: the activated clip's end is posed"
    );
}

/// A bone-less `0x0FA1` chunk carrying `(id, start, end)` local sequences
/// (`agent_model::sequences`' test fixture, again).
fn sequence_skeleton(rows: &[(u32, i32, i32)]) -> Vec<u8> {
    use eden_assets::model::{SKELETON_HEADER_LEN, SKELETON_VERSION};
    let mut c = vec![0_u8; SKELETON_HEADER_LEN];
    c[..4].copy_from_slice(&SKELETON_VERSION.to_le_bytes());
    c[0x18..0x1c].copy_from_slice(&u32::try_from(rows.len()).unwrap().to_le_bytes());
    for &(id, start, end) in rows {
        c.push(0);
        c.extend_from_slice(&id.to_le_bytes());
        c.extend_from_slice(&start.to_le_bytes());
        c.extend_from_slice(&end.to_le_bytes());
        c.extend_from_slice(&[0, 0]);
        c.extend_from_slice(&0_u32.to_le_bytes());
        c.extend_from_slice(&0.0_f32.to_le_bytes());
    }
    c
}

/// Model 1 over the skeleton `bytes` with these geosets (one group each):
/// still, one instance, no visibility lists.
fn bare_model(bytes: &std::sync::Arc<[u8]>, geosets: &[u32]) -> super::AnimatedModel {
    use eden_assets::model::{GroupTable, SequencePlayback, Skeleton, SkeletonData};
    let skeleton = Skeleton::parse(bytes).expect("parses");
    let parts = geosets
        .iter()
        .map(|&geoset| super::ModelPart {
            geoset,
            groups: GroupTable::from_parts(&[1], &[0]).expect("one group"),
            boxes: Vec::new(),
        })
        .collect();
    super::AnimatedModel {
        default_hidden: std::collections::BTreeSet::new(),
        model_id: 1,
        skeleton: SkeletonData::parse(std::sync::Arc::clone(bytes)).expect("parses"),
        parts,
        first_template: 0,
        playback: SequencePlayback::default_for_prop(&skeleton),
        moves: false,
        billboard: false,
        instances: vec![0],
        vis: None,
    }
}

/// The unposed instance of `model` on its default sequence, with no server
/// sequence set.
fn bare_instance(model: &super::AnimatedModel) -> super::AnimatedInstance {
    let origin = ([0.0; 3], [0.0; 3]);
    super::AnimatedInstance {
        model: 0,
        prop_index: 0,
        root: PoseMatrix::IDENTITY,
        clip: model.playback.map(|play| super::Clip {
            sequence: 0,
            flags: 0,
            play,
        }),
        fade: super::CrossFade::default(),
        blend: 0.0,
        set: false,
        palettes: vec![Vec::new(); model.parts.len()],
        bounds: vec![origin; model.parts.len()],
        union: origin,
        posed: false,
        vis: super::VisLatch::default(),
        vis_hidden: std::collections::BTreeSet::new(),
        overridden: super::SequenceOverride::Default,
        server: None,
        idle: false,
    }
}

/// A map's props holding `instance` of `model`, under these tags.
fn props_of(
    model: super::AnimatedModel,
    instance: super::AnimatedInstance,
    tags: &[(u16, usize)],
) -> PropAnimation {
    PropAnimation {
        by_id: BTreeMap::from([(model.model_id, 0)]),
        by_prop: std::collections::HashMap::from([(instance.prop_index, 0)]),
        models: vec![model],
        instances: vec![instance],
        view: None,
        frame: 0,
        tags: tags.iter().copied().collect(),
        sound_windows: Vec::new(),
        steady: false,
        birds: None,
        posed: Vec::new(),
    }
}

/// One tagged instance (tag 7) of a part-less model whose sequence 0
/// plays: what `set_animation` and `update` need, without geometry.
fn one_tagged_prop() -> PropAnimation {
    let bytes: std::sync::Arc<[u8]> =
        sequence_skeleton(&[(0x10, 0, 50_000), (0x20, 100_000, 150_000)]).into();
    let model = super::AnimatedModel {
        moves: true,
        ..bare_model(&bytes, &[])
    };
    let instance = super::AnimatedInstance {
        posed: true,
        ..bare_instance(&model)
    };
    props_of(model, instance, &[(7, 0)])
}

/// **A PROP'S SERVER SEQUENCE CROSS-FADES IN 0.2 S UNLESS `b & 1`**: after
/// `270` with `b = 0`, the next 0.05 s frame still draws sequence 0 fading out
/// (`0 < w < 1`, jittered step); with `b = 1` (start at the end, no cross-fade)
/// it is cut.
///
/// Fails when `set_animation` replaces the clip without the fade (`w` is `0` in
/// the first case).
#[test]
fn a_props_server_sequence_fades_in_unless_told_not_to() {
    use super::prop_animation_flags;
    let step = FrameStep {
        dt: 0.05,
        view_direction: None,
    };
    let mut faded = one_tagged_prop();
    assert!(faded.set_animation(7, 0x20, prop_animation_flags(0)));
    faded.update(step, |_| true, |_, _, _, _| {});
    let instance = &faded.instances[0];
    assert!(
        instance.blend > 0.0 && instance.blend < 1.0,
        "sequence 0 fading out: {}",
        instance.blend
    );
    assert_eq!(instance.fade.old().map(|c| c.sequence), Some(0));
    assert_eq!(instance.clip.map(|c| c.sequence), Some(1));

    let mut cut = one_tagged_prop();
    assert!(cut.set_animation(7, 0x20, prop_animation_flags(1)));
    cut.update(step, |_| true, |_, _, _, _| {});
    assert_eq!(cut.instances[0].blend, 0.0, "b & 1: no cross-fade");
}

/// Model 252324's own shape (map 389544): sequence 0 `0x303419c9`
/// [2200000, 2203333] and the idle `0x35e6ae29` [166666, 1123333]; one
/// visibility track, gate 31, keys `[0, 2200000, 2233333]`, parity 0, listing
/// submodel 0 (the one-texel box). One part, geoset 0. Bone-less: its pose
/// fails, which the visibility step does not wait for.
fn rune_ring() -> PropAnimation {
    let bytes = one_track_skeleton(
        &[0, 2_200_000, 2_233_333],
        &[
            (0x3034_19c9, 2_200_000, 2_203_333),
            (0x35e6_ae29, 166_666, 1_123_333),
        ],
    );
    let skeleton = eden_assets::model::Skeleton::parse(&bytes).expect("parses");
    assert_eq!(skeleton.vis_track_count(), 1);
    // Its sequence 0 holds the box shown throughout (`vis_moves`), so it
    // does not move.
    let model = super::AnimatedModel {
        model_id: 252_324,
        vis: Some(one_list(0)),
        ..bare_model(&bytes, &[0])
    };
    let instance = super::AnimatedInstance {
        posed: true,
        ..bare_instance(&model)
    };
    props_of(model, instance, &[(7395, 0)])
}

/// **AN OFFLINE GADGET PLAYS ITS IDLE, AND THE IDLE'S VISIBILITY TRACKS HIDE
/// THE SLAB**. Fixture: the rune ring's sequences and box track
/// ([`rune_ring`]). Before a sequence is set, `part_hidden` has no opinion (the
/// load-time default decides); `play_idle` sets `0x35e6ae29` on the tagged
/// instance, and one frame later its box is hidden; a second `play_idle`
/// changes nothing; a server sequence 0 (`0x303419c9`) shows the box again (the
/// rising edge). Fails on: `play_idle` picking the table's first sequence,
/// `step_vis` not called (or called only after a successful pose: this
/// fixture's pose fails), or `part_hidden` ignoring the latch.
#[test]
fn an_offline_gadget_plays_its_idle_and_the_idle_hides_the_slab() {
    let step = FrameStep {
        dt: 0.0,
        view_direction: None,
    };
    let mut ring = rune_ring();
    assert_eq!(
        ring.part_hidden(0, 0),
        None,
        "no sequence set: the default decides"
    );
    assert_eq!(ring.play_idle(), 1);
    assert_eq!(
        ring.instances[0].clip.map(|c| c.sequence),
        Some(1),
        "the idle, table index 1"
    );
    ring.update(step, |_| true, |_, _, _, _| {});
    assert_eq!(ring.part_hidden(0, 0), Some(true), "the idle hides the box");
    assert_eq!(ring.play_idle(), 0, "a set sequence is kept");
    assert!(ring.set_animation(7395, 0x3034_19c9, 2));
    ring.update(step, |_| true, |_, _, _, _| {});
    assert_eq!(
        ring.part_hidden(0, 0),
        Some(false),
        "sequence 0 shows it again"
    );
}

/// **THE OFFLINE IDLE IS SWITCHABLE, AND AN OVERRIDE WINS OVER IT** (OURS, the
/// explorer). Fixture: [`rune_ring`]. `drop_idle` puts the idle instance back
/// on the table's first sequence (the box shows again); `play_idle` takes it
/// back; a `Sequence0` override is kept by both; the `Default` override goes
/// back to the idle while the switch is on; a frozen clip carries
/// `SEQUENCE_FLAG_FROZEN` at its clamped tick; `instance_state` names the tag
/// and the playing id. Fails on: `drop_idle` leaving the idle, a switch flip
/// overriding an override, the frozen tick not clamped.
#[test]
fn the_offline_idle_is_switchable_and_an_override_wins() {
    use super::SequenceOverride;
    let step = FrameStep {
        dt: 0.0,
        view_direction: None,
    };
    let mut ring = rune_ring();
    assert_eq!(ring.play_idle(), 1);
    ring.update(step, |_| true, |_, _, _, _| {});
    assert_eq!(ring.part_hidden(0, 0), Some(true), "the idle hides the box");
    assert_eq!(ring.drop_idle(), 1);
    assert_eq!(ring.instances[0].clip.map(|c| c.sequence), Some(0));
    ring.update(step, |_| true, |_, _, _, _| {});
    assert_eq!(ring.part_hidden(0, 0), Some(false), "sequence 0 shows it");
    assert_eq!(ring.play_idle(), 1, "switched back on");
    assert!(ring.set_override(0, SequenceOverride::Sequence0, true));
    assert_eq!(ring.instances[0].clip.map(|c| c.sequence), Some(0));
    assert_eq!(ring.play_idle(), 0, "an override is kept");
    assert_eq!(ring.drop_idle(), 0, "nothing plays the idle now");
    assert!(ring.set_override(0, SequenceOverride::Default, true));
    assert_eq!(ring.instances[0].clip.map(|c| c.sequence), Some(1));
    let state = ring.instance_state(0).expect("instance 0");
    assert_eq!(state.tag, Some(7395));
    assert_eq!(state.sequence_id, Some(0x35e6_ae29));
    assert!(state.idle);
    assert!(ring.set_override(0, SequenceOverride::Frozen(i32::MAX), true));
    let clip = ring.instances[0].clip.expect("a clip");
    assert_ne!(clip.flags & eden_assets::model::SEQUENCE_FLAG_FROZEN, 0);
    assert_eq!(clip.play.tick(), clip.play.window().1, "clamped to the end");
}

/// A skeleton with no bones, one visibility track (gate 31, parity 0,
/// `keys`) and `sequences` (`id`, `start`, `end`).
fn one_track_skeleton(keys: &[i32], sequences: &[(u32, i32, i32)]) -> std::sync::Arc<[u8]> {
    use eden_assets::model::{SKELETON_HEADER_LEN, SKELETON_VERSION};
    let mut c = vec![0_u8; SKELETON_HEADER_LEN];
    c[..4].copy_from_slice(&SKELETON_VERSION.to_le_bytes());
    let count = u32::try_from(sequences.len()).expect("a few");
    c[0x18..0x1c].copy_from_slice(&count.to_le_bytes());
    c[0x38..0x3c].copy_from_slice(&1_u32.to_le_bytes());
    let key_count = u32::try_from(keys.len()).expect("a few");
    for word in [31_u32, key_count, 0] {
        c.extend_from_slice(&word.to_le_bytes());
    }
    for key in keys {
        c.extend_from_slice(&key.to_le_bytes());
    }
    for &(id, start, end) in sequences {
        c.push(0);
        c.extend_from_slice(&id.to_le_bytes());
        c.extend_from_slice(&start.to_le_bytes());
        c.extend_from_slice(&end.to_le_bytes());
        c.extend_from_slice(&[0, 0]);
        c.extend_from_slice(&0_u32.to_le_bytes());
        c.extend_from_slice(&0.0_f32.to_le_bytes());
    }
    c.into()
}

/// Track 0's list: one object of `raw_kind` naming submodel / geoset 0.
fn one_list(raw_kind: u32) -> eden_assets::animation::vis::VisObjectLists {
    use eden_assets::animation::vis::{VisObject, VisObjectLists};
    VisObjectLists {
        lists: vec![vec![VisObject { raw_kind, index: 0 }]],
    }
}

/// **A MODEL WHOSE SEQUENCE-0 VISIBILITY TRACKS CHANGE IS ANIMATED**. Sequence
/// 0 is `[0, 100000]`; track 0 hides geoset 0 before key 50000 and shows it
/// after. `vis_moves` says yes for that, and no for a key only at the start, a
/// key past the end, or a list naming a cloud (kind 2) instead of a submodel.
/// Fails when: (1) the start's own edges counted (the load-time default is no
/// change); (2) keys past the sequence end counted; (3) a non-submodel list
/// counted.
#[test]
fn a_model_whose_sequence_0_tracks_change_is_animated() {
    use eden_assets::model::{SequencePlayback, Skeleton};
    let moves = |keys: &[i32], kind: u32| {
        let bytes = one_track_skeleton(keys, &[(0x1234, 0, 100_000)]);
        let skeleton = Skeleton::parse(&bytes).expect("parses");
        let playback = SequencePlayback::default_for_prop(&skeleton);
        super::vis_moves(&skeleton, Some(&one_list(kind)), playback)
    };
    assert!(moves(&[0, 50_000], 0), "shown at 50000, inside the window");
    assert!(!moves(&[0], 0), "hidden from the start and throughout");
    assert!(
        !moves(&[0, 200_000], 0),
        "the change is past the window's end"
    );
    assert!(!moves(&[0, 50_000], 2), "a cloud is not a submodel");
}

/// **AN UN-MESSAGED PROP'S VISIBILITY TRACKS RUN EVERY FRAME**.
/// No sequence is set; the model is animated by its tracks alone
/// (`moves`, as `classify` sets it). At the start geoset 0 is hidden; 0.6 s
/// later (60,000 ticks and more, past key 50000) it shows. Fails when: (1)
/// `step_vis` still gated on a set sequence; (2) `part_hidden` still gated on a
/// set sequence.
#[test]
fn an_unmessaged_prop_steps_its_visibility_tracks_every_frame() {
    let bytes = one_track_skeleton(&[0, 50_000], &[(0x1234, 0, 100_000)]);
    let model = super::AnimatedModel {
        moves: true,
        vis: Some(one_list(0)),
        ..bare_model(&bytes, &[0])
    };
    let instance = bare_instance(&model);
    let mut props = props_of(model, instance, &[]);
    let step = FrameStep {
        dt: 0.0,
        view_direction: None,
    };
    props.update(step, |_| true, |_, _, _, _| {});
    assert_eq!(props.part_hidden(0, 0), Some(true), "hidden at the start");
    props.prime(0.6);
    props.update(step, |_| true, |_, _, _, _| {});
    assert_eq!(
        props.part_hidden(0, 0),
        Some(false),
        "shown after key 50000"
    );
}

/// **A GEOSET THE DEFAULT STATE HIDES IS KEPT, HIDDEN UNTIL A SET SEQUENCE'S
/// TRACKS SHOW IT** (phoenix 28108's subs 1-6). A still model whose clock does
/// not run: the default-hidden geoset 0 is `Some(true)`, geoset 1 is left
/// alone; once a sequence is set, the tracks decide. Fails on the
/// default-hidden part drawn while the clock does not run, or still hidden
/// after the tracks show it.
#[test]
fn a_default_hidden_geoset_waits_for_a_set_sequence() {
    let bytes = one_track_skeleton(&[0, 50_000], &[(0x1234, 0, 100_000)]);
    let model = super::AnimatedModel {
        default_hidden: std::collections::BTreeSet::from([0]),
        vis: Some(one_list(0)),
        ..bare_model(&bytes, &[0, 1])
    };
    let instance = super::AnimatedInstance {
        clip: None,
        ..bare_instance(&model)
    };
    let mut props = props_of(model, instance, &[]);
    assert_eq!(props.part_hidden(0, 0), Some(true), "default-hidden");
    assert_eq!(props.part_hidden(0, 1), None, "the default shows it");
    props.instances[0].set = true;
    assert_eq!(props.part_hidden(0, 0), Some(false), "the tracks show it");
}

/// **A PROP CLIP'S SOUND WINDOWS** -- a clock that moved `t0 → t1` gives `[t0,
/// t1)` from the sequence's start; one that wrapped gives `[t0, end)` then a
/// window ending at `t1`; one that held, or a clip that changed sequence, gives
/// none. Fails on an absolute tick handed out, a wrap dropped, or a held clock
/// sounding every frame.
#[test]
fn a_prop_clips_sound_windows_are_sequence_times() {
    use eden_assets::model::{SequencePlayback, Skeleton};
    let bytes = sequence_skeleton(&[(0x10, 10_000, 60_000), (0x20, 100_000, 150_000)]);
    let skeleton = Skeleton::parse(&bytes).expect("parses");
    let play = SequencePlayback::start(skeleton.sequence(0).expect("seq 0"), 0).expect("plays");
    let clip = |sequence, tick| super::Clip {
        sequence,
        flags: 0,
        play: play.at_time(tick),
    };
    let windows = |a, b| super::clip_sound_windows(&skeleton, a, b);
    assert_eq!(
        windows(clip(0, 11_000), clip(0, 12_000)),
        vec![(0, 1_000, 2_000)]
    );
    assert!(windows(clip(0, 12_000), clip(0, 12_000)).is_empty(), "held");
    let wrapped = windows(clip(0, 59_000), clip(0, 11_000));
    assert_eq!(wrapped.len(), 2, "a wrap: {wrapped:?}");
    assert_eq!(wrapped[0], (0, 49_000, 50_000));
    assert_eq!(wrapped[1].2, 1_000, "the second ends at t1");
    assert!(
        windows(clip(0, 11_000), clip(1, 101_000)).is_empty(),
        "changed"
    );
}

/// **A POSED PROP'S CLOCK HANDS OUT ITS SOUND WINDOW** -- one `update` with a
/// non-zero step leaves one window for prop 0 on sequence 0 that moved forward;
/// a zero step leaves none. Fails on: Windows not cleared per frame, or not
/// recorded.
#[test]
fn a_posed_props_clock_hands_out_its_sound_window() {
    let mut props = one_tagged_prop();
    let still = FrameStep {
        dt: 0.0,
        view_direction: None,
    };
    props.update(still, |_| true, |_, _, _, _| {});
    assert!(props.sound_windows().is_empty(), "no time passed");
    let step = FrameStep {
        dt: 0.05,
        view_direction: None,
    };
    props.update(step, |_| true, |_, _, _, _| {});
    let windows = props.sound_windows();
    assert_eq!(windows.len(), 1, "{windows:?}");
    let (prop, sequence, from, to) = windows[0];
    assert_eq!((prop, sequence), (0, 0));
    assert!(from < to, "forward: {from} .. {to}");
}

/// **the timeline reads back the clip's window, loop point and time; `seek`
/// clamps into the window; `set_paused` holds the clock across an update and
/// resumes it; `set_once` holds the last frame.** Fails on: `seek` not
/// clamping, a paused clip advancing, or a one-shot wrapping to its loop point.
#[test]
fn the_sequence_timeline_reads_seeks_pauses_and_plays_once() {
    let step = FrameStep {
        dt: 0.05,
        view_direction: None,
    };
    let mut prop = one_tagged_prop();
    let line = prop.timeline(0).expect("a clip");
    assert_eq!((line.start, line.end), (0, 50_000));
    assert!(line.loop_point >= line.start && line.loop_point <= line.end);
    assert!(!line.once && !line.paused);
    assert!(prop.seek(0, 80_000));
    assert_eq!(
        prop.timeline(0).map(|l| l.time),
        Some(50_000),
        "clamped to the end"
    );
    assert!(prop.seek(0, 10_000));
    assert!(prop.set_paused(0, true));
    prop.update(step, |_| true, |_, _, _, _| {});
    assert_eq!(
        prop.timeline(0).map(|l| (l.time, l.paused)),
        Some((10_000, true))
    );
    assert!(prop.set_paused(0, false));
    prop.update(step, |_| true, |_, _, _, _| {});
    assert!(prop.timeline(0).is_some_and(|l| l.time > 10_000), "resumed");
    assert!(prop.set_once(0, true));
    assert!(prop.seek(0, 49_000));
    for _ in 0..20 {
        prop.update(step, |_| true, |_, _, _, _| {});
    }
    assert_eq!(
        prop.timeline(0).map(|l| l.time),
        Some(50_000),
        "held at its end"
    );
    assert!(!prop.seek(5, 0), "no such instance");
}
