//! The frame's shadow recording: the cascade passes and their lists, the
//! fog prepass, the contact plan and the cascades' gather.

use vulkano::{
    command_buffer::{AutoCommandBufferBuilder, PrimaryAutoCommandBuffer},
    pipeline::graphics::viewport::Viewport,
};

use crate::{
    error::RenderError,
    gpu_timing::GpuTimer,
    terrain::pass::{CameraRelative, TerrainScene},
};

use super::{
    ShadowMap,
    caster::{
        Gathered, IN_VIEW, ShadowCaster, ShadowStats, SunWalk, TakenCasters, Takers,
        TranslucentGroup, ViewWalk,
    },
    contact,
    cull::{AgentCut, FrameTest, WideBox},
    math, surface, transmit,
    uniform::{ShadowFrame, ShadowUniform},
};

/// One cascade as the caster pass records it: its box, its layer viewport and its
/// rasterizer bias (`[constant, slope]`).
#[derive(Debug, Clone)]
pub(super) struct CascadePass {
    /// The cascade starts within the agent distance
    /// (or the cut is off), so living agents cast into it.
    pub(super) agents: bool,
    /// Its layer still holds an earlier frame's draw: nothing is drawn.
    pub(super) kept: bool,
    pub(super) frame: ShadowFrame,
    /// `frame`'s test, widened once for the pass's boxes.
    pub(super) test: FrameTest,
    pub(super) viewport: Viewport,
    pub(super) bias: [f32; 2],
    /// Its bit in a caster's [`Takers`].
    pub(super) taker: Takers,
}

/// Each pass's casters (indices into `casters`, by who takes them) and their
/// union, in `casters` order.
pub(super) fn cascade_lists(
    passes: &[CascadePass],
    (casters, takers): TakenCasters<'_>,
) -> (Vec<Vec<usize>>, Vec<usize>) {
    let mut seen: Vec<Vec<usize>> = passes.iter().map(|_| Vec::new()).collect();
    let mut union = Vec::with_capacity(casters.len());
    for (at, (caster, takers)) in casters.iter().zip(takers).enumerate() {
        let mut any = false;
        for (pass, list) in passes.iter().zip(&mut seen) {
            if takers & pass.taker != 0 && (!caster.agent || pass.agents) {
                list.push(at);
                any = true;
            }
        }
        if any {
            union.push(at);
        }
    }
    (seen, union)
}

/// Points the caster pass at `pass`'s tile and bias (both dynamic state).
pub(super) fn begin_cascade(
    builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
    pass: &CascadePass,
) -> Result<(), RenderError> {
    builder
        .set_viewport(0, [pass.viewport.clone()].into_iter().collect())
        .map_err(RenderError::vulkan("set a cascade's viewport"))?
        .set_depth_bias(pass.bias[0], 0.0, pass.bias[1])
        .map_err(RenderError::vulkan("set a cascade's depth bias"))?;
    Ok(())
}

/// The view's forward axis: the camera matrix's fourth row (`clip.w =
/// z_view`, as [`fit_sun_box`](super::fit_sun_box) reads it).
pub(super) fn view_forward(camera: &CameraRelative) -> [f32; 3] {
    let m = camera.view_proj;
    let row = [f64::from(m[0][3]), f64::from(m[1][3]), f64::from(m[2][3])];
    math::normalize(row).map_or([0.0; 3], math::narrow3)
}

/// A host frame's shadow half, before its main render pass: fit
/// the box to the terrain camera and the map's sun, then draw the terrain and
/// `scene`'s casters. `WindowUi::render` and `OffscreenMap::render` both call
/// it, so the two surfaces cannot disagree. `gpu` splits its GPU time into
/// the stamps `EDEN_FRAME_TIMING` reports (the prepass, the march and AO,
/// each cascade). `fog_wanted`: the air's fog will draw
/// this frame, so a camera depth prepass is drawn for it in any mode
/// ([`record_fog_prepass`]). `sea`: the world z of the water that mirrors the
/// ground or models this frame.
///
/// # Errors
///
/// As [`ShadowMap::update`] and [`ShadowMap::record`].
#[allow(
    clippy::too_many_arguments,
    reason = "the host frame's inputs, each named in the docs"
)]
pub(crate) fn record_frame(
    shadow: &mut ShadowMap,
    builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
    (camera, sea): (&CameraRelative, Option<f32>),
    env: &crate::light::TerrainEnv,
    (terrain, scene): (Option<&TerrainScene>, Option<&crate::scene::Scene>),
    (extent, fog_wanted): ([u32; 2], bool),
    gpu: Option<&GpuTimer>,
) -> Result<ShadowStats, RenderError> {
    shadow.contact_frame = None;
    // Day and Night's finish reads the same depth.
    let finish_paints = shadow.finish_paints;
    // The light of fires, in every mode; `w` is the map's doubled light.
    let moving = scene.is_some_and(crate::scene::Scene::dx9s_weather_moving);
    let props = shadow.light_fade.step(moving);
    let stats = record_shadow(shadow, builder, camera, env, terrain, scene, extent, gpu)?;
    let shares = (env.sun_colour[3], props);
    shadow.record_point_lights(builder, (camera, sea), shares, gpu)?;
    record_fog_prepass(
        shadow,
        builder,
        camera,
        (terrain, scene),
        (extent, fog_wanted || finish_paints),
        gpu,
    )?;
    record_cloth_prepass(shadow, builder, camera, scene, extent, gpu)?;
    Ok(stats)
}

/// Has the depths that Day and Night's finish asks for each frame
/// ([`record_fog_prepass`], [`record_cloth_prepass`]) and their pipelines ready
/// with the load; nothing while no finish paints. `solid`: every caster of
/// `scene`. Returns how many pipelines were asked for.
///
/// # Errors
///
/// As [`ShadowMap::prepare_pipelines`].
pub(super) fn prepare_depths(
    shadow: &mut ShadowMap,
    (terrain, scene): (Option<&TerrainScene>, Option<&crate::scene::Scene>),
    solid: &[ShadowCaster<'_>],
) -> Result<usize, RenderError> {
    if !shadow.finish_paints {
        return Ok(0);
    }
    let mut asked = 0_usize;
    if shadow.contact.is_none() {
        let prepass = fog_prepass(shadow)?;
        asked = prepass.prepare_pipelines(terrain.is_some(), solid)?;
    }
    let every = ViewWalk {
        posed_only: false,
        seen: &|_| true,
    };
    let cloth = scene.map_or_else(Gathered::default, |scene| scene.cloth_casters(None, every));
    if !cloth.casters.is_empty() {
        let prepass = cloth_prepass(shadow)?;
        asked = asked.saturating_add(prepass.prepare_pipelines(false, &cloth.casters)?);
    }
    Ok(asked)
}

/// [`prepare_depths`] with the pipelines of the ground alone.
///
/// # Errors
///
/// As [`ShadowMap::prepare_pipelines`].
pub(super) fn prepare_ground_depths(
    shadow: &mut ShadowMap,
    terrain: Option<&TerrainScene>,
    scene: Option<&crate::scene::Scene>,
) -> Result<usize, RenderError> {
    let asked = prepare_depths(shadow, (terrain, None), &[])?;
    let every = ViewWalk {
        posed_only: false,
        seen: &|_| true,
    };
    if shadow.finish_paints
        && scene.is_some_and(|scene| !scene.cloth_casters(None, every).casters.is_empty())
    {
        let _made = cloth_prepass(shadow)?;
    }
    Ok(asked)
}

/// The fog's own camera prepass, made on first use.
fn fog_prepass(shadow: &mut ShadowMap) -> Result<&mut contact::FogPrepass, RenderError> {
    let held = match shadow.fog_prepass.take() {
        Some(held) => held,
        None => Box::new(contact::FogPrepass::new(&shadow.device)?),
    };
    Ok(shadow.fog_prepass.insert(held))
}

/// The see-through parts' camera prepass, made on first use.
fn cloth_prepass(shadow: &mut ShadowMap) -> Result<&mut contact::FogPrepass, RenderError> {
    let held = if let Some(held) = shadow.cloth_prepass.take() {
        held
    } else {
        let mut prepass = contact::FogPrepass::new(&shadow.device)?;
        // As this map: a window builds no pipeline inside a frame.
        if let Some(on) = shadow.pipelines.background() {
            prepass.set_async_pipelines(on);
        }
        Box::new(prepass)
    };
    Ok(shadow.cloth_prepass.insert(held))
}

/// The air's fog reads the prepass's depth, which only the
/// contact pass drew (dynamic shadows, `EDEN_CONTACT` on, a sun), so under
/// baked or no shadows a fog condition drew nothing, the volume included.
/// While `fog_wanted` and the contact pass drew none, the fog's own camera
/// prepass ([`contact::FogPrepass`], built on first use) draws the same
/// depth; while the fog asks for none, it is dropped.
fn record_fog_prepass(
    shadow: &mut ShadowMap,
    builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
    camera: &CameraRelative,
    (terrain, scene): (Option<&TerrainScene>, Option<&crate::scene::Scene>),
    (extent, fog_wanted): ([u32; 2], bool),
    gpu: Option<&GpuTimer>,
) -> Result<(), RenderError> {
    shadow.fog_frame = None;
    if !fog_wanted {
        shadow.fog_prepass = None;
        return Ok(());
    }
    if shadow.contact_frame.is_some() {
        return Ok(());
    }
    let prepass = fog_prepass(shadow)?;
    let key = scene.map(|scene| {
        transmit::plan_key(
            &[contact::view_frame(camera)],
            camera.camera_pos,
            scene.prepass_serial(),
        )
    });
    let kept = key.as_ref().is_some_and(|key| prepass.kept(key));
    let view = ViewWalk {
        posed_only: kept,
        seen: &|bounds| contact::in_view(&camera.view_proj, camera.camera_pos, bounds),
    };
    let seen = scene.map_or_else(Gathered::default, |scene| {
        // Only what the frame draws casts.
        scene.gather_casters(Some(camera.camera_pos), Some(view), None)
    });
    shadow.fog_frame = prepass
        .record(
            builder,
            camera,
            extent,
            (terrain, seen.taken()),
            key,
            (gpu, "fog prepass"),
        )?
        .map(|size| (camera.view_proj, size));
    Ok(())
}

/// Draws the see-through parts `scene` shows `camera` into a depth of their
/// own ([`ShadowMap::cloth_depth`]) while Day and Night's finish paints or its
/// glow is on, or a soft weather batch fades by it. The prepass has the solid world alone: the ambient occlusion,
/// the contact shadows and the weather's fog must not take cloth for a wall.
/// For the weather alone only the posed parts are drawn (a cape, a banner):
/// the walk and the sort of a map's grass and leaf cards, new in each frame
/// the camera turns, cost it half a millisecond.
fn record_cloth_prepass(
    shadow: &mut ShadowMap,
    builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
    camera: &CameraRelative,
    scene: Option<&crate::scene::Scene>,
    extent: [u32; 2],
    gpu: Option<&GpuTimer>,
) -> Result<(), RenderError> {
    shadow.cloth_drawn = false;
    let soft = scene.is_some_and(crate::scene::Scene::wants_soft_depth);
    let every = shadow.finish_paints || shadow.glows;
    if !(every || soft) {
        shadow.cloth_prepass = None;
        return Ok(());
    }
    let Some(scene) = scene else {
        return Ok(());
    };
    // The posed parts alone leave no plan to keep.
    let key = every.then(|| {
        transmit::plan_key(
            &[contact::view_frame(camera)],
            camera.camera_pos,
            scene.prepass_serial(),
        )
    });
    let prepass = shadow.cloth_prepass.as_ref();
    let kept = (key.as_ref()).is_some_and(|key| prepass.is_some_and(|p| p.kept(key)));
    let view = ViewWalk {
        posed_only: kept || !every,
        seen: &|bounds| contact::in_view(&camera.view_proj, camera.camera_pos, bounds),
    };
    let seen = scene.cloth_casters(Some(camera.camera_pos), view);
    // No cloth in view: the solid world's depth is all there is.
    if seen.casters.is_empty() && !kept {
        return Ok(());
    }
    shadow.cloth_drawn = cloth_prepass(shadow)?
        .record(
            builder,
            camera,
            extent,
            (None, seen.taken()),
            key,
            (gpu, "cloth prepass"),
        )?
        .is_some();
    Ok(())
}

/// Whether the pass runs this frame, and whether it
/// marches contact shadows, from whether cascades were `fitted`, the
/// `EDEN_CONTACT` switch and whether something else (the AO, the shadows in
/// the light of fires) looks into the prepass. The shadows want both of the
/// first; the others want the prepass alone.
pub(super) const fn contact_plan(fitted: bool, contact_on: bool, others: bool) -> (bool, bool) {
    let shadows = fitted && contact_on;
    (shadows || others, shadows)
}

/// [`record_frame`]'s shadow half: the box, the contact pass, the cascades.
#[allow(
    clippy::too_many_arguments,
    reason = "the host frame's inputs, each named in record_frame's docs"
)]
#[allow(
    clippy::too_many_lines,
    reason = "`record_shadow`'s steps in order, each named"
)]
fn record_shadow(
    shadow: &mut ShadowMap,
    builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
    camera: &CameraRelative,
    env: &crate::light::TerrainEnv,
    terrain: Option<&TerrainScene>,
    scene: Option<&crate::scene::Scene>,
    extent: [u32; 2],
    gpu: Option<&GpuTimer>,
) -> Result<ShadowStats, RenderError> {
    let sun = [
        env.sun_direction[0],
        env.sun_direction[1],
        env.sun_direction[2],
    ];
    // The occlusion map, in every mode (none while off).
    if let Some(held) = shadow.occlusion.as_mut() {
        // Straight down, whatever the wind.
        let view = (camera.camera_pos, view_forward(camera));
        held.record(builder, view, terrain, scene)?;
        // The surface conditions: this frame's levels over the maps as last drawn.
        let mut block = surface::SurfaceUniform::new(
            &shadow.surface_terms,
            camera.camera_pos,
            [&held.fine, &held.coarse]
                .map(|level| level.frame().map(|frame| (frame, level.size()))),
        );
        // The probe's flag (`surface.glsl` `rain.w`).
        block.rain[3] = if shadow.receiver.binds_probe() {
            1.0
        } else {
            0.0
        };
        // The translated props' share of the levels, none
        // while their parts move onto the surface twins.
        let moving = scene.is_some_and(crate::scene::Scene::dx9s_weather_moving);
        let props = shadow.prop_fade.step(moving, shadow.surface_terms.time);
        shadow.write_surface(&block, props)?;
    } else if shadow.surface_off_owed {
        // The dropped map's OFF block, where the
        // frame writes its block.
        shadow.write_surface(&surface::SurfaceUniform::OFF, 0.0)?;
        shadow.surface_off_owed = false;
    }
    let fitted = shadow.update(camera, sun)?.is_some();
    // The camera depth prepass and the contact march, before
    // the cascades so their uniform carries the mask. `EDEN_CONTACT=0` skips.
    // The contact shadows want the cascades and
    // `EDEN_CONTACT`; the prepass and the AO run for `EDEN_AO` alone, and the
    // prepass for lights that cast shadows.
    // Before, the AO reached
    // no surface under baked or no shadows, nor with `EDEN_CONTACT=0`.
    shadow.contact_frame = None;
    let mut contact_gathered = 0_u32;
    let fires = (shadow.point_lights.as_ref()).is_some_and(|l| l.shadows && !l.lights.is_empty());
    let (run, shadows) = contact_plan(
        fitted,
        crate::switches::on("EDEN_CONTACT"),
        contact::ao_enabled() || fires,
    );
    // The prepass keeps its rigid plan as the cascades theirs, keyed on
    // its own box (the camera), the eye and the placements.
    let prepass = (shadow.contact.as_ref()).filter(|_| run).map(|contact| {
        let key = scene.map(|scene| {
            transmit::plan_key(
                &[contact::view_frame(camera)],
                camera.camera_pos,
                scene.prepass_serial(),
            )
        });
        let kept = key.as_ref().is_some_and(|key| contact.kept(key));
        (key, kept)
    });
    // The rigid casters' per-cascade lists are kept while the boxes, the eye
    // and the scene's placements are unchanged: then only the posed casters
    // are gathered (a still camera; as `SortedGroups`).
    // The render workers gather, not a thread started in each frame: that one
    // gets no turn while other programs hold every core, and the frame waits.
    let inputs = fitted.then(|| gather_inputs(shadow, camera.camera_pos, scene));
    let seen = |bounds| contact::in_view(&camera.view_proj, camera.camera_pos, bounds);
    let view = prepass.as_ref().map(|&(_, posed_only)| ViewWalk {
        posed_only,
        seen: &seen,
    });
    let gathered = gather_casters(scene, camera.camera_pos, view, inputs.as_ref());
    if let Some((key, _)) = prepass
        && let Some(contact) = shadow.contact.as_mut()
    {
        let in_view = gathered
            .takers
            .iter()
            .filter(|&&takers| takers & IN_VIEW != 0);
        contact_gathered = u32::try_from(in_view.count()).unwrap_or(u32::MAX);
        shadow.contact_frame = contact.record(
            builder,
            camera,
            sun,
            extent,
            (terrain, gathered.taken()),
            (key, shadows),
            gpu,
        )?;
    }
    let Some(inputs) = inputs else {
        // No cascades (baked, off, no sun): the receivers' block carries the
        // mask alone, with the eye `game_screen_clip` measures from.
        if let Some(frame) = shadow.contact_frame.as_ref() {
            let mut uniform = ShadowUniform::inactive(shadow.mode);
            let [x, y, z] = shadow.view.0;
            uniform.cam = [x, y, z, 0.0];
            uniform.set_contact(Some(frame));
            shadow.write_uniform(&uniform)?;
        }
        return Ok(ShadowStats::default());
    };
    let translucent = gather_translucent(scene, camera.camera_pos, &inputs);
    let mut stats = shadow.record_with(
        builder,
        terrain,
        (gathered.taken(), (inputs.opaque_plan.0, gathered.culled)),
        (&translucent, inputs.transmit_plan.0),
        gpu,
    )?;
    stats.contact_gathered = contact_gathered;
    Ok(stats)
}

/// The cascades' gather inputs, read from the map ([`gather_casters`]).
#[derive(Debug, Clone)]
struct GatherInputs {
    frames: Vec<ShadowFrame>,
    /// How far living agents cast (`None`: everywhere).
    agents: Option<AgentCut>,
    transmit: bool,
    /// Tinted shadows off: the translucent casters cast into depth instead
    /// (`Scene::translucent_depth_casters`).
    solid_translucent: bool,
    /// The opaque plan key, and whether the kept counts cover it.
    opaque_plan: (Option<transmit::PlanKey>, bool),
    /// The transmittance plan key, and whether the kept plan reuses it.
    transmit_plan: (Option<transmit::PlanKey>, bool),
}

/// Flipped into the opaque plan key's placement serial while the
/// translucent casters cast into depth ([`GatherInputs::solid_translucent`]):
/// a kept plan never outlives the switch.
const SOLID_TRANSLUCENT_SERIAL: u64 = 1 << 63;

/// The cascades' boxes, the plan keys and what the kept plans cover.
fn gather_inputs(
    shadow: &ShadowMap,
    eye: [f32; 3],
    scene: Option<&crate::scene::Scene>,
) -> GatherInputs {
    let frames: Vec<ShadowFrame> = shadow.cascades().iter().map(|c| c.frame).collect();
    // The blended "over" parts, into the transmittance map
    // (`EDEN_SHADOW_TRANSMIT=0`: into depth, solid).
    let transmit_on = crate::switches::on("EDEN_SHADOW_TRANSMIT");
    // The opaque list holds the translucent casters while the switch is off,
    // so a plan kept across the switch would hold the other list.
    let list_bit = if transmit_on {
        0
    } else {
        SOLID_TRANSLUCENT_SERIAL
    };
    let agents = shadow.agent_cut(eye);
    let key = scene.map(|scene| {
        let serial = scene.placement_serial() ^ list_bit;
        transmit::cut_plan_key(&frames, (eye, agents), serial)
    });
    let opaque_kept = key.as_ref().is_some_and(|key| {
        shadow
            .indirect
            .as_ref()
            .is_some_and(|held| held.kept_counts(key).is_some())
    });
    let reuse = key.clone().filter(|_| transmit_on);
    let kept = shadow
        .transmit
        .as_ref()
        .zip(reuse.as_ref())
        .is_some_and(|(held, key)| held.reuses(key));
    GatherInputs {
        frames,
        agents,
        transmit: transmit_on && shadow.transmit.is_some(),
        solid_translucent: !transmit_on,
        opaque_plan: (key, opaque_kept),
        transmit_plan: (reuse, kept),
    }
}

/// The prepass's casters (`view`) and the cascades' (`inputs`) in one walk.
/// Only those the camera or some cascade's box sees are built, of what the
/// frame draws; the rest are counted as culled.
fn gather_casters<'a>(
    scene: Option<&'a crate::scene::Scene>,
    eye: [f32; 3],
    view: Option<ViewWalk<'_>>,
    inputs: Option<&GatherInputs>,
) -> Gathered<'a> {
    let sun = inputs.map(|inputs| SunWalk {
        posed_only: inputs.opaque_plan.1,
        frames: &inputs.frames,
        agents: inputs.agents,
    });
    let Some(scene) = scene.filter(|_| view.is_some() || sun.is_some()) else {
        return Gathered::default();
    };
    let mut gathered = scene.gather_casters(Some(eye), view, sun);
    if let Some(sun) = sun.filter(|_| inputs.is_some_and(|inputs| inputs.solid_translucent)) {
        gathered.extend(scene.translucent_depth_casters(Some(eye), sun));
    }
    gathered
}

/// The cascades' translucent groups, culled to the cascades before they are
/// built, as the opaque casters are.
fn gather_translucent<'a>(
    scene: Option<&'a crate::scene::Scene>,
    eye: [f32; 3],
    inputs: &GatherInputs,
) -> Vec<TranslucentGroup<'a>> {
    // Each cascade's test widened once, each box once.
    let tests: Vec<FrameTest> = inputs.frames.iter().map(FrameTest::of).collect();
    let scene = scene.filter(|_| inputs.transmit);
    scene.map_or_else(Vec::new, |scene| {
        scene.translucent_groups_where(
            (Some(eye), inputs.agents),
            |(min, max)| {
                let boxed = WideBox::of(min, max);
                tests.iter().any(|test| test.keeps(&boxed))
            },
            inputs.transmit_plan.1,
        )
    })
}

#[cfg(test)]
mod tests {
    use super::{ShadowMap, record_frame};
    use crate::gpu_tests::device_or_skip;
    use crate::offscreen::OffscreenTarget;
    use crate::shadow::settings::{ShadowMode, ShadowSettings};
    use crate::terrain::pass::CameraRelative;

    /// Day and Night's finish has a camera prepass while it paints, also
    /// where nothing else draws one; when it does not paint, none is drawn
    /// or kept.
    ///
    /// Fails with `fog_wanted` alone in `record_frame`, or always true.
    #[test]
    fn no_paint_no_prepass() {
        let Some(device) = device_or_skip("the finish's prepass") else {
            return;
        };
        let mut shadow = ShadowMap::new(&device, ShadowMode::Baked, ShadowSettings::SHIPPED)
            .expect("a shadow map");
        // As with the ambient occlusion off.
        shadow.contact = None;
        let look = crate::camera::camera(
            [0.0; 3],
            [1.0, 0.0, 0.0],
            [0.0, 0.0, -1.0],
            1.0,
            1.0,
            48.0,
            30_000.0,
        )
        .expect("a camera");
        let camera = CameraRelative::new(look.view_projection().cols, [0.0; 3]);
        let env = crate::light::TerrainEnv::unfogged(crate::light::TerrainLight {
            ambient: [1.0; 4],
            diffuse_plus_ambient: [1.0; 4],
            sun_colour: [0.0; 3],
            sun_direction: [0.6, 0.0, 0.8],
        });
        let target = OffscreenTarget::new(&device, [8, 8]).expect("a target");
        let mut drawn = |paints| {
            shadow.finish_paints = paints;
            let mut builder = target.begin_command_buffer().expect("a command buffer");
            record_frame(
                &mut shadow,
                &mut builder,
                (&camera, None),
                &env,
                (None, None),
                ([8, 8], false),
                None,
            )
            .expect("the shadows' half of a frame");
            [shadow.fog_depth().is_some(), shadow.fog_prepass.is_some()]
        };
        assert_eq!(drawn(false), [false; 2], "nothing asks for one");
        assert_eq!(drawn(true), [true; 2], "the finish paints");
        assert_eq!(drawn(false), [false; 2], "it paints no more");
    }
}
