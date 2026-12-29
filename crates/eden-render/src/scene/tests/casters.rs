//! What casts a shadow and how.

use std::num::NonZeroU16;

use super::super::Scene;
use super::super::types::{PartAppearance, PartGeometry, Subject};
use super::order::{BLUE, RED};
use super::{load_quad, quad_at, quad_scene, textured_quad};
use crate::light::PART_COLOURS;
use crate::shadow::uniform::ShadowFrame;

/// The "over" blend.
const OVER: Option<crate::Blend> = Some(crate::Blend {
    src: crate::BlendFactor::SrcAlpha,
    dst: crate::BlendFactor::InvSrcAlpha,
});

/// A cascade of `radius` about the origin, its axes the world's.
fn flat_frame(radius: f32) -> ShadowFrame {
    ShadowFrame {
        view_proj: [[0.0; 4]; 4],
        origin: [0.0; 3],
        radius,
        texel_world: 1.0,
        axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        depth: [-3000.0, 3000.0],
        pancake: false,
        seen: None,
    }
}

/// **A hidden part casts nothing**: it is in neither caster list, opaque or
/// blended, and comes back when shown. **Fails if** `caster_lists` does not
/// ask `hidden`, or `set_hidden` keeps the lists built before it.
#[test]
fn a_hidden_part_is_in_no_caster_list() {
    let Some((_target, mut scene)) = quad_scene("hidden casters") else {
        return;
    };
    let solid = load_quad(&mut scene, Subject::Props, (0.0, 0.0), RED);
    // A blended caster needs a texture.
    let (desc, vertices, indices) = textured_quad(-50.0, 50.0);
    let (transform, (min, max)) = quad_at(100.0, 0.0);
    let atlas = scene
        .upload_atlas(1, 1, &[0, 255, 0, 128])
        .expect("an atlas");
    let glass = scene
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
                base_colour: BLUE,
                atlas: Some(atlas),
                blend: OVER,
                alpha_test: None,
            },
        )
        .expect("the quad uploads");
    let casts = |scene: &Scene| {
        (
            scene.shadow_casters().len(),
            scene.translucent_groups().len(),
        )
    };
    assert_eq!(casts(&scene), (1, 1), "both cast");
    assert!(scene.set_hidden(solid, true));
    assert_eq!(casts(&scene), (0, 1), "the solid part is hidden");
    assert!(scene.set_hidden(glass, true));
    assert_eq!(casts(&scene), (0, 0), "both are hidden");
    assert!(scene.set_hidden(solid, false) && scene.set_hidden(glass, false));
    assert_eq!(casts(&scene), (1, 1), "both are shown again");
}

/// **A character's blended part is in its accurate shadow's
/// silhouette**, as the client's accurate shadow lays every pass white by its
/// own blend.
///
/// Fails when the silhouette filters blended parts out again. A part that does
/// not cast still leaves.
#[test]
fn a_characters_blended_part_casts_its_silhouette() {
    let Some((_target, mut scene)) = quad_scene("blended character silhouette") else {
        return;
    };
    let armour = load_quad(&mut scene, Subject::Character, (0.0, 0.0), RED);
    scene.parts.last_mut().expect("armour").appearance.blend = OVER;
    assert_eq!(
        scene.shadow_casters_of(&[armour]).len(),
        1,
        "the armour casts"
    );
    assert!(scene.set_casts_shadow(armour, false));
    assert!(
        scene.shadow_casters_of(&[armour]).is_empty(),
        "not casting: none"
    );
}

/// **a living agent shelters nothing** -- its parts (`set_agent_caster`) are
/// left out of the precipitation occlusion map's casters, a prop beside it is
/// not. The canopy's filter is the same flag (its blended/cut-out parts need an
/// atlas and texture coordinates this fixture has not). Fails on the flag not
/// read. Skipped without a device.
#[test]
fn a_living_agent_casts_no_shelter() {
    let Some((_target, mut scene)) = quad_scene("agent shelter") else {
        return;
    };
    let prop = load_quad(&mut scene, Subject::Props, (0.0, 0.0), RED);
    let agent = load_quad(&mut scene, Subject::Props, (100.0, 0.0), RED);
    assert!(scene.set_agent_caster(agent, true));
    let frame =
        crate::shadow::occlusion::fit_top_down([0.0; 3], (2560.0, 1024, 320.0), 6000.0, false)
            .expect("a box");
    let casters = scene.occlusion_casters(&frame);
    assert_eq!(casters.len(), 1, "the prop alone");
    let _ = prop;
}

/// **Living agents are cut on their own, props never**: of a prop and three
/// agents, opaque and see-through alike, a cut keeps the prop and the agents
/// within its reach, and counts the others as left out.
///
/// Fails if either gather runs without its cut.
#[test]
fn a_cut_drops_agents_and_no_props() {
    use crate::shadow::cull::AgentCut;
    let Some((_target, mut scene)) = quad_scene("the agents' cut") else {
        return;
    };
    let atlas = scene
        .upload_atlas(1, 1, &[0, 255, 0, 128])
        .expect("an atlas");
    let (desc, vertices, indices) = textured_quad(-50.0, 50.0);
    for (x, agent) in [(3000.0, false), (0.0, true), (800.0, true), (3000.0, true)] {
        let opaque = load_quad(&mut scene, Subject::Props, (x, 0.0), RED);
        let (transform, (min, max)) = quad_at(x, 0.0);
        let geometry = PartGeometry {
            desc,
            vertices: &vertices,
            indices: &indices,
            min,
            max,
        };
        let look = PartAppearance {
            base_colour: RED,
            atlas: Some(atlas),
            blend: OVER,
            alpha_test: None,
        };
        let clear = scene
            .load(Subject::Props, geometry, transform, look)
            .expect("the quad uploads");
        assert!(scene.set_agent_caster(opaque, agent) && scene.set_agent_caster(clear, agent));
    }
    let frames = [flat_frame(9000.0)];
    let within = |reach| {
        Some(AgentCut {
            from: [0.0; 3],
            reach,
        })
    };
    // The camera is elsewhere: it does not count.
    let eye = Some([5000.0, 0.0, 0.0]);
    for (cut, kept) in [
        (None, 4),
        (within(Some(1500.0)), 3),
        (within(Some(300.0)), 2),
        (within(None), 1),
    ] {
        let left_out = 4 - kept;
        let (opaque, culled) = scene.shadow_casters_split(&frames, (eye, cut), false);
        assert_eq!((opaque.len(), culled), (kept as usize, [left_out, 0]));
        let sun = crate::shadow::caster::SunWalk {
            posed_only: false,
            frames: &frames,
            agents: cut,
        };
        let solid = scene.translucent_depth_casters(eye, sun);
        let counts = (solid.casters.len(), solid.culled);
        assert_eq!(counts, (kept as usize, [left_out, 0]));
        // The camera takes an agent too far to cast.
        let view = crate::shadow::caster::ViewWalk {
            posed_only: false,
            seen: &|_| true,
        };
        let both = scene.gather_casters(eye, Some(view), Some(sun));
        assert_eq!((both.casters.len(), both.culled), (4, [left_out, 0]));
        let clear = scene.translucent_groups_where((eye, cut), |_| true, false);
        assert_eq!(clear.len(), kept as usize, "{cut:?}");
    }
}

/// **Tinted shadows off: the translucent casters cast into depth, cut**
/// (`Scene::translucent_depth_casters`). An "over" quad with no alpha test is
/// cut at `SOLID_REFERENCE`, one with its own test keeps it, one with no
/// texture casts whole; the opaque list stays without them. Fails on the
/// translucent parts missing from the depth list, cast uncut (a leaf card's
/// holes filled), or leaking into the opaque list.
#[test]
fn translucent_casters_cast_into_depth_cut_at_their_texels() {
    let Some((_target, mut scene)) = quad_scene("solid translucent") else {
        return;
    };
    let atlas = scene
        .upload_atlas(1, 1, &[0, 255, 0, 128])
        .expect("an atlas");
    let tested = crate::AlphaTest {
        greater_equal: true,
        reference: 0.5,
    };
    let (desc, vertices, indices) = textured_quad(-50.0, 50.0);
    for (x, atlas, alpha_test) in [
        (0.0, Some(atlas), None),
        (200.0, Some(atlas), Some(tested)),
        (400.0, None, None),
    ] {
        let (transform, (min, max)) = quad_at(x, 0.0);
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
                    atlas,
                    blend: OVER,
                    alpha_test,
                },
            )
            .expect("the quad uploads");
    }
    let _ = load_quad(&mut scene, Subject::Props, (600.0, 0.0), PART_COLOURS[1]);
    let frames = [flat_frame(5000.0)];
    let (opaque, _) = scene.shadow_casters_split(&frames, (None, None), false);
    assert_eq!(opaque.len(), 1, "the opaque quad alone");
    let sun = crate::shadow::caster::SunWalk {
        posed_only: false,
        frames: &frames,
        agents: None,
    };
    let solid = scene.translucent_depth_casters(None, sun);
    assert_eq!(solid.culled, [0, 0]);
    let cuts: Vec<Option<(f32, f32)>> = solid
        .casters
        .iter()
        .map(|c| c.cutout.as_ref().map(|cut| (cut.mode, cut.reference)))
        .collect();
    assert_eq!(
        cuts,
        [
            Some((1.0, super::super::casters::SOLID_REFERENCE)),
            Some((1.0, 0.5)),
            None
        ]
    );
}

/// **What a character's see-through part casts**: it absorbs, whatever its
/// colour, where a prop's tints; and one that writes no depth (smoke, a card)
/// casts nothing, tinted or solid, where a prop's still does.
///
/// Fails if `is_character` leaves out `Subject::Agents`, or `set_draw_state`
/// keeps the lists.
#[test]
fn a_characters_card_that_writes_no_depth_casts_nothing() {
    let Some((_target, mut scene)) = quad_scene("a character's card") else {
        return;
    };
    let atlas = scene
        .upload_atlas(1, 1, &[255, 255, 255, 128])
        .expect("an atlas");
    let (desc, vertices, indices) = textured_quad(-50.0, 50.0);
    let [_, agent] = [(Subject::Props, 0.0), (Subject::Agents, 200.0)].map(|(subject, x)| {
        let (transform, (min, max)) = quad_at(x, 0.0);
        let geometry = PartGeometry {
            desc,
            vertices: &vertices,
            indices: &indices,
            min,
            max,
        };
        let look = PartAppearance {
            base_colour: RED,
            atlas: Some(atlas),
            blend: OVER,
            alpha_test: None,
        };
        let part = scene.load(subject, geometry, transform, look);
        part.expect("the quad uploads")
    });
    let frames = [flat_frame(5000.0)];
    let casts = |scene: &Scene| {
        let groups = scene.translucent_groups();
        let sun = crate::shadow::caster::SunWalk {
            posed_only: false,
            frames: &frames,
            agents: None,
        };
        let solid = scene.translucent_depth_casters(None, sun).casters.len();
        (groups.iter().map(|g| g.coloured).collect::<Vec<_>>(), solid)
    };
    assert_eq!(casts(&scene), (vec![true, false], 2));
    let unwritten = crate::DepthRule {
        write: false,
        ..crate::DepthRule::OPAQUE
    };
    assert!(scene.set_draw_state(agent, unwritten, crate::mesh::DrawBand::OPAQUE));
    assert_eq!(casts(&scene), (vec![true], 1));
}

/// **A shadow's cut-out is read at the UV set the part's first stage names.**
///
/// Fails if `base_uv` is always the first set.
#[test]
fn a_cut_out_casts_by_its_stages_uv_set() {
    let Some((_target, mut scene)) = quad_scene("a cut-out's UV set") else {
        return;
    };
    let atlas = scene.upload_atlas(1, 1, &[255; 4]).expect("an atlas");
    let (mut desc, one, indices) = textured_quad(-50.0, 50.0);
    // The second set behind the first.
    let vertices: Vec<u8> = one
        .as_chunks::<32>()
        .0
        .iter()
        .flat_map(|vertex| vertex.iter().copied().chain([0; 8]))
        .collect();
    desc.stride = NonZeroU16::new(40).expect("40 is not zero");
    desc.texcoord1_offset = NonZeroU16::new(32);
    let (transform, (min, max)) = quad_at(0.0, 0.0);
    let geometry = PartGeometry {
        desc,
        vertices: &vertices,
        indices: &indices,
        min,
        max,
    };
    let look = PartAppearance {
        base_colour: RED,
        atlas: Some(atlas),
        blend: None,
        alpha_test: Some(crate::AlphaTest {
            greater_equal: true,
            reference: 0.5,
        }),
    };
    let part = scene.load(Subject::Props, geometry, transform, look);
    let part = part.expect("the quad uploads");
    let uv = |scene: &Scene| {
        let casters = scene.shadow_casters();
        casters[0].cutout.as_ref().map(|cut| cut.uv_offset)
    };
    assert_eq!(uv(&scene), Some(24), "no program: the first set");
    for (set, offset) in [(0, 24), (1, 32)] {
        let stage = crate::StageDesc {
            tex_coord: crate::StageTexCoord::Uv(set),
            ..crate::StageProgram::LEGACY.stages()[0]
        };
        let stages = crate::StageMaterial {
            program: crate::StageProgram::new(&[stage]).expect("a program"),
            textures: std::array::from_fn(|slot| (slot == 0).then_some(atlas)),
            tfactor: crate::StageMaterial::WHITE,
            uv_transforms: crate::StageMaterial::NO_UV_TRANSFORMS,
        };
        assert!(scene.set_stages(part, Some(stages)));
        assert_eq!(uv(&scene), Some(offset), "set {set}");
    }
}
