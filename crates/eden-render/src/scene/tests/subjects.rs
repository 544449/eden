//! Subjects loaded, drawn and cleared on their own.

use super::super::placeholder::{PLACEHOLDER_MAX, PLACEHOLDER_MIN, placeholder_prism};
use super::super::types::{PartAppearance, PartGeometry, SceneCamera, Subject};
use super::super::{DepthAttachment, Scene, Transform};
use super::frame::{SCENE_MAX, SCENE_MIN};
use super::{frame_pixels, framing, inked_fraction, load, textured_quad};
use crate::camera::frame_bounding_box;
use crate::gpu_tests::device_or_skip;
use crate::light::{CLEAR_COLOUR, PART_COLOURS, rig_uniform};
use crate::offscreen::OffscreenTarget;

/// **EACH PART SAMPLES THE ATLAS ITS OWN `load` NAMED — through the window
/// path's own type.**
///
/// The window draws through [`Scene::record`] and nothing else, so this is
/// where the join is measurable without a swapchain: two parts, two
/// atlases, uploaded through [`Scene::upload_atlas`] and named per part.
/// One atlas is pure red and the other pure green, and the two quads stand
/// in the left and right halves of the frame — so *which* atlas each part
/// sampled is readable off the image, which is the one thing a picture of
/// a character cannot tell you.
///
/// The colours are chosen against the rig rather than for contrast: the
/// base colour is `PART_COLOURS[0]`, and the assertion is on the **hue**
/// each half is dominated by, not on a luminance. `light.rs`'s clear colour
/// has zero green, so a green-dominant texel cannot come from the
/// background.
///
/// Fails on: `Scene::record` writing `None` into `MeshDraw::atlas` and losing
/// what `load` was told, which is exactly the state this file was in before the
/// join was wired — both halves come back at the base colour. One atlas bound
/// for every part — both halves come back the same hue, which is the
/// wrong-atlas defect in the form a picture *can* show. The two handles swapped
/// — the halves come back inverted. An `AtlasId` recycled across a reload would
/// land here too.
#[test]
fn each_part_samples_the_atlas_its_own_load_named() {
    let Some(device) = device_or_skip("the scene's per-part atlas") else {
        return;
    };

    let extent = [256, 256];
    let target = OffscreenTarget::with_depth(&device, extent).expect("a target with depth");
    let depth = DepthAttachment::new(&device).expect("a depth format");
    let mut scene =
        Scene::new(&device, target.subpass(), depth, framing(), rig_uniform()).expect("a scene");

    // 1x1 atlases, so every texel of a quad comes from one known colour and
    // the assertion needs no sampling argument.
    let red = scene
        .upload_atlas(1, 1, &[255, 0, 0, 255])
        .expect("the red atlas uploads");
    let green = scene
        .upload_atlas(1, 1, &[0, 255, 0, 255])
        .expect("the green atlas uploads");
    assert_ne!(red, green, "two uploads must not name one atlas");

    let (desc, vertices, indices) = textured_quad(-100.0, -10.0);
    load(
        &mut scene,
        Subject::Character,
        (desc, &vertices, &indices),
        ([-100.0, 0.0, -100.0], [-10.0, 0.0, 0.0]),
        PART_COLOURS[0],
        Some(red),
    );
    let (desc, vertices, indices) = textured_quad(10.0, 100.0);
    load(
        &mut scene,
        Subject::Character,
        (desc, &vertices, &indices),
        ([10.0, 0.0, -100.0], [100.0, 0.0, 0.0]),
        PART_COLOURS[1],
        Some(green),
    );

    let mut builder = target
        .begin_command_buffer()
        .expect("begin the command buffer");
    target
        .begin(&mut builder, CLEAR_COLOUR)
        .expect("begin the render pass");
    scene
        .record(&mut builder, extent)
        .expect("record the scene draws");
    let pixels = target.finish(builder).expect("submit and read back");

    // Count texels whose red beats their green and vice versa, per half of
    // the frame. A texel is only counted when one channel clearly leads, so
    // the clear colour and the unlit background fall out of both tallies.
    let mut left = (0usize, 0usize);
    let mut right = (0usize, 0usize);
    for (index, texel) in pixels.as_chunks::<4>().0.iter().enumerate() {
        let half = if index % (extent[0] as usize) < (extent[0] as usize) / 2 {
            &mut left
        } else {
            &mut right
        };
        if texel[0] > texel[1].saturating_add(32) {
            half.0 += 1;
        } else if texel[1] > texel[0].saturating_add(32) {
            half.1 += 1;
        }
    }
    println!(
        "left (red, green) = {left:?}, right = {right:?} on {:?}",
        device.device_ids()
    );

    assert!(
        left.0 > 0 && right.1 > 0,
        "one of the two atlases never reached the frame: left {left:?}, \
         right {right:?}. Both halves at the base colour is `Scene::record` \
         dropping what `Scene::load` was told"
    );
    assert!(
        left.0 > left.1,
        "the left half is green-dominant ({left:?}), so the part loaded \
         with the RED atlas sampled the other one -- the wrong-atlas defect"
    );
    assert!(
        right.1 > right.0,
        "the right half is red-dominant ({right:?}), so the part loaded \
         with the GREEN atlas sampled the other one -- the wrong-atlas \
         defect"
    );
}

/// **The production scene path, end to end, with no window.**
///
/// `mesh_picture_tests` renders its own local fixture; this renders the one
/// [`Scene::load_placeholder`] actually uploads, through the same
/// [`Scene::record`] the window frame calls, into an offscreen target with
/// a depth attachment. So the packing above, the descriptor, the upload
/// validation, the per-frame camera derivation and the draw recording are
/// all measured together -- which is everything the window path does
/// except acquiring an image.
///
/// The green channel is the discriminator, not a brightness: `light.rs`'s
/// clear colour has **zero green** and the rig cannot produce a shaded
/// pixel without any, so "nothing drew" is a hue rather than a darkness
/// and cannot be confused with a dim render.
///
/// Fails on an empty frame -- a packing the shader reads as garbage, a stride
/// or offset that walks off the vertices, a camera framing a box the geometry
/// is not in, a near plane clipping everything. A full frame -- a NaN vertex
/// producing a screen-covering triangle, or an eye inside the box. Both are the
/// failures that a window shows as a blank pane and that no compile catches.
#[test]
fn the_placeholder_subject_draws_through_the_production_scene_path() {
    let Some(device) = device_or_skip("the placeholder subject") else {
        return;
    };

    let extent = [256, 256];
    // The offscreen target owns its own depth image, so the `Scene`'s
    // `DepthAttachment` goes unused here -- that half is measured by
    // `compose`'s `a_resized_depth_attachment_is_reallocated_to_the_new_extent`,
    // which needs no render pass. What this measures is everything else.
    let target = OffscreenTarget::with_depth(&device, extent).expect("a target with depth");
    let depth = DepthAttachment::new(&device).expect("a depth format");
    let mut scene = Scene::new(
        &device,
        target.subpass(),
        depth,
        SceneCamera {
            up: [0.0, 0.0, -1.0],
            axis: [0.0, -1.0, 0.0],
            fov_y_radians: std::f32::consts::FRAC_PI_6,
        },
        rig_uniform(),
    )
    .expect("a scene");

    assert!(scene.is_empty(), "a fresh scene holds no subject");
    scene.load_placeholder().expect("the placeholder uploads");
    assert!(!scene.is_empty());

    let mut builder = target
        .begin_command_buffer()
        .expect("begin the command buffer");
    target
        .begin(&mut builder, CLEAR_COLOUR)
        .expect("begin the render pass");
    scene
        .record(&mut builder, extent)
        .expect("record the scene draws");
    let pixels = target.finish(builder).expect("submit and read back");

    let inked = pixels
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|texel| texel[1] > 32)
        .count();
    let total = pixels.len() / 4;
    let fraction = inked as f64 / total as f64;
    println!(
        "placeholder: {inked}/{total} inked ({fraction:.4}) on {:?}",
        device.device_ids()
    );
    assert!(
        fraction > 0.0,
        "nothing drew: the clear colour has no green channel and the rig \
         cannot produce a shaded pixel without one"
    );
    assert!(
        fraction < 0.95,
        "the frame is {fraction:.4} covered, which is a screen-filling \
         triangle or a camera inside the subject rather than a drawn box"
    );
}

/// **Replacing one subject leaves the other one exactly as it was.**
///
/// This is the whole of what the pregame surface needs when a card is
/// clicked: the character goes and comes back, and the backdrop — which
/// cost seconds to decode and whose draw order is the client's own
/// algorithm — is neither re-uploaded nor disturbed. A `clear_subject`
/// that cleared the list, or that dropped the parts and kept the bounds,
/// would leave a stale box framing the camera at a character that is no
/// longer loaded.
///
/// Fails on: Clearing every part rather than the named subject; retaining the
/// parts but not the bounds entry, or the converse; a second load appending to
/// the wrong subject.
///
/// What it does **not** measure is draw *order*, which `parts` is private
/// to and which only a rendered frame could show. That claim is carried by
/// `retain`'s documented order-preserving contract and by the doc comment
/// on [`Scene::clear_subject`].
#[test]
fn clearing_one_subject_leaves_the_other_untouched() {
    let Some(device) = device_or_skip("replacing a subject") else {
        return;
    };

    let extent = [256, 256];
    let target = OffscreenTarget::with_depth(&device, extent).expect("a target with depth");
    let depth = DepthAttachment::new(&device).expect("a depth format");
    let mut scene = Scene::new(
        &device,
        target.subpass(),
        depth,
        SceneCamera {
            up: [0.0, 0.0, -1.0],
            axis: [0.0, -1.0, 0.0],
            fov_y_radians: std::f32::consts::FRAC_PI_6,
        },
        rig_uniform(),
    )
    .expect("a scene");

    // Two environment parts, so a `retain` that kept only the first would
    // show, then the character.
    let (desc, vertices, indices) = placeholder_prism();
    for _ in 0..2 {
        load(
            &mut scene,
            Subject::Environment,
            (desc, &vertices, &indices),
            (SCENE_MIN, SCENE_MAX),
            PART_COLOURS[0],
            None,
        );
    }
    scene.load_placeholder().expect("the placeholder uploads");
    assert_eq!(scene.subject_len(Subject::Environment), 2);
    assert_eq!(scene.subject_len(Subject::Character), 1);

    scene.clear_subject(Subject::Character);
    assert_eq!(
        scene.subject_len(Subject::Character),
        0,
        "the character's parts must be gone"
    );
    assert_eq!(
        scene.subject_bounds(Subject::Character),
        None,
        "a cleared subject must not keep a box the camera can still frame"
    );
    assert_eq!(
        scene.subject_len(Subject::Environment),
        2,
        "the backdrop must survive a character replacement"
    );
    assert_eq!(
        scene.subject_bounds(Subject::Environment),
        Some((SCENE_MIN, SCENE_MAX))
    );

    // And it comes back, into the same subject and beside the same
    // backdrop.
    scene.load_placeholder().expect("the replacement uploads");
    assert_eq!(scene.subject_len(Subject::Character), 1);
    assert_eq!(scene.subject_len(Subject::Environment), 2);
    assert_eq!(
        scene.subject_bounds(Subject::Character),
        Some((PLACEHOLDER_MIN, PLACEHOLDER_MAX)),
        "the replacement's box, not a union with the one that was cleared"
    );
}

#[test]
fn two_subjects_are_held_separately_and_both_draw() {
    let Some(device) = device_or_skip("two scene subjects") else {
        return;
    };

    let extent = [256, 256];
    let target = OffscreenTarget::with_depth(&device, extent).expect("a target with depth");
    let depth = DepthAttachment::new(&device).expect("a depth format");
    let mut scene =
        Scene::new(&device, target.subpass(), depth, framing(), rig_uniform()).expect("a scene");

    // The same bytes twice, under two subjects and two boxes. The bytes are
    // not what is under test; the bookkeeping is.
    let (desc, vertices, indices) = placeholder_prism();
    load(
        &mut scene,
        Subject::Environment,
        (desc, &vertices, &indices),
        (SCENE_MIN, SCENE_MAX),
        PART_COLOURS[0],
        None,
    );
    scene.load_placeholder().expect("the placeholder uploads");

    assert_eq!(scene.subject_len(Subject::Character), 1);
    assert_eq!(scene.subject_len(Subject::Environment), 1);
    assert_eq!(
        scene.subject_bounds(Subject::Character),
        Some((PLACEHOLDER_MIN, PLACEHOLDER_MAX)),
        "the character box must not have absorbed the environment one"
    );
    assert_eq!(
        scene.subject_bounds(Subject::Environment),
        Some((SCENE_MIN, SCENE_MAX))
    );
    assert_eq!(scene.union_bounds(), Some((SCENE_MIN, SCENE_MAX)));

    // Framing the character: the prism at the origin is in frame, and the
    // far plane still reaches the environment box.
    scene.frame_on(Some(Subject::Character));
    assert!(
        inked_fraction(&target, &mut scene, extent) > 0.0,
        "framing the character drew nothing"
    );

    // Framing a subject with nothing loaded falls back to the union rather
    // than to nothing: a character that failed to decode must not blank a
    // backdrop that did.
    let fallback_depth = DepthAttachment::new(&device).expect("a depth format");
    let mut only_environment = Scene::new(
        &device,
        target.subpass(),
        fallback_depth,
        framing(),
        rig_uniform(),
    )
    .expect("a scene");
    load(
        &mut only_environment,
        Subject::Environment,
        (desc, &vertices, &indices),
        (PLACEHOLDER_MIN, PLACEHOLDER_MAX),
        PART_COLOURS[0],
        None,
    );
    only_environment.frame_on(Some(Subject::Character));
    assert!(
        inked_fraction(&target, &mut only_environment, extent) > 0.0,
        "framing an empty subject drew nothing instead of falling back"
    );
}

/// **ONE UPLOADED MESH DRAWS IN TWO PLACES UNDER TWO TRANSFORMS.**
///
/// The claim the transform exists for, end to end through the production
/// [`Scene::record`] path: a prop instanced 3,776 times is one upload and
/// 3,776 draws, not 129.2 MB of baked vertices. Two loads of the **same**
/// quad geometry, translated left and right by [`Transform`] alone, and
/// the two halves of the frame are read back separately.
///
/// **The discriminator is the empty middle.** The quad is **narrow**
/// (`x ∈ [−20, 20]`) and the shifts are large, so applying the transforms puts
/// ink in the outer thirds and **none in the middle**, while discarding them
/// puts every texel in the middle and leaves the outer thirds empty.
///
/// Fails on a `MeshDraw::transform` dropped on the way to the push constant —
/// the middle third is inked and the outer two are empty. The translation
/// written into the wrong column of the column-major
/// array — the quads move along the wrong axis, or not at all. `mesh.vert`
/// computing `gl_Position` from the model matrix alone, or the view-projection
/// uniform never written — nothing is inked at all and both outer assertions
/// fail.
#[test]
fn one_uploaded_mesh_draws_at_two_places_under_two_transforms() {
    let Some(device) = device_or_skip("the per-part model transform") else {
        return;
    };

    let extent = [256, 256];
    let target = OffscreenTarget::with_depth(&device, extent).expect("a target with depth");
    let depth = DepthAttachment::new(&device).expect("a depth format");
    let mut scene =
        Scene::new(&device, target.subpass(), depth, framing(), rig_uniform()).expect("a scene");

    // ONE geometry, authored around the origin, and NARROW: at identity
    // both draws land inside the middle third, which is what makes the
    // empty middle a discriminator rather than a coincidence.
    let (desc, vertices, indices) = textured_quad(-20.0, 20.0);
    for shift in [-120.0_f32, 120.0] {
        let transform = Transform::from_basis_scale_translation(
            [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            1.0,
            [shift, 0.0, 0.0],
        );
        // The bounding box is the CALLER's and must already carry the
        // transform -- `Scene::load` says so, and framing on a box that
        // did not would put the camera in the wrong place.
        scene
            .load(
                Subject::Character,
                PartGeometry {
                    desc,
                    vertices: &vertices,
                    indices: &indices,
                    min: [shift - 20.0, 0.0, -100.0],
                    max: [shift + 20.0, 0.0, 0.0],
                },
                transform,
                PartAppearance {
                    base_colour: PART_COLOURS[0],
                    atlas: None,
                    blend: None,
                    alpha_test: None,
                },
            )
            .expect("the instance loads");
    }

    let pixels = frame_pixels(&target, &mut scene, extent);
    let [left, middle, right] = thirds_inked(&pixels, extent);
    assert!(
        left > 100 && right > 100,
        "two transforms of one mesh must ink both outer thirds; \
         left {left}, middle {middle}, right {right}"
    );
    assert_eq!(
        middle, 0,
        "the middle third must be empty: ink there means both draws landed \
         at the model-space position, i.e. the transform never arrived"
    );
}

/// Texels inked in the left, middle and right thirds of a frame, by column.
///
/// The mask is the green channel, for the reason [`inked_fraction`] gives:
/// [`CLEAR_COLOUR`] has **zero** green, so a masked texel is one a part
/// drew rather than one the background left.
fn thirds_inked(pixels: &[u8], extent: [u32; 2]) -> [usize; 3] {
    let width = usize::try_from(extent[0]).unwrap_or(1).max(1);
    let third = width / 3;
    let mut counts = [0usize; 3];
    for (index, texel) in pixels.as_chunks::<4>().0.iter().enumerate() {
        if texel[1] <= 32 {
            continue;
        }
        let column = index % width;
        let band = if column < third {
            0
        } else if column < third.saturating_mul(2) {
            1
        } else {
            2
        };
        if let Some(slot) = counts.get_mut(band) {
            *slot = slot.saturating_add(1);
        }
    }
    counts
}

/// **EACH PART DRAWS THE BASE COLOUR ITS OWN `load` NAMED, WHATEVER ITS
/// POSITION IN THE LIST.**
///
/// Cycling [`PART_COLOURS`] over the part list would make a part's hue a
/// function of load order: with 64 terrain patches followed by 3,084 props
/// the ground draws as six repeating bands, and clearing one subject re-dyes
/// everything after it.
///
/// The fixture is built **against that mechanism**: eight parts are loaded —
/// [`PART_COLOURS`] has six, so cycling would wrap — and every one is given the
/// *same* saturated colour. The assertion is that **no inked texel has any
/// red**, which no entry in `PART_COLOURS` (whose lowest channel is `0.70`) can
/// satisfy.
///
/// A pure green base colour is the instrument for the same reason
/// `setting_the_rig_relights_a_loaded_scene…` uses one: red and blue are
/// exactly zero, the shader multiplies the albedo by the light and cannot
/// introduce a channel the albedo does not have — so a single red texel
/// among the inked ones means a colour this test did not choose.
///
/// Fails on the `PART_COLOURS` cycle restored — every part goes grey-pink and
/// red is high everywhere. `base_colour` read from the wrong part — the same. A
/// `PartAppearance` whose colour is dropped on the way into `MeshDraw`.
#[test]
fn each_part_draws_the_base_colour_its_own_load_named() {
    let Some(device) = device_or_skip("the per-part base colour") else {
        return;
    };

    let extent = [256, 256];
    let target = OffscreenTarget::with_depth(&device, extent).expect("a target with depth");
    let depth = DepthAttachment::new(&device).expect("a depth format");
    let mut scene =
        Scene::new(&device, target.subpass(), depth, framing(), rig_uniform()).expect("a scene");

    // MORE PARTS THAN `PART_COLOURS` HAS ENTRIES, so a cycle would have
    // wrapped and produced every one of its six hues.
    assert!(8 > PART_COLOURS.len(), "the fixture must outrun the cycle");
    let chosen = [0.0_f32, 1.0, 0.0];
    for step in 0..8_i16 {
        let low = f32::from(step).mul_add(24.0, -96.0);
        let (desc, vertices, indices) = textured_quad(low, low + 20.0);
        load(
            &mut scene,
            Subject::Character,
            (desc, &vertices, &indices),
            ([low, 0.0, -100.0], [low + 20.0, 0.0, 0.0]),
            chosen,
            None,
        );
    }

    let pixels = frame_pixels(&target, &mut scene, extent);
    let mut inked = 0usize;
    let mut reddest = 0u8;
    for texel in pixels.as_chunks::<4>().0 {
        if texel[1] <= 32 {
            continue;
        }
        inked += 1;
        reddest = reddest.max(texel[0]);
    }
    assert!(inked > 400, "the eight parts drew only {inked} texels");
    assert_eq!(
        reddest, 0,
        "an inked texel carried red, so a base colour this test did not \
         choose reached the shader"
    );
}

/// **PROPS ARE FRAMED SEPARATELY FROM THE GROUND THEY STAND ON.**
///
/// On map `292251`, 49 of 3,084 prop parts reach outside the map rect, and
/// framing their union with the ground makes the ground smaller in the picture.
/// With one `Environment` label covering both there would be no way to ask for
/// the ground.
///
/// The fixture has the *shape* of that case: a wide ground box and one
/// outlying prop well beyond its edge.
/// Three framings are compared, and the middle one is the control that
/// makes the other two mean anything:
///
/// | framed on | box |
/// |---|---|
/// | `Environment` | the ground alone |
/// | `None` | ground ∪ prop — everything |
/// | `Props` | the prop alone |
///
/// Fails on: `Subject::Props` folded into `Environment` anywhere in `load`,
/// `clear_subject` or `subject_bounds` — the first row grows to the union and
/// equals the second. A `frame_on` that ignores its argument — all three rows
/// agree. `Scene::load` merging every part into one box — the same.
#[test]
fn props_are_framed_separately_from_the_ground_they_stand_on() {
    let Some(device) = device_or_skip("the props subject") else {
        return;
    };

    let target = OffscreenTarget::with_depth(&device, [64, 64]).expect("a target with depth");
    let depth = DepthAttachment::new(&device).expect("a depth format");
    let mut scene =
        Scene::new(&device, target.subpass(), depth, framing(), rig_uniform()).expect("a scene");

    let (desc, vertices, indices) = textured_quad(-45.0, 45.0);
    // **NOT SQUARE, AND THAT IS THE FIXTURE'S WHOLE JOB.** A square ground and
    // a square outlier put the x-span ratio and the radius ratio within 1e-5 of
    // each other, and the assertion below could not tell them apart. The ground
    // is wide and shallow; the prop lies outside it on TWO axes, and further on
    // the one the ground is short in.
    let ground = (
        [-30_000.0_f32, -5_000.0, -500.0],
        [30_000.0_f32, 5_000.0, 0.0],
    );
    let outlier = (
        [25_000.0_f32, 48_000.0, -400.0],
        [40_000.0_f32, 49_000.0, 0.0],
    );
    for (subject, (min, max)) in [(Subject::Environment, ground), (Subject::Props, outlier)] {
        load(
            &mut scene,
            subject,
            (desc, &vertices, &indices),
            (min, max),
            PART_COLOURS[0],
            None,
        );
    }

    assert_eq!(scene.subject_bounds(Subject::Environment), Some(ground));
    assert_eq!(scene.subject_bounds(Subject::Props), Some(outlier));
    assert_eq!(scene.subject_len(Subject::Environment), 1);
    assert_eq!(scene.subject_len(Subject::Props), 1);
    // The union is the OLD behaviour and it is still what `frame_on(None)`
    // gives: separating the subjects added a choice and removed nothing.
    assert_eq!(scene.union_bounds(), Some((ground.0, outlier.1)));

    // **THE FRAME SCALES WITH THE RADIUS, NOT WITH THE X-SPAN.**
    // `frame_bounding_box` places the eye at `radius / tan(fov/2) * 1.2`, so the
    // two framings' eye distances stand in exactly the ratio of their bounding
    // radii -- and in NO fixed relation to their x-spans.
    let radius_of = |(min, max): ([f32; 3], [f32; 3])| {
        let mut sum = 0.0_f32;
        for (lo, hi) in min.iter().zip(max.iter()) {
            sum += (hi - lo) * (hi - lo);
        }
        sum.sqrt() / 2.0
    };
    let distance_of = |(min, max): ([f32; 3], [f32; 3])| {
        let camera = frame_bounding_box(
            min,
            max,
            framing().up,
            framing().axis,
            framing().fov_y_radians,
            1.0,
        )
        .expect("the fixture's boxes and axes describe a camera");
        let (eye, at) = (camera.eye(), camera.target());
        let mut sum = 0.0_f32;
        for (e, a) in eye.iter().zip(at.iter()) {
            sum += (e - a) * (e - a);
        }
        sum.sqrt()
    };

    let union = (ground.0, outlier.1);
    let radius_ratio = radius_of(ground) / radius_of(union);
    let distance_ratio = distance_of(ground) / distance_of(union);
    assert!(
        distance_ratio < 1.0,
        "framing the union must place the eye further out than framing the \
         ground alone; ratio {distance_ratio}"
    );
    assert!(
        (distance_ratio - radius_ratio).abs() <= radius_ratio * 1e-4,
        "the framed distance must scale with the RADIUS: distance ratio \
         {distance_ratio}, radius ratio {radius_ratio}"
    );
    // And it does NOT scale with the x-span: the assertion is only that the two
    // ratios DIFFER, and the boxes are chosen to keep them apart.
    let span_ratio = (ground.1[0] - ground.0[0]) / (union.1[0] - union.0[0]);
    assert!(
        (span_ratio - radius_ratio).abs() > radius_ratio * 1e-3,
        "the fixture must keep the span ratio and the radius ratio \
         distinguishable, or it cannot show that the span is the wrong \
         quantity: span {span_ratio}, radius {radius_ratio}"
    );

    // And clearing the props leaves the ground alone, which is what a
    // chapter or chunk reload does.
    scene.clear_subject(Subject::Props);
    assert_eq!(scene.subject_bounds(Subject::Props), None);
    assert_eq!(scene.subject_bounds(Subject::Environment), Some(ground));
    assert_eq!(scene.union_bounds(), Some(ground));
}
