//! The map's wind force, the one global every cloth reads
//! (a model's cloth animation divides it by the piece's scale) and every cloud
//! advances with: the environment update builds it once a frame and hands it to
//! the models.
//!
//! ```text
//! if wind.blend > 0 || wind changed:
//!     t += dt // one clock, never reset
//!     a = sin(t * 2.223); b = sin(t * 3.223 + 0.1243123); k = invsqrt(a² + b²)
//!     d = (cos el · cos az, cos el · sin az, sin el) // the authored direction
//!     v = d + ((a k, b k, 0) - d) · blend
//!     force = normalise(v) · wind.force
//! ```
//!
//! Eden's choice: the map-wide record (the defaults environment's wind
//! selector, as `map_content::water::global_water` takes it); the client blends the
//! zone environments it stands in first.

use eden_assets::map::sky::{EnvironmentChunk, WindRecord};

/// `sin(t * 2.223)`: the wobble's x frequency.
const WOBBLE_X: f32 = 2.223;
/// `sin(t * 3.223 + 0.1243123)`: its y frequency and phase.
const WOBBLE_Y: f32 = 3.223;
/// See [`WOBBLE_Y`].
const WOBBLE_Y_PHASE: f32 = 0.124_312_3;

/// The map's wind, advanced per frame.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct MapWind {
    record: Option<WindRecord>,
    /// The environment update's wind clock, seconds.
    time: f32,
    /// The force last set; `None` before the first.
    force: Option<[f32; 3]>,
}

impl MapWind {
    /// The wind `record` drives (`None`: no wind).
    #[must_use]
    pub const fn new(record: Option<WindRecord>) -> Self {
        Self {
            record,
            time: 0.0,
            force: None,
        }
    }

    /// The map-wide wind of `env`.
    #[must_use]
    pub fn of_environment(env: &EnvironmentChunk) -> Self {
        Self::new(
            env.winds
                .get(usize::from(env.defaults.selectors.wind))
                .copied(),
        )
    }

    /// The map-wide wind of map file `file_id`; none when its environment
    /// will not read.
    pub fn load(source: &dyn eden_store::AssetSource, file_id: u32) -> Self {
        let Ok(bytes) = crate::geometry::fetch(source, file_id) else {
            return Self::default();
        };
        let Ok(container) = eden_assets::map::MapChunks::parse(&bytes) else {
            return Self::default();
        };
        container
            .by_tag(eden_assets::map::ChunkTag::Environment)
            .filter(|chunk| !chunk.id.is_path_table())
            .last()
            .and_then(|chunk| EnvironmentChunk::parse(chunk.bytes).ok())
            .map_or_else(Self::default, |env| Self::of_environment(&env))
    }

    /// The force this frame, `dt` seconds on.
    #[allow(
        clippy::many_single_char_names,
        reason = "the client's wobble formula: a, b, k, d, t, v, n"
    )]
    pub fn advance(&mut self, dt: f32) -> [f32; 3] {
        let Some(wind) = self.record else {
            return [0.0; 3];
        };
        if wind.blend > 0.0 || self.force.is_none() {
            self.time += dt;
            let a = (self.time * WOBBLE_X).sin();
            let b = (self.time * WOBBLE_Y + WOBBLE_Y_PHASE).sin();
            let k = inv_sqrt(a * a + b * b);
            let (el_sin, el_cos) = wind.elevation.sin_cos();
            let d = [
                el_cos * wind.azimuth.cos(),
                el_cos * wind.azimuth.sin(),
                el_sin,
            ];
            let t = wind.blend;
            let v = [
                d[0] + (a * k - d[0]) * t,
                d[1] + (b * k - d[1]) * t,
                d[2] - d[2] * t,
            ];
            let n = inv_sqrt(v[0] * v[0] + v[1] * v[1] + v[2] * v[2]);
            self.force = Some(v.map(|c| c * n * wind.force));
        }
        self.force.unwrap_or([0.0; 3])
    }

    /// Whether the map authors a wind.
    #[must_use]
    pub const fn blows(&self) -> bool {
        self.record.is_some()
    }

    /// The authored azimuth, radians (the record's, before the wobble);
    /// `None` with no wind. The shared wind's calm heading
    /// (`weather::wind`).
    #[must_use]
    pub fn azimuth(&self) -> Option<f32> {
        self.record.map(|w| w.azimuth)
    }

    /// The authored force, `0..=996.09` (the magnitude [`Self::advance`]
    /// gives every frame); 0 with no wind. The shared wind's calm strength
    /// (`weather::wind`).
    #[must_use]
    pub fn force_magnitude(&self) -> f32 {
        self.record.map_or(0.0, |w| w.force)
    }

    /// The force last set.
    #[must_use]
    pub fn force(&self) -> [f32; 3] {
        self.force.unwrap_or([0.0; 3])
    }

    /// The unit wind direction last set (`normalise(v)`, before the
    /// force), what the cloud's update scrolls the sheet along
    /// ([`crate::map_content::sky::SkyScroll`]); zero with no wind or a zero force.
    /// Assumed: the client's wind direction is this unit vector; its force-free
    /// form is not known.
    #[must_use]
    pub fn direction(&self) -> [f32; 3] {
        let [x, y, z] = self.force();
        let length = (x * x + y * y + z * z).sqrt();
        if length > 0.0 && length.is_finite() {
            [x / length, y / length, z / length]
        } else {
            [0.0; 3]
        }
    }
}

/// The inverse square root; `0` for a zero or non-finite length.
fn inv_sqrt(x: f32) -> f32 {
    let r = 1.0 / x.sqrt();
    if r.is_finite() { r } else { 0.0 }
}
