//! Textures and atlases kept while a part names them, released after.

use super::super::types::{PartAppearance, PartGeometry, Subject};
use super::super::{DepthAttachment, Scene, Transform};
use super::{framing, load_quad, quad_at, quad_scene, textured_quad};
use crate::gpu_tests::device_or_skip;
use crate::light::{PART_COLOURS, rig_uniform};
use crate::offscreen::OffscreenTarget;

/// An untinted legacy material sampling `atlas` in its first slot.
fn one_texture(atlas: crate::mesh::AtlasId) -> crate::StageMaterial {
    crate::StageMaterial {
        program: crate::StageProgram::LEGACY,
        textures: std::array::from_fn(|slot| (slot == 0).then_some(atlas)),
        tfactor: crate::StageMaterial::WHITE,
        uv_transforms: crate::StageMaterial::NO_UV_TRANSFORMS,
    }
}

/// **The bindless array's atlas set survives a per-frame UV re-stage and is
/// dropped by a texture change** (`Scene::live_atlases`). (a) A re-stage
/// with the same textures but a new texture transform keeps it, as does a
/// later-pass rewrite naming the same textures. (b) A new texture in pass 0,
/// a later pass with another texture, a loaded part and a cleared subject
/// each drop it. **Fails if** every re-stage invalidates (the per-frame
/// rebuild comes back) or a texture change keeps a stale set.
#[test]
fn the_live_atlas_set_is_kept_until_the_textures_change() {
    let Some((_target, mut scene)) = quad_scene("live atlases") else {
        return;
    };
    let part = load_quad(&mut scene, Subject::Props, (10.0, 10.0), PART_COLOURS[0]);
    let [red, green] = [[255, 0, 0, 255], [0, 255, 0, 255]]
        .map(|texel| scene.upload_atlas(1, 1, &texel).expect("an atlas"));
    let later = |atlas| crate::LaterPass {
        stages: one_texture(atlas),
        blend: None,
        alpha_test: None,
        depth_func: crate::DepthFunc::Equal,
        biased: false,
    };
    let built = |scene: &mut Scene| scene.live_atlases = Some(std::collections::HashSet::new());
    assert!(scene.restage(part, Some(one_texture(red)), vec![later(green)]));
    built(&mut scene);

    let mut scrolled = one_texture(red);
    scrolled.uv_transforms[0] = Some([1.0, 0.0, 0.5, 0.0, 1.0, 0.0]);
    assert!(scene.restage(part, Some(scrolled), vec![later(green)]));
    assert!(scene.live_atlases.is_some(), "a UV re-stage keeps the set");

    assert!(scene.set_stages(part, Some(one_texture(green))));
    assert!(
        scene.live_atlases.is_none(),
        "a new pass-0 texture drops it"
    );
    built(&mut scene);
    assert!(scene.set_later_passes(part, vec![later(red)]));
    assert!(
        scene.live_atlases.is_none(),
        "a new later-pass texture drops it"
    );
    built(&mut scene);
    let _ = load_quad(&mut scene, Subject::Props, (20.0, 20.0), PART_COLOURS[1]);
    assert!(scene.live_atlases.is_none(), "a loaded part drops it");
    built(&mut scene);
    scene.clear_subject(Subject::Props);
    assert!(scene.live_atlases.is_none(), "a cleared subject drops it");
}

/// **Clearing a subject brings the live atlas count back to what it was
/// before that subject's parts were added**: the atlases only its parts named
/// are released and their handles name nothing; an atlas a part of another
/// subject also names stays, and so does the scene colour copy. **Fails if**
/// a clear leaves its atlases resident (the count grows map after map), or
/// releases one another subject still draws with.
#[test]
fn clearing_a_subject_releases_the_atlases_only_its_parts_named() {
    let Some((_target, mut scene)) = quad_scene("atlases released on clear") else {
        return;
    };
    let ground = load_quad(
        &mut scene,
        Subject::Environment,
        (0.0, 0.0),
        PART_COLOURS[0],
    );
    let shared = scene.upload_atlas(1, 1, &[0, 0, 255, 255]).expect("shared");
    assert!(scene.set_stages(ground, Some(one_texture(shared))));
    let copy = scene.scene_copy_atlas().expect("the scene copy");
    let before = scene.atlas_count();

    let [red, green] = [[255, 0, 0, 255], [0, 255, 0, 255]]
        .map(|texel| scene.upload_atlas(1, 1, &texel).expect("an atlas"));
    for (k, atlas) in [red, green, shared, copy].into_iter().enumerate() {
        let x = 10.0 * (k as f32 + 1.0);
        let prop = load_quad(&mut scene, Subject::Props, (x, x), PART_COLOURS[1]);
        assert!(scene.set_stages(prop, Some(one_texture(atlas))));
    }
    assert_eq!(scene.atlas_count(), before + 2);

    scene.clear_subject(Subject::Props);
    assert_eq!(
        scene.atlas_count(),
        before,
        "back to the count before the props"
    );
    assert!(!scene.has_atlas(red) && !scene.has_atlas(green), "released");
    assert!(scene.has_atlas(shared), "the ground still names it");
    assert!(scene.has_atlas(copy), "the scene's own copy stays");
    let again = scene
        .upload_atlas(1, 1, &[9, 9, 9, 255])
        .expect("a reused slot");
    assert!(
        !scene.has_atlas(red) && !scene.has_atlas(green),
        "still nothing"
    );
    assert!(scene.has_atlas(again));
    assert_eq!(scene.atlas_count(), before + 1);
}

/// **Map after map, a cleared subject's translated textures and cubes leave
/// the device**: three times, a quad over a texture and one over a cube, named
/// by their translated passes alone, are loaded, drawn and cleared beside a
/// white quad of another subject. Each round shows its own colours and the
/// white quad, and after each clear nothing holds the round's two images.
/// **Fails if** the clear skips a texture only a translated pass names, the
/// translated pass's arrays keep a released view (memory grew with every map
/// change), or an element used again is read as the old texture.
#[test]
fn clearing_a_subject_frees_its_translated_textures_and_cubes() {
    use crate::dx9s::draw::tests::{cube_material, quad, texel_material};
    const WHITE: [u8; 4] = [255; 4];
    const EXTENT: [u32; 2] = [320, 240];
    let Some((target, mut scene)) = quad_scene("translated textures freed on clear") else {
        return;
    };
    let (desc, vertices, indices) = quad();
    let load = |scene: &mut Scene, subject, x: f32| {
        scene
            .load(
                subject,
                PartGeometry {
                    desc,
                    vertices: &vertices,
                    indices: &indices,
                    min: [x - 50.0, -1.0, -50.0],
                    max: [x + 50.0, 1.0, 50.0],
                },
                Transform::from_rows([
                    [1.0, 0.0, 0.0, x],
                    [0.0, 1.0, 0.0, 0.0],
                    [0.0, 0.0, 1.0, 0.0],
                ]),
                PartAppearance {
                    base_colour: [0.0; 3],
                    atlas: None,
                    blend: None,
                    alpha_test: None,
                },
            )
            .expect("the quad uploads")
    };
    let kept = load(&mut scene, Subject::Character, 0.0);
    let white = scene.upload_atlas(1, 1, &WHITE).expect("the kept texture");
    assert!(
        scene
            .set_dx9s(kept, vec![texel_material(white)])
            .expect("prepares")
    );
    for (flat, cubic) in [
        ([255, 0, 0, 255], [0, 255, 0, 255]),
        ([0, 0, 255, 255], [255, 255, 0, 255]),
        ([0, 255, 255, 255], [255, 0, 255, 255]),
    ] {
        let atlas = scene.upload_atlas(1, 1, &flat).expect("the texture");
        let cube = scene
            .upload_dx9s_cube(1, 1, &vec![cubic.to_vec(); 6])
            .expect("the cube uploads")
            .expect("the translated pass");
        for (x, material) in [
            (-150.0, texel_material(atlas)),
            (150.0, cube_material(cube)),
        ] {
            let part = load(&mut scene, Subject::Props, x);
            assert!(scene.set_dx9s(part, vec![material]).expect("prepares"));
        }
        let views = [
            scene.pass.atlas_view(atlas).expect("held").0,
            scene
                .dx9s
                .as_ref()
                .and_then(|pass| pass.cube_view(cube))
                .expect("held"),
        ]
        .map(std::sync::Arc::downgrade);

        let mut builder = target.begin_command_buffer().expect("a command buffer");
        target
            .begin(&mut builder, [0.0, 0.0, 0.0, 1.0])
            .expect("the pass begins");
        scene.record(&mut builder, EXTENT).expect("records");
        let rgba = target.finish(builder).expect("read back");
        for colour in [WHITE, flat, cubic] {
            assert!(
                rgba.as_chunks::<4>().0.contains(&colour),
                "{colour:?} is drawn"
            );
        }

        scene.clear_subject(Subject::Props);
        assert_eq!(
            views.map(|view| view.strong_count()),
            [0, 0],
            "holders of the texture and of the cube"
        );
        assert!(scene.has_atlas(white), "the other subject's texture stays");
    }
}

/// **A map's textures no part names go with the map**: an atlas (a
/// particle's, say) and a cube uploaded and never named are released by
/// [`Scene::clear_map`]; another subject's atlas and the scene colour copy
/// stay. Twice, the second over the slots the first freed. **Fails if** they
/// stay resident, or a freed slot is freed again.
#[test]
fn clearing_the_map_releases_the_textures_no_part_names() {
    let Some((_target, mut scene)) = quad_scene("unnamed textures released") else {
        return;
    };
    let kept = load_quad(&mut scene, Subject::Character, (0.0, 0.0), PART_COLOURS[0]);
    let named = scene.upload_atlas(1, 1, &[255; 4]).expect("an atlas");
    assert!(scene.set_stages(kept, Some(one_texture(named))));
    let copy = scene.scene_copy_atlas().expect("the scene copy");
    let before = scene.atlas_count();
    for _ in 0..2 {
        let loose = [1, 2].map(|v| scene.upload_atlas(1, 1, &[v; 4]).expect("an atlas"));
        let cube = scene
            .upload_dx9s_cube(1, 1, &vec![vec![9; 4]; 6])
            .expect("the cube uploads")
            .expect("the translated pass");
        scene.clear_map();
        assert_eq!(scene.atlas_count(), before);
        assert!(loose.iter().all(|&atlas| !scene.has_atlas(atlas)));
        assert!(scene.has_atlas(named) && scene.has_atlas(copy));
        let pass = scene.dx9s.as_ref().expect("the translated pass");
        assert!(pass.cube_view(cube).is_none(), "the cube");
    }
}

/// **A see-through caster's texture goes with the map**: drawn into the
/// transmittance map, then [`Scene::clear_map`] and one frame of the next map,
/// its view is gone. **Fails if** the transmittance pass keeps a texture set no
/// draw names.
#[test]
fn a_translucent_casters_texture_goes_with_the_map() {
    use crate::WorldFrame as _;

    let map = crate::offscreen_map::OffscreenMap::headless([320, 240], framing(), rig_uniform());
    let mut map = match map {
        Ok(map) => map,
        Err(error) => {
            assert!(device_or_skip("a cleared caster").is_none(), "{error}");
            return;
        }
    };
    map.set_shadow_mode(crate::shadow::settings::ShadowMode::Dynamic)
        .expect("shadows");
    // A camera 1,600 units off and a slanted sun: without them no cascade fits.
    let eye = [0.0, -600.0, -1500.0];
    let [near, far] = crate::camera::CLIENT_NEAR_FAR;
    let cam = crate::camera::camera(
        [0.0; 3],
        [0.0, 600.0, 1500.0],
        [0.0, 0.0, -1.0],
        1.0,
        1.0,
        near,
        far,
    )
    .expect("a camera");
    let mut view_proj = [[0.0_f32; 4]; 4];
    let columns = cam.to_col_major_array();
    for (column, chunk) in view_proj.iter_mut().zip(columns.as_chunks::<4>().0) {
        *column = *chunk;
    }
    map.set_terrain_view(
        crate::terrain::pass::CameraRelative::new(view_proj, eye),
        [1.0, 1.0, 0.0, 0.0],
    );
    let mut env = crate::light::TerrainEnv::UNLIT;
    env.sun_direction = [0.3, 0.2, 0.93, 0.0];
    map.set_terrain_environment(env);
    let (desc, vertices, indices) = textured_quad(-50.0, 50.0);
    let (transform, (min, max)) = quad_at(0.0, 0.0);
    let scene = map.scene();
    let atlas = scene
        .upload_atlas(1, 1, &[0, 255, 0, 128])
        .expect("an atlas");
    scene
        .load(
            Subject::Props,
            PartGeometry {
                desc,
                vertices: &vertices,
                indices: &indices,
                min,
                max,
            },
            transform,
            PartAppearance {
                base_colour: PART_COLOURS[0],
                atlas: Some(atlas),
                blend: Some(crate::Blend {
                    src: crate::BlendFactor::SrcAlpha,
                    dst: crate::BlendFactor::InvSrcAlpha,
                }),
                alpha_test: None,
            },
        )
        .expect("the quad uploads");
    assert_eq!(scene.translucent_groups().len(), 1, "it casts");
    let view = {
        let (view, _) = scene.pass.atlas_view(atlas).expect("its view");
        std::sync::Arc::downgrade(view)
    };
    map.render([0.0; 4]).expect("a frame");
    map.scene().clear_map();
    // The next map: with nothing loaded the shadow pass does not run.
    let _ = load_quad(map.scene(), Subject::Props, (0.0, 0.0), PART_COLOURS[0]);
    map.render([0.0; 4]).expect("the next map's frame");
    assert!(view.upgrade().is_none(), "nothing holds the old map's view");
}

/// **Only a waited, never-rewritten atlas is settled** (the bindless and
/// cut-out arrays leave settled elements untracked, `mesh::bindless`): a
/// scene upload is; the scene copy, which the OIT pair blits every frame, is
/// not, so its reads keep vulkano's barrier after the blit. **Fails if** an
/// atlas is settled at register time (before the submit's wait), or the scene
/// copy is settled.
#[test]
fn only_waited_atlases_that_no_frame_writes_are_settled() {
    let Some(device) = device_or_skip("settled atlases") else {
        return;
    };
    let target = OffscreenTarget::with_depth(&device, [8, 8]).expect("a target with depth");
    let depth = DepthAttachment::new(&device).expect("a depth format");
    let mut scene =
        Scene::new(&device, target.subpass(), depth, framing(), rig_uniform()).expect("a scene");
    let atlas = scene
        .upload_atlas(1, 1, &[255, 0, 0, 255])
        .expect("an atlas uploads");
    assert!(
        scene.pass.atlas_settled(atlas),
        "a waited upload is settled"
    );
    let copy = scene.scene_copy_atlas().expect("the scene copy");
    assert!(
        !scene.pass.atlas_settled(copy),
        "the frame-written scene copy stays tracked"
    );
}
