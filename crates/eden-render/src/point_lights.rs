//! OURS: the light that fires and glowing things give the ground and the
//! models, `point_light.glsl`'s block. Carried on
//! [`crate::shadow::receiver::ShadowReceiver`] beside the weather's surfaces,
//! so a pass that takes the sun's shadow can take these with it.
//!
//! The terrain and the mesh pass do, and the translated materials
//! ([`crate::dx9s`]) from a block of their own ([`LightBinding::props`]). The
//! fog's volume ([`crate::fog::volume`]) takes them too, and Day and Night's
//! finish ([`crate::day_finish`]) asks where they are.
//!
//! **Off is the base program**: without lights the passes draw their
//! pipelines built without them
//! ([`crate::shadow::surface::SURFACE_CONSTANT_ID`]), and the block is not
//! written.
//!
//! Source: GWToolbox++ `Windows/GwForever/Shaders/finish_ps.hlsl` (MIT): how
//! much light fills the sun's shadow by day and by night, how it joins the
//! night, and how bright the highlights on shiny parts are.

use std::time::Instant;

use vulkano::{
    buffer::{BufferContents, BufferUsage, Subbuffer},
    descriptor_set::{WriteDescriptorSet, layout::DescriptorSetLayout},
};

use crate::{
    device::RenderDevice,
    error::RenderError,
    shadow::contact::{ContactFrame, Z_TOL_ABS, Z_TOL_REL},
    shadow::surface::PropFade,
    terrain::pass::CameraRelative,
};

/// The most lights in a frame (`point_light.glsl` `rows`, two for each).
pub const MAX_POINT_LIGHTS: usize = 32;

/// The light of a surface at which a light fills half of the sun's shadow,
/// by day and by night, when little other light is left.
const FILL_BY_DAY: f32 = 2.0;
/// See [`FILL_BY_DAY`].
const FILL_BY_NIGHT: f32 = 0.25;

/// One light.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PointLight {
    /// Where it is, in the game's coordinates.
    pub position: [f32; 3],
    /// How far it reaches.
    pub radius: f32,
    /// Its colour times its brightness: 1 is as bright as the texture.
    pub colour: [f32; 3],
    /// How far its light goes around what it lights: 0 stops where the
    /// surface turns away.
    pub wrap: f32,
    /// How far it is in, `0..=1`, which its colour has already: what it lacks
    /// is left to the light of the picture ([`crate::glow::light`]).
    pub share: f32,
    /// How large what burns is: nothing this near casts a shadow in its light.
    pub size: f32,
    /// Most of it stays near it (`game_point_falloff`).
    pub narrow: bool,
}

/// A frame's lights, the most important first.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PointLights {
    /// Those past [`MAX_POINT_LIGHTS`] are not drawn.
    pub lights: Vec<PointLight>,
    /// How far it is night, `0..=1`.
    pub night: f32,
    /// What shiny parts catch.
    pub highlights: Highlights,
    /// What the hour leaves of the map's own light (red, green, blue), which
    /// the passes are lit by. With it a light rolls off toward white at night,
    /// or, on passes multiplied with each other, one that is not warm adds no
    /// more than the surface lacks to white by day; `None`: all of it.
    pub hour: Option<[f32; 3]>,
    /// What the picture shows casts shadows in this light
    /// (`light_shadow.frag`).
    pub shadows: bool,
}

/// The highlights on parts the game draws as reflective.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Highlights {
    /// How strong they all are; 0 draws none.
    pub strength: f32,
    /// The colour times the brightness of the sun's or the moon's.
    pub sun: [f32; 3],
}

/// How bright a light's highlight is at [`Highlights::strength`] 1.
const LIGHT_HIGHLIGHT: f32 = 6.0;
/// And the sun's or the moon's.
const SUN_HIGHLIGHT: f32 = 1.5;

/// `GamePointLights` in `point_light.glsl`: std140, 81 `vec4`s, 1296 bytes.
#[derive(Clone, Copy, Debug, PartialEq, BufferContents)]
#[repr(C)]
pub(crate) struct PointLightUniform {
    /// `x` how many; `y` the light that fills half of the sun's shadow; `z`
    /// how much brighter a colour is where the map does not double it.
    head: [f32; 4],
    /// Two rows a light: its place and reach, its colour and wrap.
    rows: [[[f32; 4]; 2]; MAX_POINT_LIGHTS],
    /// The highlight of the sun or the moon, and how bright a light's is.
    highlights: [f32; 4],
    /// How much brighter the map's own light is than the hour's, and how far
    /// it is night; 0 without an hour.
    hour: [f32; 4],
    /// The clip of the prepass whose mask says what is left of the light.
    left_view_proj: [[f32; 4]; 4],
    /// Its eye, and whether there is one.
    left_eye: [f32; 4],
    /// Its extent, and the depth a surface may differ, relative and absolute.
    left_size: [f32; 4],
    /// [`PointLight::size`], in the rows' order.
    sizes: [[f32; 4]; MAX_POINT_LIGHTS.div_ceil(4)],
}

impl PointLightUniform {
    /// No light.
    const OFF: Self = Self {
        head: [0.0; 4],
        rows: [[[0.0; 4]; 2]; MAX_POINT_LIGHTS],
        highlights: [0.0; 4],
        hour: [0.0; 4],
        left_view_proj: [[0.0; 4]; 4],
        left_eye: [0.0; 4],
        left_size: [0.0; 4],
        sizes: [[0.0; 4]; MAX_POINT_LIGHTS.div_ceil(4)],
    };

    /// The `lights` that reach something `camera` sees, then those that reach
    /// only what it sees mirrored in the sea at world z `sea` (`None`: the sea
    /// mirrors nothing they light). A map whose surfaces double their light
    /// (`doubling` 2, else 1) doubles these as well, so they are written as
    /// that much less. Nothing doubles a highlight, the fog or a glint in wet
    /// ground, so those take that back.
    pub(crate) fn new(
        lights: &PointLights,
        (camera, sea): (&CameraRelative, Option<f32>),
        doubling: f32,
    ) -> Self {
        let doubling = doubling.max(1.0);
        let sees = |light: &PointLight| {
            let edge = |side: f32| light.position.map(|at| side.mul_add(light.radius, at));
            light.radius > 0.0
                && crate::shadow::contact::in_view(
                    &camera.view_proj,
                    camera.camera_pos,
                    (edge(-1.0), edge(1.0)),
                )
        };
        // The mirrored eye sees a light where this one sees its mirror image.
        let mirrored = |light: &PointLight| {
            sea.is_some_and(|sea| {
                let [x, y, z] = light.position;
                sees(&PointLight {
                    position: [x, y, 2.0_f32.mul_add(sea, -z)],
                    ..*light
                })
            })
        };
        let direct = lights.lights.iter().filter(|light| sees(light));
        let reflected = lights
            .lights
            .iter()
            .filter(|light| !sees(light) && mirrored(light));
        let mut out = Self::OFF;
        let mut count = 0.0;
        let sizes = out.sizes.iter_mut().flatten();
        let rows = out.rows.iter_mut().zip(sizes);
        for ((rows, size), light) in rows.zip(direct.chain(reflected)) {
            let [x, y, z] = light.position;
            let [red, green, blue] = light.colour.map(|c| c / doubling);
            let reach = if light.narrow {
                -light.radius
            } else {
                light.radius
            };
            *rows = [[x, y, z, reach], [red, green, blue, light.wrap]];
            *size = light.size;
            count += 1.0;
        }
        let night = lights.night.clamp(0.0, 1.0);
        let fill = (FILL_BY_NIGHT - FILL_BY_DAY).mul_add(night, FILL_BY_DAY);
        out.head = [count, fill / doubling, doubling, 0.0];
        let Highlights { strength, sun } = lights.highlights;
        let [red, green, blue] = sun.map(|c| c * strength * SUN_HIGHLIGHT);
        out.highlights = [red, green, blue, strength * LIGHT_HIGHLIGHT * doubling];
        if let Some(left) = lights.hour {
            let [red, green, blue] = left.map(|c| c.max(0.001).recip());
            out.hour = [red, green, blue, night];
        }
        out
    }

    /// Whether it holds a light.
    pub(crate) const fn lights_any(&self) -> bool {
        self.head[0] > 0.0
    }

    /// The contact mask's fourth channel, drawn with `mask` from `eye`, says
    /// what is left of the lights.
    pub(crate) const fn shade(&mut self, mask: &ContactFrame, eye: [f32; 3]) {
        let ([x, y, z], [width, height]) = (eye, mask.extent);
        self.left_view_proj = mask.view_proj;
        self.left_eye = [x, y, z, 1.0];
        self.left_size = [width, height, Z_TOL_REL, Z_TOL_ABS];
    }

    /// This block with `share` (`0..=1`) of every light.
    fn at(mut self, share: f32) -> Self {
        for [_, [red, green, blue, _]] in &mut self.rows {
            for colour in [red, green, blue] {
                *colour *= share;
            }
        }
        self
    }
}

/// The translated parts' share of the lights: none while they move onto the
/// modules that take them, a few in each frame, then all together, as
/// [`PropFade`] has it for the weather, on a clock of its own.
#[derive(Debug, Default)]
pub(crate) struct LightFade {
    fade: PropFade,
    clock: Option<Instant>,
}

impl LightFade {
    /// This frame's share, `moving` while parts move.
    pub(crate) fn step(&mut self, moving: bool) -> f32 {
        let since = self.clock.get_or_insert_with(Instant::now);
        self.fade.step(moving, since.elapsed().as_secs_f32())
    }
}

/// A block that holds no light.
///
/// # Errors
///
/// [`RenderError::Vulkan`] if it cannot be allocated.
pub(crate) fn no_lights(
    device: &RenderDevice,
) -> Result<Subbuffer<PointLightUniform>, RenderError> {
    crate::host_buffer::written_one(
        device.memory_allocator(),
        BufferUsage::UNIFORM_BUFFER,
        PointLightUniform::OFF,
        "allocate the point light uniform",
    )
}

/// What a receiver binds for the lights, and whether the passes draw their
/// pipelines with them.
#[derive(Clone, Debug)]
pub(crate) struct LightBinding {
    pub(crate) uniform: Subbuffer<PointLightUniform>,
    /// The block as the translated parts bind it, at their share
    /// ([`LightFade`]).
    pub(crate) props: Subbuffer<PointLightUniform>,
    /// No light, never written: [`LightBinding::faces`]'s.
    pub(crate) none: Subbuffer<PointLightUniform>,
    pub(crate) on: bool,
}

impl LightBinding {
    /// No light.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] if the block cannot be allocated.
    pub(crate) fn off(device: &RenderDevice) -> Result<Self, RenderError> {
        Ok(Self {
            uniform: no_lights(device)?,
            props: no_lights(device)?,
            none: no_lights(device)?,
            on: false,
        })
    }

    /// Writes this frame's `lights`, the translated parts' at `share`.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] if a block cannot be written.
    pub(crate) fn fill(
        &self,
        device: &RenderDevice,
        lights: &PointLightUniform,
        share: f32,
    ) -> Result<(), RenderError> {
        // Behind the frame gate.
        let gate = device.frame_gate();
        for (block, value) in [(&self.uniform, *lights), (&self.props, lights.at(share))] {
            gate.write_value(block, value, "map the point light uniform")?;
        }
        Ok(())
    }

    /// This binding as the env probe's faces take it: no light. The translated
    /// parts' modules ask the block alone, so it holds none.
    pub(crate) fn faces(&self) -> Self {
        Self {
            uniform: self.none.clone(),
            props: self.none.clone(),
            none: self.none.clone(),
            on: false,
        }
    }

    /// The block at `binding`, where `layout` declares it.
    pub(crate) fn write(
        &self,
        layout: &DescriptorSetLayout,
        binding: u32,
    ) -> Option<WriteDescriptorSet> {
        layout
            .bindings()
            .contains_key(&binding)
            .then(|| WriteDescriptorSet::buffer(binding, self.uniform.clone()))
    }

    /// The translated parts' block at `binding`.
    pub(crate) fn prop_write(&self, binding: u32) -> WriteDescriptorSet {
        WriteDescriptorSet::buffer(binding, self.props.clone())
    }
}

#[cfg(test)]
mod tests;
