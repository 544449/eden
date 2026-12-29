//! The agent layer through the production `Scene` path, on a real device.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::arithmetic_side_effects,
    clippy::integer_division,
    reason = "pixel bookkeeping over a 320x240 literal extent in a test"
)]

use std::num::NonZeroU16;

use eden_assets::model::MeshDesc;

use super::{AgentLayer, AgentPart};
use crate::camera::{CLIENT_NEAR_FAR, camera};
use crate::device::RenderDevice;
use crate::gpu_tests::device_or_skip;
use crate::light::{CLEAR_COLOUR, PART_COLOURS, rig_uniform};
use crate::mesh::{AtlasId, PaletteMatrix};
use crate::offscreen::OffscreenTarget;
use crate::scene::{
    DepthAttachment, Scene, types::PartAppearance, types::PartGeometry, types::SceneCamera,
    types::ScenePose,
};

const EXTENT: [u32; 2] = [320, 240];

/// A 40-unit-wide, 80-tall two-group quad standing on the model origin in
/// the `x`/`z` plane (up is `-z`), facing `-y`: group 0 the legs, group 1 the
/// body, stride 28 with the group index at 24.
fn two_group_figure() -> (MeshDesc, Vec<u8>, Vec<u8>) {
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    for (group, (z0, z1)) in (0_u32..).zip([(0.0_f32, -40.0_f32), (-40.0, -80.0)]) {
        let base = u16::try_from(group * 4).unwrap();
        for (x, z) in [(-20.0_f32, z0), (20.0, z0), (20.0, z1), (-20.0, z1)] {
            for value in [x, 0.0, z, 0.0, -1.0, 0.0] {
                vertices.extend_from_slice(&value.to_le_bytes());
            }
            vertices.extend_from_slice(&group.to_le_bytes());
        }
        for index in [base, base + 1, base + 2, base + 2, base + 3, base] {
            indices.extend_from_slice(&index.to_le_bytes());
        }
    }
    let desc = MeshDesc {
        group_offset: NonZeroU16::new(24),
        normal_offset: NonZeroU16::new(12),
        ..MeshDesc::bare(8, NonZeroU16::new(28).unwrap(), 12)
    };
    (desc, vertices, indices)
}

fn framing() -> SceneCamera {
    SceneCamera {
        up: [0.0, 0.0, -1.0],
        axis: [0.0, -1.0, 0.0],
        fov_y_radians: std::f32::consts::FRAC_PI_4,
    }
}

const POSE: ScenePose = ScenePose {
    eye: [0.0, -1_200.0, -40.0],
    target: [0.0, 0.0, -40.0],
};

/// An empty scene under [`POSE`] and the target it is drawn into.
fn posed_scene(device: &RenderDevice) -> (OffscreenTarget, Scene) {
    let target = OffscreenTarget::with_depth(device, EXTENT).expect("target");
    let depth = DepthAttachment::new(device).expect("depth");
    let mut scene =
        Scene::new(device, target.subpass(), depth, framing(), rig_uniform()).expect("scene");
    scene.set_pose(Some(POSE));
    (target, scene)
}

/// [`two_group_figure`] as an agent's part.
fn figure_part<'a>(
    (desc, vertices, indices): (MeshDesc, &'a [u8], &'a [u8]),
    atlas: Option<AtlasId>,
) -> AgentPart<'a> {
    AgentPart {
        geometry: PartGeometry {
            desc,
            vertices,
            indices,
            min: [-20.0, 0.0, -80.0],
            max: [20.0, 0.0, 0.0],
        },
        appearance: PartAppearance {
            base_colour: PART_COLOURS[1],
            atlas,
            blend: None,
            alpha_test: None,
        },
    }
}

fn frame(target: &OffscreenTarget, scene: &mut Scene) -> Vec<u8> {
    let mut builder = target.begin_command_buffer().expect("begin");
    target.begin(&mut builder, CLEAR_COLOUR).expect("pass");
    scene.record(&mut builder, EXTENT).expect("record");
    target.finish(builder).expect("read back")
}

/// Mean column of the inked texels, or `None` for an empty frame. Ink is
/// green: the clear colour has none.
fn inked_column(pixels: &[u8]) -> Option<f32> {
    let width = EXTENT[0] as usize;
    let (sum, n) = pixels
        .as_chunks::<4>()
        .0
        .iter()
        .enumerate()
        .filter(|(_, t)| t[1] > 32)
        .fold((0.0_f64, 0_usize), |(s, n), (i, _)| {
            (s + (i % width) as f64, n + 1)
        });
    (n > 0).then_some((sum / n as f64) as f32)
}

/// Inked columns split into runs separated by blank columns.
fn inked_runs(pixels: &[u8]) -> Vec<(u32, u32)> {
    let width = EXTENT[0] as usize;
    let mut cols = vec![false; width];
    for (i, t) in pixels.as_chunks::<4>().0.iter().enumerate() {
        if t[1] > 32 {
            cols[i % width] = true;
        }
    }
    let mut runs: Vec<(u32, u32)> = Vec::new();
    for (x, inked) in (0_u32..).zip(cols) {
        match (inked, runs.last_mut()) {
            (true, Some(run)) if run.1 + 1 == x => run.1 = x,
            (true, _) => runs.push((x, x)),
            (false, _) => {}
        }
    }
    runs
}

/// The column the scene's camera projects `world` to.
fn column_of(world: [f32; 3]) -> f32 {
    let cam = camera(
        POSE.eye,
        POSE.target,
        framing().up,
        framing().fov_y_radians,
        EXTENT[0] as f32 / EXTENT[1] as f32,
        CLIENT_NEAR_FAR[0],
        CLIENT_NEAR_FAR[1],
    )
    .expect("the scene's camera");
    let clip = cam
        .view_projection()
        .mul_vec4([world[0], world[1], world[2], 1.0]);
    f32::midpoint(clip[0] / clip[3], 1.0) * EXTENT[0] as f32
}

fn at(x: f32) -> Vec<PaletteMatrix> {
    let m = [
        [1.0, 0.0, 0.0, x],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
    ];
    vec![m, m]
}

fn boxed(x: f32) -> ([f32; 3], [f32; 3]) {
    ([x - 20.0, 0.0, -80.0], [x + 20.0, 0.0, 0.0])
}

/// **The agents outlive their map's scenery, not their map**: with the props
/// cleared (a quality change uploads them again) a drawn agent still takes its
/// pose and its texture stays; with the map cleared both are gone. **Fails if**
/// agents load as props: they vanished until the next map.
#[test]
fn an_agent_outlives_the_scenery_but_not_the_map() {
    let Some(device) = device_or_skip("the agents' subject") else {
        return;
    };
    let (target, mut scene) = posed_scene(&device);
    let atlas = scene.upload_atlas(1, 1, &[255; 4]).expect("an atlas");
    let (desc, vertices, indices) = two_group_figure();
    let part = figure_part((desc, &vertices, &indices), Some(atlas));
    let mut layer = AgentLayer::default();
    let _ = layer
        .add_model(&mut scene, (crate::Subject::Agents, 0), [part])
        .expect("upload");
    assert!(layer.spawn(&mut scene, 7, 0));

    scene.clear_subject(crate::Subject::Props);
    scene.clear_subject(crate::Subject::Environment);
    assert_eq!(layer.pose(&mut scene, 7, &[at(0.0)], boxed(0.0)), 1);
    assert!(scene.has_atlas(atlas));
    assert!(inked_column(&frame(&target, &mut scene)).is_some(), "drawn");

    scene.clear_map();
    assert_eq!(layer.pose(&mut scene, 7, &[at(0.0)], boxed(0.0)), 0);
    assert!(!scene.has_atlas(atlas));
}

/// **AN AGENT DRAWS WHERE ITS POSE PUTS IT, MOVES WITH IT, AND GOES WHEN IT
/// DESPAWNS.** A template alone draws nothing; one spawned agent posed at
/// `x = -200` inks around the column the scene's camera projects `-200` to;
/// posed at `+200` the ink moves there; a second agent of the same model draws
/// beside it from the same upload; a despawn removes one and the next spawn
/// reuses its parts.
///
/// Fails on: a template left visible (an extra figure at the origin); `pose`
/// applying the palette to the wrong agent's parts or not at all (the figure
/// stays hidden, frame empty); `spawn` sharing the template's handles (one
/// figure moves both); a despawn that leaves the parts drawn. The reference is
/// `camera::camera` over the same pose and planes `Scene` uses; a 3 px
/// tolerance covers rasterisation. With no device it skips.
#[test]
fn an_agent_draws_where_its_pose_puts_it() {
    let Some(device) = device_or_skip("the agent layer") else {
        return;
    };
    let (target, mut scene) = posed_scene(&device);

    let (desc, vertices, indices) = two_group_figure();
    let mut layer = AgentLayer::default();
    let part = figure_part((desc, &vertices, &indices), None);
    assert_eq!(
        layer
            .add_model(&mut scene, (crate::Subject::Agents, 0), [part])
            .expect("upload")
            .len(),
        1
    );
    assert!(!layer.spawn(&mut scene, 99, 5), "no model 5");
    assert_eq!(
        inked_column(&frame(&target, &mut scene)),
        None,
        "a template is hidden"
    );

    assert!(layer.spawn(&mut scene, 7, 0));
    assert_eq!(
        inked_column(&frame(&target, &mut scene)),
        None,
        "unposed is hidden"
    );

    for x in [-200.0_f32, 200.0] {
        assert_eq!(layer.pose(&mut scene, 7, &[at(x)], boxed(x)), 1);
        let got = inked_column(&frame(&target, &mut scene)).expect("the agent drew");
        let want = column_of([x, 0.0, -40.0]);
        assert!(
            (got - want).abs() <= 3.0,
            "x {x}: ink at column {got}, camera puts it at {want}"
        );
    }

    assert!(layer.spawn(&mut scene, 8, 0));
    assert_eq!(layer.pose(&mut scene, 8, &[at(-200.0)], boxed(-200.0)), 1);
    assert_eq!(
        inked_runs(&frame(&target, &mut scene)).len(),
        2,
        "two agents, one upload"
    );

    assert!(layer.despawn(&mut scene, 7));
    let runs = inked_runs(&frame(&target, &mut scene));
    assert_eq!(runs.len(), 1, "{runs:?}");
    assert!(
        (runs[0].0 as f32) < column_of([0.0, 0.0, -40.0]),
        "agent 8 is the one left"
    );
    assert_eq!(layer.stats().pooled, 1);
    assert!(layer.spawn(&mut scene, 9, 0));
    assert_eq!(layer.stats().pooled, 0, "the spawn took the pooled parts");
    assert_eq!(
        layer.pose(&mut scene, 7, &[at(0.0)], boxed(0.0)),
        0,
        "7 is gone"
    );

    // Churn: a hundred despawn/spawn rounds of two agents never make a set
    // beyond the peak of two alive at once (the module docs' bound).
    for round in 0..100_u32 {
        for id in [8, 9] {
            assert!(layer.despawn(&mut scene, id + round * 2));
        }
        for id in [8, 9] {
            assert!(layer.spawn(&mut scene, id + (round + 1) * 2, 0));
        }
    }
    let stats = layer.stats();
    assert_eq!((stats.agents, stats.pooled, stats.sets), (2, 0, 2));
}

/// Inked texels and their mean row.
fn ink(pixels: &[u8]) -> (usize, f32) {
    let width = EXTENT[0] as usize;
    let rows: Vec<usize> = (0..)
        .zip(pixels.as_chunks::<4>().0)
        .filter(|(_, t)| t[1] > 32)
        .map(|(i, _): (usize, _)| i / width)
        .collect();
    let mean = rows.iter().sum::<usize>() as f32 / rows.len().max(1) as f32;
    (rows.len(), mean)
}

/// **A PART DRAWS THE LOD RANGE IT IS SET TO, FROM ONE UPLOAD.** The figure's
/// 12 indices uploaded whole, LOD 0 = all, LOD 1 = the legs' 6, LOD 2 = the
/// body's 6: LOD 0 inks both halves, LOD 1 the lower half, LOD 2 the upper,
/// and a despawned agent's parts come back at LOD 0.
///
/// Fails on: a window that does not reach the draw (LOD 1 inks as LOD 0); a
/// spawned copy that loses its template's windows; a pooled set kept at its
/// last LOD. Halves by ink count and mean row; with no device it skips.
#[test]
fn a_part_draws_the_lod_range_it_is_set_to() {
    let Some(device) = device_or_skip("the agent layer LODs") else {
        return;
    };
    let (target, mut scene) = posed_scene(&device);
    let (desc, vertices, indices) = two_group_figure();
    let mut layer = AgentLayer::default();
    let part = figure_part((desc, &vertices, &indices), None);
    let template = layer
        .add_model(&mut scene, (crate::Subject::Agents, 0), [part])
        .expect("upload")[0];
    assert!(
        !scene.set_lod_windows(template, [(0, 12), (0, 6), (6, 7)]),
        "past the block"
    );
    assert!(scene.set_lod_windows(template, [(0, 12), (0, 6), (6, 6)]));
    assert!(layer.spawn(&mut scene, 7, 0));
    assert_eq!(layer.pose(&mut scene, 7, &[at(0.0)], boxed(0.0)), 1);
    let (whole, whole_row) = ink(&frame(&target, &mut scene));
    assert!(whole > 0, "LOD 0 drew");

    layer.set_lod(&mut scene, 7, 1);
    let (legs, legs_row) = ink(&frame(&target, &mut scene));
    layer.set_lod(&mut scene, 7, 2);
    let (body, body_row) = ink(&frame(&target, &mut scene));
    assert!(layer.reduced());
    for half in [legs, body] {
        assert!(
            half * 3 < whole * 2 && half * 3 > whole,
            "{half} of {whole}"
        );
    }
    assert!(
        legs_row > whole_row && body_row < whole_row,
        "{legs_row} {body_row}"
    );

    assert!(layer.despawn(&mut scene, 7));
    assert!(layer.spawn(&mut scene, 8, 0));
    assert_eq!(layer.pose(&mut scene, 8, &[at(0.0)], boxed(0.0)), 1);
    assert_eq!(
        ink(&frame(&target, &mut scene)).0,
        whole,
        "pooled back at LOD 0"
    );
}

/// **AN ANCHORED PART TAKES THE LOD ITS RULE PICKS FROM ITS DISTANCE, AND
/// A COUNT OF 0 HIDES IT.** A loaded part (a map prop's) anchored at the
/// origin with LOD 2 empty: a rule that picks 2 for the eye's distance
/// empties the frame, one that picks 1 draws the legs, and no rule (LOD
/// selection off) puts it back at LOD 0.
///
/// Fails on: a rule fed the wrong distance or size; an empty window that still
/// draws or panics; selection off that leaves the part reduced. Ink counts
/// against the same part's LOD 0; with no device it skips.
#[test]
fn an_anchored_part_takes_the_lod_its_rule_picks() {
    let Some(device) = device_or_skip("the anchored LODs") else {
        return;
    };
    let (target, mut scene) = posed_scene(&device);
    let (desc, vertices, indices) = two_group_figure();
    let id = scene
        .load(
            crate::Subject::Props,
            PartGeometry {
                desc,
                vertices: &vertices,
                indices: &indices,
                min: [-20.0, 0.0, -80.0],
                max: [20.0, 0.0, 0.0],
            },
            crate::Transform::IDENTITY,
            PartAppearance {
                base_colour: PART_COLOURS[1],
                atlas: None,
                blend: None,
                alpha_test: None,
            },
        )
        .expect("upload");
    assert!(scene.set_lod_windows(id, [(0, 12), (0, 6), (6, 0)]));
    assert!(scene.set_lod_anchor(id, Some(([0.0; 3], (36.0, 72.0)))));
    let (whole, _) = ink(&frame(&target, &mut scene));
    assert!(whole > 0);
    // The eye is 1200 from the origin in y and 40 in z.
    let want = 1_200.0_f32 * 1_200.0 + 40.0 * 40.0;
    let far = |d2: f32, size: (f32, f32)| {
        assert_eq!(size, (36.0, 72.0));
        if (d2 - want).abs() < 1.0 { 2 } else { 0 }
    };
    assert_eq!(scene.select_lods(POSE.eye, Some(&far)), 1);
    assert_eq!(ink(&frame(&target, &mut scene)).0, 0, "hidden at LOD 2");
    assert_eq!(scene.select_lods(POSE.eye, Some(&|_, _| 1)), 1);
    let (legs, _) = ink(&frame(&target, &mut scene));
    assert!(legs > 0 && legs < whole, "{legs} of {whole}");
    assert_eq!(scene.select_lods(POSE.eye, None), 1);
    assert_eq!(scene.select_lods(POSE.eye, None), 0, "nothing reduced");
    assert_eq!(ink(&frame(&target, &mut scene)).0, whole);
}
