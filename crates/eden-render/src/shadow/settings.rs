//! The shadow settings: the mode, the map size, the cascade range and the
//! agent cut, with the `EDEN_SHADOW*` switches that set them.

/// The environment variable that selects the mode: `dynamic`, `baked` or `off`.
pub const SHADOWS_ENV: &str = "EDEN_SHADOWS";

/// Which occlusion the world takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ShadowMode {
    /// The sun shadow map (OURS). Baked occlusion is dropped.
    #[default]
    Dynamic,
    /// The client's baked occlusion: the terrain plate, and props' slot-3
    /// lightmap once the materials load extra layers. No shadow map.
    Baked,
    /// Neither.
    Off,
}

/// `EDEN_SHADOWS` held something other than the three modes.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("`{0}` is not a shadow mode; use dynamic, baked or off")]
pub struct ShadowModeError(pub String);

impl ShadowMode {
    /// Parses `dynamic`, `baked` or `off`, ignoring case and surrounding space.
    ///
    /// # Errors
    ///
    /// [`ShadowModeError`] for anything else.
    pub fn parse(text: &str) -> Result<Self, ShadowModeError> {
        match text.trim().to_ascii_lowercase().as_str() {
            "dynamic" => Ok(Self::Dynamic),
            "baked" => Ok(Self::Baked),
            "off" => Ok(Self::Off),
            _ => Err(ShadowModeError(text.to_owned())),
        }
    }

    /// [`SHADOWS_ENV`], or [`ShadowMode::Dynamic`] when unset. An unreadable
    /// value warns and falls back to the default rather than failing a frame.
    #[must_use]
    pub fn from_env() -> Self {
        match crate::switches::var(SHADOWS_ENV) {
            Some(text) => Self::parse(&text).unwrap_or_else(|error| {
                tracing::warn!(%error, "falling back to dynamic shadows");
                Self::Dynamic
            }),
            None => Self::Dynamic,
        }
    }

    /// The word `shadow_sample.glsl` reads from `origin_mode.w`.
    #[must_use]
    pub const fn code(self) -> f32 {
        match self {
            Self::Off => 0.0,
            Self::Dynamic => 1.0,
            Self::Baked => 2.0,
        }
    }
}

/// The shadow map's tunables. [`ShadowSettings::SHIPPED`] is their shipped
/// defaults.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShadowSettings {
    /// Texels per side. 4096 gives ~2.6 world units a texel at 6000 coverage.
    pub size: u32,
    /// How far down the view the box reaches, world units.
    pub distance: f32,
    /// OURS: the cascades after the first drawn at half
    /// the side (each into the corner of its layer;
    /// [`ShadowSettings::cascade_size`]).
    pub far_half: bool,
    /// OURS: how far the LAST cascade reaches, world
    /// units; the inner splits stay where [`ShadowSettings::distance`] puts
    /// them. Below `distance` it is `distance` (the shipped picture).
    pub last_distance: f32,
    /// Depth range extension toward the sun, for casters outside the view.
    pub pull: f32,
    /// Receiver bias, NDC depth.
    pub ndc_bias: f32,
    /// Caster rasterizer `depthBiasConstantFactor`.
    pub depth_bias: f32,
    /// Caster rasterizer `depthBiasSlopeFactor`.
    pub slope_bias: f32,
    /// PCF taps: 9 (3x3) or 1.
    pub taps: u32,
    /// Edge fade slope, in 1/uv: 24 fades over the outer ~4 %.
    pub fade: f32,
    /// 1 removes the sun term fully in shadow; 0 disables the darkening.
    pub strength: f32,
    /// Cascades, `1..=4`; 1 is the single map. Each is `size²`, one
    /// layer of the map.
    pub cascades: u32,
    /// PSSM split blend: 1 logarithmic, 0 uniform.
    pub cascade_lambda: f32,
    /// The blend band before each split, a fraction of its depth.
    pub cascade_blend: f32,
    /// Casters nearer the sun than the box's near plane are clamped onto it
    /// (depth clamp) instead of clipped, and the cull keeps the box extruded
    /// toward the sun (see
    /// [`ShadowFrame::overlaps`](super::uniform::ShadowFrame::overlaps)).
    /// `false` clips them (depth clip on). Honoured only on a
    /// device with `depthClamp`.
    pub pancake: bool,
}

impl ShadowSettings {
    /// Eden's shipped defaults.
    pub const SHIPPED: Self = Self {
        size: 4096,
        distance: 6000.0,
        far_half: false,
        last_distance: 6000.0,
        pull: 4000.0,
        ndc_bias: 0.0009,
        depth_bias: 300.0,
        slope_bias: 3.0,
        taps: 9,
        fade: 24.0,
        strength: 1.0,
        // Default ON.
        cascades: 4,
        cascade_lambda: 0.85,
        cascade_blend: 0.1,
        pancake: false,
    };

    /// [`ShadowSettings::SHIPPED`] with [`ShadowSettings::pancake`] on and
    /// [`ShadowSettings::size`] from [`SIZE_SWITCH`] (the Options row).
    #[must_use]
    pub fn from_env() -> Self {
        Self {
            pancake: true,
            size: Self::size_from_text(crate::switches::var(SIZE_SWITCH).as_deref()),
            far_half: crate::switches::var(FAR_HALF_SWITCH).is_some_and(|text| text.trim() == "1"),
            ..Self::SHIPPED
        }
    }

    /// Cascade `c`'s side in texels: [`Self::size`], or
    /// half of it for `c > 0` under [`Self::far_half`].
    #[must_use]
    pub fn cascade_size(&self, c: usize) -> u32 {
        if self.far_half && c > 0 {
            (self.size >> 1).max(1)
        } else {
            self.size
        }
    }

    /// [`SIZE_SWITCH`]'s value as a side: one of [`SIZES`], else
    /// [`ShadowSettings::SHIPPED`]'s 4096.
    #[must_use]
    pub fn size_from_text(text: Option<&str>) -> u32 {
        text.and_then(|t| t.trim().parse::<u32>().ok())
            .filter(|size| SIZES.contains(size))
            .unwrap_or(Self::SHIPPED.size)
    }
}

/// The Options row "Shadow map size" (`EdenShadowSize`): each
/// cascade's side, `4096` (default), `3072` (the middle ground) or
/// `2048` (about 1-2 ms of GPU less, softer thin-caster edges). The map view
/// rebuilds the map when it moves.
pub const SIZE_SWITCH: &str = "EDEN_SHADOW_SIZE";

/// The Options row "Far shadow cascades: half
/// resolution" (`EdenShadowFarHalf`): `1` draws the cascades after the first
/// at half the side ([`ShadowSettings::far_half`]); anything else, unset
/// included, full. The map view rebuilds the map when it moves.
pub const FAR_HALF_SWITCH: &str = "EDEN_SHADOW_FAR_HALF";

/// The sides [`SIZE_SWITCH`] takes, the default first.
pub const SIZES: [u32; 3] = [4096, 3072, 2048];

impl Default for ShadowSettings {
    fn default() -> Self {
        Self::SHIPPED
    }
}

/// OURS (on by default): a living agent (player, NPC, pet, and the items
/// linked to it) whose bound lies farther than [`agent_cut`] from the camera
/// casts into no cascade, and a cascade that starts beyond the distance takes
/// no agents. A hard cut (a fade would need the hashed caster).
/// `EDEN_SHADOW_AGENT_CUT=0` (the Options row "Cut far agents' shadows")
/// turns it off.
pub const AGENT_CUT_SWITCH: &str = "EDEN_SHADOW_AGENT_CUT";

/// The cut's distance in world units.
pub const AGENT_DIST: f32 = 2500.0;

/// The distance this frame, `None` when the cut is off.
#[must_use]
pub fn agent_cut() -> Option<f32> {
    crate::switches::on(AGENT_CUT_SWITCH).then_some(AGENT_DIST)
}
