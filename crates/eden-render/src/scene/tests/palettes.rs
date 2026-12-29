//! Parts posed by a palette.

use std::num::NonZeroU16;

use eden_assets::model::MeshDesc;

use super::super::types::{ScenePose, Subject};
use super::super::{DepthAttachment, Scene, Transform};
use super::{frame_pixels, framing, load};
use crate::gpu_tests::device_or_skip;
use crate::light::{PART_COLOURS, rig_uniform};
use crate::offscreen::OffscreenTarget;

/// The lifts [`a_palette_set_on_a_scene_part_moves_each_group_to_its_own_matrix`]
/// gives groups 0, 1 and 2, in world units along game up (`-z`).
///
/// **Unequal steps, 100 then 150**, so a palette read one slot off moves a
/// band to a height no correct slot produces, rather than to the next
/// band's.
const SKIN_LIFTS: [f32; 3] = [0.0, 100.0, 250.0];

/// Half-extents of the three groups' quads. Distinct, so which group sits
/// at which height is readable off each band's width.
const SKIN_HALVES: [f32; 3] = [10.0, 20.0, 30.0];

/// Three coplanar quads about the origin in the `x`/`z` plane, facing `-y`,
/// one per vertex group, at stride 28 with the group index at 24.
fn grouped_quads() -> (MeshDesc, Vec<u8>, Vec<u8>) {
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    for (group, half) in (0_u32..).zip(SKIN_HALVES) {
        let base = u16::try_from(group * 4).expect("twelve vertices fit u16");
        for (dx, dz) in [(-1.0_f32, -1.0_f32), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            for value in [dx * half, 0.0, dz * half, 0.0, -1.0, 0.0] {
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
        ..MeshDesc::bare(12, NonZeroU16::new(28).expect("28 is not zero"), 18)
    };
    (desc, vertices, indices)
}

/// Each run of consecutive inked rows, top to bottom, as
/// `(first row, last row, first column, last column)`. Ink is green above
/// 32, for [`inked_fraction`]'s reason: the clear has no green.
fn inked_bands(pixels: &[u8], extent: [u32; 2]) -> Vec<(u32, u32, u32, u32)> {
    let width = extent[0] as usize;
    let mut bands: Vec<(u32, u32, u32, u32)> = Vec::new();
    let mut open = false;
    for (y, row) in (0_u32..).zip(pixels.chunks_exact(width * 4)) {
        let inked: Vec<u32> = (0_u32..)
            .zip(row.as_chunks::<4>().0.iter())
            .filter(|(_, texel)| texel[1] > 32)
            .map(|(x, _)| x)
            .collect();
        match (inked.first().zip(inked.last()), open) {
            (Some((&lo, &hi)), false) => {
                bands.push((y, y, lo, hi));
                open = true;
            }
            (Some((&lo, &hi)), true) => {
                let band = bands.last_mut().expect("an open band exists");
                band.1 = y;
                band.2 = band.2.min(lo);
                band.3 = band.3.max(hi);
            }
            (None, _) => open = false,
        }
    }
    bands
}

/// **A PALETTE SET ON A `Scene` PART REACHES THE DRAW, AND EACH GROUP
/// LANDS WHERE ITS OWN MATRIX PUTS IT, IN ABSOLUTE PIXELS.**
///
/// The retail skinning test draws through `MeshPass` directly, so it cannot
/// see [`Scene::record`] drop the palette. This goes through [`Scene::load`],
/// [`Scene::set_palette`] and [`Scene::record`], the path the pregame window
/// draws a character by.
///
/// Three frames of one scene:
///
/// 1. **no palette** and 2. **a rest palette** (three identities) must be
///    **byte-identical** -- the positive control; a rest pose alone does not
///    test skinning;
/// 3. **the lifted palette** must draw three bands, each at the rows and
///    columns its own quad projects to through the scene's camera, to
///    within 2 px.
///
/// Fails when `Scene::record` passes `palette: None` (frame 3 equals frame 1,
/// one band), `set_palette` stores nothing or stores it on the wrong part, the
/// palette is indexed one slot off or reversed (a band lands at a lift -- 0, 100
/// and 250 are unequal steps -- or a width its group does not have), or
/// `mesh_bindless.vert.spv` is stale (one band). The 2 px tolerance covers
/// rasterisation at the band edges. The extent is 4:3 so a transposed
/// projection cannot land on the same columns. With no device it skips.
#[test]
fn a_palette_set_on_a_scene_part_moves_each_group_to_its_own_matrix() {
    let Some(device) = device_or_skip("skinning through the scene path") else {
        return;
    };

    let extent = [320, 240];
    let target = OffscreenTarget::with_depth(&device, extent).expect("a target with depth");
    let depth = DepthAttachment::new(&device).expect("a depth format");
    let mut scene =
        Scene::new(&device, target.subpass(), depth, framing(), rig_uniform()).expect("a scene");

    let (desc, vertices, indices) = grouped_quads();
    let part = load(
        &mut scene,
        Subject::Character,
        (desc, &vertices, &indices),
        ([-30.0, 0.0, -280.0], [30.0, 0.0, 30.0]),
        PART_COLOURS[1],
        None,
    );

    let pose = ScenePose {
        eye: [0.0, -1_500.0, -135.0],
        target: [0.0, 0.0, -135.0],
    };
    scene.set_pose(Some(pose));

    let unposed = frame_pixels(&target, &mut scene, extent);

    let lift = |z: f32| -> super::super::PaletteMatrix {
        [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, -z],
        ]
    };
    assert!(scene.set_palette(part, Some(&[lift(0.0), lift(0.0), lift(0.0)])));
    assert_eq!(scene.posed_parts(), 1);
    let rest = frame_pixels(&target, &mut scene, extent);
    assert!(
        rest == unposed,
        "a rest palette must draw exactly what no palette draws"
    );

    let lifted_palette = SKIN_LIFTS.map(lift);
    assert!(scene.set_palette(part, Some(&lifted_palette)));
    let lifted = frame_pixels(&target, &mut scene, extent);

    let bands = inked_bands(&lifted, extent);
    println!(
        "bands (first row, last row, first col, last col): {bands:?}; unposed: {:?}",
        inked_bands(&unposed, extent)
    );

    let camera = crate::camera::camera(
        pose.eye,
        pose.target,
        framing().up,
        framing().fov_y_radians,
        320.0 / 240.0,
        46.875,
        48_000.0,
    )
    .expect("the scene's camera");
    let to_pixel = |world: [f32; 3]| -> (f32, f32) {
        let clip = camera
            .view_projection()
            .mul_vec4([world[0], world[1], world[2], 1.0]);
        (
            f32::midpoint(clip[0] / clip[3], 1.0) * 320.0,
            f32::midpoint(clip[1] / clip[3], 1.0) * 240.0,
        )
    };

    assert_eq!(
        bands.len(),
        3,
        "three groups at three matrices must draw three bands; one band is \
         the palette never reaching the draw"
    );
    // Group 2 is lifted furthest, so it is the TOP band.
    for (band, group) in bands.iter().zip([2_usize, 1, 0]) {
        let (raise, half) = (SKIN_LIFTS[group], SKIN_HALVES[group]);
        let (west, top) = to_pixel([-half, 0.0, -raise - half]);
        let (east, bottom) = to_pixel([half, 0.0, -raise + half]);
        let measured = [band.0, band.1, band.2, band.3].map(|v| v as f32);
        // The last inked row and column are one texel inside the edge.
        let expected = [top, bottom - 1.0, west, east - 1.0];
        for (what, (m, e)) in ["top", "bottom", "left", "right"]
            .iter()
            .zip(measured.iter().zip(expected))
        {
            assert!(
                (m - e).abs() <= 2.0,
                "group {group}'s {what} edge is at {m} px, its matrix puts it at {e}"
            );
        }
    }
}

/// **EVERY PASS READS A PART'S ROWS FROM ONE UPLOAD, AND A NEW POSE MOVES
/// THEM ALL.** Two posed instances of one mesh and an unposed one: the draws'
/// windows and the shadow casters' are the same rows of the same buffer, the
/// upload is kept until a pose changes, and the next one holds the new pose
/// at its part's window.
///
/// Fails on a pass packing its own rows; an upload per pass; a pose change that
/// keeps the old upload; a window that is another part's.
#[test]
fn every_pass_reads_a_parts_rows_from_one_upload() {
    let Some(device) = device_or_skip("the shared pose rows") else {
        return;
    };
    let target = OffscreenTarget::with_depth(&device, [64, 64]).expect("a target with depth");
    let depth = DepthAttachment::new(&device).expect("a depth format");
    let mut scene =
        Scene::new(&device, target.subpass(), depth, framing(), rig_uniform()).expect("a scene");
    let (desc, vertices, indices) = grouped_quads();
    let (min, max) = ([-30.0, 0.0, -280.0], [30.0, 0.0, 30.0]);
    let first = load(
        &mut scene,
        Subject::Props,
        (desc, &vertices, &indices),
        (min, max),
        PART_COLOURS[1],
        None,
    );
    let mut again = || {
        scene
            .load_instance(first, Transform::IDENTITY, min, max)
            .expect("the source is live")
    };
    let (unposed, second) = (again(), again());
    let tagged = |tag: f32| -> super::super::PaletteMatrix { [[tag; 4]; 3] };
    assert!(scene.set_palette(first, Some(&[tagged(1.0), tagged(2.0)])));
    assert!(scene.set_posed(second, &[tagged(3.0)], min, max));

    let ids = [first, unposed, second];
    // Each part's first matrix as the draws read it, the casters checked
    // against it.
    let read = |scene: &Scene| -> Vec<Option<[f32; 4]>> {
        let poses = || {
            scene
                .poses
                .frame(scene.pass.device(), &scene.parts)
                .expect("the rows upload")
        };
        let casters = scene.shadow_casters_of(&ids);
        assert_eq!(casters.len(), ids.len());
        let held = poses();
        let out = scene
            .parts
            .iter()
            .zip(&casters)
            .map(|(part, caster)| {
                let drawn = held.window(part);
                let cast = caster.posed.map(|posed| posed.window);
                assert_eq!(drawn.map(|w| w.pal), cast.map(|w| w.pal));
                assert!(drawn.map(|w| w.rows) == cast.map(|w| w.rows), "one buffer");
                let window = drawn?;
                let at = usize::try_from(window.unbiased()[0]).expect("a small base") * 3;
                window.rows.read().expect("read the rows").get(at).copied()
            })
            .collect();
        assert!(
            std::ptr::eq(held, poses()),
            "one upload until a pose changes"
        );
        out
    };
    assert_eq!(read(&scene), [Some([1.0; 4]), None, Some([3.0; 4])]);
    assert!(scene.set_posed(second, &[tagged(4.0)], min, max));
    assert_eq!(read(&scene), [Some([1.0; 4]), None, Some([4.0; 4])]);
    assert!(scene.set_palette(first, None));
    assert_eq!(read(&scene), [None, None, Some([4.0; 4])]);
}

/// **A PART POSED WITH ITS BOX IS CULLED WHERE THE POSE PUTS IT, AND AN
/// INSTANCE DRAWS THE SAME GEOMETRY UNDER ITS OWN PALETTE** (map props).
///
/// Fails on: `set_posed` leaving the part uncullable (every animated prop drawn
/// every frame) or not moving its box (culled where it no longer is);
/// `load_instance` sharing the source's palette or dropping its appearance; a
/// lookup that finds the wrong part.
#[test]
fn a_posed_box_culls_and_an_instance_draws_under_its_own_palette() {
    let Some(device) = device_or_skip("posed culling and instances") else {
        return;
    };
    let extent = [320, 240];
    let target = OffscreenTarget::with_depth(&device, extent).expect("a target with depth");
    let depth = DepthAttachment::new(&device).expect("a depth format");
    let mut scene =
        Scene::new(&device, target.subpass(), depth, framing(), rig_uniform()).expect("a scene");
    let (desc, vertices, indices) = grouped_quads();
    let (min, max) = ([-30.0, 0.0, -280.0], [30.0, 0.0, 30.0]);
    let part = load(
        &mut scene,
        Subject::Props,
        (desc, &vertices, &indices),
        (min, max),
        PART_COLOURS[1],
        None,
    );
    scene.set_pose(Some(ScenePose {
        eye: [0.0, -1_500.0, -135.0],
        target: [0.0, 0.0, -135.0],
    }));
    let lift = |x: f32, z: f32| -> super::super::PaletteMatrix {
        [
            [1.0, 0.0, 0.0, x],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, -z],
        ]
    };
    let lifted = SKIN_LIFTS.map(|z| lift(0.0, z));
    let away = SKIN_LIFTS.map(|z| lift(1.0e5, z));
    let away_box = ([1.0e5 - 30.0, 0.0, -280.0], [1.0e5 + 30.0, 0.0, 30.0]);

    assert!(scene.set_posed(part, &lifted, min, max));
    let source = frame_pixels(&target, &mut scene, extent);
    assert_eq!(scene.last_record_stats().culled, 0);

    // Moved out of view with its box: culled. `set_palette` would not cull.
    assert!(scene.set_posed(part, &away, away_box.0, away_box.1));
    let _ = frame_pixels(&target, &mut scene, extent);
    assert_eq!(scene.last_record_stats().culled, 1, "a posed box must cull");
    assert!(scene.set_palette(part, Some(&away)));
    let _ = frame_pixels(&target, &mut scene, extent);
    assert_eq!(scene.last_record_stats().culled, 0);

    // The source stays away; an instance of it posed where the source was
    // draws the source's picture.
    assert!(scene.set_posed(part, &away, away_box.0, away_box.1));
    let copy = scene
        .load_instance(part, Transform::IDENTITY, min, max)
        .expect("the source is live");
    assert_ne!(copy, part);
    assert!(scene.set_posed(copy, &lifted, min, max));
    let instanced = frame_pixels(&target, &mut scene, extent);
    assert_eq!(scene.last_record_stats().culled, 1);
    assert!(
        instanced == source,
        "an instance must draw its source's geometry and appearance under its own palette"
    );
    scene.clear_subject(Subject::Props);
    assert!(
        !scene.set_posed(copy, &lifted, min, max),
        "a cleared part is gone"
    );
    assert_eq!(
        scene.load_instance(part, Transform::IDENTITY, min, max),
        None
    );
}
