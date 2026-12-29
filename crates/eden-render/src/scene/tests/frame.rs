//! The picture's framing, clear and lights.

use super::super::framing::{aspect_ratio, far_plane};
use super::super::placeholder::{
    PLACEHOLDER_CORNER_SIDES, PLACEHOLDER_MAX, PLACEHOLDER_MIN, PLACEHOLDER_NORMAL_OFFSET,
    PLACEHOLDER_STRIDE, placeholder_corners, placeholder_prism,
};
use super::super::types::{SceneCamera, ScenePose, Subject};
use super::super::{DepthAttachment, Scene, merge};
use super::{
    CLIENT_AMBIENT, PACKED_INDEX_BYTES, PACKED_VERTEX_BYTES, frame_pixels, framing, inked_fraction,
    load, textured_quad,
};
use crate::camera::frame_bounding_box;
use crate::gpu_tests::device_or_skip;
use crate::light::{OmniLight, PART_COLOURS, rig_uniform, rig_uniform_from_scene_with_omni};
use crate::offscreen::OffscreenTarget;

/// The descriptor and the bytes it describes are produced together, so
/// this is the check that they describe the *same* geometry.
///
/// Fails on a packing that writes a different number of floats per vertex than
/// [`PLACEHOLDER_STRIDE`] claims; a corner or a triangle added to one array and
/// not the other; an index that does not address a vertex -- which
/// `MeshPass::upload_mesh` refuses at runtime on a machine with a GPU, and
/// which CI, having no ICD, would never see.
#[test]
fn the_placeholder_descriptor_matches_the_bytes_it_describes() {
    let (desc, vertices, indices) = placeholder_prism();

    assert_eq!(desc.stride.get(), PLACEHOLDER_STRIDE);
    assert_eq!(desc.vertex_count, 8);
    assert_eq!(desc.index_count, 36);
    assert_eq!(
        vertices.len(),
        PACKED_VERTEX_BYTES,
        "the packed block must hold exactly `vertex_count` whole vertices"
    );
    assert_eq!(indices.len(), PACKED_INDEX_BYTES);

    for pair in indices.as_chunks::<2>().0 {
        let index = u16::from_le_bytes([pair[0], pair[1]]);
        assert!(
            u32::from(index) < desc.vertex_count,
            "index {index} does not address a vertex"
        );
    }

    assert_eq!(desc.position_offset, 0);
    assert_eq!(
        desc.normal_offset.map(std::num::NonZeroU16::get),
        Some(PLACEHOLDER_NORMAL_OFFSET),
        "the normal must follow the position, or `mesh.rs` reads the \
         position as a normal and the subject draws unshaded"
    );
}

/// The corners span the declared bounding box, and every normal points out
/// of it.
///
/// Fails on a corner table that visits a face twice and misses another, so the
/// box is not closed; a normal built from the wrong side, which turns the
/// shading inside out; a `min`/`max` mix-up, which would frame the camera
/// around a box the geometry is not in.
#[test]
fn every_placeholder_corner_is_on_the_bounding_box_and_its_normal_points_out() {
    let corners = placeholder_corners();
    assert_eq!(corners.len(), PLACEHOLDER_CORNER_SIDES.len());

    let mut seen = std::collections::BTreeSet::new();
    for (position, normal) in corners {
        for ((component, low), high) in position
            .into_iter()
            .zip(PLACEHOLDER_MIN)
            .zip(PLACEHOLDER_MAX)
        {
            // Bit-exact: the corner is a copy of one of the two constants,
            // not the result of a calculation over them.
            assert!(
                component.to_bits() == low.to_bits() || component.to_bits() == high.to_bits(),
                "corner component {component} is on neither face"
            );
        }
        for ((component, position_component), low) in
            normal.into_iter().zip(position).zip(PLACEHOLDER_MIN)
        {
            // No zero component: that is what makes a misread land
            // somewhere implausible rather than on a plausible small
            // value.
            assert!(
                component.abs() > 0.5,
                "normal component {component} is zero-ish"
            );
            // And it points away from the centre: negative on the `min`
            // face, positive on the `max` face.
            let on_low_face = position_component.to_bits() == low.to_bits();
            assert_eq!(
                component.is_sign_negative(),
                on_low_face,
                "the normal points into the box on one axis"
            );
        }
        seen.insert(position.map(f32::to_bits));
    }
    assert_eq!(seen.len(), 8, "two corners of the box coincide");
}

/// A scene-sized box the character-sized [`PLACEHOLDER_MIN`] box sits
/// inside, in game world space.
///
/// The numbers carry the *shape* of the measured Chapter 1 environment --
/// tens of thousands of units across, ground near `z = 0` -- rather than
/// the values themselves, which are an asset's and would pin this test to
/// an archive it cannot read.
pub(super) const SCENE_MIN: [f32; 3] = [-30000.0, -36000.0, -27000.0];

/// The other corner. See [`SCENE_MIN`].
pub(super) const SCENE_MAX: [f32; 3] = [25000.0, 22000.0, 200.0];

/// **The rule that decides whether a decoded backdrop is visible at all.**
///
/// `frame_bounding_box` derives near and far from the one box it frames.
/// That is right for one subject and wrong for two: framing a 150-unit
/// character puts `far` a few hundred units out, and a 60,000-unit backdrop
/// is then clipped away entirely. The symptom is an empty background, which
/// reads as *the environment did not decode* -- the exact false negative
/// the failure policy exists to prevent, and one no compile and no test of
/// the decoder can catch.
///
/// This drives the **same two calls `Scene::record` makes**, with no
/// device: `frame_bounding_box` on the framed subject, then [`far_plane`]
/// over the union from the eye that produced.
///
/// Fails on a far plane taken from the framed subject alone; a union that is
/// not a union; a sphere radius taken as the diagonal rather than half of it,
/// which would still pass the "covers it" half and quietly halve the depth
/// precision; a widening that fires on a **single** subject, which would
/// silently give a one-subject scene a different camera than
/// `frame_bounding_box` chose.
#[test]
fn the_far_plane_reaches_the_farthest_subject_and_never_shrinks() {
    let framed = frame_bounding_box(
        PLACEHOLDER_MIN,
        PLACEHOLDER_MAX,
        [0.0, 0.0, -1.0],
        [0.0, -1.0, 0.0],
        std::f32::consts::FRAC_PI_6,
        1.0,
    )
    .expect("the placeholder box frames");
    let eye = framed.eye();
    let floor = framed.near_far()[1];

    // One subject: the framing camera's own answer, untouched. A widening
    // here would mean a scene with nothing but a character silently gets a
    // camera nobody chose.
    assert_eq!(
        far_plane(Some((PLACEHOLDER_MIN, PLACEHOLDER_MAX)), eye, floor),
        floor,
        "the framed subject is already inside its own far plane"
    );
    // And nothing loaded is that answer too.
    assert_eq!(far_plane(None, eye, floor), floor);

    // Two subjects: the union, which the scene box swallows whole.
    let union = {
        let mut held = (PLACEHOLDER_MIN, PLACEHOLDER_MAX);
        merge(&mut held, SCENE_MIN, SCENE_MAX);
        held
    };
    assert_eq!(
        union,
        (SCENE_MIN, SCENE_MAX),
        "the scene box contains the prism, so the union is the scene box"
    );

    let far = far_plane(Some(union), eye, floor);
    assert!(
        far > floor,
        "far {far} did not grow past the framed subject's {floor}"
    );
    for x in [SCENE_MIN[0], SCENE_MAX[0]] {
        for y in [SCENE_MIN[1], SCENE_MAX[1]] {
            for z in [SCENE_MIN[2], SCENE_MAX[2]] {
                let corner =
                    ((x - eye[0]).powi(2) + (y - eye[1]).powi(2) + (z - eye[2]).powi(2)).sqrt();
                assert!(
                    far >= corner,
                    "far {far} does not reach a corner at {corner}"
                );
            }
        }
    }
}

/// Splits one frame into the texels the **pure green** atlas drew and
/// everything else that inked, with the mean R, G and B over the latter.
///
/// A green atlas has red and blue at exactly zero, and no base colour in
/// [`PART_COLOURS`] has a channel below `0.70` over an unconditional
/// ambient floor — so `R < 32` is the atlas and nothing else can be. The
/// means are taken over *everything else*, because the atlas quad's own red
/// and blue cannot report an ambient at all.
fn split_by_atlas(pixels: &[u8]) -> (usize, [f64; 3], usize) {
    let mut atlas = 0usize;
    let mut sums = [0.0_f64; 3];
    let mut other = 0usize;
    for texel in pixels.as_chunks::<4>().0 {
        if texel[0] < 32 && texel[2] < 32 && texel[1] > 64 {
            atlas += 1;
            continue;
        }
        if texel[1] <= 32 {
            continue;
        }
        other += 1;
        for (sum, channel) in sums.iter_mut().zip(texel.iter()) {
            *sum += f64::from(*channel);
        }
    }
    if other > 0 {
        for sum in &mut sums {
            *sum /= other as f64;
        }
    }
    (atlas, sums, other)
}

/// **THE WINDOW PASS IS LIT BY THE SCENE, NOT BY THE DIAGNOSTIC DEFAULT, AND
/// THE RIG CAN BE REPLACED UNDER A LOADED SCENE WITHOUT LOSING ITS TEXTURE.**
///
/// One scene, already holding an uploaded atlas and a part bound to it, is
/// drawn under the diagnostic rig, relit in place (what a chapter switch
/// needs) and drawn again; a scene built with the lit rig from the start must
/// then give the same picture. The failures:
///
/// * If [`Scene::set_rig`] did nothing, the lighting assertions go flat —
///   which is the same defect the `MeshPass::new` default was.
/// * If it were implemented by **rebuilding the pass**, the lighting would
///   change and the atlas would be silently lost: a rebuilt pass mints a
///   new tag, [`AtlasId::index_in`] refuses the old handle, and the part
///   falls back to the white texel and its diagnostic base colour. **The
///   picture is still a picture** — correctly placed, correctly shaded,
///   wrong texels — which is the one defect class an image cannot show and
///   the reason the rebuild is not allowed.
///
/// The instrument for the second half is a **pure green** 1x1 atlas, whose
/// texels have red and blue at exactly zero. No base colour in
/// [`PART_COLOURS`] has a channel below `0.70`, and the ambient floor is
/// unconditional, so an untextured part cannot produce `R < 32`. A count of
/// such texels is therefore *"how much of the frame the atlas drew"*, and
/// it must survive the relight **unchanged** — a rig cannot move a vertex.
///
/// **The discriminators are two CHANNEL RELATIONSHIPS, never a brightness**,
/// which a wrong ambient changes too: `R − B` isolates the ambient (the omni
/// light is pure green) and `G − R` the omni light (the warm ambient pushes it
/// the *other* way). An omni array written but a count left at zero, or a
/// cutoff and a reference transposed, leaves `G − R` where it was.
///
/// Fails on a `Scene` built through `MeshPass::new`, which ignores the rig
/// (the two built pictures differ), on a `set_rig` that writes nothing, or writes a rig the descriptors do
/// not point at — both freeze `R − B` and `G − R`. A `set_rig` that rebuilds
/// the pass — the green count collapses to zero. A write that lands in the
/// wrong half of the block: the ambient and the omni array are asserted
/// separately, and the warm ambient pushes `G − R` the *other* way, so neither
/// can pass on the other's account.
#[test]
fn setting_the_rig_relights_a_loaded_scene_and_leaves_its_atlases_bound() {
    let Some(device) = device_or_skip("the in-place light rig update") else {
        return;
    };

    let extent = [256, 256];
    let target = OffscreenTarget::with_depth(&device, extent).expect("a target with depth");

    // On the camera's side of the prism (`framing()` puts the eye at -Y) and
    // well inside `far / 32`, so the attenuation saturates at 1.0. Pure green,
    // so it cannot move `R - B`.
    let omni = OmniLight {
        position: [0.0, -120.0, -75.0],
        colour: [0.0, 1.0, 0.0],
        intensity: 1.0,
        far: Some(8000.0),
    };
    let lit_rig = || rig_uniform_from_scene_with_omni(&[], &[omni], CLIENT_AMBIENT);
    let loaded = |rig| {
        let mut scene = Scene::new(
            &device,
            target.subpass(),
            DepthAttachment::new(&device).expect("a depth format"),
            framing(),
            rig,
        )
        .expect("a scene");
        let green = scene
            .upload_atlas(1, 1, &[0, 255, 0, 255])
            .expect("the atlas uploads");
        let (desc, vertices, indices) = textured_quad(10.0, 100.0);
        load(
            &mut scene,
            Subject::Environment,
            (desc, &vertices, &indices),
            ([10.0, 0.0, -100.0], [100.0, 0.0, 0.0]),
            PART_COLOURS[0],
            Some(green),
        );
        // An untextured part beside it, because the atlas quad's own red and
        // blue are zero and cannot report an ambient at all.
        scene.load_placeholder().expect("the placeholder uploads");
        scene
    };
    // The diagnostic rig: the doll's two directionals over the renderer's
    // diagnostic grey, and NO omni light.
    let mut scene = loaded(rig_uniform());

    let (before_atlas, before_mean, before_other) =
        split_by_atlas(&frame_pixels(&target, &mut scene, extent));

    scene
        .set_rig(lit_rig())
        .expect("the rig is rewritten in place");

    let relit = frame_pixels(&target, &mut scene, extent);
    assert!(
        relit == frame_pixels(&target, &mut loaded(lit_rig()), extent),
        "a scene built with the lit rig draws another picture than one relit \
         in place"
    );
    let (after_atlas, after_mean, after_other) = split_by_atlas(&relit);
    println!(
        "atlas {before_atlas} -> {after_atlas}, other {before_mean:?} over \
         {before_other} -> {after_mean:?} over {after_other} on {:?}",
        device.device_ids()
    );

    assert!(
        before_atlas > 0,
        "the textured quad never drew, so this measures nothing about \
         whether its atlas survives"
    );
    assert_eq!(
        after_atlas, before_atlas,
        "the atlas stopped drawing across a rig update. That is what \
         rebuilding the pass does: a new pass tag, every issued `AtlasId` \
         refused, and every textured part silently flat"
    );
    assert!(
        before_other > 0 && after_other == before_other,
        "the two frames must draw the same geometry: only the rig differs, \
         and a rig cannot move a vertex"
    );

    // The ambient's hue, over the untextured part. Grey -> the client's cool.
    let before_cool = before_mean[2] - before_mean[0];
    let after_cool = after_mean[2] - after_mean[0];
    assert!(
        after_cool > before_cool + 2.0,
        "B - R went {before_cool:.2} -> {after_cool:.2}: the new \
         ambient did not reach the uniform, so the write did nothing the \
         shader can see"
    );

    // The omni light. The warm ambient pushes this the other way.
    let before_green = before_mean[1] - before_mean[0];
    let after_green = after_mean[1] - after_mean[0];
    assert!(
        after_green > before_green + 2.0,
        "G - R went {before_green:.2} -> {after_green:.2}: the omni block \
         or its count did not reach the uniform"
    );
}

/// Fails on a minimised window -- `0 x 0` on Windows, measured by
/// `eden-platform` -- reaching `frame_bounding_box` as a zero or infinite
/// aspect, which it refuses. That would turn an ordinary resize into a reported
/// render failure and stop the pregame loop.
#[test]
fn a_zero_extent_yields_no_aspect_ratio() {
    assert_eq!(
        aspect_ratio([1024, 768]).map(f32::to_bits),
        Some((1024.0_f32 / 768.0_f32).to_bits())
    );
    assert_eq!(aspect_ratio([0, 768]), None);
    assert_eq!(aspect_ratio([1024, 0]), None);
    assert_eq!(aspect_ratio([0, 0]), None);
}

/// **THE ELEVATION A MAP EXPLORER NEEDS IS REFUSED BY `frame_bounding_box`
/// AND DRAWN BY A CHOSEN POSE.**
///
/// The same view is asked for twice:
///
/// 1. through the **derived** path, with the eye axis raised off the plane
///    perpendicular to `up` — refused, `EyeAxisNotPerpendicular`, which is
///    the perpendicularity guard doing exactly what it is kept for; and
/// 2. through [`Scene::set_pose`], at an eye in the same direction —
///    drawn.
///
/// So a `set_framing_axes(up, axis)` would not have unblocked the explorer:
/// the value it set is the value the next call rejects. The refusal is
/// asserted rather than described, because *"the guard would refuse it"*
/// is precisely the kind of true-sounding claim to measure.
///
/// Fails on a pose path that still routes through `frame_bounding_box` — the
/// second half errors instead of drawing. A pose that is ignored, leaving the
/// derived camera in place — the frame is then framed on the perpendicular axis
/// and the final `set_pose(None)` half becomes indistinguishable from the
/// first. A near/far pair fitted to nothing — the frame comes back empty and
/// `inked` is zero.
#[test]
fn a_chosen_pose_draws_the_elevation_that_frame_bounding_box_refuses() {
    let Some(device) = device_or_skip("the chosen-pose camera") else {
        return;
    };

    let extent = [256, 256];
    let target = OffscreenTarget::with_depth(&device, extent).expect("a target with depth");
    let depth = DepthAttachment::new(&device).expect("a depth format");

    // The game's up, and an eye axis raised 45 degrees off the perpendicular
    // plane -- the shape of an explorer looking down at a map.
    let up = [0.0_f32, 0.0, -1.0];
    let elevated = [
        0.0_f32,
        -std::f32::consts::FRAC_1_SQRT_2,
        -std::f32::consts::FRAC_1_SQRT_2,
    ];

    // (1) The derived path refuses it, before any device work.
    let refusal = frame_bounding_box(
        PLACEHOLDER_MIN,
        PLACEHOLDER_MAX,
        up,
        elevated,
        std::f32::consts::FRAC_PI_3,
        1.0,
    );
    assert!(
        matches!(
            refusal,
            Err(crate::camera::ProjectionError::EyeAxisNotPerpendicular { .. })
        ),
        "the perpendicularity guard must refuse an elevated axis; got {refusal:?}"
    );

    // (2) The chosen-pose path draws it.
    let mut scene = Scene::new(
        &device,
        target.subpass(),
        depth,
        SceneCamera {
            up,
            // Deliberately the framing axis the derived path would have
            // used: it must be IGNORED once a pose is set, so the second half
            // tests the pose and not the axis.
            axis: [0.0, -1.0, 0.0],
            fov_y_radians: std::f32::consts::FRAC_PI_3,
        },
        rig_uniform(),
    )
    .expect("a scene");
    scene.load_placeholder().expect("the placeholder uploads");

    let mut centre = [0.0_f32; 3];
    for (slot, (lo, hi)) in centre
        .iter_mut()
        .zip(PLACEHOLDER_MIN.iter().zip(PLACEHOLDER_MAX.iter()))
    {
        *slot = f32::midpoint(*lo, *hi);
    }
    let reach = 400.0_f32;
    scene.set_pose(Some(ScenePose {
        eye: [
            centre[0] + reach * elevated[0],
            centre[1] + reach * elevated[1],
            centre[2] + reach * elevated[2],
        ],
        target: centre,
    }));
    assert!(scene.pose().is_some(), "the pose is held");

    let inked = inked_fraction(&target, &mut scene, extent);
    assert!(
        inked > 0.01,
        "an elevated chosen pose drew {inked} of the frame"
    );

    // And it goes back: clearing the pose returns to the derived camera,
    // which frames the same prism from the perpendicular axis and still
    // draws. Without this, "the pose works" would be indistinguishable
    // from "the pose is the only camera there is".
    scene.set_pose(None);
    assert!(scene.pose().is_none());
    let derived = inked_fraction(&target, &mut scene, extent);
    assert!(
        derived > 0.01,
        "clearing the pose must restore the derived camera; drew {derived}"
    );
}
