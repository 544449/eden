//! Puddles gather in low or flat terrain (randomly where all of it is flat): where
//! the rain's water gathers on the terrain. One small map per terrain, built at map
//! load from the mesh's own heights and read by `terrain.frag` with one tap
//! (`surface.glsl` `game_low`): per grid node, how far it lies under its
//! surroundings (its height against the mean of the nodes around it). A hollow
//! lifts the random puddle mask and a rise lowers it; level ground, and so a flat
//! map, keeps the mask it had before.
//!
//! The client has no weather: nothing here is the client's, every constant is
//! `untuned`. The slope's half is the pixel's normal, in the shader
//! ([`crate::shadow::surface::puddle_mask`] is the whole placement).
//!
//! Eden-original.

use std::sync::Arc;

use vulkano::{
    buffer::{BufferUsage, Subbuffer},
    descriptor_set::{WriteDescriptorSet, layout::DescriptorSetLayout},
    image::{
        sampler::{Filter, Sampler, SamplerAddressMode, SamplerCreateInfo, SamplerMipmapMode},
        view::ImageView,
    },
};

use crate::{device::RenderDevice, error::RenderError, terrain::TerrainMesh};

/// One texel of the map, world units: the terrain grid's cell, so a texel is
/// a grid node.
pub const POOL_TEXEL: f32 = 96.0;
/// The surroundings a node is measured against: the nodes within this many
/// cells of it, each way (`untuned`).
pub const POOL_RADIUS: usize = 4;
/// A node this far under the mean of its surroundings, world units, is a full
/// hollow; as far above, a full rise (`untuned`).
pub const POOL_DEPTH: f32 = 48.0;
/// The byte of level ground; [`POOL_SPAN`] bytes over it a full hollow, as
/// many under a full rise.
const POOL_LEVEL: u8 = 128;
/// See [`POOL_LEVEL`].
const POOL_SPAN: f32 = 127.0;
/// The largest map side built, texels; a larger grid keeps the level map.
const POOL_MAX_SIDE: usize = 4096;
/// A mesh vertex this far off a grid node, world units, is not on the grid.
const POOL_SNAP: f32 = 1.0;

/// `terrain.frag`'s `pool_map`.
const POOL_MAP_BINDING: u32 = 18;
/// `terrain.frag`'s `TerrainPool` block.
const POOL_BLOCK_BINDING: u32 = 19;

/// The pooling map of one terrain: per grid node one byte, how far the node
/// lies under its surroundings (`POOL_LEVEL` level, 255 a full hollow, 1 a
/// full rise).
#[derive(Debug, Clone, PartialEq)]
pub struct PoolMap {
    columns: usize,
    rows: usize,
    /// World `xy` of node `(0, 0)`.
    origin: [f32; 2],
    texels: Vec<u8>,
}

impl PoolMap {
    /// No terrain data: level everywhere, so every puddle falls at random as
    /// before.
    #[must_use]
    pub fn flat() -> Self {
        Self {
            columns: 1,
            rows: 1,
            origin: [0.0; 2],
            texels: vec![POOL_LEVEL],
        }
    }

    /// The map of a `columns x rows` grid of `heights` (row-major, the game's: a
    /// larger height is lower), its nodes [`POOL_TEXEL`] apart along world
    /// `+x` and `+y` from `origin`. [`PoolMap::flat`] when the slice is not
    /// that grid.
    #[must_use]
    pub fn bake(heights: &[f32], columns: usize, rows: usize, origin: [f32; 2]) -> Self {
        if columns == 0 || rows == 0 || heights.len() != columns.saturating_mul(rows) {
            return Self::flat();
        }
        let mean = window_mean(heights, columns);
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a value within 1..=255"
        )]
        let texels = heights
            .iter()
            .zip(&mean)
            .map(|(&z, &mean)| {
                let low = ((z - mean) / POOL_DEPTH).clamp(-1.0, 1.0);
                POOL_SPAN.mul_add(low, f32::from(POOL_LEVEL)).round() as u8
            })
            .collect();
        Self {
            columns,
            rows,
            origin,
            texels,
        }
    }

    /// The map of `grid`; [`PoolMap::flat`] without one (a test's unit grid, a
    /// rotated placement).
    pub(crate) fn of(grid: Option<&Grid>) -> Self {
        grid.map_or_else(Self::flat, |grid| {
            Self::bake(&grid.heights, grid.columns, grid.rows, grid.origin)
        })
    }

    /// `terrain.frag`'s `terrain_pool.place`: `xy` the world corner of texel
    /// `(0, 0)`, `zw` uv per world unit. All 0 for [`PoolMap::flat`] (every
    /// tap reads its one texel).
    #[must_use]
    pub fn placement(&self) -> [f32; 4] {
        if self.texels.len() <= 1 {
            return [0.0; 4];
        }
        #[allow(clippy::cast_precision_loss, reason = "a side of at most 4096")]
        let (columns, rows) = (self.columns as f32, self.rows as f32);
        [
            self.origin[0] - 0.5 * POOL_TEXEL,
            self.origin[1] - 0.5 * POOL_TEXEL,
            1.0 / (POOL_TEXEL * columns),
            1.0 / (POOL_TEXEL * rows),
        ]
    }

    /// How far the ground at world `xy` lies under its surroundings, `-1..=1`
    /// (`surface.glsl`'s `game_low`), as `terrain.frag`'s tap reads it:
    /// bilinear, clamped at the map's edge.
    #[must_use]
    pub fn sample(&self, world: [f32; 2]) -> f32 {
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            clippy::cast_precision_loss,
            reason = "a node index clamped to the map"
        )]
        let axis = |v: f32, origin: f32, count: usize| {
            let last = count.saturating_sub(1);
            let f = ((v - origin) / POOL_TEXEL).clamp(0.0, last as f32);
            let lo = (f.floor() as usize).min(last);
            (lo, lo.saturating_add(1).min(last), f - f.floor())
        };
        let (x0, x1, tx) = axis(world[0], self.origin[0], self.columns);
        let (y0, y1, ty) = axis(world[1], self.origin[1], self.rows);
        let texel = |x: usize, y: usize| {
            let index = y.saturating_mul(self.columns).saturating_add(x);
            f32::from(self.texels.get(index).copied().unwrap_or(POOL_LEVEL))
        };
        // Fused (one rounding), unlike `eden_client::lerp::lerp` (two): kept
        // apart and named for it.
        let fused_lerp = |a: f32, b: f32, t: f32| (b - a).mul_add(t, a);
        let byte = fused_lerp(
            fused_lerp(texel(x0, y0), texel(x1, y0), tx),
            fused_lerp(texel(x0, y1), texel(x1, y1), tx),
            ty,
        );
        (byte - f32::from(POOL_LEVEL)) / POOL_SPAN
    }
}

/// The terrain's height at each node of its grid.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Grid {
    pub(crate) columns: usize,
    pub(crate) rows: usize,
    /// World `xy` of node `(0, 0)`.
    pub(crate) origin: [f32; 2],
    /// Row-major, the game's: a larger height is lower.
    pub(crate) heights: Vec<f32>,
}

impl Grid {
    /// The grid of `mesh`, from its vertices' own positions; `None` for a mesh
    /// that is not a whole axis-aligned grid of [`POOL_TEXEL`] cells.
    pub(crate) fn from_mesh(mesh: &TerrainMesh) -> Option<Self> {
        let (min, max) = mesh.bounds();
        let [min_x, min_y, _] = min;
        let [max_x, max_y, _] = max;
        let columns = side(min_x, max_x)?;
        let rows = side(min_y, max_y)?;
        let mut heights = vec![f32::NAN; columns.saturating_mul(rows)];
        for patch in mesh.patches() {
            let desc = patch.desc();
            let at = usize::from(desc.position_offset);
            for vertex in patch
                .vertices()
                .chunks_exact(usize::from(desc.stride.get()))
            {
                let mut xyz = vertex
                    .get(at..)
                    .unwrap_or_default()
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|b| f32::from_le_bytes(*b));
                let (x, y, z) = (xyz.next()?, xyz.next()?, xyz.next()?);
                let (column, row) = (node(x, min_x)?, node(y, min_y)?);
                let index = row.saturating_mul(columns).saturating_add(column);
                let slot = heights.get_mut(index).filter(|_| column < columns)?;
                *slot = z;
            }
        }
        heights.iter().all(|z| z.is_finite()).then_some(Self {
            columns,
            rows,
            origin: [min_x, min_y],
            heights,
        })
    }
}

/// How many nodes span `min..max`, when that is a grid the map can hold.
fn side(min: f32, max: f32) -> Option<usize> {
    let count = node(max, min)?.saturating_add(1);
    (2..=POOL_MAX_SIDE).contains(&count).then_some(count)
}

/// The node `v` sits on along an axis that starts at `min`; `None` off the
/// grid.
fn node(v: f32, min: f32) -> Option<usize> {
    let f = (v - min) / POOL_TEXEL;
    let n = f.round();
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss,
        reason = "checked: finite, not negative, at most POOL_MAX_SIDE"
    )]
    (n.is_finite()
        && n >= 0.0
        && n <= POOL_MAX_SIDE as f32
        && ((f - n) * POOL_TEXEL).abs() <= POOL_SNAP)
        .then_some(n as usize)
}

/// The mean of each node's surroundings in a row-major grid of `columns`:
/// of the nodes within [`POOL_RADIUS`] along the row, then of those means
/// within [`POOL_RADIUS`] along the column (a square window, cut at the
/// grid's edge).
fn window_mean(src: &[f32], columns: usize) -> Vec<f32> {
    let columns = columns.max(1);
    let along = |line: &[f32]| -> Vec<f32> {
        (0..line.len())
            .map(|i| {
                let lo = i.saturating_sub(POOL_RADIUS);
                let hi = i
                    .saturating_add(POOL_RADIUS)
                    .saturating_add(1)
                    .min(line.len());
                let window = line.get(lo..hi).unwrap_or_default();
                #[allow(clippy::cast_precision_loss, reason = "at most 9 nodes")]
                let count = window.len().max(1) as f32;
                window.iter().sum::<f32>() / count
            })
            .collect()
    };
    let wide: Vec<f32> = src.chunks_exact(columns).flat_map(along).collect();
    let mut out = vec![0.0; wide.len()];
    for x in 0..columns {
        let column: Vec<f32> = wide.iter().skip(x).step_by(columns).copied().collect();
        for (y, v) in along(&column).into_iter().enumerate() {
            if let Some(slot) = out.get_mut(y.saturating_mul(columns).saturating_add(x)) {
                *slot = v;
            }
        }
    }
    out
}

/// What `terrain.frag` binds for the pooling map: the map, its sampler and
/// its block: the placement, then the sea over this ground.
#[derive(Debug, Clone)]
pub(crate) struct PoolBindings {
    map: Arc<ImageView>,
    sampler: Arc<Sampler>,
    placement: [f32; 4],
    block: Subbuffer<[[f32; 4]; 2]>,
}

impl PoolBindings {
    /// Uploads `pool`.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for an upload, sampler or buffer failure.
    pub(crate) fn upload(device: &RenderDevice, pool: &PoolMap) -> Result<Self, RenderError> {
        let texels: Vec<u8> = pool
            .texels
            .iter()
            .flat_map(|&low| [low, 0, 0, 255])
            .collect();
        let map = crate::terrain::shiny::upload_2d(
            device,
            u32::try_from(pool.columns).unwrap_or(0),
            u32::try_from(pool.rows).unwrap_or(0),
            &texels,
        )?;
        let sampler = Sampler::new(
            Arc::clone(device.device()),
            SamplerCreateInfo {
                mag_filter: Filter::Linear,
                min_filter: Filter::Linear,
                mipmap_mode: SamplerMipmapMode::Nearest,
                address_mode: [SamplerAddressMode::ClampToEdge; 3],
                ..Default::default()
            },
        )
        .map_err(RenderError::vulkan("create the terrain pool sampler"))?;
        let placement = pool.placement();
        let block = crate::host_buffer::written_one(
            device.memory_allocator(),
            BufferUsage::UNIFORM_BUFFER,
            [placement, [0.0; 4]],
            "allocate the terrain pool block",
        )?;
        Ok(Self {
            map,
            sampler,
            placement,
            block,
        })
    }

    /// The sea over this ground for the next frames: `terrain.frag`'s
    /// `terrain_pool.sea`.
    pub(crate) fn set_sea(&self, device: &RenderDevice, sea: [f32; 4]) -> Result<(), RenderError> {
        let block = [self.placement, sea];
        device
            .frame_gate()
            .write_value(&self.block, block, "write the sea over the terrain")
    }

    /// The map's and the block's writes, when `layout` declares them.
    pub(crate) fn writes(&self, layout: &DescriptorSetLayout) -> Vec<WriteDescriptorSet> {
        if ![POOL_MAP_BINDING, POOL_BLOCK_BINDING]
            .iter()
            .all(|at| layout.bindings().contains_key(at))
        {
            return Vec::new();
        }
        vec![
            WriteDescriptorSet::image_view_sampler(
                POOL_MAP_BINDING,
                Arc::clone(&self.map),
                Arc::clone(&self.sampler),
            ),
            WriteDescriptorSet::buffer(POOL_BLOCK_BINDING, self.block.clone()),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shadow::surface::{PUDDLE_FILL_START, puddle_fill, puddle_mask};

    /// A full soak: the puddles' whole outline.
    const FULL: f32 = 1.0;

    /// **A puddle fills and drains with the soak**: none at or under
    /// [`PUDDLE_FILL_START`]; then only the deepest hollow measure pools, and
    /// the covered share of the measure's range grows with every step of the
    /// soak to today's outline at a full one. Drying retraces it (the soak is
    /// the only state). Fails on the edge fixed (the old fade: shallow hollows
    /// pool as early as deep ones), the order reversed, or the fade-in dropped
    /// (a pop at the start).
    #[test]
    #[allow(clippy::float_cmp, reason = "zero coverage is exact")]
    fn a_puddle_starts_in_the_deepest_spot_and_spreads_with_the_soak() {
        #[allow(clippy::cast_precision_loss, reason = "a small sample count")]
        let covered = |wet: f32| -> f32 {
            (0..=200)
                .map(|i| puddle_fill(i as f32 / 200.0, wet))
                .sum::<f32>()
                / 201.0
        };
        assert_eq!(covered(PUDDLE_FILL_START), 0.0, "dry at the start");
        assert!(covered(PUDDLE_FILL_START + 0.002) < 0.01, "no pop");
        let early = PUDDLE_FILL_START + 0.15 * (1.0 - PUDDLE_FILL_START);
        assert!(
            puddle_fill(1.0, early) > 0.5,
            "the deepest spot pools early"
        );
        assert_eq!(puddle_fill(0.62, early), 0.0, "a shallower one waits");
        assert!(puddle_fill(0.72, FULL) > 0.99, "and pools at a full soak");
        let mut last = 0.0;
        for step in 1..=20 {
            #[allow(clippy::cast_precision_loss, reason = "a small step count")]
            let wet = PUDDLE_FILL_START + (1.0 - PUDDLE_FILL_START) * step as f32 / 20.0;
            let now = covered(wet);
            assert!(now > last, "soak {wet}: {now} after {last}");
            last = now;
        }
    }

    /// Puddles gather in low or flat terrain: **the terrain moves the puddles, and level
    /// ground keeps the random mask**. Fixture: a 96 x 64 node grid, its west
    /// third level, its middle third a steady 30 degree slope, its east third
    /// level again with one bowl 120 units deep and a mound as high.
    ///
    /// - the slope: no puddle at any noise (its normal);
    /// - the bowl's floor: a puddle at the mean noise, where the old mask had
    ///   none; the mound's top: none at a noise where the old mask pooled;
    /// - the level west: for every noise the mask is the old one,
    ///   `smoothstep(0.6, 0.72, noise)`.
    #[test]
    #[allow(clippy::float_cmp, reason = "the fallback is the old mask, exactly")]
    fn puddles_gather_in_hollows_shun_slopes_and_fall_at_random_on_level_ground() {
        let old_mask = |noise: f32| {
            let t = ((noise - 0.6) / (0.72 - 0.6)).clamp(0.0, 1.0);
            t * t * (3.0 - 2.0 * t)
        };
        let (columns, rows) = (96_usize, 64_usize);
        let slope = 30.0_f32.to_radians().tan() * POOL_TEXEL;
        let bump = |x: f32, y: f32, cx: f32, cy: f32| {
            let d2 = (x - cx).powi(2) + (y - cy).powi(2);
            120.0 * (1.0 - d2 / 16.0).max(0.0)
        };
        let mut heights = Vec::new();
        for y in 0..rows {
            for x in 0..columns {
                #[allow(clippy::cast_precision_loss, reason = "small grid indices")]
                let (x, y) = (x as f32, y as f32);
                // The game's heights: larger is lower.
                let ramp = (x - 32.0).clamp(0.0, 32.0) * slope;
                heights.push(ramp + bump(x, y, 76.0, 20.0) - bump(x, y, 76.0, 44.0));
            }
        }
        let pool = PoolMap::bake(&heights, columns, rows, [1000.0, -2000.0]);
        let at = |x: f32, y: f32| pool.sample([1000.0 + x * POOL_TEXEL, -2000.0 + y * POOL_TEXEL]);
        let level_up = 1.0;
        let slope_up = 30.0_f32.to_radians().cos();

        for noise in [0.0, 0.5, 0.8, 1.0] {
            assert_eq!(
                puddle_mask(noise, slope_up, at(48.0, 32.0), FULL),
                0.0,
                "the slope, noise {noise}"
            );
        }
        let (bowl, mound) = (at(76.0, 20.0), at(76.0, 44.0));
        assert!(bowl > 0.9 && mound < -0.9, "bowl {bowl}, mound {mound}");
        assert_eq!(old_mask(0.5), 0.0);
        assert_eq!(
            puddle_mask(0.5, level_up, bowl, FULL),
            1.0,
            "the bowl pools"
        );
        assert_eq!(old_mask(0.9), 1.0);
        assert_eq!(
            puddle_mask(0.9, level_up, mound, FULL),
            0.0,
            "the mound is dry"
        );
        let west = at(12.0, 32.0);
        assert_eq!(west, 0.0, "level ground");
        for noise in [0.0, 0.55, 0.63, 0.66, 0.7, 0.9, 1.0] {
            assert_eq!(
                puddle_mask(noise, level_up, west, FULL),
                old_mask(noise),
                "level ground, noise {noise}"
            );
        }
        assert_eq!(PoolMap::flat().sample([5.0, 7.0]), 0.0);
        assert_eq!(PoolMap::flat().placement(), [0.0; 4]);

        let glsl = include_str!("../../shaders/surface.glsl");
        for line in [
            "const float PUDDLE_SLOPE_MIN = 0.94;",
            "const float PUDDLE_SLOPE_MAX = 0.99;",
            "const float PUDDLE_HOLLOW_MIN = 0.6;",
            "const float PUDDLE_HOLLOW_MAX = 0.72;",
            "const float PUDDLE_LOW_GAIN = 0.4;",
            "clamp(game_noise(world.xy, 260.0) + PUDDLE_LOW_GAIN * game_low, 0.0, 1.0)",
            "smoothstep(PUDDLE_SLOPE_MIN, PUDDLE_SLOPE_MAX, up)",
            "const float PUDDLE_FILL_START = 0.25;",
            "float fill = clamp((w - PUDDLE_FILL_START) / (1.0 - PUDDLE_FILL_START), 0.0, 1.0);",
            "const float PUDDLE_FILL_EDGE = 0.95;",
            "const float PUDDLE_FILL_RIM = 0.03;",
            "float band = mix(PUDDLE_FILL_RIM, PUDDLE_HOLLOW_MAX - PUDDLE_HOLLOW_MIN, fill);",
            "float edge = mix(PUDDLE_FILL_EDGE, PUDDLE_HOLLOW_MIN, fill);",
            "return smoothstep(edge, edge + band, hollow) * smoothstep(0.0, 0.05, fill);",
            "float pool = game_puddle_fill(hollow, w) * flat_ground * gloss;",
        ] {
            assert!(glsl.contains(line), "surface.glsl: {line}");
        }
        assert!(include_str!("../../shaders/terrain.frag").contains("* 255.0 - 128.0) / 127.0;"));
    }
}
