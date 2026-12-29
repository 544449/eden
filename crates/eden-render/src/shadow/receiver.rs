//! The receivers' half of the map: the sampled views, the sampler and the
//! uniform a receiving pass binds.

use std::sync::Arc;

use vulkano::{
    buffer::Subbuffer,
    descriptor_set::WriteDescriptorSet,
    image::{sampler::Sampler, view::ImageView},
};

use crate::{device::RenderDevice, error::RenderError, point_lights::LightBinding};

use super::{
    resources::{
        clear_once, compare_sampler, depth_layers, plain_sampler, shadow_format, uniform_buffer,
    },
    settings::ShadowMode,
    surface,
    uniform::ShadowUniform,
};

/// What a receiver binds: the map, its comparison sampler and the uniform.
#[derive(Debug, Clone)]
pub struct ShadowReceiver {
    pub(crate) view: Arc<ImageView>,
    pub(crate) sampler: Arc<Sampler>,
    pub(crate) uniform: Subbuffer<ShadowUniform>,
    /// The mask (`shadow_sample.glsl`'s map binding + 1) and its sampler;
    /// the 1x1 depth map where there is none (it reads as no surface).
    pub(crate) contact: (Arc<ImageView>, Arc<Sampler>),
    /// The transmittance and nearest translucent depth atlases
    /// (`GAME_SHADOW_TRANS_BINDING` and + 1) and a plain sampler; the depth map
    /// twice where there are none (never read: `params2.z` stays 0).
    pub(crate) transmit: (Arc<ImageView>, Arc<ImageView>, Arc<Sampler>),
    /// OURS: `surface.glsl`'s block and the occlusion map.
    pub(crate) surface: surface::SurfaceBinding,
    /// OURS: the light of fires, `point_light.glsl`'s block.
    pub(crate) lights: LightBinding,
    /// OURS: the passes draw soft edges ([`super::ShadowMap::set_soft`]).
    pub(crate) soft: bool,
    /// OURS: the block as the probe's faces bind
    /// it ([`ShadowReceiver::for_faces`]), rewritten with `uniform` each frame
    /// without the tint (`params2.z` 0), so a face skips `game_csm_tint`'s
    /// taps. `None` on a placeholder, whose block never tints.
    pub(crate) faces_uniform: Option<Subbuffer<ShadowUniform>>,
}

impl ShadowReceiver {
    /// The surfaces' two writes at `binding` and `binding + 1`,
    /// where `layout` declares them.
    pub(crate) fn surface_writes(
        &self,
        layout: &vulkano::descriptor_set::layout::DescriptorSetLayout,
        binding: u32,
    ) -> Vec<WriteDescriptorSet> {
        self.surface.writes(layout, binding)
    }

    /// [`ShadowReceiver::surface_writes`] for the translated
    /// props, over their own block ([`surface::PropFade`]).
    pub(crate) fn prop_surface_writes(
        &self,
        layout: &vulkano::descriptor_set::layout::DescriptorSetLayout,
        binding: u32,
    ) -> Vec<WriteDescriptorSet> {
        self.surface.prop_writes(layout, binding)
    }

    /// The write of the fires' light at `binding`, where `layout` declares it.
    pub(crate) fn light_write(
        &self,
        layout: &vulkano::descriptor_set::layout::DescriptorSetLayout,
        binding: u32,
    ) -> Option<WriteDescriptorSet> {
        self.lights.write(layout, binding)
    }

    /// The write of the map as plain depth at `binding`, where `layout`
    /// declares it: the view the comparison sampler reads, through the plain one.
    pub(crate) fn depth_write(
        &self,
        layout: &vulkano::descriptor_set::layout::DescriptorSetLayout,
        binding: u32,
    ) -> Option<WriteDescriptorSet> {
        let (_, _, plain) = &self.transmit;
        layout.bindings().contains_key(&binding).then(|| {
            WriteDescriptorSet::image_view_sampler(
                binding,
                Arc::clone(&self.view),
                Arc::clone(plain),
            )
        })
    }

    /// Whether the passes draw the weather's surfaces.
    #[must_use]
    pub const fn surfaces_on(&self) -> bool {
        self.surface.on
    }

    /// Which pipelines the terrain and the meshes draw; `None`: the base ones.
    pub(crate) const fn surfaces(&self) -> Option<surface::Surfaces> {
        surface::Surfaces::of(self.surface.on, self.lights.on || self.soft)
    }

    /// This receiver as the probe's faces take it
    /// ([`surface::SurfaceBinding::faces`]): no surface terms, no light of
    /// fires and no soft edge, and never the probe's cube, and the faces'
    /// block, without the leaf tint (low shader detail in the cube).
    #[must_use]
    pub(crate) fn for_faces(&self) -> Self {
        Self {
            surface: self.surface.faces(),
            lights: LightBinding {
                on: false,
                ..self.lights.clone()
            },
            soft: false,
            uniform: self
                .faces_uniform
                .clone()
                .unwrap_or_else(|| self.uniform.clone()),
            ..self.clone()
        }
    }

    /// Whether no [`ShadowMap`](super::ShadowMap) made this receiver.
    pub(crate) const fn is_placeholder(&self) -> bool {
        self.faces_uniform.is_none()
    }

    /// Whether this receiver binds the env probe's cube.
    #[must_use]
    pub(crate) const fn binds_probe(&self) -> bool {
        self.surface.probe.is_some()
    }

    /// The two writes at `binding` and `binding + 1`, those `layout`
    /// declares: a receiver that never calls `game_csm_tint` declares neither.
    pub(crate) fn transmit_writes(
        &self,
        layout: &vulkano::descriptor_set::layout::DescriptorSetLayout,
        binding: u32,
    ) -> Vec<WriteDescriptorSet> {
        let (map, depth, sampler) = &self.transmit;
        [(binding, map), (binding.saturating_add(1), depth)]
            .into_iter()
            .filter(|(at, _)| layout.bindings().contains_key(at))
            .map(|(at, view)| {
                WriteDescriptorSet::image_view_sampler(at, Arc::clone(view), Arc::clone(sampler))
            })
            .collect()
    }
}

impl ShadowReceiver {
    /// A 1x1 cleared map and an inactive uniform in [`ShadowMode::Baked`]: the
    /// picture from before shadows existed, plate included. What a receiver
    /// binds until a [`ShadowMap`](super::ShadowMap) is handed to it.
    ///
    /// # Errors
    ///
    /// [`RenderError`] for any allocation or upload failure.
    pub fn placeholder(device: &RenderDevice) -> Result<Self, RenderError> {
        let format = shadow_format(device)?;
        let (view, layers) = depth_layers(device, format.0, (1, 1), false)?;
        clear_once(device, &view)?;
        let plain = plain_sampler(device)?;
        let layer = layers.first().cloned().unwrap_or_else(|| Arc::clone(&view));
        let sampler = compare_sampler(device, format.1)?;
        Ok(Self {
            surface: surface::SurfaceBinding::off(
                device,
                Arc::clone(&layer),
                Arc::clone(&sampler),
            )?,
            lights: LightBinding::off(device)?,
            soft: false,
            contact: (Arc::clone(&layer), Arc::clone(&plain)),
            transmit: (Arc::clone(&layer), layer, plain),
            view,
            sampler,
            uniform: uniform_buffer(device, &ShadowUniform::inactive(ShadowMode::Baked))?,
            faces_uniform: None,
        })
    }

    /// TEST ONLY: a DYNAMIC receiver in full shadow at world `(x, y, z)`:
    /// one recorded cascade whose clip is 0.1 of the way from there, at depth
    /// 0.5, so that point samples the
    /// centre of a 1x1 map cleared to depth 0 (no border in the bilinear),
    /// one tap, no edge fade, strength 1, no contact mask, no tint.
    /// `game_sun_shadow` reads exactly 0 there.
    #[cfg(test)]
    pub(crate) fn shadowed_for_test(
        device: &RenderDevice,
        [x, y]: [f32; 2],
    ) -> Result<Self, RenderError> {
        let format = shadow_format(device)?;
        let (view, layers) = depth_layers(device, format.0, (1, 1), false)?;
        super::resources::clear_depth(device, &view, 0.0)?;
        let plain = plain_sampler(device)?;
        let layer = layers.first().cloned().unwrap_or_else(|| Arc::clone(&view));
        let mut uniform = ShadowUniform::inactive(ShadowMode::Dynamic);
        if let Some(c0) = uniform.view_proj.first_mut() {
            *c0 = [
                [0.1, 0.0, 0.0, 0.0],
                [0.0, 0.1, 0.0, 0.0],
                [0.0, 0.0, 0.0, 0.0],
                [-0.1 * x, -0.1 * y, 0.5, 1.0],
            ];
        }
        if let Some(split) = uniform.split.first_mut() {
            *split = [1.0e9, 1.0e9, 0.0, 0.0];
        }
        uniform.cam = [0.0, 0.0, 0.0, 1.0];
        uniform.fwd = [0.0, 0.0, 1.0, 1.0];
        uniform.params = [1.0, 0.0, 1.0e-6, 1.0];
        uniform.params2 = [1.0, 1.0e9, 0.0, 0.0];
        let sampler = compare_sampler(device, format.1)?;
        Ok(Self {
            surface: surface::SurfaceBinding::off(
                device,
                Arc::clone(&layer),
                Arc::clone(&sampler),
            )?,
            lights: LightBinding::off(device)?,
            soft: false,
            contact: (Arc::clone(&layer), Arc::clone(&plain)),
            transmit: (Arc::clone(&layer), layer, plain),
            view,
            sampler,
            uniform: uniform_buffer(device, &uniform)?,
            faces_uniform: None,
        })
    }
}
