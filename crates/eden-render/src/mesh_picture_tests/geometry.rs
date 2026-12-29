//! Where a mesh lands in the picture: depth, up, the vertex input.

use eden_assets::model::MeshDesc;

use super::{
    EXTENT, FOV, GAME_UP, VIEW_AXIS, box_mesh, depth_target_and_pass, measure, opaque_draw,
    pack_indices, quad_mesh, render, upload,
};
use crate::camera::frame_bounding_box;
use crate::gpu_tests::{device_or_skip, write_bmp};
use crate::light::PART_COLOURS;
use crate::mesh::MeshDraw;
use crate::offscreen::OffscreenTarget;

/// Fails on a device offering none of the three depth-only formats, or a
/// selection that silently returns a combined depth/stencil format — which
/// would drag a stencil aspect into every clear value and transition.
#[test]
fn the_device_offers_a_depth_only_format() {
    let Some(device) = device_or_skip("the mesh depth format") else {
        return;
    };
    let format = device.depth_format().expect("a depth attachment format");
    println!("depth format: {format:?} on {:?}", device.device_ids());
    assert!(matches!(
        format,
        vulkano::format::Format::D32_SFLOAT
            | vulkano::format::Format::X8_D24_UNORM_PACK32
            | vulkano::format::Format::D16_UNORM
    ));

    let with_depth = OffscreenTarget::with_depth(&device, [8, 8]).expect("a target with depth");
    let colour_only = OffscreenTarget::new(&device, [8, 8]).expect("a colour-only target");
    assert_eq!(with_depth.depth_format(), Some(format));
    assert_eq!(colour_only.depth_format(), None);

    // vulkano rejects a pipeline whose subpass has a depth/stencil attachment
    // while its `depth_stencil_state` is `None`
    // (`VUID-VkGraphicsPipelineCreateInfo-renderPass-06043`), and other
    // pipelines built on `new`'s subpass set no depth state. So the claim is
    // made against the subpass description itself, not a struct field.
    assert!(
        with_depth
            .subpass()
            .subpass_desc()
            .depth_stencil_attachment
            .is_some(),
        "`with_depth`'s subpass must carry a depth attachment, or the mesh \
         pipeline's depth state is the invalid combination instead"
    );
    assert!(
        colour_only
            .subpass()
            .subpass_desc()
            .depth_stencil_attachment
            .is_none(),
        "`new`'s subpass must NOT carry a depth attachment: eight existing \
         pipelines set no depth state and would fail at pipeline creation, at \
         RUNTIME rather than at compile time"
    );
}

/// Fails on an empty frame (the `−Z` projection, a near plane clipping
/// everything, a pipeline that failed); a full frame (a NaN vertex producing a
/// screen-covering triangle, or a camera inside the geometry).
#[test]
fn a_synthetic_prism_draws_and_is_framed() {
    let Some(device) = device_or_skip("the mesh synthetic prism") else {
        return;
    };
    let (target, mut pass) = depth_target_and_pass(&device);

    let min = [-25.0, -25.0, -150.0];
    let max = [25.0, 25.0, 0.0];
    let (vertices, indices) = box_mesh(min, max);
    let mesh = upload(&pass, &vertices, &indices, true);
    let camera = frame_bounding_box(min, max, GAME_UP, VIEW_AXIS, FOV, 1.0).expect("framing");

    let pixels = render(
        &target,
        &mut pass,
        &camera,
        &[opaque_draw(&mesh, PART_COLOURS[0])],
    );
    let path = write_bmp(&pixels, EXTENT, "mesh-prism");
    let ink = measure(&pixels, EXTENT);
    println!(
        "prism: {ink:?} fraction {:.4} -> {}",
        ink.fraction(),
        path.display()
    );

    assert!(
        ink.fraction() > 0.0 && ink.fraction() < 0.95,
        "ink fraction {:.4} is outside (0, 0.95)",
        ink.fraction()
    );
    assert!(
        ink.min_x > 0 && ink.min_y > 0 && ink.max_x < EXTENT[0] - 1 && ink.max_y < EXTENT[1] - 1,
        "the silhouette touches the frame edge: {ink:?}"
    );
    assert!(
        ink.width() >= 8 && ink.height() >= 8,
        "the silhouette is {}x{} px, which is not a drawn subject",
        ink.width(),
        ink.height()
    );
    assert!(
        ink.max_luminance > ink.min_luminance,
        "the drawn region has one luminance ({}), so geometry drew but the \
         shading is dead -- a decoded normal, a light direction or the rig \
         binding is wrong",
        ink.min_luminance
    );
}

/// **This is the assertion that catches an upside-down render**, which no
/// proportion check can: an inverted standing humanoid has identical
/// proportions.
///
/// Fails on a missing Y negation in the projection (row 1 written `+focal`); a
/// caller passing `up = (0, 0, +1)`; any basis handling that inverts the
/// vertical — including the composed double basis change, which is `det = +1`
/// and green on every proportion assertion.
#[test]
fn game_world_up_renders_upward() {
    let Some(device) = device_or_skip("the mesh up-axis fixture") else {
        return;
    };
    let (target, mut pass) = depth_target_and_pass(&device);

    // The game's up is -Z, so the wide slab at z = -100 is the TOP of the subject
    // and the thin stalk below it reaches down to the origin.
    let (slab_v, slab_i) = box_mesh([-60.0, -10.0, -110.0], [60.0, 10.0, -90.0]);
    let (stalk_v, stalk_i) = box_mesh([-5.0, -5.0, -90.0], [5.0, 5.0, 0.0]);
    let slab = upload(&pass, &slab_v, &slab_i, true);
    let stalk = upload(&pass, &stalk_v, &stalk_i, true);

    let camera = frame_bounding_box(
        [-60.0, -10.0, -110.0],
        [60.0, 10.0, 0.0],
        GAME_UP,
        VIEW_AXIS,
        FOV,
        1.0,
    )
    .expect("framing");

    let pixels = render(
        &target,
        &mut pass,
        &camera,
        &[
            opaque_draw(&slab, PART_COLOURS[0]),
            opaque_draw(&stalk, PART_COLOURS[1]),
        ],
    );
    let path = write_bmp(&pixels, EXTENT, "mesh-up-axis");
    let ink = measure(&pixels, EXTENT);
    println!(
        "up axis: above {} below {} -> {}",
        ink.above_middle,
        ink.below_middle,
        path.display()
    );

    assert!(ink.below_middle > 0, "nothing drew below the middle row");
    assert!(
        ink.above_middle > 2 * ink.below_middle,
        "a top-heavy subject put {} px above the middle row and {} below; the game's \
         world up (-Z) is rendering downward",
        ink.above_middle,
        ink.below_middle
    );
}

/// **The only assertion that proves the depth buffer works.**
///
/// Fails on the depth test off, the compare op reversed, depth writes off, a
/// swapped near/far in the projection. A missing depth attachment fails
/// earlier, at pipeline creation.
#[test]
fn the_depth_test_orders_two_overlapping_quads() {
    let Some(device) = device_or_skip("the mesh depth ordering") else {
        return;
    };
    let (target, mut pass) = depth_target_and_pass(&device);

    // The camera sits at +y on `VIEW_AXIS`, so the quad at y = +40 is nearer.
    // `near` and `far` are relative to the camera.
    let (near_v, near_i) = quad_mesh(40.0, 30.0);
    let (far_v, far_i) = quad_mesh(-40.0, 30.0);
    let near = upload(&pass, &near_v, &near_i, true);
    let far = upload(&pass, &far_v, &far_i, true);

    let warm = PART_COLOURS[1];
    let cool = PART_COLOURS[3];
    let camera = frame_bounding_box(
        [-30.0, -40.0, -30.0],
        [30.0, 40.0, 30.0],
        GAME_UP,
        VIEW_AXIS,
        FOV,
        1.0,
    )
    .expect("framing");

    let orders: [[MeshDraw<'_>; 2]; 2] = [
        [opaque_draw(&near, warm), opaque_draw(&far, cool)],
        [opaque_draw(&far, cool), opaque_draw(&near, warm)],
    ];

    for (which, draws) in orders.iter().enumerate() {
        let pixels = render(&target, &mut pass, &camera, draws);
        let centre = crate::gpu_tests::texel(&pixels, EXTENT, EXTENT[0] / 2, EXTENT[1] / 2);
        println!("draw order {which}: centre texel {centre:?}");
        assert!(
            centre[0] > centre[2],
            "draw order {which}: the centre texel is {centre:?}; the WARM \
             (nearer) quad must win regardless of draw order, and a cool \
             centre means draw order is ordering the picture rather than the \
             depth buffer"
        );
    }
}

/// The test that justifies `position_offset` being a field rather than an
/// assumption.
///
/// Fails on a vertex input reading `stride` where it means `position_offset`,
/// or ignoring the offset because *"it is always 0"*.
#[test]
fn the_vertex_input_reads_the_offset_it_is_given() {
    let Some(device) = device_or_skip("the mesh vertex offset") else {
        return;
    };
    let (target, mut pass) = depth_target_and_pass(&device);

    let triangle: [[f32; 3]; 3] = [[-20.0, 0.0, -20.0], [20.0, 0.0, -20.0], [0.0, 0.0, 20.0]];

    // Tight: position at 0, stride 12, no normal.
    let mut tight_bytes = Vec::new();
    for position in triangle {
        for value in position {
            tight_bytes.extend_from_slice(&value.to_le_bytes());
        }
    }
    let tight = MeshDesc {
        // This fixture carries NO texcoord at all, so no set 1-3 either.
        ..MeshDesc::bare(3, std::num::NonZeroU16::new(12).expect("12 is not zero"), 3)
    };

    // Loose: the same positions at offset 16 of a 36-byte stride, with junk
    // in every other byte. If the offset were ignored the junk would be read
    // as the position and the images could not match.
    let mut loose_bytes = Vec::new();
    for position in triangle {
        loose_bytes.extend(std::iter::repeat_n(0xA5u8, 16));
        for value in position {
            loose_bytes.extend_from_slice(&value.to_le_bytes());
        }
        loose_bytes.extend(std::iter::repeat_n(0x5Au8, 8));
    }
    let loose = MeshDesc {
        // No texcoord at all, so no set 1 to 3 either; the mesh pass would not
        // read them (`the_mesh_pass_ignores_texcoord_sets_1_and_2_in_both_the_key_and_the_input`).
        position_offset: 16,
        ..MeshDesc::bare(3, std::num::NonZeroU16::new(36).expect("36 is not zero"), 3)
    };

    let indices = pack_indices(&[0, 1, 2]);
    let tight_mesh = pass
        .upload_mesh(tight, &tight_bytes, &indices)
        .expect("the tight fixture uploads");
    let loose_mesh = pass
        .upload_mesh(loose, &loose_bytes, &indices)
        .expect("the loose fixture uploads");

    let camera = frame_bounding_box(
        [-20.0, -1.0, -20.0],
        [20.0, 1.0, 20.0],
        GAME_UP,
        VIEW_AXIS,
        FOV,
        1.0,
    )
    .expect("framing");

    let a = render(
        &target,
        &mut pass,
        &camera,
        &[opaque_draw(&tight_mesh, PART_COLOURS[0])],
    );
    let b = render(
        &target,
        &mut pass,
        &camera,
        &[opaque_draw(&loose_mesh, PART_COLOURS[0])],
    );

    let ink = measure(&a, EXTENT);
    assert!(ink.inked > 0, "the tight fixture drew nothing to compare");
    assert_eq!(
        a, b,
        "the same triangle at stride 12/offset 0 and at stride 36/offset 16 \
         must render identically"
    );
}
