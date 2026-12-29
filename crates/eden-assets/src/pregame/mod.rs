//! What the pregame scene **is**: the four chapters' models, lights, haze and
//! camera, as constants rather than data authored in the archive.
//!
//! This is the pregame's answer to what [`map::sky`](crate::map::sky) is for a
//! real map. A map authors its environment in an `Environment` chunk; the
//! login screen does not load a map at all. Nothing here renders, animates or
//! resolves an asset: it is the description, and the frame loop belongs to
//! whoever owns the frame loop.
//!
//! **No asset is needed to build or assert any of this.** Every value is a
//! literal; [`Chapter::scene`] is a `const fn` over `const` tables, and the
//! whole test module runs with no archive present.
//!
//! # Which chapter
//!
//! Preference id 43 is written only by the options window, so **a fresh
//! install reads 0 and draws Chapter 1**. Only `0..=3` can be stored, so
//! [`Chapter::from_pref_value`] saturating at 3 is never reached by a stored
//! value.
//!
//! # Lighting: there are THREE zones, and the second pass wins
//!
//! 1. **The global zone.** One directional light per chapter — the scene's key.
//! 2. **The environment zone**. **Chapters 3 and 4 only**, two lights each.
//!    **It lights the character, and only the character** — see
//!    [`LightZone::Environment`].
//! 3. **The character rig**, a separate zone that the environment merely
//!    *triggers* — and that lights the character on Chapters 1 and 2 only
//!    (Chapters 3 and 4 use zone 2). It is **not** duplicated here — Eden
//!    already carries it in `eden-render`'s `light` module. What the
//!    environment contributes is [`SceneDesc::character_rig_base`], the base
//!    the rig's own table is scaled by: `1.0` for Chapters 1 and 2, `0.5` for
//!    Chapters 3 and 4.
//!
//! **A load pass runs first and an activate pass runs after it and
//! overwrites what it set.** For Chapter 1 that is not a formality: the two
//! passes build the direction from the same two angles by different formulas,
//! so they compute **different** vectors. The ordering is therefore modelled rather than collapsed
//! — see [`Pass`], [`SceneLight::direction_for`] and
//! [`SceneLight::unit_direction`]. **Ship the activate pass.** If the scene
//! looks wrong, swapping to [`Pass::Load`] is the first thing to try.
//!
//! ## The Chapter 1 key and the character rig's key are TWO lights
//!
//! They coincide in colour — `(134, 164, 209)` — and in intensity — `0.347`,
//! the same `f32` — which invites reading them as one
//! source used twice. They are not:
//!
//! * different **zones**: the global zone against the rig's
//!   own zone;
//! * different **lifetimes**;
//! * different **directions** — `(0.687898, 0.096668, -0.719340)` here
//!   against `(0.219458, -0.845840, 0.484309)` in the rig;
//! * and only the rig is scaled by [`SceneDesc::character_rig_base`].
//!
//! Assumed: the shared colour and intensity are one artist palette entry
//! reused, not one light. **Model them separately**, which is what this module
//! and `eden-render`'s rig do. The test
//! `the_environment_key_is_not_the_character_rig_key` pins it, so nobody
//! deduplicates them later on the strength of the coincidence.
//!
//! # Draw order
//!
//! The draw list is rebuilt every frame in order and presented after a
//! colour+depth clear. **There is no sort, no sky-first rule and no
//! per-material ordering**: a depth buffer plus this order is the whole
//! algorithm, so [`DrawOrder`] is ordered and that order is load-bearing.
//!
//! **All four per-frame orders are known**, so every chapter carries a
//! [`DrawOrder::Listed`]. Three things Chapter 1 alone does not show, and
//! which the other three make unavoidable:
//!
//! * **There are TWO draw lists**, not one — primary and overlay. The
//!   second is drawn *after* the post-process chain, so it is exempt from it.
//!   Chapter 1 leaves it empty. See [`DrawList`].
//! * **Some appends are conditional** — on a character being shown, on a
//!   render-capability word, and on a detail setting that picks one of two
//!   mutually exclusive models. See [`DrawCondition`]; a consumer that ignores
//!   it draws one of Chapter 4's models twice.
//! * **Chapters 2 to 4 bind the primary list in two ranges**, not one:
//!   everything up to and including the birds, then the chapter's `0xa2` model
//!   — followed by the water in Chapters 2 and 3, which Chapter 4 does not
//!   have. Chapter 1 binds one range. See [`DrawStep::batch_group`].
//!
//! # Camera
//!
//! **Chapter 1 supplies one and nobody else does**, so [`SceneDesc::camera`]
//! being `None` is absence rather than an unread value. Chapter 1's is an
//! **animated track baked into model 386737**; [`track_view`] is that
//! computation. Do not conflate it with the character-creation orbit camera,
//! which has its own distance and mode switch; the two
//! numbers borrowed from that side are [`PREGAME_FOV_Y_RADIANS`] and
//! [`PREGAME_FAR_PLANE`], each labelled where it is declared.

mod chapters;

#[cfg(test)]
mod tests;

/// The vertical field of view the scene view is drawn with: **75.000 deg**,
/// `0x3fa78d37`.
///
/// It is the character camera's field of view for modes 0, 1 and 3 (mode 2 is
/// 50.000 deg). Assumed: the *scene* view uses it: that camera is the
/// **character-creation orbit camera**, a separate thing from the
/// environment's own track, and the environment sets no fov of its own.
pub const PREGAME_FOV_Y_RADIANS: f32 = 1.308_997;

/// The far plane the pregame draws with: **48000.0**, `0x473b8000`.
///
/// **This is the character camera's number, not the environment's**. It is
/// carried here because a renderer needs a far plane today and this is the
/// only one in the chain. **There is no near plane** anywhere in the pregame
/// camera path.
pub const PREGAME_FAR_PLANE: f32 = 48_000.0;

/// The colour the frame is cleared to before the one render call: fully
/// transparent black.
///
/// Chapter 1 clears to it (colour and depth).
///
/// **Chapters 2 to 4 are NOT this value, so this constant is Chapter 1's and
/// not the pregame's.** Each clears to its own [`Haze`] colour:
/// `[42, 42, 36, 255]` (Chapter 2), `[43, 22, 14, 255]` (Chapter 3), and
/// `0xff111523` = `[35, 21, 17, 255]` (Chapter 4). `eden-cli`'s
/// `chapter_clear_colour` already ships that per-chapter rule.
pub const CLEAR_COLOUR: [u8; 4] = [0, 0, 0, 0];

/// Which pregame environment is built: preference id 43.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Chapter {
    /// The chapter 1 environment, pref value 0 — and what a fresh install draws.
    Prophecies,
    /// The chapter 2 environment, pref value 1.
    Factions,
    /// The chapter 3 environment, pref value 2.
    Nightfall,
    /// The chapter 4 environment, pref value 3.
    EyeOfTheNorth,
}

impl Chapter {
    /// Every chapter, in pref-value order.
    pub const ALL: [Self; 4] = [
        Self::Prophecies,
        Self::Factions,
        Self::Nightfall,
        Self::EyeOfTheNorth,
    ];

    /// The chapter a stored preference id 43 selects.
    ///
    /// Saturates at [`Chapter::EyeOfTheNorth`]. The saturation is unreachable
    /// with a stored value: only `0..=3` are legal.
    #[must_use]
    pub const fn from_pref_value(value: u32) -> Self {
        match value {
            0 => Self::Prophecies,
            1 => Self::Factions,
            2 => Self::Nightfall,
            _ => Self::EyeOfTheNorth,
        }
    }

    /// The preference value for this chapter.
    #[must_use]
    pub const fn pref_value(self) -> u32 {
        match self {
            Self::Prophecies => 0,
            Self::Factions => 1,
            Self::Nightfall => 2,
            Self::EyeOfTheNorth => 3,
        }
    }

    /// This chapter's complete scene description.
    #[must_use]
    pub const fn scene(self) -> SceneDesc {
        match self {
            Self::Prophecies => chapters::CH1,
            Self::Factions => chapters::CH2,
            Self::Nightfall => chapters::CH3,
            Self::EyeOfTheNorth => chapters::CH4,
        }
    }
}

/// Everything one pregame chapter is made of.
#[derive(Debug, Clone, Copy)]
pub struct SceneDesc {
    /// Which chapter this describes.
    pub chapter: Chapter,
    /// Every model the chapter loads, **in order**.
    pub models: &'static [SceneModel],
    /// The per-frame draw list, when it is known. See [`DrawOrder`].
    pub draw: DrawOrder,
    /// The chapter's own lights, across the global and environment zones.
    /// **Not** the character rig — see [`SceneDesc::character_rig_base`].
    pub lights: &'static [SceneLight],
    /// The chapter's haze, as the activate pass leaves it.
    pub haze: Haze,
    /// The map water pair, where the chapter has one.
    pub water: Option<Water>,
    /// The scene camera. `None` is absence — see the module docs.
    pub camera: Option<SceneCamera>,
    /// The base the **character rig**'s own table is scaled by, decided by
    /// the chapter's mod2x choice: `1.0` for Chapters 1 and 2, `0.5` for
    /// Chapters 3 and 4.
    ///
    /// A light's colour is multiplied by `base * row.intensity`; the rig's
    /// ambient takes `base` unscaled.
    pub character_rig_base: f32,
    /// The chapter's bloom amount, drawn over the backdrop and the character
    /// (with post effects off, the grey quad).
    ///
    /// Every chapter sets it, at half scale: Chapter 1 `0.337`, Chapter 2
    /// `0.48`, Chapter 3 `0.5`, Chapter 4 `0.5` (every frame).
    pub post_bloom: f32,
}

impl SceneDesc {
    /// The total number of model instances the chapter creates, counting each
    /// bird separately.
    #[must_use]
    pub fn instance_count(&self) -> u32 {
        self.models.iter().map(|m| u32::from(m.instances)).sum()
    }

    /// The lights in one zone, in creation order.
    ///
    /// The items are `&'static`, not borrowed from `self`, so this composes
    /// on a temporary: `Chapter::Nightfall.scene().lights_in(zone)`.
    pub fn lights_in(&self, zone: LightZone) -> impl Iterator<Item = &'static SceneLight> {
        self.lights.iter().filter(move |l| l.zone == zone)
    }

    /// Whether the chapter turns on mod2x lighting: Chapters 3 and 4 do, Chapters 1 and 2 do not.
    ///
    /// Read off [`SceneDesc::character_rig_base`] rather than stored twice:
    /// that base is 0.5 with mod2x on, else 1.0.
    #[must_use]
    pub fn mod2x(&self) -> bool {
        self.character_rig_base < 1.0
    }
}

/// One model the chapter creates, and how many instances it stands for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SceneModel {
    /// The decoded archive file id.
    pub file_id: u32,
    /// The model's create flags, carried verbatim.
    ///
    /// Their meaning is not known. The values are `0x22`, `0xa2` (`0x22 | 0x80`)
    /// and `0x02`. Carrying the literal is deliberate — a normalised value
    /// would erase a distinction the game makes.
    pub create_flags: u32,
    /// How many instances this row stands for: `1` everywhere except the ten
    /// birds.
    pub instances: u8,
    /// What the model is for.
    pub role: ModelRole,
}

impl SceneModel {
    /// One row.
    #[must_use]
    pub const fn new(file_id: u32, create_flags: u32, instances: u8, role: ModelRole) -> Self {
        Self {
            file_id,
            create_flags,
            instances,
            role,
        }
    }
}

/// What one of a chapter's models is for.
///
/// No chapter overrides a model's textures, so no role here implies any
/// override plumbing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelRole {
    /// The backdrop: drawn first, and the source of the character stand point
    /// (its action coordinates).
    Backdrop,
    /// The bird flight-path rig — animated to be sampled, not (necessarily)
    /// to be seen.
    BirdRig,
    /// The bird instances: ten of them, scaled and phased per instance.
    BirdInstance,
    /// The model carrying the baked camera track. Chapter 1 only.
    CameraTrack,
    /// The model sampled for where a character stands. Chapter 1 only; the
    /// other chapters take the stand point off their backdrop instead.
    StandPoints,
    /// The slow drifting sky layer, animated at one twentieth speed.
    SlowSky,
    /// A prop placed at the chapter's stand point.
    Prop,
    /// Created and released during loading with no further use.
    CreatedAndReleased,
    /// Created, with no known further use.
    Unspecified,
}

/// The per-frame draw list, when it is known.
///
/// This is deliberately not an `Option<&[DrawStep]>`: the two cases are
/// *"known, and here it is"* and *"not known"*, and neither means *"this
/// chapter draws nothing"*.
#[derive(Debug, Clone, Copy)]
pub enum DrawOrder {
    /// The chapter's per-frame order, in append order.
    Listed(&'static [DrawStep]),
    /// The chapter's per-frame order is not known. Falling back to
    /// [`SceneDesc::models`] order is the available approximation.
    ///
    /// **The consumer branch is keyed on THIS VARIANT, not on `steps()` being
    /// empty** — `eden-client`'s `load_scene` matches `DrawOrder::Unlisted`. An
    /// empty `Listed` says the update appends nothing, and falling back to
    /// creation order would draw every model the chapter creates.
    ///
    /// **No shipped descriptor carries this**: all four orders are known.
    ///
    /// The variant stays because it means *"not known"*, which is a
    /// different claim from *"draws nothing"*.
    Unlisted,
}

impl DrawOrder {
    /// The steps, or an empty slice when the order is not known.
    #[must_use]
    pub const fn steps(self) -> &'static [DrawStep] {
        match self {
            Self::Listed(steps) => steps,
            Self::Unlisted => &[],
        }
    }
}

/// One model drawn at one position in a chapter's per-frame order: one
/// append to the draw list.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DrawStep {
    /// The model animated, and therefore drawn, at this position.
    pub file_id: u32,
    /// How many instances append here.
    pub instances: u8,
    /// The animation flags.
    ///
    /// `0` means *no flag is known*. The only
    /// known value is the `8` on Chapter 1's bird rig; its meaning is not
    /// known.
    pub animate_flags: u32,
    /// What the frame time is multiplied by before the model is animated. `1.0`
    /// everywhere except Chapter 1's sky layer, which
    /// runs at `0.05`.
    pub time_scale: f32,
    /// Which of the environment's two lists this append goes to.
    pub list: DrawList,
    /// The test made before this append.
    ///
    /// [`DrawCondition::Always`] for every Chapter 1 step.
    pub condition: DrawCondition,
    /// Which of the chapter's bind ranges the append lands in.
    ///
    /// A range of the list is bound to one transform. **It is not a sort:
    /// nothing is reordered.** Chapters 2 to 4 bind **twice over the primary
    /// list** — once over everything appended so far, then once over the tail
    /// appended afterwards. Chapter 1 has one range, so every step is group `0`.
    ///
    /// **The tail is the chapter's single `0xa2` model, plus the water in
    /// Chapters 2 and 3 only** — Chapter 4 has no water and its tail is
    /// `301069` alone. The water is not one of the chapter's models and so is
    /// not a [`DrawStep`]; nothing here carries it.
    pub batch_group: u8,
}

impl DrawStep {
    /// One step: primary list, unconditional, batch `0`.
    #[must_use]
    pub const fn new(file_id: u32, instances: u8, animate_flags: u32, time_scale: f32) -> Self {
        Self {
            file_id,
            instances,
            animate_flags,
            time_scale,
            list: DrawList::Primary,
            condition: DrawCondition::Always,
            batch_group: 0,
        }
    }

    /// The same step, appended to `list` rather than the primary one.
    #[must_use]
    pub const fn on(mut self, list: DrawList) -> Self {
        self.list = list;
        self
    }

    /// The same step, made conditional.
    #[must_use]
    pub const fn when(mut self, condition: DrawCondition) -> Self {
        self.condition = condition;
        self
    }

    /// The same step, in a later batch group.
    #[must_use]
    pub const fn in_batch(mut self, batch_group: u8) -> Self {
        self.batch_group = batch_group;
        self
    }
}

/// Which of the environment's two draw lists an append goes to.
///
/// The primary list goes through the
/// post-process chain; the secondary one is drawn into the finished image
/// afterwards. Only Chapters 3 and 4 put anything in the second, and only
/// under [`DrawCondition::RenderCapability6`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DrawList {
    /// The scene, and everything the post-process chain sees.
    Primary,
    /// Drawn after post-processing, and so exempt from it.
    Overlay,
}

/// The test made before one append.
///
/// **A consumer that ignores this draws too much.** [`DrawCondition::DetailLow`]
/// and [`DrawCondition::DetailHigh`] are the two arms of one `if` in Chapter 4
/// and are mutually exclusive; taking both draws that model twice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DrawCondition {
    /// No test — the append always happens.
    Always,
    /// A character is being shown. The same test gates the
    /// character's own append, which is not a [`DrawStep`] because the
    /// character is not one of the chapter's models.
    CharacterPresent,
    /// A render capability, number `6`. Which capability is not known. It is
    /// read once per frame and passed on to the model when it changes.
    RenderCapability6,
    /// Chapter 4's low-detail arm: `(<option 0x13> & 0x10000) == 0`
    /// **or** `<option 9> < 2`.
    DetailLow,
    /// Chapter 4's high-detail arm — the exact complement of
    /// [`DrawCondition::DetailLow`].
    DetailHigh,
}

/// Which light zone a light is created in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LightZone {
    /// The default zone. Every chapter puts exactly one light
    /// here.
    Global,
    /// The environment's own zone. **Chapters 3 and 4 only.**
    ///
    /// **It is the CHARACTER's zone, not the backdrop's**: the character's
    /// models are in it (Chapters 1 and 2 take the doll zone) and skip the
    /// default zone, so these lights are the character's whole light, and the
    /// [`LightZone::Global`] light and the models' omni lights light only the
    /// backdrop.
    Environment,
}

/// One directional light the environment creates.
///
/// `type 0` is the directional type. Every light here is type 0.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SceneLight {
    /// Which zone it is created in.
    pub zone: LightZone,
    /// Three bytes, in R, G, B order. Stored as `(r * intensity /
    /// 255, ...)`.
    pub colour: [u8; 3],
    /// What [`SceneLight::colour`] is scaled by.
    pub intensity: f32,
    /// The light's ambient pair, where the chapter sets one.
    pub ambient: Option<Ambient>,
    /// The direction as the load pass leaves it.
    ///
    /// **Chapter 1's differs from [`SceneLight::direction`].** For every other
    /// chapter the two are equal, which is itself asserted.
    pub direction_on_load: [f32; 3],
    /// The direction as the activate pass leaves it — **the one
    /// that survives**, and the one to ship.
    ///
    /// Not always unit length: it is normalised when set on the light, so
    /// Chapter 4's environment key is stored at length `0.862314`. Use
    /// [`SceneLight::unit_direction`].
    pub direction: [f32; 3],
}

impl SceneLight {
    /// The raw stored direction for one pass.
    #[must_use]
    pub const fn direction_for(self, pass: Pass) -> [f32; 3] {
        match pass {
            Pass::Load => self.direction_on_load,
            Pass::Activate => self.direction,
        }
    }

    /// The direction for one pass, normalised.
    ///
    /// Takes the pass rather than reading the surviving one so that the
    /// ordering stays executable: a caller that wants the final
    /// state passes [`Pass::SURVIVING`].
    #[must_use]
    pub fn unit_direction(self, pass: Pass) -> [f32; 3] {
        normalise(self.direction_for(pass))
    }

    /// `colour * intensity / 255`, the stored colour.
    #[must_use]
    pub fn scaled_colour(self) -> [f32; 3] {
        scale_colour(self.colour, self.intensity)
    }

    /// The colour the device lights with, RGB ([`device_rgb`]).
    #[must_use]
    pub fn rgb(self) -> [f32; 3] {
        device_rgb(self.scaled_colour())
    }
}

/// An ambient colour and its scale.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ambient {
    /// Its bytes in memory order: B, G, R ([`device_rgb`]).
    pub colour: [u8; 3],
    /// The float the colour is scaled by.
    pub intensity: f32,
}

impl Ambient {
    /// One ambient setting.
    #[must_use]
    pub const fn new(colour: [u8; 3], intensity: f32) -> Self {
        Self { colour, intensity }
    }

    /// `colour * intensity / 255`.
    #[must_use]
    pub fn scaled_colour(self) -> [f32; 3] {
        scale_colour(self.colour, self.intensity)
    }

    /// The colour the device lights with, RGB ([`device_rgb`]).
    #[must_use]
    pub fn rgb(self) -> [f32; 3] {
        device_rgb(self.scaled_colour())
    }
}

/// A stored light colour as the device lights with it, RGB. A light colour's
/// bytes are kept in B, G, R order and uploaded **reversed** (the ambient
/// likewise), so the third byte is red.
#[must_use]
pub fn device_rgb([b, g, r]: [f32; 3]) -> [f32; 3] {
    [r, g, b]
}

/// Which of the two lighting passes a direction is read from.
///
/// A load pass runs and then an activate pass,
/// which re-applies direction, ambient and colour over the top. This enum
/// exists so that ordering is a value a caller can hold rather than a comment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pass {
    /// The load pass, which runs first.
    Load,
    /// The activate pass, which runs second and overwrites.
    Activate,
}

impl Pass {
    /// The pass whose state is left in place, and the one Eden ships.
    pub const SURVIVING: Self = Self::Activate;
}

/// The distance haze and height haze.
///
/// The engine calls this **haze**.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Haze {
    /// Its bytes in memory order: **B, G, R, A** (a D3DCOLOR word, as a map's
    /// `color_bgr` and a light's `device_rgb`). Chapter 4's `0xff111523` is RGB
    /// `(17, 21, 35)`, navy.
    pub colour: [u8; 4],
    /// The near end of the haze range, in game world units.
    pub near: f32,
    /// The far end of the haze range, in game world units.
    pub far: f32,
    /// The height haze's first bound.
    pub height_min: f32,
    /// The height haze's second bound.
    pub height_max: f32,
}

impl Haze {
    /// This setting as a map's haze record, so one formula serves both
    /// (`HazeRecord::fog_params`). A map's heights are applied **negated** and a
    /// chapter's as they are (chapter 4: `(colour, 1190, 13503)`,
    /// `(4999, 5000)`), so the heights are stored negated here. No global haze
    /// multiplier: only the environment update applies one.
    #[must_use]
    pub fn record(self) -> crate::map::sky::HazeRecord {
        let [b, g, r, _alpha] = self.colour;
        crate::map::sky::HazeRecord {
            color_bgr: [b, g, r],
            start: self.near,
            end: self.far,
            height_0: -self.height_min,
            height_1: -self.height_max,
        }
    }

    /// One haze setting.
    #[must_use]
    pub const fn new(
        colour: [u8; 4],
        near: f32,
        far: f32,
        height_min: f32,
        height_max: f32,
    ) -> Self {
        Self {
            colour,
            near,
            far,
            height_min,
            height_max,
        }
    }
}

/// The water pattern and perturb pair a chapter loads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Water {
    /// The pattern file id.
    pub pattern_file_id: u32,
    /// The perturb file id.
    pub perturb_file_id: u32,
    /// Whether the perturb is turned on.
    pub perturb_enabled: bool,
}

impl Water {
    /// One water pair.
    #[must_use]
    pub const fn new(pattern_file_id: u32, perturb_file_id: u32, perturb_enabled: bool) -> Self {
        Self {
            pattern_file_id,
            perturb_file_id,
            perturb_enabled,
        }
    }
}

/// Chapter 1's scene camera: an animated track baked into a model.
///
/// The track is not part of the per-frame update, so it never appears in
/// [`DrawOrder`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SceneCamera {
    /// The model carrying the track.
    pub track_model: u32,
    /// The sequence set on it at load.
    pub track_sequence: u32,
    /// See [`PREGAME_FOV_Y_RADIANS`], including what is assumed about it.
    pub fov_y_radians: f32,
}

/// `(eye, target)` for the scene camera with the track's camera at
/// `position` (`eden_assets::model::director_camera`, camera `0`).
///
/// Chapter 1's camera writes `eye = -position` and `target = eye - (0, 1, 0)`. The
/// track's rotation does not reach the view: the camera always looks along `-Y`, as
/// the orbit camera's `VIEW_AXIS` does on the other chapters.
#[must_use]
pub fn track_view(position: [f32; 3]) -> ([f32; 3], [f32; 3]) {
    let eye = [-position[0], -position[1], -position[2]];
    let target = [eye[0], eye[1] - 1.0, eye[2]];
    (eye, target)
}

/// A unit vector, or the zero vector when the input has no direction.
///
/// The zero guard is not a path anything takes — every stored direction here
/// has a length between `0.86` and `1.0`, which the tests pin — it is there so
/// that a degenerate quaternion cannot turn into a `NaN` downstream.
fn normalise(v: [f32; 3]) -> [f32; 3] {
    let len_sq = v[0] * v[0] + v[1] * v[1] + v[2] * v[2];
    if !len_sq.is_finite() || len_sq <= 0.0 {
        return [0.0, 0.0, 0.0];
    }
    let len = len_sq.sqrt();
    [v[0] / len, v[1] / len, v[2] / len]
}

/// `colour * scale / 255`, the stored colour.
fn scale_colour(colour: [u8; 3], intensity: f32) -> [f32; 3] {
    [
        f32::from(colour[0]) * intensity / 255.0,
        f32::from(colour[1]) * intensity / 255.0,
        f32::from(colour[2]) * intensity / 255.0,
    ]
}
