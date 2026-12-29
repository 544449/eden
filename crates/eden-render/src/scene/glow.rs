//! OURS, beyond the client: what of a scene gives off light, drawn in Day and
//! Night's glow ([`crate::glow`]): the particles, and the parts whose passes
//! add to what is behind them (a flame's card, a portal, a glowing weapon);
//! and what the finish leaves its colour, drawn again in the same way
//! ([`crate::marker_layer`]).
//!
//! A part's passes are drawn with their own programs, stage passes and
//! translated ones alike.

use std::borrow::Cow;

use vulkano::{
    command_buffer::{AutoCommandBufferBuilder, PrimaryAutoCommandBuffer},
    render_pass::Subpass,
};

use super::{
    Scene, SubjectPart,
    dx9s::{draw_of, translated},
    record::{band_after, bindless_live, model_opacity, part_drop, part_opacity, stage_draw},
    types::{LaterPass, Subject},
};
use crate::{
    camera::Camera,
    dx9s::draw::{Dx9sDraw, Dx9sMaterial, Dx9sPrepared, PASS_NO_COLOUR},
    error::RenderError,
    glow::gives_light,
    mesh::{DepthFunc, DepthRule, DrawAlpha, MeshDraw, registry::BuildSite},
};

/// What glows in one frame ([`Scene::prepare_glow`]).
#[derive(Debug)]
pub(crate) struct Glowing {
    /// The main record's camera.
    camera: Camera,
    /// The parts, by their place in the scene's list.
    parts: Vec<usize>,
    /// The light shafts, where they are asked for apart.
    shafts: Vec<usize>,
}

impl Glowing {
    /// Whether [`Scene::record_shafts`] draws anything.
    pub(crate) const fn has_shafts(&self) -> bool {
        !self.shafts.is_empty()
    }
}

/// What keeps its colour in one frame ([`Scene::kept`]).
#[derive(Debug)]
pub(crate) struct Kept {
    /// The main record's camera.
    camera: Camera,
    /// The parts, by their place in the scene's list.
    parts: Vec<usize>,
    /// The corners of each one's box.
    pub(crate) boxes: Vec<[[f32; 3]; 8]>,
}

/// Which passes of a part are drawn again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Again {
    /// Those that give off light.
    Light,
    /// All that are in the picture.
    All,
}

/// A light shaft is longer than this: what gives off light itself, a portal
/// or a lamp's halo, is smaller.
const SHAFT_LENGTH: f32 = 1000.0;

/// Whether `part`, which glows, is a shaft of the light from outside: a sheet
/// of the map that never moves, longer than anything that burns. What it
/// falls on is lit already. A stream's water is such a sheet too, lying flat,
/// and gives no light of its own either.
fn is_shaft(part: &SubjectPart) -> bool {
    let (min, max) = part.bounds;
    part.subject == Subject::Props
        && part.palette.is_none()
        && min
            .into_iter()
            .zip(max)
            .any(|(low, high)| high - low > SHAFT_LENGTH)
}

/// The stage passes of `part` drawn `again`, each with its number;
/// `None` for pass 0, whose state is the part's. `by_program`: the part is
/// drawn by its translated passes, and only the later ones behind those are
/// stage passes.
///
/// Behind a pass 0 that writes no depth, a later pass that asks for an equal
/// one is not in the picture either.
fn stage_passes(
    part: &SubjectPart,
    by_program: bool,
    again: Again,
) -> impl Iterator<Item = (u8, Option<&LaterPass>)> {
    let later = if by_program {
        &part.translated_later
    } else {
        &part.later
    };
    let writes = part.depth.write;
    (!by_program)
        .then_some((0, None))
        .into_iter()
        .chain((1_u8..).zip(later.iter().map(Some)))
        .filter(move |(_, pass)| {
            let (blend, biased, drawn) =
                pass.map_or((part.appearance.blend, false, true), |pass| {
                    let drawn = writes || pass.depth_func != DepthFunc::Equal;
                    (pass.blend, pass.biased, drawn)
                });
            part.depth.test
                && drawn
                && (again == Again::All
                    || gives_light(blend, !writes && !biased, part.subject == Subject::Agents))
        })
}

/// The depth a later stage pass of `part` is drawn at. Never equal to the depth
/// here, which is that of four pixels by four and does not hold what is
/// see-through.
const fn later_depth(part: &SubjectPart) -> DepthRule {
    DepthRule {
        func: DepthFunc::LessOrEqual,
        ..part.depth
    }
}

/// The translated passes of `part` drawn `again`, each with its
/// material; none while it is not drawn `by_program`.
fn translated_passes(
    part: &SubjectPart,
    by_program: bool,
    again: Again,
) -> impl Iterator<Item = (&Dx9sPrepared, &Dx9sMaterial)> {
    let agent = part.subject == Subject::Agents;
    part.dx9s
        .iter()
        .zip(&part.dx9s_materials)
        .filter(move |(prepared, material)| {
            by_program
                && !prepared.is_post()
                && material.pass_flags & PASS_NO_COLOUR == 0
                && material.depth.test
                && (again == Again::All
                    || gives_light(material.state.blend, !material.depth.write, agent))
        })
}

impl Scene {
    /// Whether `part` is drawn by its translated passes from `eye`.
    fn by_program(&self, eye: [f32; 3], part: &SubjectPart) -> bool {
        translated(self.dx9s_on, part) && model_opacity(eye, part) >= 1.0
    }

    /// Readies what glows in the main record that follows at `extent`, which
    /// has a soft depth when a batch asks for one; `None` when nothing glows.
    /// `apart`: the light shafts are left to [`Self::record_shafts`].
    ///
    /// # Errors
    ///
    /// As [`Self::record`].
    pub(crate) fn prepare_glow(
        &mut self,
        extent: [u32; 2],
        apart: bool,
    ) -> Result<Option<Glowing>, RenderError> {
        let Some(camera) = self.record_camera(extent)? else {
            return Ok(None);
        };
        let soft = self.particles.wants_soft_depth();
        let particles = self.particles.prepare_glow(&self.pass, &camera, soft)?;
        let (view_proj, eye) = (camera.to_col_major_array(), camera.eye());
        let (shafts, parts): (Vec<_>, Vec<_>) = self
            .parts
            .iter()
            .enumerate()
            .filter(|(_, part)| {
                let by_program = self.by_program(eye, part);
                (stage_passes(part, by_program, Again::Light)
                    .next()
                    .is_some()
                    || translated_passes(part, by_program, Again::Light)
                        .next()
                        .is_some())
                    && part_drop((self.vis.as_ref(), self.cull), part, (&view_proj, eye)).is_none()
            })
            .partition(|(_, part)| apart && is_shaft(part));
        let [parts, shafts] =
            [parts, shafts].map(|found| found.into_iter().map(|(at, _)| at).collect::<Vec<_>>());
        let glows = particles || !parts.is_empty() || !shafts.is_empty();
        Ok(glows.then_some(Glowing {
            camera,
            parts,
            shafts,
        }))
    }

    /// Whether what glows lights the world, so that a load builds the
    /// pipelines of that too ([`Self::prepare_pipelines`]).
    pub const fn set_screen_light(&mut self, on: bool) {
        self.screen_light = on;
    }

    /// Builds now what [`Self::record_glow`] draws with while what glows
    /// lights the world, where [`Self::set_screen_light`] says it does.
    pub(super) fn prepare_glow_pipelines(&self) -> Result<usize, RenderError> {
        if !self.screen_light {
            return Ok(0);
        }
        self.ask_glow_pipelines(BuildSite::Load)
            .map(|(asked, _)| asked)
    }

    /// Whether a glow that lights the world can be drawn whole. In a window
    /// whose light is switched on after the load, workers build its pipelines:
    /// all of them are started, and until the last is there the glow stays as
    /// it was. One that cannot be built is not waited for. A shot builds what
    /// it draws.
    ///
    /// # Errors
    ///
    /// As [`Self::record_glow`].
    pub(crate) fn glow_can_light(&self) -> Result<bool, RenderError> {
        Ok(!self.pass.builds_off_thread() || !self.ask_glow_pipelines(BuildSite::Record)?.1)
    }

    /// Asks at `site` for every pipeline of a glow that lights the world;
    /// returns how many, and whether workers still build some.
    fn ask_glow_pipelines(&self, site: BuildSite) -> Result<(usize, bool), RenderError> {
        let Some(subpass) = crate::glow::lit_subpass(self.pass.device(), self.pass.subpass())?
        else {
            return Ok((0, false));
        };
        let glowing = || {
            let parts = self.parts.iter().filter(|part| !is_shaft(part));
            parts.map(|part| (part, translated(self.dx9s_on, part)))
        };
        let (stage, stage_waits) = self.pass.prepare_glow_pipelines(
            glowing().flat_map(|(part, by_program)| {
                stage_passes(part, by_program, Again::Light).map(|(_, pass)| {
                    let (blend, depth) = pass.map_or((part.appearance.blend, part.depth), |pass| {
                        (pass.blend, later_depth(part))
                    });
                    (&part.mesh, blend, depth, part.cull)
                })
            }),
            (&subpass, site),
        )?;
        let programs: Vec<_> = glowing()
            .flat_map(|(part, by_program)| {
                translated_passes(part, by_program, Again::Light)
                    .map(|(_, material)| (&part.mesh, material))
            })
            .collect();
        let programs_wait = match self.dx9s.as_ref() {
            Some(pass) => crate::mesh::registry::ask_all(&programs, site, |&ask| {
                Ok(pass.glowing(ask, &subpass, site)?.is_none() && pass.builds_glowing(ask))
            })?,
            None => false,
        };
        let (particles, particles_wait) = self.particles.prepare_glow_pipelines(&subpass, site)?;
        let asked = stage
            .saturating_add(programs.len())
            .saturating_add(particles);
        Ok((asked, stage_waits || programs_wait || particles_wait))
    }

    /// Draws what [`Self::prepare_glow`] readied into the glow's open pass,
    /// `extent` pixels of it: with `lit` that subpass
    /// ([`crate::glow::GlowPass::lit`]).
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for a pipeline or recording failure.
    pub(crate) fn record_glow(
        &mut self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        extent: [u32; 2],
        glowing: &Glowing,
        lit: Option<&Subpass>,
    ) -> Result<(), RenderError> {
        let camera = &glowing.camera;
        let light = (glowing.parts.as_slice(), Again::Light);
        self.record_again(builder, (extent, camera), light, (0, lit))?;
        self.particles.record_glow(builder, extent, camera, lit)
    }

    /// Draws the light shafts into the glow's pass, open again, as
    /// [`Self::record_glow`] does the rest of a glow that does not light the
    /// world.
    ///
    /// # Errors
    ///
    /// As [`Self::record_glow`].
    pub(crate) fn record_shafts(
        &mut self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        extent: [u32; 2],
        glowing: &Glowing,
    ) -> Result<(), RenderError> {
        self.record_again(
            builder,
            (extent, &glowing.camera),
            (&glowing.shafts, Again::Light),
            (1, None),
        )
    }

    /// The parts of the main record at `extent` that keep their colour
    /// ([`Self::set_keeps_colour`]); `None`: none is in view.
    ///
    /// # Errors
    ///
    /// As [`Self::record`].
    pub(crate) fn kept(&self, extent: [u32; 2]) -> Result<Option<Kept>, RenderError> {
        if !self.parts.iter().any(|part| part.keeps_colour) {
            return Ok(None);
        }
        let Some(camera) = self.record_camera(extent)? else {
            return Ok(None);
        };
        let (view_proj, eye) = (camera.to_col_major_array(), camera.eye());
        let (parts, boxes): (Vec<_>, Vec<_>) = self
            .parts
            .iter()
            .enumerate()
            .filter(|(_, part)| {
                part.keeps_colour
                    && part_drop((self.vis.as_ref(), self.cull), part, (&view_proj, eye)).is_none()
            })
            .map(|(at, part)| (at, crate::marker_layer::corners_of(part.bounds)))
            .unzip();
        Ok((!parts.is_empty()).then_some(Kept {
            camera,
            parts,
            boxes,
        }))
    }

    /// Draws `kept` into an open pass over the main record's depth: in a clear
    /// picture its alpha is how much they cover.
    ///
    /// # Errors
    ///
    /// As [`Self::record_glow`].
    pub(crate) fn record_kept(
        &mut self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        extent: [u32; 2],
        kept: &Kept,
    ) -> Result<(), RenderError> {
        let all = (kept.parts.as_slice(), Again::All);
        self.record_again(builder, (extent, &kept.camera), all, (2, None))
    }

    /// Draws `parts` again through the `spare`th of the glow's spares, with
    /// `lit` as [`Self::record_glow`].
    fn record_again(
        &mut self,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        (extent, camera): ([u32; 2], &Camera),
        (parts, again): (&[usize], Again),
        (spare, lit): (usize, Option<&Subpass>),
    ) -> Result<(), RenderError> {
        if parts.is_empty() {
            return Ok(());
        }
        let eye = camera.eye();
        let live = bindless_live(&mut self.live_atlases, &self.parts);
        let lights = self.map_lights.as_slice();
        let poses = self.poses.frame(self.pass.device(), &self.parts)?;
        let mut stage: Vec<MeshDraw<'_>> = Vec::new();
        let mut programs: Vec<(&SubjectPart, Cow<'_, Dx9sPrepared>)> = Vec::new();
        for part in parts.iter().filter_map(|&at| self.parts.get(at)) {
            let by_program = self.by_program(eye, part);
            let base = stage_draw(part, (lights, poses));
            let (band, opacity) = if by_program {
                (band_after(part.band), 1.0)
            } else {
                (part.band, part_opacity(eye, part, self.fade_in_opacity))
            };
            let base = MeshDraw {
                band,
                alpha: DrawAlpha {
                    opacity,
                    ..DrawAlpha::FULL
                },
                ..base
            };
            stage.extend(stage_passes(part, by_program, again).map(|(k, pass)| {
                let Some(pass) = pass else {
                    return base;
                };
                MeshDraw {
                    pass: k,
                    blend: pass.blend,
                    alpha_test: pass.alpha_test,
                    stages: Some(&pass.stages),
                    depth: later_depth(part),
                    ..base
                }
            }));
            for (prepared, material) in translated_passes(part, by_program, again) {
                let Some((pass, subpass)) = self.dx9s.as_ref().zip(lit) else {
                    programs.push((part, Cow::Borrowed(prepared)));
                    continue;
                };
                // Still building on a worker: it waits a frame or two.
                let ask = (&part.mesh, material);
                if let Some(twin) = pass.glowing(ask, subpass, BuildSite::Record)? {
                    programs.push((part, Cow::Owned(prepared.by(twin))));
                }
            }
        }
        let programs: Vec<Dx9sDraw<'_>> = programs
            .iter()
            .map(|(part, prepared)| draw_of(part, prepared, (lights, poses)))
            .collect();
        if let Some(spare) = self
            .glow_spares
            .get_mut(spare)
            .filter(|_| !stage.is_empty())
        {
            self.pass
                .record_glow(builder, (extent, camera), (&stage, &live), (spare, lit))?;
        }
        match self.dx9s.as_ref() {
            Some(pass) if !programs.is_empty() => pass.record(builder, extent, camera, &programs),
            _ => Ok(()),
        }
    }

    /// Drops what only the glow's record needs (its row is off).
    pub(crate) fn drop_glow_spare(&mut self) {
        let [glow, shafts, _] = &mut self.glow_spares;
        (*glow, *shafts) = (None, None);
    }
}
