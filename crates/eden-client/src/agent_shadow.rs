//! The client's own character shadows under its Shadow quality (the Options
//! shadow-quality combo): what Eden draws under an agent when its dynamic sun
//! shadow is off (`EDEN_SHADOWS=baked|off`).
//!
//! **The mechanism**: every living agent near the camera owns one
//! shadow, drawn as a map overlay on the ground under it
//! (the selection ring's machinery, `eden_render::select_ring`) with the blend
//! `ZERO / INVSRCCOLOR` (the ground darkens by the overlay's colour). It is
//! either a **blob** (`.dat` 9087, a soft round gradient) or an **accurate**
//! shadow: the agent's posed models rendered from a sun of fixed azimuth into a
//! pooled texture and laid on the ground as a rectangle stretched away from the
//! sun.
//!
//! | Here | the client |
//! |---|---|
//! | [`ShadowQuality::pool`] | Off and Low no textures; Medium, High and Ultra one group |
//! | [`ShadowQuality::max_distance`], [`distance_fade`] | The reach and the distance fade |
//! | [`shadow_colour`] | The map's first environment light gives the overlay colour |
//! | [`blob_radius`] | The blob's size |
//! | [`accurate_eligible`] | Which agents may have an accurate shadow |
//! | [`SunSlant`] | The map's sun elevation, clamped |
//! | [`ShadowSize`] | The accurate shadow's size |
//! | [`AgentShadows::frame`] | The texture pool: transitions, reassignment, the nearest-first sort |
//!
//! **Off and Low draw the same thing**: at Off every agent still has its blob.
//!
//! Only an agent that drew models this frame has a shadow, and status bit `0x1000`
//! skips it. The caller honours both (it shadows drawn livings, without the bit).

use std::collections::BTreeMap;

use crate::map_content::sky::MapTerrainLight;

#[cfg(test)]
mod tests;

/// The blob's texture, (path id `0x247e 0x0100`): a white centre fading to
/// black.
pub const BLOB_TEXTURE_FILE: u32 = 9087;

/// The shadow-quality pref, the Options combo's values.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ShadowQuality {
    /// `0x579` "Off" — blobs, as Low (module docs).
    Off,
    /// `0x57a` "Low": blobs only.
    Low,
    /// `0x57b` "Medium": one accurate shadow (the viewpoint's).
    Medium,
    /// `0x57c` "High": the nine nearest accurate.
    High,
    /// `0x187b2` "Ultra": the 32 nearest, larger textures, farther reach.
    Ultra,
}

/// One texture pool group: how many accurate shadows, and their texture's
/// side.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TexPool {
    /// Textures in the group: the nearest this many agents.
    pub count: usize,
    /// Each texture's width and height, pixels.
    pub side: u32,
}

/// Medium's group `{1, 128, 128}`.
const MEDIUM_POOL: TexPool = TexPool {
    count: 1,
    side: 128,
};
/// High's `{9, 128, 128}`.
const HIGH_POOL: TexPool = TexPool {
    count: 9,
    side: 128,
};
/// Ultra's `{32, 256, 256}`.
const ULTRA_POOL: TexPool = TexPool {
    count: 32,
    side: 256,
};

/// The shadow's reach below Ultra.
const MAX_DISTANCE: f32 = 1500.0;
/// The shadow's reach at Ultra.
const ULTRA_MAX_DISTANCE: f32 = 2500.0;
/// The fade starts past this camera distance.
pub const FADE_START: f32 = 1000.0;

impl ShadowQuality {
    /// The pref's value; `None` past Ultra.
    #[must_use]
    pub const fn from_pref(value: u32) -> Option<Self> {
        match value {
            0 => Some(Self::Off),
            1 => Some(Self::Low),
            2 => Some(Self::Medium),
            3 => Some(Self::High),
            4 => Some(Self::Ultra),
            _ => None,
        }
    }

    /// The accurate shadows' group (the budget); `None` draws blobs alone.
    #[must_use]
    pub const fn pool(self) -> Option<TexPool> {
        match self {
            Self::Off | Self::Low => None,
            Self::Medium => Some(MEDIUM_POOL),
            Self::High => Some(HIGH_POOL),
            Self::Ultra => Some(ULTRA_POOL),
        }
    }

    /// No shadow at or past this camera distance (Ultra 2500, else 1500).
    #[must_use]
    pub const fn max_distance(self) -> f32 {
        match self {
            Self::Ultra => ULTRA_MAX_DISTANCE,
            _ => MAX_DISTANCE,
        }
    }
}

/// The fade's distance term: `1` to [`FADE_START`], then `(max - d) / (max -
/// 1000)` (`1500` at Ultra, `500` below).
#[must_use]
pub fn distance_fade(quality: ShadowQuality, distance: f32) -> f32 {
    if distance <= FADE_START {
        return 1.0;
    }
    let max = quality.max_distance();
    (max - distance) / (max - FADE_START)
}

/// The shadow's strength cap.
const STRENGTH_MAX: f32 = 0.75;
/// Rec. 709 luma weights applied to the sun's B, G, R bytes.
const LUMA_BGR: [f32; 3] = [0.072_169, 0.715_16, 0.212_671];
/// A byte channel's full scale.
const CHANNEL_MAX: f32 = 255.0;

/// The shadow strength `s` from the frame's zone-blended environment light:
/// `ambient_intensity + (1 − sun_intensity · luma(sun) / 255)`, at most 0.75.
#[must_use]
pub fn shadow_strength(light: &MapTerrainLight) -> f32 {
    let luma: f32 = light
        .sun_bgr
        .iter()
        .zip(LUMA_BGR)
        .map(|(&byte, weight)| f32::from(byte) * weight)
        .sum();
    let s = light.ambient_intensity + (1.0 - light.sun_intensity * luma / CHANNEL_MAX);
    s.min(STRENGTH_MAX)
}

/// The overlay colour, R, G, B: `fade · (255 − ambient[c] · s)` per channel
/// (assumed truncated). Under that blend the ground keeps `1 − texel · colour`:
/// a dim ambient darkens more, a faded shadow (colour 0) leaves the ground
/// alone.
#[must_use]
pub fn shadow_colour(light: &MapTerrainLight, fade: f32) -> [u8; 3] {
    let s = shadow_strength(light);
    let channel = |byte: u8| {
        let value = fade * (CHANNEL_MAX - f32::from(byte) * s);
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "clamped to 0..=255 first"
        )]
        let out = value.clamp(0.0, CHANNEL_MAX) as u8;
        out
    };
    let [b, g, r] = light.ambient_bgr;
    [channel(r), channel(g), channel(b)]
}

/// The blob's share of the cylinder radius.
const BLOB_SCALE: f32 = 0.75;
/// The radius cap of the blob and the accurate shadow.
const MAX_RADIUS: f32 = 150.0;
/// The accurate shadow's height cap.
const MAX_HEIGHT: f32 = 200.0;

/// The blob's radius: the model's bound-1 cylinder radius × the
/// model's scale × 0.75, at most 150.
#[must_use]
pub fn blob_radius(cylinder_radius: f32, scale: f32) -> f32 {
    (scale * cylinder_radius * BLOB_SCALE).min(MAX_RADIUS)
}

/// A model whose cylinder 0 is 150 wide or 200 tall (scaled) never takes an
/// accurate texture; it stays a blob.
#[must_use]
pub fn accurate_eligible(radius: f32, height: f32, scale: f32) -> bool {
    radius * scale < MAX_RADIUS && scale * height < MAX_HEIGHT
}

/// The clamp on the map's sun elevation, radians.
const ELEVATION_MIN: f32 = 0.698_131_74;
/// The clamp's top: 85°.
const ELEVATION_MAX: f32 = 1.483_529_8;

/// The accurate shadows' sun: the map's single elevation (from the global light) clamped
/// to 40°–85°, its sine, cosine and cotangent. Its azimuth is fixed: the light travels
/// along world `+X` (the camera in the accurate render stands at `−X`), whatever the
/// map's sun.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SunSlant {
    /// `sin e`.
    pub sin: f32,
    /// `cos e`.
    pub cos: f32,
    /// `cos e / sin e`: a height's reach along `+X`.
    pub cot: f32,
}

impl SunSlant {
    /// From the map's sun direction of travel `(cos a, 0, sin a)`
    /// (`eden_assets::map::sky::GlobalRecord::sun_direction`).
    #[must_use]
    pub fn from_direction(direction: [f32; 3]) -> Self {
        let [x, _, z] = direction;
        let elevation = z.atan2(x).clamp(ELEVATION_MIN, ELEVATION_MAX);
        let (sin, cos) = elevation.sin_cos();
        Self {
            sin,
            cos,
            cot: cos / sin,
        }
    }
}

/// The margin on a grown extent.
const SIZE_MARGIN: f32 = 10.0;
/// Frames of smaller extents before the shadow shrinks to their maximum.
const SHRINK_FRAMES: u32 = 500;

/// The accurate shadow's radius and height, grown at once (plus 10) and shrunk
/// only after 500 frames of smaller ones.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ShadowSize {
    radius: f32,
    height: f32,
    seen_radius: f32,
    seen_height: f32,
    frames: u32,
}

impl ShadowSize {
    /// One frame's measured `(radius, height)`, each capped (150, 200);
    /// returns whether the overlay's rectangle changes.
    pub fn update(&mut self, radius: f32, height: f32) -> bool {
        let radius = radius.min(MAX_RADIUS);
        let height = height.min(MAX_HEIGHT);
        let grew = self.radius < radius;
        if grew {
            self.radius = radius + SIZE_MARGIN;
        }
        if height <= self.height {
            if grew {
                self.restart();
                return true;
            }
            self.seen_radius = self.seen_radius.max(radius);
            self.seen_height = self.seen_height.max(height);
            self.frames = self.frames.saturating_add(1);
            if self.frames < SHRINK_FRAMES {
                return false;
            }
            self.radius = self.seen_radius;
            self.height = self.seen_height;
        } else {
            self.height = height + SIZE_MARGIN;
        }
        self.restart();
        true
    }

    fn restart(&mut self) {
        self.seen_radius = 0.0;
        self.seen_height = 0.0;
        self.frames = 0;
    }

    /// The radius and height the rectangle is built from.
    #[must_use]
    pub const fn extent(&self) -> (f32, f32) {
        (self.radius, self.height)
    }

    /// The next update grows from nothing.
    fn reset(&mut self) {
        *self = Self::default();
    }
}

/// The accurate overlay's rectangle about the agent, `[x0, y0, x1, y1]`:
/// `{−R, −R, R + H·cot, R}`.
#[must_use]
pub fn accurate_rect(radius: f32, height: f32, slant: SunSlant) -> [f32; 4] {
    [-radius, -radius, height * slant.cot + radius, radius]
}

/// One agent the caller would shadow this frame: a living within reach whose
/// model's geometry class lacks `0x20` and whose status lacks `0x1000`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShadowAgent {
    /// The agent id.
    pub id: u32,
    /// Its drawn feet.
    pub position: [f32; 3],
    /// Its path plane.
    pub plane: u32,
    /// The camera's distance from its feet.
    pub camera_distance: f32,
    /// [`blob_radius`].
    pub blob_radius: f32,
    /// [`accurate_eligible`].
    pub eligible: bool,
    /// This frame's posed `(radius about the feet, height above them)`.
    pub extent: (f32, f32),
    /// It is the viewpoint agent.
    pub viewpoint: bool,
}

/// What one shadow draws.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ShadowShape {
    /// The 9087 circle of this radius about the feet.
    Blob {
        /// World units.
        radius: f32,
    },
    /// The silhouette in pool texture `slot`, over `rect` about the feet.
    Accurate {
        /// [`accurate_rect`].
        rect: [f32; 4],
        /// The texture: `0..count` of the quality's [`TexPool`].
        slot: usize,
        /// The extent the rectangle was built from, `(R, H)`.
        extent: (f32, f32),
    },
}

/// One shadow to draw this frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShadowDraw {
    /// The agent.
    pub agent: u32,
    /// Its feet.
    pub position: [f32; 3],
    /// Its path plane.
    pub plane: u32,
    /// [`shadow_colour`] at this frame's fade.
    pub colour: [u8; 3],
    /// Blob or accurate.
    pub shape: ShadowShape,
}

/// The rate after a reassignment: a fade out over 0.25 s.
const FADE_OUT_RATE: f32 = 4.0;
/// The rate after the swap: the fade back in.
const FADE_IN_RATE: f32 = -4.0;
/// The proximity sort's floor on a squared distance.
const SORT_EPSILON: f32 = 0.0001;

/// One shadow's state.
#[derive(Clone, Copy, Debug, PartialEq)]
struct ShadowState {
    /// The pool texture held, `None` a blob.
    slot: Option<usize>,
    /// Where it moves after its fade out (`true` the group, `false` a blob);
    /// `None` with no transition.
    pending: Option<bool>,
    /// The opacity.
    opacity: f32,
    /// The opacity's rate.
    rate: f32,
    /// The viewpoint agent's shadow.
    viewpoint: bool,
    /// Not too big for a texture (it is then in the pool's list).
    eligible: bool,
    /// The feet, for the sort.
    position: [f32; 3],
    size: ShadowSize,
}

/// Every agent's shadow and the texture pool.
#[derive(Clone, Debug, Default)]
pub struct AgentShadows {
    quality: Option<ShadowQuality>,
    shadows: BTreeMap<u32, ShadowState>,
    /// The pool's free textures.
    free: Vec<usize>,
}

impl AgentShadows {
    /// One frame (the agents' advance then render): `agents` are this frame's
    /// shadowed agents; any other agent's shadow is closed. Returns what to
    /// draw, the agents in order.
    pub fn frame(
        &mut self,
        quality: ShadowQuality,
        dt: f32,
        agents: &[ShadowAgent],
        (light, slant): (&MapTerrainLight, SunSlant),
    ) -> Vec<ShadowDraw> {
        if self.quality != Some(quality) {
            self.set_budget(quality);
        }
        // An agent skipped for distance loses its shadow.
        let kept: eden_core::ids::IdSet = agents
            .iter()
            .filter(|a| a.camera_distance < quality.max_distance())
            .map(|a| a.id)
            .collect();
        self.shadows.retain(|id, _| kept.contains(id));
        let released: Vec<usize> = self.held_slots_missing();
        self.free.extend(released);
        // A finished fade out swaps.
        self.update_transitions();
        // Reassign around the viewpoint.
        let viewpoint = agents
            .iter()
            .find(|a| a.viewpoint)
            .map_or([0.0; 3], |a| a.position);
        for agent in agents {
            if let Some(state) = self.shadows.get_mut(&agent.id) {
                state.position = agent.position;
            }
        }
        self.reassign(viewpoint, false);
        let mut draws = Vec::new();
        for agent in agents {
            if agent.camera_distance >= quality.max_distance() {
                continue;
            }
            if !self.shadows.contains_key(&agent.id) {
                self.create(agent);
                if agent.viewpoint {
                    self.reassign(agent.position, true);
                }
            }
            let Some(state) = self.shadows.get_mut(&agent.id) else {
                continue;
            };
            state.position = agent.position;
            let fade = state.update_opacity(quality, dt, agent.camera_distance);
            if fade == 0.0 {
                continue;
            }
            let shape = match state.slot {
                None => ShadowShape::Blob {
                    radius: agent.blob_radius,
                },
                Some(slot) => {
                    let (r, h) = agent.extent;
                    state.size.update(r, h);
                    let extent = state.size.extent();
                    ShadowShape::Accurate {
                        rect: accurate_rect(extent.0, extent.1, slant),
                        slot,
                        extent,
                    }
                }
            };
            draws.push(ShadowDraw {
                agent: agent.id,
                position: agent.position,
                plane: agent.plane,
                colour: shadow_colour(light, fade),
                shape,
            });
        }
        draws
    }

    /// A new budget: every texture released, the pool rebuilt; the next
    /// reassignment hands them out again.
    fn set_budget(&mut self, quality: ShadowQuality) {
        self.quality = Some(quality);
        for state in self.shadows.values_mut() {
            state.slot = None;
            state.pending = None;
            state.size.reset();
        }
        self.free = quality
            .pool()
            .map_or_else(Vec::new, |pool| (0..pool.count).rev().collect());
    }

    /// Slots no live shadow holds any more but the free list lacks: a closed
    /// shadow's.
    fn held_slots_missing(&self) -> Vec<usize> {
        let Some(pool) = self.quality.and_then(ShadowQuality::pool) else {
            return Vec::new();
        };
        (0..pool.count)
            .filter(|slot| !self.free.contains(slot))
            .filter(|&slot| !self.shadows.values().any(|s| s.slot == Some(slot)))
            .collect()
    }

    /// A new shadow: a free texture at once when the agent may have one
    /// (assumed: while one is left), else a blob.
    fn create(&mut self, agent: &ShadowAgent) {
        let slot = if agent.eligible {
            self.free.pop()
        } else {
            None
        };
        self.shadows.insert(
            agent.id,
            ShadowState {
                slot,
                pending: None,
                opacity: 1.0,
                rate: 0.0,
                viewpoint: agent.viewpoint,
                eligible: agent.eligible,
                position: agent.position,
                size: ShadowSize::default(),
            },
        );
    }

    /// The pool's shadows nearest `from` first (squared 3D distance + 0.0001,
    /// the viewpoint's `0`).
    fn sorted(&self, from: [f32; 3]) -> Vec<u32> {
        let mut keyed: Vec<(f32, u32)> = self
            .shadows
            .iter()
            .filter(|(_, s)| s.eligible)
            .map(|(&id, s)| {
                let key = if s.viewpoint {
                    0.0
                } else {
                    let [x, y, z] = s.position;
                    let [fx, fy, fz] = from;
                    (fz - z).powi(2) + (fx - x).powi(2) + (fy - y).powi(2) + SORT_EPSILON
                };
                (key, id)
            })
            .collect();
        keyed.sort_by(|a, b| a.0.total_cmp(&b.0));
        keyed.into_iter().map(|(_, id)| id).collect()
    }

    /// Reassignment, fading or immediate: the nearest `count` hold textures. A
    /// fading one waits while any transition runs.
    fn reassign(&mut self, from: [f32; 3], immediate: bool) {
        let count = self
            .quality
            .and_then(ShadowQuality::pool)
            .map_or(0, |pool| pool.count);
        if immediate {
            // The immediate reassign ends any running transition first.
            for state in self.shadows.values_mut().filter(|s| s.pending.is_some()) {
                state.pending = None;
                state.opacity = 1.0;
                state.rate = 0.0;
            }
        } else if self.shadows.values().any(|s| s.pending.is_some()) {
            return;
        }
        let order = self.sorted(from);
        for (rank, id) in order.into_iter().enumerate() {
            let want = rank < count;
            let Some(state) = self.shadows.get_mut(&id) else {
                continue;
            };
            if state.slot.is_some() == want {
                continue;
            }
            if immediate {
                state.pending = None;
                state.opacity = 1.0;
                state.rate = 0.0;
                if let Some(slot) = state.slot.take() {
                    self.free.push(slot);
                }
                state.size.reset();
            } else {
                state.opacity = 1.0;
                state.rate = FADE_OUT_RATE;
                state.pending = Some(want);
            }
        }
        if immediate {
            for id in self.sorted(from).into_iter().take(count) {
                if let Some(state) = self.shadows.get_mut(&id)
                    && state.slot.is_none()
                {
                    state.slot = self.free.pop();
                    state.size.reset();
                }
            }
        }
    }

    /// The transition update: once the fades out are done, every pending
    /// shadow releases its texture, takes its new group's and fades in.
    fn update_transitions(&mut self) {
        let pending: Vec<u32> = self
            .shadows
            .iter()
            .filter(|(_, s)| s.pending.is_some())
            .map(|(&id, _)| id)
            .collect();
        if pending.is_empty()
            || pending
                .iter()
                .any(|id| self.shadows.get(id).is_some_and(|s| s.rate != 0.0))
        {
            return;
        }
        for id in &pending {
            if let Some(state) = self.shadows.get_mut(id) {
                if let Some(slot) = state.slot.take() {
                    self.free.push(slot);
                }
                state.size.reset();
            }
        }
        for id in &pending {
            if let Some(state) = self.shadows.get_mut(id) {
                if state.pending == Some(true) {
                    state.slot = self.free.pop();
                }
                state.pending = None;
                state.opacity = 0.0;
                state.rate = FADE_IN_RATE;
            }
        }
    }

    /// The textures held now, for a log line.
    #[must_use]
    pub fn held(&self) -> usize {
        self.shadows.values().filter(|s| s.slot.is_some()).count()
    }
}

impl ShadowState {
    /// The fade: the distance term, under the transition's opacity while it
    /// runs.
    fn update_opacity(&mut self, quality: ShadowQuality, dt: f32, distance: f32) -> f32 {
        let mut fade = distance_fade(quality, distance);
        if self.rate != 0.0 {
            let opacity = (self.opacity - dt * self.rate).clamp(0.0, 1.0);
            self.opacity = opacity;
            fade = fade.min(opacity);
            if opacity <= 0.0 || opacity >= 1.0 {
                self.rate = 0.0;
            }
        }
        fade
    }
}
