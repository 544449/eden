//! What the receivers read: the fitted frame and the shadow uniform block.

use vulkano::buffer::BufferContents;

use super::{
    contact,
    cull::{FrameTest, WideBox},
    fit::{Cascade, MAX_CASCADES},
    math::narrow,
    settings::{ShadowMode, ShadowSettings},
};

/// One fitted light box. `view_proj * (world - origin)` is light clip space:
/// `x, y` in `[-1, 1]` across the box, `z` in `[0, 1]` from the pulled near
/// plane to the far side of the view sphere.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShadowFrame {
    /// Column-major, camera-relative to [`ShadowFrame::origin`].
    pub view_proj: [[f32; 4]; 4],
    /// The texel-snapped box centre, world.
    pub origin: [f32; 3],
    /// The view sphere's radius: half the box side.
    pub radius: f32,
    /// World units per shadow texel.
    pub texel_world: f32,
    /// Light-space axes: right, up, and the sun's travel direction.
    pub axes: [[f32; 3]; 3],
    /// Near and far depth relative to the origin along the travel direction.
    pub depth: [f32; 2],
    /// [`ShadowSettings::pancake`]: casters before `depth[0]` are clamped onto
    /// it, so the box reaches toward the sun without end.
    pub pancake: bool,
    /// The part of the box the view can see shadows in (`None`: all of it).
    pub seen: Option<super::cull::SeenPart>,
}

impl ShadowFrame {
    /// Whether a world box can put depth into the map: it overlaps the light
    /// box laterally and in depth — with [`ShadowFrame::pancake`], the box
    /// extruded toward the sun, so only the far side bounds the depth.
    /// Conservative (the box's own extents are projected onto each axis).
    #[must_use]
    pub fn overlaps(&self, min: [f32; 3], max: [f32; 3]) -> bool {
        FrameTest::of(self).keeps(&WideBox::of(min, max))
    }

    /// Light clip coordinates of a world point: `(x, y, z)` after the divide.
    #[must_use]
    pub fn project(&self, world: [f32; 3]) -> [f32; 3] {
        let rel = [
            f64::from(world[0]) - f64::from(self.origin[0]),
            f64::from(world[1]) - f64::from(self.origin[1]),
            f64::from(world[2]) - f64::from(self.origin[2]),
        ];
        let m = self.view_proj;
        let row = |r: usize| -> f64 {
            let col = |c: usize| {
                m.get(c)
                    .and_then(|v| v.get(r))
                    .map_or(0.0, |v| f64::from(*v))
            };
            col(0) * rel[0] + col(1) * rel[1] + col(2) * rel[2] + col(3)
        };
        [narrow(row(0)), narrow(row(1)), narrow(row(2))]
    }
}

/// The receiver block, `GameShadowParams` in `shadow_sample.glsl`. std140: four
/// `mat4`s, four, four and five `vec4`s, a `mat4` and three `vec4`s, 576 bytes.
#[derive(Debug, Clone, Copy, PartialEq, BufferContents)]
#[repr(C)]
pub struct ShadowUniform {
    /// Per cascade, [`ShadowFrame::view_proj`] (relative to its own origin).
    pub view_proj: [[[f32; 4]; 4]; MAX_CASCADES],
    /// Per cascade: `xyz` the box origin, `w` its receiver bias (NDC depth).
    pub origin: [[f32; 4]; MAX_CASCADES],
    /// Per cascade: `x` the view depth the next takes over at, `y` its blend
    /// band's start, `zw` the cascade's tile offset in the atlases, uv.
    pub split: [[f32; 4]; MAX_CASCADES],
    /// `xyz` the eye, world; `w` the cascade count (0 inactive).
    pub cam: [f32; 4],
    /// `xyz` the view's forward axis; `w` a tile's side in the atlas uv.
    pub fwd: [f32; 4],
    /// `xy` the soft edge ([`ShadowMap::set_soft`](super::ShadowMap::set_soft)),
    /// 0 without; `w` [`ShadowMode::code`].
    pub origin_mode: [f32; 4],
    /// `x` 1 when this frame's map was recorded, `z` one cascade texel in its
    /// own uv, `w` strength.
    pub params: [f32; 4],
    /// `x` PCF taps, `y` edge fade, `z` `TRANSMIT_COLOURED` on a frame that
    /// wrote the map, `w` the weather's PCF tap spacing in texels
    /// (0 or 1: one texel; [`ShadowWeather::pcf_spacing`](super::ShadowWeather::pcf_spacing)).
    pub params2: [f32; 4],
    /// The depth prepass's clip from `world - cam.xyz`.
    pub contact_vp: [[f32; 4]; 4],
    /// `x` 1 when the contact mask was recorded, `y`/`z` the prepass match's
    /// relative and absolute view-depth tolerance.
    pub contact: [f32; 4],
    /// `xy` the prepass extent, mask texels; `z` 1 when that is less than
    /// the frame's ([`contact::ContactFrame::squeezed`]).
    pub contact_size: [f32; 4],
    /// Per cascade, the share of its layer it was drawn
    /// into from the origin ([`ShadowSettings::cascade_size`] over the side).
    pub scale: [f32; 4],
}

impl ShadowUniform {
    /// Arms the mask for this frame (`None`: off).
    pub fn set_contact(&mut self, frame: Option<&contact::ContactFrame>) {
        match frame {
            Some(frame) => {
                self.contact_vp = frame.view_proj;
                // w: the mask's `.z` carries the AO (GTAO).
                self.contact = [
                    1.0,
                    contact::Z_TOL_REL,
                    contact::Z_TOL_ABS,
                    if frame.ao { 1.0 } else { 0.0 },
                ];
                let squeezed = if frame.squeezed { 1.0 } else { 0.0 };
                self.contact_size = [frame.extent[0], frame.extent[1], squeezed, 0.0];
            }
            None => self.contact = [0.0; 4],
        }
    }

    /// Inactive, in `mode`: samples as lit everywhere, and in
    /// [`ShadowMode::Baked`] keeps the plate.
    #[must_use]
    pub fn inactive(mode: ShadowMode) -> Self {
        Self {
            view_proj: [[[0.0; 4]; 4]; MAX_CASCADES],
            origin: [[0.0; 4]; MAX_CASCADES],
            split: [[0.0; 4]; MAX_CASCADES],
            cam: [0.0; 4],
            fwd: [0.0; 4],
            origin_mode: [0.0, 0.0, 0.0, mode.code()],
            params: [0.0; 4],
            params2: [1.0, 0.0, 0.0, 0.0],
            contact_vp: [[0.0; 4]; 4],
            contact: [0.0; 4],
            contact_size: [0.0; 4],
            scale: [1.0; 4],
        }
    }

    /// Active, for one recorded set of `cascades` seen from `eye` along
    /// `forward`.
    #[must_use]
    pub fn active(
        cascades: &[Cascade],
        (eye, forward): ([f32; 3], [f32; 3]),
        settings: &ShadowSettings,
    ) -> Self {
        let size = f64::from(settings.size.max(1));
        let tile = if cascades.len() > 1 { 0.5 } else { 1.0 };
        let mut out = Self::inactive(ShadowMode::Dynamic);
        for (c, cascade) in cascades.iter().take(MAX_CASCADES).enumerate() {
            let frame = &cascade.frame;
            let [ox, oy] = tile_offset(c, tile);
            if let Some(slot) = out.view_proj.get_mut(c) {
                *slot = frame.view_proj;
            }
            if let Some(slot) = out.origin.get_mut(c) {
                *slot = [
                    frame.origin[0],
                    frame.origin[1],
                    frame.origin[2],
                    settings.ndc_bias * cascade.bias_scale,
                ];
            }
            if let Some(slot) = out.split.get_mut(c) {
                *slot = [cascade.far, cascade.band, ox, oy];
            }
            if let Some(slot) = out.scale.get_mut(c) {
                *slot = narrow(f64::from(settings.cascade_size(c)) / size);
            }
        }
        let count = u16::try_from(cascades.len().min(MAX_CASCADES)).unwrap_or(1);
        out.cam = [eye[0], eye[1], eye[2], f32::from(count)];
        out.fwd = [forward[0], forward[1], forward[2], tile];
        out.params = [
            1.0,
            settings.ndc_bias,
            narrow(1.0 / size),
            settings.strength,
        ];
        out.params2 = [
            if settings.taps > 4 { 9.0 } else { 1.0 },
            settings.fade,
            0.0,
            0.0,
        ];
        out
    }
}

/// `params2.z` on a frame that wrote the map: the coloured tint.
pub(super) const TRANSMIT_COLOURED: f32 = 2.0;

/// Cascade `c`'s tile in the 2x2 atlases, uv (`tile` 1 for the single map).
pub(super) fn tile_offset(c: usize, tile: f32) -> [f32; 2] {
    if tile >= 1.0 {
        return [0.0, 0.0];
    }
    [
        if c % 2 == 1 { tile } else { 0.0 },
        if c >= 2 { tile } else { 0.0 },
    ]
}
