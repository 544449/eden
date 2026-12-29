//! The **map's** light for props and foliage: sun, ambient, the mod2x latch
//! and the placed point lights, and the per-draw light term.
//!
//! The character doll's rig ([`crate::light::rig_uniform`]) is not a world
//! light. World models are lit by the map sun with its ambient and every `LITE`
//! omni light; the white 35 % fill lights characters only. So a map prop gets
//! **no fill**.
//!
//! # The term, per draw
//!
//! `oD0 = saturate(ambient + sum_dir colour * lambert(N.L) + sum_omni ...)`,
//! **unhalved**. The stage then multiplies: MODULATE gives `tex * oD0`, MODULATE2X
//! `saturate(2 * tex * oD0)`. Which op a layer gets is the stage builder's (a
//! layer with `(texFlags & 0x22) == 0x22` is MODULATE2X while the map's mod2x
//! latch is set), not this module's.
//!
//! The models' latch is **the map's level byte, 3 or more**
//! (`MapTerrain::doubles_models`). The ground's is the flags' bit `0x20`
//! (`MapTerrain::mod2x`), which a level of 3 sets too; but a few maps have the
//! bit under a low level, and there only the ground is doubled.
//!
//!   - **Directional**: when the draw's wrapped-Lambert verdict (from its flags)
//!     says wrap, `max((0.5 N.L + 0.5)^2, 0)`. Directional lights only; omni never wraps.
//! - **Omni**: `max(N.L, 0) * ref / max(d, ref) * (d < far)`, `ref = far/32`
//!   (see [`crate::light::OMNI_ATTENUATION_REFERENCE_DIVISOR`]). The `max(d,
//!   ref)` near clamp is Eden's choice.
//! - **Selection** ([`select_draw_lights`]): AABB `[pos ± far]` overlap,
//!   strict, then the first [`DRAW_OMNI_CAP`] (assumed), in **map order** (a
//!   deterministic choice), never nearest-N.
//! - **Terrain chunks** ([`select_chunk_lights`]): the same overlap over the
//!   map's list in creation order, the first [`CHUNK_GATHER_CAP`] gathered;
//!   a chunk that gathers 8 takes none (the count is kept `& 7`). Its term is
//!   [`vertex_lamps`], added to `v1` before the saturate.
//! - **Per vertex**: Eden lights the **lamps** per vertex ([`vertex_lamps`], no
//!   near clamp, saturated at the vertex): a lamp's hard `d < far` cut then
//!   falls on vertices and ramps across a straddling triangle. Evaluated per
//!   pixel, the cut is a sharp sphere through the surface at `colour / 32`,
//!   which for a bright lamp is nearly its full colour.
//!
//! `shaders/map_light.glsl` is the GLSL twin of the arithmetic here.

use eden_math::v3::{add, dot, scale};
use vulkano::buffer::BufferContents;

use crate::light::{
    DirectionalLight, LightRig, OmniLight, RIG_DIR_SENSE, TerrainEnv, rig_uniform_from_scene,
    to_light_under,
};

/// **OURS**: how much of the sun's shadow a part that takes no sun (flag
/// word bit 64, a translated program with no directional) takes on its
/// ambient and omnis. `1` darkens it as much as a sun-lit neighbour with its
/// normal at the same spot (`game_sunless_shadow`, `shadow_sample.glsl`); the
/// weather's overcast lowers it.
const SUNLESS_SHADOW: f32 = 1.0;

/// Omni lights one draw may carry: **7** (the count is kept `& 7`).
pub const DRAW_OMNI_CAP: usize = 7;

/// The map's light, as plain renderer data. Built from the same
/// [`TerrainEnv`] the ground draws with, so props and ground share one sun by
/// construction.
#[derive(Debug, Clone)]
pub struct MapLighting {
    /// Sun `rgb * intensity / 255`, unclamped.
    pub sun_colour: [f32; 3],
    /// Sun direction of **travel**, `(cos a, 0, sin a)`, unflipped.
    pub sun_direction: [f32; 3],
    /// Ambient `rgb * intensity / 255`.
    pub ambient: [f32; 3],
    /// Whether the map doubles its models' light (module docs).
    pub mod2x: bool,
    /// The map's `LITE` omni lights, world space, file order.
    pub points: Vec<OmniLight>,
    /// The characters' white fill strength, `sun intensity * 0.35`
    /// ([`MapLighting::with_character_fill`]); `0` = none.
    pub character_fill: f32,
}

/// The fill's share of the sun's intensity: it lights characters only.
pub const CHARACTER_FILL_SCALE: f32 = 0.35;

impl MapLighting {
    /// The map light from the terrain environment plus the placed lights, the
    /// models doubled as the ground is ([`MapLighting::doubling_models`]).
    #[must_use]
    pub fn from_env(env: &TerrainEnv, points: Vec<OmniLight>) -> Self {
        let [ar, ag, ab, _] = env.light_ambient;
        let [sr, sg, sb, m2x] = env.sun_colour;
        let [dx, dy, dz, _] = env.sun_direction;
        Self {
            sun_colour: [sr, sg, sb],
            sun_direction: [dx, dy, dz],
            ambient: [ar, ag, ab],
            mod2x: m2x > 1.5,
            points,
            character_fill: 0.0,
        }
    }

    /// The same light with the models doubled, or not, by the map's level.
    #[must_use]
    pub const fn doubling_models(mut self, doubles: bool) -> Self {
        self.mod2x = doubles;
        self
    }

    /// The same light with the characters' fill for a sun of
    /// `sun_intensity` (before the colour).
    #[must_use]
    pub fn with_character_fill(mut self, sun_intensity: f32) -> Self {
        self.character_fill = sun_intensity * CHARACTER_FILL_SCALE;
        self
    }

    /// The rig the mesh pass's per-frame uniform can carry today: the map sun
    /// in the key slot, **no fill**, the map ambient, and **no omni** —
    /// point lights are per draw ([`select_draw_lights`]).
    #[must_use]
    pub fn rig(&self) -> LightRig {
        let sun = DirectionalLight {
            colour: self.sun_colour,
            intensity: 1.0,
            direction: self.sun_direction,
        };
        // One light: `rig_uniform_from_scene` fills slot 2 with a DARK light
        // on the same direction, never the doll's fill.
        let mut rig = rig_uniform_from_scene(&[sun], self.ambient);
        // Map-light mode: the shader takes `max` and saturates the sum.
        rig.omni_count[1] = 1.0;
        // The character fill (`mesh.frag`, character-light parts only).
        rig.omni_count[2] = self.character_fill;
        // OURS: how much of the sun's shadow a part with no
        // sun takes (`game_sunless_shadow`, `shadow_sample.glsl`).
        rig.omni_count[3] = SUNLESS_SHADOW;
        rig
    }

    /// Unit vector from the surface toward the sun: the same `-travel` the
    /// terrain uses (`terrain.vert`).
    #[must_use]
    pub fn to_sun(&self) -> [f32; 3] {
        to_light_under(RIG_DIR_SENSE, self.sun_direction)
    }
}

/// The Lambert for a directional light: plain `max(x, 0)`, or the
/// wrapped-and-squared curve when the draw's verdict says wrap.
#[must_use]
pub fn lambert(ndl: f32, wrap: bool) -> f32 {
    if wrap {
        let w = ndl.mul_add(0.5, 0.5);
        (w * w).max(0.0)
    } else {
        ndl.max(0.0)
    }
}

/// One directional light's contribution: `colour * lambert(N . to_light)`.
#[must_use]
pub fn directional_term(n: [f32; 3], to_light: [f32; 3], colour: [f32; 3], wrap: bool) -> [f32; 3] {
    scale(colour, lambert(dot(n, to_light), wrap))
}

/// One omni light's contribution at `p`: hard `d < far` gate, `max(N.L, 0)`,
/// `ref / max(d, ref)`.
#[must_use]
pub fn omni_term(n: [f32; 3], p: [f32; 3], light: &OmniLight) -> [f32; 3] {
    let to = [
        light.position[0] - p[0],
        light.position[1] - p[1],
        light.position[2] - p[2],
    ];
    let d_sq = dot(to, to);
    let (far, reference) = light.cutoff_and_reference();
    if d_sq <= 0.0 {
        return [0.0; 3];
    }
    let d = d_sq.sqrt();
    if d >= far {
        return [0.0; 3];
    }
    let ndl = dot(n, scale(to, 1.0 / d)).max(0.0);
    scale(light.radiance(), ndl * (reference / d.max(reference)))
}

/// The draw's selected lamps at one **vertex**, the twin of `map_light.glsl`'s
/// `game_vertex_lamps`: `max(N.L, 0) * ref / d * (d < far)` with **no** near
/// clamp, summed and clamped to `[-1, 1]`
/// (past either end the vertex colour's saturated sum no longer moves). The
/// rasteriser interpolates the result. `d == 0` contributes nothing.
#[must_use]
pub fn vertex_lamps(
    lighting: &MapLighting,
    selected: &DrawLights,
    n: [f32; 3],
    p: [f32; 3],
) -> [f32; 3] {
    let sum = selected
        .indices()
        .filter_map(|i| lighting.points.get(usize::from(i)))
        .fold([0.0; 3], |acc, light| {
            let to = [
                light.position[0] - p[0],
                light.position[1] - p[1],
                light.position[2] - p[2],
            ];
            let d = dot(to, to).sqrt();
            let (far, reference) = light.cutoff_and_reference();
            if d <= 0.0 || d >= far {
                return acc;
            }
            let ndl = dot(n, scale(to, 1.0 / d)).max(0.0);
            add(acc, scale(light.radiance(), ndl * (reference / d)))
        });
    sum.map(|c| c.clamp(-1.0, 1.0))
}

/// `oD0`: the whole sum, saturated per channel, **not halved**.
#[must_use]
pub fn light_sum(ambient: [f32; 3], terms: &[[f32; 3]]) -> [f32; 3] {
    let total = terms.iter().fold(ambient, |acc, t| add(acc, *t));
    total.map(|c| c.clamp(0.0, 1.0))
}

/// The map light at one point for one draw: sun + ambient + the draw's
/// selected omni lights, saturated.
#[must_use]
pub fn map_diffuse(
    lighting: &MapLighting,
    selected: &DrawLights,
    n: [f32; 3],
    p: [f32; 3],
    wrap: bool,
) -> [f32; 3] {
    let mut terms = vec![directional_term(
        n,
        lighting.to_sun(),
        lighting.sun_colour,
        wrap,
    )];
    terms.extend(
        selected
            .indices()
            .filter_map(|i| lighting.points.get(usize::from(i)))
            .map(|light| omni_term(n, p, light)),
    );
    light_sum(lighting.ambient, &terms)
}

/// The texture stage's multiply against `oD0`: MODULATE, or MODULATE2X with
/// the stage's saturate. Mirrors `stage_program.glsl`; kept here so the
/// worked numbers can be checked end to end.
#[must_use]
pub fn stage_modulate(tex: [f32; 3], diffuse: [f32; 3], modulate2x: bool) -> [f32; 3] {
    let k = if modulate2x { 2.0 } else { 1.0 };
    [
        (k * tex[0] * diffuse[0]).clamp(0.0, 1.0),
        (k * tex[1] * diffuse[1]).clamp(0.0, 1.0),
        (k * tex[2] * diffuse[2]).clamp(0.0, 1.0),
    ]
}

/// One draw's omni selection: up to [`DRAW_OMNI_CAP`] indices into
/// [`MapLighting::points`], in map order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DrawLights {
    slots: [u16; DRAW_OMNI_CAP],
    count: u8,
}

impl DrawLights {
    /// The selected indices, in selection order.
    pub fn indices(&self) -> impl Iterator<Item = u16> + '_ {
        self.slots.iter().copied().take(usize::from(self.count))
    }

    /// How many lights were selected.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.count as usize
    }

    /// Whether the draw has no omni light.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.count == 0
    }

    /// The shader word: eight `u16` halves, slots 0..7 the indices and slot 7
    /// the count (`map_light.glsl`'s `game_draw_light`).
    #[must_use]
    pub fn pack(&self) -> [u32; 4] {
        let mut halves = [0_u32; 8];
        for (half, slot) in halves.iter_mut().zip(self.slots.iter()) {
            *half = u32::from(*slot);
        }
        if let Some(last) = halves.last_mut() {
            *last = u32::from(self.count);
        }
        let mut words = [0_u32; 4];
        for (word, pair) in words.iter_mut().zip(halves.as_chunks::<2>().0.iter()) {
            let &[lo, hi] = pair;
            *word = lo | (hi << 16);
        }
        words
    }
}

/// The per-draw omni selection over the draw's world AABB: every
/// light whose `[pos ± far]` box overlaps it (strict), first
/// [`DRAW_OMNI_CAP`] in **map order** — not nearest-N. An unbounded light (`far == None`) overlaps
/// everything.
#[must_use]
pub fn select_draw_lights(min: [f32; 3], max: [f32; 3], lights: &[OmniLight]) -> DrawLights {
    DrawLights::from_indices(overlapping(min, max, lights))
}

/// The lights a terrain chunk takes: every light of the map's list (the
/// default zone's, in creation order) whose `[pos ± far]` box overlaps the
/// chunk's bound, the first [`CHUNK_GATHER_CAP`] gathered. The count is kept
/// `& 7`, so a chunk that gathers **8 takes none**; fewer are kept as
/// gathered.
#[must_use]
pub fn select_chunk_lights(min: [f32; 3], max: [f32; 3], lights: &[OmniLight]) -> DrawLights {
    let gathered: Vec<usize> = overlapping(min, max, lights)
        .take(CHUNK_GATHER_CAP)
        .collect();
    if gathered.len() >= CHUNK_GATHER_CAP {
        return DrawLights::default();
    }
    DrawLights::from_indices(gathered.into_iter())
}

/// The most point lights gathered for one draw: 8.
pub const CHUNK_GATHER_CAP: usize = 8;

/// The indices of `lights` whose `[pos ± far]` box overlaps `[min, max]`
/// (strict), in list order. An unbounded light (`far == None`) overlaps
/// everything.
fn overlapping(
    min: [f32; 3],
    max: [f32; 3],
    lights: &[OmniLight],
) -> impl Iterator<Item = usize> + '_ {
    lights.iter().enumerate().filter_map(move |(index, light)| {
        let far = light.far.unwrap_or(f32::INFINITY);
        (0..3)
            .all(|axis| {
                let (p, lo, hi) = (
                    light.position.get(axis).copied().unwrap_or(0.0),
                    min.get(axis).copied().unwrap_or(0.0),
                    max.get(axis).copied().unwrap_or(0.0),
                );
                p - far < hi && p + far > lo
            })
            .then_some(index)
    })
}

impl DrawLights {
    /// The first [`DRAW_OMNI_CAP`] of `indices`.
    fn from_indices(indices: impl Iterator<Item = usize>) -> Self {
        let mut out = Self::default();
        for (slot, index) in out.slots.iter_mut().zip(indices) {
            // A map holds at most 88 lights in retail; an index past u16 is
            // not representable in the shader word and is left out.
            let Ok(index) = u16::try_from(index) else {
                break;
            };
            *slot = index;
            out.count = out.count.saturating_add(1);
        }
        out
    }
}

/// The map's lamp table as a storage buffer, one empty (never selected)
/// record when it has none: a storage buffer is never empty.
///
/// # Errors
///
/// [`RenderError::Vulkan`] if the buffer cannot be allocated.
pub(crate) fn map_light_table(
    device: &crate::device::RenderDevice,
    lights: &[MapLightGpu],
) -> Result<vulkano::buffer::Subbuffer<[MapLightGpu]>, crate::error::RenderError> {
    let none = [MapLightGpu {
        pos_far: [0.0; 4],
        colour_ref: [0.0; 4],
    }];
    let records = if lights.is_empty() { &none[..] } else { lights };
    crate::host_buffer::written(
        device.memory_allocator(),
        vulkano::buffer::BufferUsage::STORAGE_BUFFER,
        records.iter().copied(),
        "allocate the map light table",
    )
}

/// One map omni light as the per-draw shader path reads it: **std430, 32
/// bytes**. `pos_far.w` = the hard cutoff, `colour_ref.w` = `far / 32`.
#[derive(Debug, Clone, Copy, PartialEq, BufferContents)]
#[repr(C)]
pub struct MapLightGpu {
    /// World position, `w` = cutoff distance.
    pub pos_far: [f32; 4],
    /// `colour * intensity`, `w` = attenuation reference.
    pub colour_ref: [f32; 4],
}

impl From<&OmniLight> for MapLightGpu {
    fn from(light: &OmniLight) -> Self {
        let (far, reference) = light.cutoff_and_reference();
        let (pos, rad) = (light.position, light.radiance());
        Self {
            pos_far: [pos[0], pos[1], pos[2], far],
            colour_ref: [rad[0], rad[1], rad[2], reference],
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::float_cmp, clippy::indexing_slicing)]

    use super::{
        CHUNK_GATHER_CAP, DRAW_OMNI_CAP, DrawLights, MapLightGpu, MapLighting, directional_term,
        lambert, light_sum, map_diffuse, omni_term, select_chunk_lights, select_draw_lights,
        stage_modulate, vertex_lamps,
    };
    use crate::light::{FILL, KEY, OmniLight, TerrainEnv, terrain_light};

    fn close(a: f32, b: f32, tol: f32) -> bool {
        (a - b).abs() <= tol
    }

    /// Worked numbers: ambient R `0.11752`, fill R `0.11758`, sun R `0.33594`;
    /// the printed values are `clamp(tex * COLOR0 * 2)` with `tex = 1`. Both
    /// lights take one curve.
    #[test]
    fn the_light_sum_reproduces_the_worked_numbers() {
        let (amb, fill, sun) = ([0.117_52; 3], [0.117_58; 3], [0.335_94; 3]);
        let red = |ndl: f32, wrap: bool| {
            let n = [0.0, 0.0, 1.0];
            let l = [(1.0 - ndl * ndl).max(0.0).sqrt(), 0.0, ndl];
            let d = light_sum(
                amb,
                &[
                    directional_term(n, l, fill, wrap),
                    directional_term(n, l, sun, wrap),
                ],
            );
            stage_modulate([1.0; 3], d, true)[0]
        };
        for (ndl, wrap, want) in [
            (1.0, true, 1.0),
            (0.4, true, 0.6795),
            (0.4, false, 0.5979),
            (0.0, true, 0.4618),
            (0.0, false, 0.2350),
            (-0.3, true, 0.3462),
        ] {
            let got = red(ndl, wrap);
            assert!(
                close(got, want, 5e-4),
                "N.L {ndl} wrap {wrap}: {got} vs {want}"
            );
        }
    }

    /// Plain Lambert clamps at zero; the wrap is 0.25 at grazing.
    #[test]
    fn lambert_is_max_unless_wrapped() {
        assert_eq!(lambert(-0.5, false), 0.0);
        assert_eq!(lambert(0.0, true), 0.25);
        assert_eq!(lambert(1.0, true), 1.0);
    }

    /// `oD0` saturates the WHOLE sum (not the omni part alone) and is not
    /// halved: a sum of 1.4 reads 1.0, a sum of 0.6 reads 0.6.
    #[test]
    fn the_sum_is_saturated_whole_and_not_halved() {
        let d = light_sum([0.5; 3], &[[0.9, 0.1, -0.7]]);
        assert_eq!(d, [1.0, 0.6, 0.0]);
    }

    fn lamp(position: [f32; 3], far: f32) -> OmniLight {
        OmniLight {
            position,
            colour: [1.0; 3],
            intensity: 1.0,
            far: Some(far),
        }
    }

    /// `far = 1000`, `ref = 31.25`: full strength inside the reference, 1/d
    /// beyond it, and nothing at or past `far` — hard, no fade.
    #[test]
    fn the_omni_falloff_is_ref_over_d_with_a_hard_gate() {
        let n = [0.0, 0.0, 1.0];
        let light = lamp([0.0, 0.0, 0.0], 1000.0);
        let at = |d: f32| omni_term(n, [0.0, 0.0, -d], &light)[0];
        assert!(close(at(10.0), 1.0, 1e-6));
        assert!(close(at(62.5), 0.5, 1e-6));
        assert!(close(at(999.0), 31.25 / 999.0, 1e-6));
        assert_eq!(at(1000.0), 0.0);
        // Behind the surface: max(N.L, 0), no abs.
        assert_eq!(omni_term(n, [0.0, 0.0, 10.0], &light), [0.0; 3]);
    }

    /// A bright blue lamp (`far 640`, the top intensity) over a triangle edge
    /// that straddles its cutoff: per pixel the cut is a step of ~0.93; per
    /// vertex the inside end is ~0.99, the outside end 0, and the middle of
    /// the edge interpolates to half. Near the lamp there is no near clamp,
    /// only the vertex saturate.
    #[test]
    fn lamps_are_lit_per_vertex_so_the_cutoff_ramps() {
        let blue = OmniLight {
            position: [0.0; 3],
            colour: [0.0, 0.0, 29.765_625],
            intensity: 1.0,
            far: Some(640.0),
        };
        let map = MapLighting::from_env(&env(), vec![blue]);
        let sel = select_draw_lights([-1000.0; 3], [1000.0; 3], &map.points);
        let n = [0.0, 0.0, 1.0];
        let at = |d: f32| vertex_lamps(&map, &sel, n, [0.0, 0.0, -d])[2];
        // Per pixel: a hard step at the cutoff.
        let step =
            omni_term(n, [0.0, 0.0, -639.0], &blue)[2] - omni_term(n, [0.0, 0.0, -641.0], &blue)[2];
        assert!(step > 0.9, "{step}");
        // Per vertex: the two ends of the straddling edge, then its middle.
        let (inside, outside) = (at(600.0), at(700.0));
        assert!(close(inside, 29.765_625 * 20.0 / 600.0, 1e-5), "{inside}");
        assert_eq!(outside, 0.0);
        assert!(close(f32::midpoint(inside, outside), 0.496, 1e-3));
        // Close in: saturated at the vertex, not a near-clamped colour.
        assert_eq!(at(1.0), 1.0);
        let dim = OmniLight {
            colour: [0.1; 3],
            ..blue
        };
        let dim_map = MapLighting::from_env(&env(), vec![dim]);
        let got = vertex_lamps(&dim_map, &sel, n, [0.0, 0.0, -10.0])[2];
        assert!(close(got, 0.1 * 20.0 / 10.0, 1e-6), "{got}");
        // Behind the surface and at the lamp itself: nothing.
        assert_eq!(vertex_lamps(&map, &sel, n, [0.0, 0.0, 10.0]), [0.0; 3]);
        assert_eq!(vertex_lamps(&map, &sel, n, [0.0; 3]), [0.0; 3]);
    }

    /// Selection is map order, capped at 7, AABB-strict; the NEAREST light
    /// sitting at index 8 is not taken. Fails on nearest-N.
    #[test]
    fn selection_is_first_seven_in_map_order_not_nearest() {
        let mut lights: Vec<OmniLight> = (0_u8..8)
            .map(|i| lamp([500.0 + 10.0 * f32::from(i), 0.0, 0.0], 600.0))
            .collect();
        lights.push(lamp([0.0, 0.0, 0.0], 600.0)); // index 8, the nearest
        lights.push(lamp([5000.0, 0.0, 0.0], 600.0)); // out of range
        let set = select_draw_lights([-1.0; 3], [1.0; 3], &lights);
        assert_eq!(set.len(), DRAW_OMNI_CAP);
        assert_eq!(set.indices().collect::<Vec<_>>(), vec![0, 1, 2, 3, 4, 5, 6]);
        // Strict: a box that just touches does not overlap.
        let touch = select_draw_lights(
            [600.0, -1.0, -1.0],
            [700.0, 1.0, 1.0],
            &[lamp([0.0; 3], 600.0)],
        );
        assert!(touch.is_empty());
    }

    /// **A terrain chunk takes its overlapping lamps in creation order, up to
    /// 7, and a chunk that gathers 8 takes none** (the count `& 7`). Fails on
    /// nearest-first, on the props' "first 7 of any number", or on an
    /// out-of-range lamp taken.
    #[test]
    fn a_chunk_takes_up_to_seven_lamps_in_creation_order_and_eight_take_none() {
        let far = |x: f32| lamp([x, 0.0, 0.0], 600.0);
        // Index 0 out of range, then six in range with the nearest LAST.
        let mut lights = vec![far(5000.0)];
        lights.extend((1_u8..6).map(|i| far(500.0 - f32::from(i))));
        lights.push(far(0.0));
        let six = select_chunk_lights([-1.0; 3], [1.0; 3], &lights);
        assert_eq!(six.indices().collect::<Vec<_>>(), vec![1, 2, 3, 4, 5, 6]);

        lights.push(far(10.0));
        let seven = select_chunk_lights([-1.0; 3], [1.0; 3], &lights);
        assert_eq!(
            seven.indices().collect::<Vec<_>>(),
            vec![1, 2, 3, 4, 5, 6, 7]
        );

        // An eighth: 8 gathered, and `8 & 7` is 0.
        lights.push(far(20.0));
        assert!(select_chunk_lights([-1.0; 3], [1.0; 3], &lights).is_empty());
        // More than 8 is still the first 8 gathered: none.
        lights.push(far(30.0));
        assert!(select_chunk_lights([-1.0; 3], [1.0; 3], &lights).is_empty());
        assert_eq!(CHUNK_GATHER_CAP, 8);
        // The props' selection over the same list keeps the first 7.
        assert_eq!(
            select_draw_lights([-1.0; 3], [1.0; 3], &lights).len(),
            DRAW_OMNI_CAP
        );
    }

    /// **Terrain's `v1` adds the props' per-vertex lamp term before its
    /// saturate**, read from the patch's push word. Fails on the term outside
    /// the clamp, the per-pixel `game_omni`, or the word not pushed.
    #[test]
    fn terrain_v1_sums_the_vertex_lamps_into_the_ambient_before_the_saturate() {
        let vert = include_str!("../shaders/terrain.vert");
        assert!(vert.contains(
            "v_v1 = clamp(env.light_ambient.rgb\n        + game_vertex_lamps(normalize(normal), \
             position, push.lamps), 0.0, 1.0);"
        ));
        assert!(vert.contains("uvec4 lamps;"));
        assert!(!vert.contains("game_omni("));
        let frag = include_str!("../shaders/terrain.frag");
        assert!(frag.contains("vec3 s = v0 + v_v1 * masks.y;"));
        // The sun and the masks are looked up once a pixel.
        for call in ["game_sun_light(v_world", "game_screen_masks(v_world"] {
            assert_eq!(frag.matches(call).count(), 1, "{call}");
        }
    }

    #[test]
    fn the_shader_word_packs_indices_low_half_first_and_count_last() {
        let lights: Vec<OmniLight> = (0..3).map(|_| lamp([0.0; 3], 10.0)).collect();
        let set = select_draw_lights([-1.0; 3], [1.0; 3], &lights);
        assert_eq!(set.pack(), [1 << 16, 2, 0, 3 << 16]);
        assert_eq!(DrawLights::default().pack(), [0; 4]);
    }

    fn env() -> TerrainEnv {
        // Sun BGR (30, 58, 86) x 1.0 at 45 deg; ambient BGR (47, 42, 30) x 1.0.
        let a = std::f32::consts::FRAC_PI_4;
        let light = terrain_light(
            [30, 58, 86],
            1.0,
            [47, 42, 30],
            1.0,
            [a.cos(), 0.0, a.sin()],
        );
        TerrainEnv::unfogged(light).with_mod2x(true)
    }

    /// The prop rig IS the ground's sun and ambient, with no fill and no
    /// omni; the key points at the sun (to-light = -travel).
    #[test]
    fn the_map_rig_is_the_grounds_sun_with_no_fill() {
        let env = env();
        let map = MapLighting::from_env(&env, Vec::new());
        assert!(map.mod2x);
        let rig = map.rig();
        assert_eq!(rig.key_colour[..3], env.sun_colour[..3]);
        assert_eq!(rig.key_dir_intensity[3], 1.0);
        assert_eq!(rig.ambient_colour[..3], env.light_ambient[..3]);
        assert_eq!(rig.fill_dir_intensity[3], 0.0, "no fill on world geometry");
        assert_eq!(rig.omni_count[0], 0.0);
        assert_eq!(rig.omni_count[1], 1.0, "map-light mode is on");
        let travel = map.sun_direction;
        assert!(close(rig.key_dir_intensity[0], -travel[0], 1e-6));
        assert!(close(rig.key_dir_intensity[2], -travel[2], 1e-6));
        // Not the doll: neither of its two lights survives.
        assert_ne!(rig.key_colour[..3], KEY.colour[..]);
        assert_ne!(rig.fill_colour[..3], FILL.colour[..]);
    }

    /// End to end on flat ground facing the sun: ambient + sun * N.L, then
    /// the selected lamp adds within its range only.
    #[test]
    fn map_diffuse_sums_sun_ambient_and_the_selected_lamps() {
        let env = env();
        // 2 units overhead, inside `ref = 100/32`: full strength.
        let lamp_here = lamp([0.0, 0.0, -2.0], 100.0);
        let map = MapLighting::from_env(&env, vec![lamp_here]);
        let up = [0.0, 0.0, -1.0]; // Game up is -Z
        let ndl = super::dot(up, map.to_sun());
        let none = DrawLights::default();
        let d = map_diffuse(&map, &none, up, [0.0; 3], false);
        let want = (map.ambient[0] + map.sun_colour[0] * ndl.max(0.0)).clamp(0.0, 1.0);
        assert!(close(d[0], want, 1e-6), "{d:?} vs {want}");
        let sel = select_draw_lights([-1.0; 3], [1.0; 3], &map.points);
        assert_eq!(map_diffuse(&map, &sel, up, [0.0; 3], false), [1.0; 3]);
    }

    /// The GLSL twin keeps the three rules the Rust side tests: whole-sum
    /// saturate, `max` not `abs`, and the `& 7` cap.
    #[test]
    fn the_glsl_twin_states_the_same_rules() {
        let glsl = include_str!("../shaders/map_light.glsl");
        assert!(glsl.contains("clamp(ambient + directional + omni, 0.0, 1.0)"));
        assert!(glsl.contains("return max(ndl, 0.0);"));
        assert!(glsl.contains("min(game_draw_light(word, 7u), 7u)"));
        assert!(!glsl.contains("abs("), "no abs(N.L) on the map path");
    }

    #[test]
    fn the_gpu_record_is_32_bytes_with_far_over_32() {
        assert_eq!(std::mem::size_of::<MapLightGpu>(), 32);
        let gpu = MapLightGpu::from(&lamp([1.0, 2.0, 3.0], 640.0));
        assert_eq!(gpu.pos_far, [1.0, 2.0, 3.0, 640.0]);
        assert_eq!(gpu.colour_ref[3], 20.0);
    }
}
