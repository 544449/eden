//! The pregame **scene's** geometry: the chapter's own models, decoded as
//! owned bytes a surface can upload.
//!
//! [`crate::scene`] hands out the chapter's *description* — which file ids, in
//! which order, with which lights. This module is the other half: it takes that
//! description, fetches each drawable model through [`AssetSource`], and yields
//! a [`SceneGeometry`] whose parts are the same five values
//! [`crate::geometry::CharacterGeometry::part`] hands over, because a geoset is
//! a geoset whether a character or a backdrop authored it. The decode is
//! literally shared: both fetch through `geometry::fetch_runtime_form` and
//! decode through `geometry::decode_model_parts`.
//!
//! # Placement is free, and that is the whole reason this is short
//!
//! The client creates every scene model at the origin: the layout of the
//! backdrop and the sky is baked into the model asset itself. So there is no
//! placement machinery here and none is needed — the parts upload and draw at
//! **identity**, exactly as the client draws them.
//!
//! # What is deliberately NOT drawn, and why that is not a gap
//!
//! The birds, the props and the character stand points are a different thing.
//! Their transforms come from the model's action coordinates, computed **per frame**
//! from the pose: a model whose role says it is positioned that way is **skipped with
//! that reason named**, and shows up in [`SceneGeometry::models`] as such. Chapter 1's
//! `386737` is a camera *track* and `386736` is a bird *rig* — neither is backdrop
//! geometry, and neither is in the chapter's draw list either.
//!
//! # The order is the algorithm
//!
//! The client draws the models in the chapter's draw list order, with no sort
//! and no sky-first rule, so the order [`SceneGeometry`] holds its parts in is
//! that order, and a caller that reorders has changed the picture.
//! `DrawOrder::Unlisted` falls back to the creation order, which is the
//! available approximation and not permission to sort.
//!
//! All four chapters carry a draw order, so the shipped descriptors never take the
//! fallback. **Loading is deliberately blind to `DrawStep::condition` and
//! `DrawStep::list`, and submitting is not.** Loading every model is right — the
//! client creates all of them regardless of which it draws this frame — so this path
//! loads them all and [`SceneGeometry::submit_order`] decides what is drawn, under a
//! [`ScenePolicy`]. That split is why a policy change is a re-submit and not a
//! re-load. Chapter 4's `300852`/`300851` are two arms of one detail choice, not two
//! draws.
//!
//! # The scene lights itself, and this is where its lights are read
//!
//! A game model carries its own light table, and every record is a light in the
//! **same global zone** as the chapter's own key light, so a chapter's backdrop
//! is what lights the chapter. Chapter 1's `386733` declares **three**, and
//! **every model light in retail is omni**. There is no directional model light
//! to read.
//!
//! [`SceneGeometry::omni_lights`] carries them and
//! [`SceneGeometry::ambient`] carries the chapter's ambient colour set.
//! Both cross to the renderer as **plain scalars**: a light is not in the
//! declared seam set, so nothing here hands over a
//! named type.
//!
//! **The positions need no transform, for the same reason the geometry needs
//! none:** the record stores model space, and every scene model is at the
//! origin. At identity, model space *is* world space.
//!
//! # The scene textures itself, out of its models' own `baseTexs`
//!
//! A scene model binds **no composite atlas**. Each layer samples the texture
//! its material names in the model's own `0x0FA5` texture-reference table.
//!
//! So [`SceneGeometry`] carries decoded textures the way
//! [`CharacterGeometry::atlases`] carries composited ones, and the shape is
//! deliberately the same: [`SceneGeometry::textures`] hands over
//! [`SceneTexture`]s that are **plain scalars and an `R8G8B8A8` buffer**, each
//! part names one by **`.dat` file id**, and the composition root uploads the
//! first and joins the second. Nothing new crosses the renderer seam
//! — `Scene::upload_atlas` is already generic over any
//! RGBA8 image, and a `u32` file id is what [`SceneModelOutcome::file_id`]
//! already carries across this boundary.
//!
//! **Layer 0 only**, for the reason `crate::geometry`'s `base_texture_of`
//! gives; and a texture is decoded **once per distinct file id**, because six
//! materials of one backdrop routinely name one image.
//!
//! # Failure policy
//!
//! *A missing asset, an unresolvable part or a decode error degrades to drawing
//! nothing and reports why.* Nothing here can fault the process and nothing here
//! draws a placeholder. A model that will not decode is one
//! [`SceneModelOutcome`] with a reason in it; a chapter whose every model failed
//! is an **empty** [`SceneGeometry`], which is a valid state. A model whose
//! *lights* will not decode contributes none and is logged; it still draws. **A
//! texture reference that does not resolve to a decodable ATEX leaves that part
//! untextured and is neither a load failure nor a warning about the model**:
//! 14.5 % of retail table entries are the empty string by design.

use std::path::Path;

use eden_assets::map::MapChunks;
use eden_assets::material::{GEOMETRY_CHUNK_ID, MaterialSection};
use eden_assets::model::{MeshDesc, PoseMatrix, TEXTURE_TABLE_CHUNK_ID};
use eden_assets::pregame::{
    Chapter, DrawCondition, DrawList, DrawOrder, LightZone, ModelRole, SceneDesc,
};
use eden_core::AssetId;
use eden_store::AssetSource;

use crate::geometry::{
    CharacterGeometry, GeometryError, GeometryPart, PREGAME_CTOR_FLAGS, RuntimeForm, SceneImage,
    decode_model_parts, fetch_runtime_form, load_character, load_scene_image, union_bounds,
};

/// What happened to one file id in the chapter's draw order.
///
/// One of these per **distinct** file id the order names, in that order, drawn
/// or not. It is the report a reader gets: *which models drew, which were
/// skipped, and why.*
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SceneModelOutcome {
    /// The archive file id.
    pub file_id: u32,
    /// What the chapter uses this model for, as a short word for a log line.
    /// Not the `ModelRole` value itself: this type crosses to a crate that may
    /// not name `eden-assets`.
    pub role: &'static str,
    /// How many geosets it contributed. `0` exactly when `skipped` is `Some`.
    pub geosets: usize,
    /// Why nothing was drawn, or `None` when it drew.
    ///
    /// A short reason for a summary line. The detail — the store's error, the
    /// parser's error — is already in the log at `WARN` beside the same file id.
    pub skipped: Option<&'static str>,
}

/// One scene omni light, as **plain scalars**: `(world position, colour / 255,
/// intensity, cutoff distance)`. The colour is RGB: the record's colour
/// bytes are B, G, R (`eden_assets::pregame::device_rgb`).
///
/// **An alias, not a type**, and deliberately the same four values
/// `eden_assets::material::ModelLight::as_omni` hands over — a light is not in
/// the declared renderer seam set, so it crosses as
/// numbers named by nothing. `None` for the cutoff is an unbounded light: the
/// record whose second attenuation float is the `0.0` sentinel. The renderer
/// resolves that to finite numbers rather than letting an infinity reach a
/// shader.
///
/// The colour is **unscaled** and paired with its intensity rather than
/// pre-multiplied, because that is the shape the renderer's own light record
/// has; their product is the light's strength.
pub type SceneOmniLight = ([f32; 3], [f32; 3], f32, Option<f32>);

/// One decoded scene texture: which `.dat` file it came from, and its
/// `R8G8B8A8` texels.
///
/// **Every field is a scalar or a byte buffer**, so the composition root can
/// name this type and forward it to `eden_render::Scene::upload_atlas` without
/// naming an `eden-assets` type — exactly [`crate::CharacterAtlas`]'s
/// disposition, with a different key.
///
/// # Why the key is the file id and not a dense index
///
/// [`Self::file_id`] is the same number [`ScenePart`]'s seventh value carries,
/// and joining them is the whole of the mapping the caller performs. A dense
/// index into [`SceneGeometry::textures`] would have been shorter and is
/// refused: an index is a **position**, so a texture that fails to decode has
/// to either hold a slot or renumber every texture after it, and both of those
/// are the uniform, silent kind of defect a picture cannot show. A file id is
/// the texture's own **identity**, so a hole is simply an id with no entry in
/// the caller's map — the same shape as a composite slot with no atlas — and
/// the number is legible in a log line beside the model that named it.
#[derive(Debug, Clone)]
pub struct SceneTexture {
    file_id: u32,
    width: u32,
    height: u32,
    /// Shared: an agent model's textures are handed out again by the
    /// session's cache (`agent_model::load_cache`) without a copy. Filled at
    /// decode for an RGBA-path texture, and on the first [`Self::pixels`]
    /// for a block one (the GPU takes the blocks, so only a CPU
    /// reader pays for the expansion).
    pixels: std::sync::OnceLock<std::sync::Arc<[u8]>>,
    /// The file's own `DXTn` levels, when the client uploads this format as
    /// one (`geometry::atlas::load_scene_image`).
    blocks: Option<std::sync::Arc<BlockLevels>>,
    dxtn: bool,
}

/// Equal texels, whether or not a block texture has expanded them yet.
impl PartialEq for SceneTexture {
    fn eq(&self, other: &Self) -> bool {
        (self.file_id, self.width, self.height, self.dxtn)
            == (other.file_id, other.width, other.height, other.dxtn)
            && match (&self.blocks, &other.blocks) {
                (Some(a), Some(b)) => a == b,
                (None, None) => self.pixels() == other.pixels(),
                _ => false,
            }
    }
}

impl Eq for SceneTexture {}

/// The GPU block format a [`SceneTexture`]'s levels upload as (the client's
/// D3D9 `DXTn` for the source),
/// always sampled as stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextureBlocks {
    /// `DXT1`, D3D9 1-bit alpha.
    Bc1,
    /// `DXT3`, and `DXT2` (premultiplied, sampled as stored).
    Bc2,
    /// `DXT5`; `DXT4` (premultiplied, as stored); `DXTN` raw, `(0x80, G, B,
    /// X)`; and `DXTA` re-blocked to it as the client does.
    Bc3,
}

/// A block texture's levels and how to expand level 0 for a CPU reader.
#[derive(Debug, PartialEq, Eq)]
struct BlockLevels {
    kind: TextureBlocks,
    expand_as: eden_assets::texture::TextureFormat,
    levels: Vec<Vec<u8>>,
}

impl SceneTexture {
    /// `.dat` texture `file_id` as the scene's loader
    /// decodes it (`geometry::atlas::load_scene_image`): a
    /// block-uploaded format keeps every level its file stores, unexpanded;
    /// `None` for every failure. The one rule a texture outside the scene
    /// (the shore's foam) takes too.
    #[must_use]
    pub fn load(source: &dyn eden_store::AssetSource, file_id: u32) -> Option<Self> {
        load_scene_image(source, file_id).map(|image| Self::new(file_id, image))
    }

    fn new(file_id: u32, image: SceneImage) -> Self {
        match image {
            SceneImage::Rgba(image) => Self {
                file_id,
                width: image.width,
                height: image.height,
                pixels: std::sync::OnceLock::from(std::sync::Arc::<[u8]>::from(image.pixels)),
                blocks: None,
                dxtn: image.dxtn,
            },
            SceneImage::Blocks {
                width,
                height,
                kind,
                expand_as,
                levels,
                dxtn,
            } => Self {
                file_id,
                width,
                height,
                pixels: std::sync::OnceLock::new(),
                blocks: Some(std::sync::Arc::new(BlockLevels {
                    kind,
                    expand_as,
                    levels,
                })),
                dxtn,
            },
        }
    }

    /// `pixels.len` without expanding a block texture: `4 * width *
    /// height`.
    #[must_use]
    pub fn rgba_len(&self) -> usize {
        eden_assets::texture::rgba8_len(self.width, self.height).unwrap_or(0)
    }

    /// The file's own block levels, level 0 first, and the format they upload
    /// as; `None` for a texture only available as [`Self::pixels`].
    #[must_use]
    pub fn blocks(&self) -> Option<(TextureBlocks, &[Vec<u8>])> {
        self.blocks
            .as_deref()
            .map(|blocks| (blocks.kind, blocks.levels.as_slice()))
    }

    /// The file was a `DXTN` ATEX: a normal map whose texels read as the
    /// client's GPU samples them, `(0x80, G, B, X)` — X in alpha, red a
    /// constant, no coverage anywhere. A `DDS ` is never flagged.
    #[must_use]
    pub const fn is_dxtn(&self) -> bool {
        self.dxtn
    }

    /// The `.dat` file id this texture was decoded from, and the key a part
    /// names it by.
    #[must_use]
    pub const fn file_id(&self) -> u32 {
        self.file_id
    }

    /// Texels across.
    #[must_use]
    pub const fn width(&self) -> u32 {
        self.width
    }

    /// Texels down.
    #[must_use]
    pub const fn height(&self) -> u32 {
        self.height
    }

    /// Whether it is see-through as a WHOLE (a ghost's robe, a beam of light)
    /// and not a cut-out with soft rims (hair, leaves): more than half of the
    /// texels that show, alpha 16 and up, are half see-through, below 224.
    /// Reads every texel of level 0, so ask once, off the render thread.
    #[must_use]
    pub fn see_through(&self) -> bool {
        let expanded;
        let pixels = match (self.pixels.get(), self.blocks.as_deref()) {
            (None, Some(blocks)) => {
                expanded = self.expand(blocks);
                expanded.as_slice()
            }
            _ => self.pixels(),
        };
        let (mut half, mut solid) = (0_usize, 0_usize);
        for [.., alpha] in pixels.as_chunks::<4>().0 {
            half = half.saturating_add(usize::from((16..224).contains(alpha)));
            solid = solid.saturating_add(usize::from(*alpha >= 224));
        }
        half > solid
    }

    /// The texels as `R8G8B8A8`, `4 * width * height` bytes. A block texture
    /// expands level 0 on the first call, with the channels the GPU samples
    /// from its blocks (`DXT2`/`DXT4` premultiplied as stored, `DXTN` raw;
    /// `geometry::atlas::block_kind`).
    #[must_use]
    pub fn pixels(&self) -> &[u8] {
        self.pixels.get_or_init(|| {
            self.blocks
                .as_deref()
                .map_or_else(|| vec![0; self.rgba_len()], |blocks| self.expand(blocks))
                .into()
        })
    }

    /// Level 0 of `blocks` as [`Self::pixels`] has it.
    fn expand(&self, blocks: &BlockLevels) -> Vec<u8> {
        let mut out = vec![0u8; self.rgba_len()];
        if let Some(level0) = blocks.levels.first()
            && let Err(error) = eden_assets::texture::expand_into(
                blocks.expand_as,
                self.width,
                self.height,
                level0,
                &mut out,
            )
        {
            tracing::warn!(
                file_id = self.file_id,
                %error,
                "scene texture level 0 would not expand; its CPU readers see transparent black"
            );
        }
        out
    }
}

/// One scene part as [`SceneGeometry::part`] hands it over.
///
/// The first five values are `eden_render::Scene::load`'s geometry arguments,
/// in order. The sixth is the composite atlas slot the geoset's material names,
/// and the seventh is the `.dat` file id of the texture it samples at layer 0
/// — [`SceneTexture::file_id`].
///
/// **Both are reported and the caller resolves them in this order**, which is
/// what [`SceneGeometry::part`] documents: a composite atlas wins, and the
/// part's own base texture is the fallback. It is a named alias and not a
/// bare tuple only because `clippy::type_complexity` refuses the tuple; it
/// changes nothing for `eden-cli`, which destructures the seven values with
/// `let` and never writes this name.
pub type ScenePart<'a> = (
    MeshDesc,
    &'a [u8],
    &'a [u8],
    [f32; 3],
    [f32; 3],
    Option<usize>,
    Option<u32>,
    BlendState,
);

/// A part's resolved framebuffer blend state and alpha test, **as plain
/// scalars named by nothing on the renderer's side**.
///
/// `(src factor, dst factor)` as `D3DBLEND` integers, `None` when the material
/// disables blending; and `(keep-greater-equal, reference in 0..=1)` for the
/// alpha test.
///
/// **Deliberately not `eden_assets::material::BlendRow`.** A light already
/// crosses this boundary as four bare numbers for the same reason — a blend
/// state is not in the declared renderer seam set, so
/// it crosses as values `eden-cli` can forward without naming the type that
/// produced them. `eden-render` has its own enums on the far side and
/// `eden-cli` maps between them.
pub type BlendState = (Option<(u32, u32)>, Option<(bool, f32)>);

/// One chapter's drawable scene geometry, as owned bytes.
///
/// Opaque for the same reason [`CharacterGeometry`] is: the parts come back
/// through [`Self::part`] as a tuple, which is what lets a crate that may not
/// *name* `eden-assets` still carry and forward the descriptor.
#[derive(Debug, Default)]
pub struct SceneGeometry {
    /// Every decoded geoset, in the chapter's draw order. **Not sorted.**
    parts: Vec<GeometryPart>,
    /// One row per distinct file id the draw order named, in that order.
    models: Vec<SceneModelOutcome>,
    /// The chapter's ambient colour set, `colour * intensity / 255`,
    /// as RGB (`eden_assets::pregame::Ambient::rgb`).
    ///
    /// `None` when the chapter's global zone sets none, which is a real state
    /// and not a failure — the caller supplies its own fallback and knows that
    /// it did.
    ambient: Option<[f32; 3]>,
    /// Every omni light the drawn models declare, in draw order.
    omni: Vec<SceneOmniLight>,
    /// Every base texture the drawn parts name, decoded once per distinct
    /// `.dat` file id, in first-named order. Empty is a valid state: it draws
    /// the scene flat, exactly as it drew before this existed.
    textures: Vec<SceneTexture>,
    /// One entry per model that contributed parts: which parts, and the two
    /// `DrawStep` fields that decide whether and when they are drawn.
    ///
    /// Private, and it stays private: `DrawList` and `DrawCondition` are
    /// `eden-assets` types and `eden-cli` may not name that crate (the
    /// crate boundaries). [`SceneGeometry::submit_order`] is how the decision
    /// crosses — as part indices, which are nobody's format.
    gates: Vec<PartGate>,
    /// The models that move or turn, one instance each at the
    /// origin, their template parts indexing [`SceneGeometry::part`]
    /// ([`SceneGeometry::animation`]).
    animation: crate::props::animation::PropAnimation,
    /// The drawn models whose lights animate (the mdl light anim),
    /// writing over [`Self::omni`] per frame ([`Self::light_anims`]).
    light_anims: crate::scene::light_anim::SceneLightAnims,
}

/// A run of parts, and the draw-list membership and condition they inherit
/// from the `DrawStep` that named their model.
#[derive(Debug, Clone, Copy)]
struct PartGate {
    /// First index into [`SceneGeometry::parts`].
    start: usize,
    /// How many parts, contiguous from `start`.
    count: usize,
    /// Which of the environment's two lists the model is appended to.
    list: DrawList,
    /// What the client tests before appending it.
    condition: DrawCondition,
    /// The model was created with [`CREATE_NO_HAZE`]: its parts take no haze.
    unhazed: bool,
    /// Where the model is placed, the character's stand point for a
    /// [`ModelRole::Prop`] (see [`stand_drawn`]), the origin for every other
    /// model (created at the origin, never moved).
    at: [f32; 3],
    /// The model takes the character's scale
    /// ([`takes_character_scale`]).
    character_scale: bool,
}

/// The pregame models a chapter scales to the shown character's model
/// scale, `(chapter, file id)`: the third model Factions loads, and a model
/// Nightfall (its sixth) and Eye of the North share. Each is one of the
/// chapter's models drawn only while a character is shown.
const CHARACTER_SCALED: [(Chapter, u32); 3] = [
    (Chapter::Factions, 386_747),
    (Chapter::Nightfall, 164_377),
    (Chapter::EyeOfTheNorth, 164_377),
];

/// Whether `chapter_pref` scales `file_id` to the character ([`CHARACTER_SCALED`]).
fn takes_character_scale(chapter_pref: u32, file_id: u32) -> bool {
    let chapter = Chapter::from_pref_value(chapter_pref);
    CHARACTER_SCALED.contains(&(chapter, file_id))
}

/// Whether a
/// [`ModelRole::Prop`] is drawn, and where. **The `Prop` models are the
/// character's ground decals**, placed at the stand point once and never moved.
/// Chapter 2 places 164374 and 386747, Chapter 3 164374 and 164377, Chapter 4
/// 164377, each at the first `0x8ebf` point and direction, the character's own
/// ([`crate::scene::placement`]). 164377 and 386747 are one flat 9-vertex
/// geoset each a fraction of a unit above the ground, off-centre (a cast
/// shape), textured 164375 / 386745 under blend op 7: the shadow. 164374 has no
/// geoset. Chapter 4 also scales 164377 to the character model's scale each
/// frame, and Chapters 2 and 3 scale theirs once per character
/// ([`CHARACTER_SCALED`], applied by the caller through
/// [`SceneGeometry::part_takes_character_scale`]). `None` (not drawn) where
/// there is no stand point (Chapter 1, which has no `Prop` model).
fn stand_drawn(role: ModelRole, stand: Option<[f32; 3]>) -> Option<[f32; 3]> {
    if role == ModelRole::Prop { stand } else { None }
}

/// The scene model flag whose materials take no haze. Assumed: the chapter's
/// model flags are the word that is tested. Every chapter's sky or panorama
/// carries it (`0xa2`): Chapter 1's 386743, Chapter 4's 301069.
pub(crate) const CREATE_NO_HAZE: u32 = 0x80;

/// What a caller answers so [`SceneGeometry::submit_order`] can read
/// `DrawStep::condition`.
///
/// **These are Eden's policy, not the client's**: what render capability 6
/// stands for is not known, and Eden has no setting for the detail arms. The
/// defaults say what a modern machine showing a character would answer. Change
/// them here rather than at a call site, so the whole window agrees about what
/// it is drawing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScenePolicy {
    /// Whether a character is being shown.
    ///
    /// The pregame's whole subject is a character, so `true`. A surface
    /// drawing the scene alone sets it `false` and loses the two models that
    /// exist to stand behind one.
    pub character_present: bool,
    /// Whether render capability 6 is available.
    ///
    /// Which capability it is is not known. Eden answers `true`: the models it
    /// gates are Chapters 3 and 4's overlay pair, and a client that has the
    /// capability draws more, not less.
    pub render_capability_6: bool,
    /// Which of Chapter 4's two detail arms to take — `true` is
    /// [`DrawCondition::DetailHigh`].
    ///
    /// **The two arms are exclusive and taking both draws `300852` and
    /// `300851` on top of each other**, which is what this type exists to
    /// stop. Either arm alone is right; `true` is the one a machine that can
    /// run Eden's renderer would take.
    pub high_detail: bool,
}

impl Default for ScenePolicy {
    fn default() -> Self {
        Self {
            character_present: true,
            render_capability_6: true,
            high_detail: true,
        }
    }
}

impl ScenePolicy {
    /// Whether this policy draws a step carrying `condition`.
    #[must_use]
    pub(crate) fn allows(self, condition: DrawCondition) -> bool {
        match condition {
            DrawCondition::Always => true,
            DrawCondition::CharacterPresent => self.character_present,
            DrawCondition::RenderCapability6 => self.render_capability_6,
            DrawCondition::DetailLow => !self.high_detail,
            DrawCondition::DetailHigh => self.high_detail,
        }
    }
}

impl SceneGeometry {
    /// How many parts decoded and are ready to draw.
    #[must_use]
    pub fn len(&self) -> usize {
        self.parts.len()
    }

    /// Whether nothing decoded. A valid state, not an error.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.parts.is_empty()
    }

    /// One row per file id the chapter's draw order named, in that order.
    #[must_use]
    pub fn models(&self) -> &[SceneModelOutcome] {
        &self.models
    }

    /// The models posed per frame, one instance each, whose
    /// `instance_parts` are [`Self::part`] indices. The client animates every
    /// drawn scene model by the frame's `dt`, which poses its skeleton: Chapter
    /// 3's swordfish leaps.
    #[must_use]
    pub fn animation(&self) -> &crate::props::animation::PropAnimation {
        &self.animation
    }

    /// The part indices to submit, in submission order, under `policy`.
    ///
    /// **This is the half `load_scene` deliberately does not do.** Loading
    /// every model is correct — the client creates all of them regardless of
    /// which it draws this frame — but *submitting* every part is not: Chapter
    /// 4's `300852` and `300851` are two arms of one choice, not two models,
    /// and Chapters 3 and 4's overlay models are drawn after the primary
    /// stream.
    ///
    /// The order is every [`DrawList::Primary`] run in draw order, then every
    /// [`DrawList::Overlay`] run in draw order — the client's two lists, one
    /// after the other. A model whose condition the policy refuses contributes
    /// nothing; its parts stay loaded and uploaded, which is what makes a
    /// policy change a re-submit rather than a re-load.
    #[must_use]
    pub fn submit_order(&self, policy: ScenePolicy) -> Vec<usize> {
        let mut order = Vec::with_capacity(self.parts.len());
        for list in [DrawList::Primary, DrawList::Overlay] {
            for gate in &self.gates {
                if gate.list != list || !policy.allows(gate.condition) {
                    continue;
                }
                order.extend(gate.start..gate.start.saturating_add(gate.count));
            }
        }
        order
    }

    /// How many of those file ids contributed at least one geoset.
    #[must_use]
    pub fn drawn_models(&self) -> usize {
        self.models.iter().filter(|m| m.skipped.is_none()).count()
    }

    /// How many were skipped, for any reason.
    #[must_use]
    pub fn skipped_models(&self) -> usize {
        self.models.iter().filter(|m| m.skipped.is_some()).count()
    }

    /// Whether every file the scene asked for was there: no model unreadable
    /// and no part's texture missing. Another load of a scene that is not
    /// whole may find more (data still downloading).
    #[must_use]
    pub fn whole(&self) -> bool {
        let unreadable = Some(crate::geometry::FormError::UNREADABLE);
        self.models.iter().all(|model| model.skipped != unreadable)
            && self
                .parts
                .iter()
                .flat_map(|part| {
                    part.base_texture
                        .into_iter()
                        .chain(part.stages.texture_ids())
                })
                .all(|id| self.textures.iter().any(|texture| texture.file_id == id))
    }

    /// The chapter's own ambient colour, `colour * intensity / 255`, as RGB
    /// (the bytes are B, G, R: `eden_assets::pregame::device_rgb`).
    ///
    /// **Client data.** Chapters 1 and 2 set the ambient `((112, 98, 98), 1.0)`;
    /// every chapter sets one in the **global** zone, which is the zone a model's
    /// own lights are in, so this and [`SceneGeometry::omni_lights`] belong to
    /// one rig.
    ///
    /// `None` means the chapter sets none. A caller holding `None` supplies its
    /// own fallback — the renderer's diagnostic grey — and is then able to say
    /// that it did, which a zero here would hide.
    #[must_use]
    pub fn ambient(&self) -> Option<[f32; 3]> {
        self.ambient
    }

    /// Every omni light the drawn models declare, in the chapter's draw order.
    ///
    /// **This is the whole of a game scene's own lighting.** Every light record
    /// in the retail archive is omni, so there is no directional half to
    /// return; a renderer with only a directional path could consume none of
    /// them.
    ///
    /// Positions are in **world space** without a transform, because the scene
    /// models draw at identity — see the module docs. Empty is a valid state:
    /// four of Chapter 1's five models declare no lights at all.
    #[must_use]
    pub fn omni_lights(&self) -> &[SceneOmniLight] {
        &self.omni
    }

    /// The drawn models' light animation over
    /// [`Self::omni_lights`]: the caller clones it, steps it per frame and
    /// writes each frame's values over a copy of the omni list.
    #[must_use]
    pub fn light_anims(&self) -> &crate::scene::light_anim::SceneLightAnims {
        &self.light_anims
    }

    /// The union of every decoded part's bounding box, in game world space.
    ///
    /// Diagnostic only — `eden_render::Scene` computes its own union from the
    /// boxes it is handed, so this is a second reading of the same numbers for
    /// a log line.
    #[must_use]
    pub fn union_bounds(&self) -> Option<([f32; 3], [f32; 3])> {
        union_bounds(&self.parts)
    }

    /// Every base texture the drawn parts name, decoded once per distinct
    /// `.dat` file id.
    ///
    /// The caller uploads each one and builds the
    /// [`file_id`](SceneTexture::file_id)-to-handle map [`Self::part`]'s
    /// seventh value is looked up in — the same join
    /// [`CharacterGeometry::atlases`] is one half of, with a different key.
    ///
    /// **Empty is a valid state, not a failure**: a chapter whose textures
    /// would not decode draws flat rather than not at all, which is this
    /// module's failure policy applied to texels instead of to vertices.
    #[must_use]
    pub fn textures(&self) -> &[SceneTexture] {
        &self.textures
    }

    /// One part: its descriptor, its vertex block, its indices, its bounding
    /// box in game world space, its composite atlas slot, and the `.dat` file id
    /// of the texture it samples.
    ///
    /// The first five values are `eden_render::Scene::load`'s geometry
    /// arguments, in order, so a caller destructures and forwards without
    /// naming any of them. The alias is [`ScenePart`]; its first six values are
    /// [`CharacterPart`](crate::CharacterPart)'s, because the **shape** is a
    /// geoset's rather than a character's, and one decoder serves both.
    ///
    /// # The two texture values are resolved in this order, and that
    /// ordering is the caller's to apply
    ///
    /// The composite atlas of the sixth value wins; the seventh, the part's own
    /// base texture, is used only without one. A caller that reversed them would
    /// put a model's own texture over a composited one.
    ///
    /// **On a scene the sixth value is vacuous and the seventh is the answer**,
    /// since no scene model binds a composite atlas. It is still reported rather
    /// than zeroed, because the ordering has to be visible at the call site —
    /// the alternative, a caller reaching for the **character's** atlases here,
    /// is the wrong-texels defect exactly.
    ///
    /// `None` past the end. Loop `for i in 0..scene.len`.
    #[must_use]
    pub fn part(&self, index: usize) -> Option<ScenePart<'_>> {
        let part = self.parts.get(index)?;
        Some((
            part.desc,
            &part.vertices,
            &part.indices,
            part.min,
            part.max,
            part.atlas_slot,
            part.base_texture,
            blend_state_of(part.blend),
        ))
    }

    /// Part `index`'s blend, depth rule, band and cull, as a map prop's
    /// (`crate::map_content::geometry::MapProps::part_state`): the same material read
    /// through the same rule, so a backdrop glow draws in its own band without
    /// writing depth.
    #[must_use]
    pub fn part_state(&self, index: usize) -> Option<crate::map_content::geometry::PartDrawState> {
        self.parts
            .get(index)
            .map(|part| crate::map_content::geometry::draw_state_of(part.blend))
    }

    /// Part `index`'s pass-0 stage program under the mod2x latch
    /// (`crate::part_stages`).
    #[must_use]
    pub fn part_stages(
        &self,
        index: usize,
        mod2x: bool,
    ) -> Option<Result<&crate::part_stages::PartStages, crate::part_stages::PartStagesRefusal>>
    {
        self.parts.get(index).map(|part| part.stages.get(mod2x))
    }

    /// Whether part `index` takes no haze: its model carries
    /// `CREATE_NO_HAZE` (the chapter's sky or panorama).
    #[must_use]
    pub fn part_unhazed(&self, index: usize) -> bool {
        self.gate_of(index).is_some_and(|gate| gate.unhazed)
    }

    /// Where part `index` is placed: the stand point for the character's
    /// ground decals (`stand_drawn`), the origin for everything else.
    #[must_use]
    pub fn part_offset(&self, index: usize) -> [f32; 3] {
        self.gate_of(index).map_or([0.0; 3], |gate| gate.at)
    }

    /// Whether part `index`'s model is scaled to the character
    /// (the stand-point shadow decals, `CHARACTER_SCALED`): drawn at
    /// [`Self::part_offset`] scaled by the standing character's scale.
    #[must_use]
    pub fn part_takes_character_scale(&self, index: usize) -> bool {
        self.gate_of(index).is_some_and(|gate| gate.character_scale)
    }

    /// The gate whose run holds part `index`.
    fn gate_of(&self, index: usize) -> Option<&PartGate> {
        self.gates
            .iter()
            .find(|gate| (gate.start..gate.start.saturating_add(gate.count)).contains(&index))
    }

    /// Part `index`'s picked `DX9S` technique, when its material has one
    /// (`crate::map_content::geometry::MapProps::part_dx9s`). Every Chapter 4 part has
    /// one, and the client draws it instead of the `GRSN` passes.
    #[must_use]
    pub fn part_dx9s(&self, index: usize) -> Option<&crate::dx9s_material::Dx9sTechnique> {
        self.parts
            .get(index)
            .and_then(|part| part.stages.dx9s())
            .map(AsRef::as_ref)
    }
}

/// Resolves a material's first blend op into the two states a draw needs.
///
/// **`None` for the op is not the same as op 0, and both draw opaque.** `None`
/// means the material was not in the layered dialect or did not parse, so Eden
/// has not read an op; `0` means the client's own sentinel, which disables
/// blending. Collapsing them here is safe *because* they produce the same
/// draw, and the distinction is kept upstream in `GeometryPart::blend_op`
/// where it is still recoverable.
pub(crate) fn blend_state_of(inputs: crate::geometry::BlendInputs) -> BlendState {
    let Some(op) = inputs.op else {
        return (None, None);
    };
    let sharp_cutout = inputs.sharp_cutout;
    let equation =
        eden_assets::material::blend(op).map(|row| (row.src.d3d_value(), row.dst.d3d_value()));
    let test = eden_assets::material::alpha_test(op, sharp_cutout).map(|t| {
        (
            matches!(t.func, eden_assets::material::CompareFunc::GreaterEqual),
            // The client's ALPHAREF is 0..=255; the shader wants 0..=1.
            f32::from(t.reference) / 255.0,
        )
    });
    (equation, test)
}

/// Both pregame subjects, decoded from one opening of the asset chain.
///
/// They are loaded together because opening the read-only chain twice in one
/// process opens the same container twice; they are reported **separately**
/// because a character that will not resolve says nothing about whether the
/// backdrop decoded, and the surface draws whichever half it got.
#[derive(Debug)]
pub struct PregameSubjects {
    /// The character, or the reason nothing about it is known.
    pub character: Result<CharacterGeometry, GeometryError>,
    /// The chapter's scene. Total: a chapter whose every model failed is an
    /// empty [`SceneGeometry`] carrying a reason per model.
    pub scene: SceneGeometry,
}

/// The executable beside a retail archive.
const GAME_EXE_FILE: &str = "Gw.exe";

/// The read-only asset chain, **held open** so a second decode does not pay to
/// open it again.
///
/// # Why this type exists, with the number that bought it
///
/// Opening the chain, decoding and dropping it is right for a one-shot load
/// before a window exists, and wrong the moment a running surface wants a
/// *different* character. Measured on a warm 7.9 GB container,
/// opening and decoding costs **~50 ms, of which ~45 ms is**
/// parsing the container index; the character decode
/// itself is the remaining ~5 ms. So re-opening per load is an order of
/// magnitude more expensive than the work, and holding the chain turns a
/// three-frame hitch into one comfortably inside a frame.
///
/// Nothing here re-reads what a writer has published since. This is a reader
/// with no writer beside it, so the container it opened is the container it
/// has (`eden_store::ReadOnlyProvisioning::refresh` is the caller's policy and
/// no pregame surface has a reason to take it).
#[derive(Debug)]
pub struct PregameLoader {
    /// The open chain: a retail archive alone, or the local container with
    /// one behind it. The constructor chose.
    provisioning: eden_store::ReadOnlyProvisioning,
}

impl PregameLoader {
    /// Opens a chain over a retail archive: no container, no network.
    ///
    /// **Not the only chain that draws the pregame any more.** It reads the
    /// directory record's **head** stream, which carries the runtime form. A
    /// container built by `-image` holds MFT stream 0, the download form, and
    /// `geometry::fetch_runtime_form` expands its models and
    /// skeletons, so both draw the same pregame.
    ///
    /// It requires the game installed.
    ///
    /// # Errors
    ///
    /// [`GeometryError::Source`] if the archive will not open or parse,
    /// including the retail client holding it open.
    pub fn open_legacy_archive(path: &Path) -> Result<Self, GeometryError> {
        let provisioning = eden_store::bootstrap_legacy_archive(path)
            .map_err(|error| GeometryError::Source { error })?;
        Ok(Self { provisioning })
    }

    /// Opens Eden's container at `root` with the retail archive `game_dat`
    /// behind it: **no network**, and no tokio runtime needed.
    ///
    /// The chain for the pregame and the viewer's card and scene
    /// paths. Either one alone when the other is absent: `root`
    /// with no container reads the archive alone, and `game_dat` of `None`
    /// reads the container alone. [`PregameLoader::source_name`] says which
    /// (`composite`, `gw-dat` or `local-container-by-base-id`).
    ///
    /// A container built by `-image` holds MFT stream 0, the download form,
    /// and `geometry::fetch_runtime_form` expands its models and skeletons,
    /// so the pregame draws the same from either arm (palettes within ~2e-5).
    /// Maps: stored bloated at the download write
    /// (`setup::download::ServiceForm`).
    ///
    /// The container is read by baseId through the dependency table its own
    /// provisioning record names, which `-image` and the port
    /// (`eden_store::port_legacy_archive`) write.
    /// `eden_store::DependConvertingSource`'s docs say why.
    ///
    /// **With `game_dat` named, a container that is there and cannot be used is
    /// skipped for the archive**, with one `warn` naming the reason and the
    /// remedy, and is left as it is: one an older Eden made (no usable
    /// provisioning record; `EDEN-5105`), one of an unsupported format
    /// version (`EDEN-5105`), or a corrupt one (it will not open, its record
    /// will not read, or its recorded table is missing or will not parse;
    /// `EDEN-5105`). [`PregameLoader::source_name`] then says `gw-dat`. With
    /// `game_dat` of `None` each of those is an error.
    ///
    /// `root` of `None` resolves the platform default.
    ///
    /// # Errors
    ///
    /// [`GeometryError::Source`] if `game_dat` is named and will not open; if
    /// there is neither a container nor `game_dat`; if `root` will not resolve;
    /// with `game_dat` of `None`, if the container will not open, is of an
    /// unsupported version, or has no usable provisioning record or table;
    /// and, with or without `game_dat`, if a writer is checkpointing faster
    /// than the container can be read (`GenerationChurn`).
    pub fn open_container_then_legacy(
        root: Option<&Path>,
        game_dat: Option<&Path>,
    ) -> Result<Self, GeometryError> {
        let provisioning = eden_store::bootstrap_container_then_legacy(root, game_dat)
            .map_err(|error| GeometryError::Source { error })?;
        // The skin and hair colour tables live in the archive's game executable;
        // read once per process.
        if let Some(dat) = game_dat {
            crate::geometry::load_body_colours(&dat.with_file_name(GAME_EXE_FILE));
        }
        Ok(Self { provisioning })
    }

    /// Whether this loader has no container behind it.
    ///
    /// **"No container", not "from the network".** A retail-archive chain
    /// answers `true` here; [`PregameLoader::source_name`] is what
    /// distinguishes them.
    #[must_use]
    pub fn is_network_only(&self) -> bool {
        self.provisioning.is_network_only()
    }

    /// The head source's own name: `composite`, `arenanet`, `gw-dat`, or
    /// `local-container-by-base-id`.
    #[must_use]
    pub fn source_name(&self) -> &'static str {
        self.provisioning.source_name()
    }

    /// Decodes one character out of the open chain.
    ///
    /// `card` supplies the DECODED appearance word and worn item ids, which Eden
    /// may hold. `None` falls back to `PREGAME_APPEARANCE_WORD`, the developer default,
    /// which resolves to a bare body with no worn items.
    ///
    /// # Errors
    ///
    /// As [`crate::geometry::load_character`]. A single part that will not
    /// decode is **skipped rather than raised**, so an `Err` here means
    /// nothing at all about this character is known — which is what a caller
    /// holding a character it already drew needs in order to decide to keep it.
    pub fn character(
        &self,
        card: Option<&crate::CharacterCard>,
    ) -> Result<CharacterGeometry, GeometryError> {
        let (appearance, worn) = crate::geometry::appearance_of(card);
        crate::geometry::load_summary_character(
            self.provisioning.source().as_ref(),
            appearance,
            worn,
            PREGAME_CTOR_FLAGS,
            card.is_none_or(|card| card.helm_shown),
        )
    }

    /// `card`'s character-select idle (`crate::agent_model::pregame_idle`):
    /// the same appearance and shown pieces as [`PregameLoader::character`],
    /// loaded as the world's player model so it can be posed on the clip;
    /// `seed` picks the variant. `None` when the model or its idle will not
    /// load.
    #[must_use]
    pub fn character_idle(
        &self,
        card: Option<&crate::CharacterCard>,
        seed: u32,
    ) -> Option<crate::agent_model::pregame_idle::PregameIdle> {
        let source = self.provisioning.source();
        let (appearance, worn) = crate::geometry::appearance_of(card);
        let bytes = crate::geometry::fetch(
            source.as_ref(),
            eden_assets::composite::COMPOSITE_DATA_FILE_ID,
        )
        .ok()?;
        let data = eden_assets::composite::CompositeData::parse(&bytes).ok()?;
        let worn =
            crate::geometry::shown_pieces(&data, worn, card.is_none_or(|card| card.helm_shown));
        let model = crate::agent_model::AgentModel::load(
            source.as_ref(),
            &crate::agent_model::AgentKind::Player { appearance, worn },
        )
        .ok()?;
        crate::agent_model::pregame_idle::PregameIdle::new(model, seed)
    }

    /// [`PregameLoader::character`] for an in-world player: its appearance
    /// word and the pieces it wears (the inventory doll's subject).
    ///
    /// # Errors
    ///
    /// As [`PregameLoader::character`].
    pub fn character_worn(
        &self,
        appearance: u32,
        worn: &[eden_assets::composite::resolver::WornPiece],
    ) -> Result<CharacterGeometry, GeometryError> {
        load_character(
            self.provisioning.source().as_ref(),
            appearance,
            worn.to_vec(),
            PREGAME_CTOR_FLAGS,
        )
    }

    /// `key` as the world draws it (`AgentModel`: per-part draw states and
    /// stage programs, a player's cape), for a UI doll that must match the
    /// world's agent.
    ///
    /// # Errors
    ///
    /// As [`crate::agent_model::AgentModel::load`].
    pub fn agent_model(
        &self,
        key: &crate::agent_model::ModelKey,
    ) -> Result<crate::agent_model::AgentModel, crate::agent_model::AgentModelError> {
        crate::agent_model::AgentModel::load_key(self.provisioning.source().as_ref(), key)
    }

    /// An NPC model for a UI doll: `skeleton_file` alone (`parts` empty) or
    /// with its parts (a hero), as [`crate::geometry::load_npc_character`].
    #[must_use]
    pub fn npc_character(&self, skeleton_file: u32, parts: &[u32]) -> CharacterGeometry {
        crate::geometry::load_npc_character(
            self.provisioning.source().as_ref(),
            skeleton_file,
            parts,
        )
    }

    /// Decodes one chapter's scene out of the open chain, **without touching
    /// the character**.
    ///
    /// [`PregameLoader::character`]'s sibling, and it exists for the same
    /// reason: a running surface that switches chapters wants the scene half
    /// and nothing else. Going through [`PregameLoader::subjects`] for it would
    /// decode a character the caller already has and, if it then loaded it,
    /// upload a second copy of its composite atlases — which are never freed.
    ///
    /// Total: a chapter whose every model failed is an empty [`SceneGeometry`]
    /// carrying a reason per model, exactly as [`load_scene`] defines.
    #[must_use]
    pub fn scene(&self, chapter_pref: u32) -> SceneGeometry {
        load_scene(self.provisioning.source().as_ref(), chapter_pref)
    }

    /// The chapter's drawn models' particle clouds
    /// and cloth ([`crate::scene::effects::load_scene_effects`]) on the open
    /// chain.
    #[must_use]
    pub fn scene_effects(
        &self,
        chapter_pref: u32,
        policy: ScenePolicy,
    ) -> crate::props::effects::PropEffects {
        crate::scene::effects::load_scene_effects(
            self.provisioning.source().as_ref(),
            chapter_pref,
            policy,
        )
    }

    /// `/litecensus`' census of map file `file_id` (0: none) for
    /// `map_id`, read from the open chain
    /// ([`crate::qol::lite_census::census_one`]).
    #[must_use]
    pub fn lite_census(&self, map_id: u32, file_id: u32) -> crate::qol::lite_census::Census {
        let bytes = (file_id != 0)
            .then(|| crate::geometry::fetch(self.provisioning.source().as_ref(), file_id).ok())
            .flatten();
        crate::qol::lite_census::census_one(map_id, file_id, bytes.as_deref(), true)
    }

    /// Chapter `chapter_pref`'s water ([`crate::scene::water`]) on
    /// the open chain; `None` for a chapter without one.
    #[must_use]
    pub fn water(&self, chapter_pref: u32) -> Option<crate::scene::water::PregameWater> {
        crate::scene::water::pregame_water(self.provisioning.source().as_ref(), chapter_pref)
    }

    /// [`crate::scene::placement::character_placement`] on the open chain.
    #[must_use]
    pub fn character_placement(&self, chapter_pref: u32) -> Option<crate::CharacterPlacement> {
        crate::character_placement(self.provisioning.source().as_ref(), chapter_pref)
    }

    /// The chapter's login camera, playing from its start
    /// ([`crate::director_track`]); `None` for Chapters 2–4.
    #[must_use]
    pub fn director_track(&self, chapter_pref: u32) -> Option<crate::DirectorTrack> {
        crate::director_track(self.provisioning.source().as_ref(), chapter_pref)
    }

    /// Decodes both pregame subjects out of the open chain.
    ///
    /// The two halves fail independently, for the reason
    /// [`PregameSubjects`] gives.
    #[must_use]
    pub fn subjects(
        &self,
        chapter_pref: u32,
        card: Option<&crate::CharacterCard>,
    ) -> PregameSubjects {
        PregameSubjects {
            character: self.character(card),
            scene: load_scene(self.provisioning.source().as_ref(), chapter_pref),
        }
    }
}

/// [`load_scene`]'s drawn model (`file_id` at draw-list step `(list,
/// condition)`): decoded into `out.parts`, its light animation and pose
/// added, its gate recorded; the outcome either way.
fn draw_scene_model(
    source: &dyn AssetSource,
    out: &mut SceneGeometry,
    desc: &SceneDesc,
    chapter_pref: u32,
    (file_id, list, condition): (u32, DrawList, DrawCondition),
    at: Option<[f32; 3]>,
    role: ModelRole,
) -> SceneModelOutcome {
    let start = out.parts.len();
    match decode_scene_model(source, file_id, &mut out.parts) {
        Ok((geosets, lights, rig, animated)) => {
            // Its light animation, on its own clock
            // (sequence 0, at the chapter's animation rate).
            let skeleton = (!animated.1.is_empty())
                .then(|| rig.skeleton.clone())
                .flatten();
            out.light_anims.add(
                file_id,
                animated,
                skeleton.as_deref(),
                crate::scene::pregame_time_scale(chapter_pref, file_id),
                out.omni.len(),
            );
            // Posed per frame when it moves or turns.
            let models = out.animation.model_count();
            let parts = out.parts.get(start..).unwrap_or_default();
            if out
                .animation
                .add_model(file_id, parts, rig, (start, false))
                .is_some()
            {
                out.animation
                    .place_root(file_id, models, PoseMatrix::IDENTITY);
            }
            // The run this model just appended, with the gate the draw
            // list gives it. Recorded here rather than derived later
            // from `geosets`: this is the only place the range is a
            // fact rather than a reconstruction.
            out.gates.push(PartGate {
                start,
                count: out.parts.len().saturating_sub(start),
                list,
                condition,
                unhazed: model_create_flags(desc, file_id) & CREATE_NO_HAZE != 0,
                at: at.unwrap_or([0.0; 3]),
                character_scale: takes_character_scale(chapter_pref, file_id),
            });
            tracing::info!(
                file_id,
                role = role_name(role),
                geosets,
                omni_lights = lights.len(),
                "scene model drawn at identity"
            );
            out.omni.extend(lights);
            SceneModelOutcome {
                file_id,
                role: role_name(role),
                geosets,
                skipped: None,
            }
        }
        Err(reason) => SceneModelOutcome {
            file_id,
            role: role_name(role),
            geosets: 0,
            skipped: Some(reason),
        },
    }
}

/// Decodes one chapter's drawable scene models out of `source`.
///
/// Total: there is no failure mode that is not a [`SceneModelOutcome`]. The
/// source seam is the whole reason this is separate from
/// [`PregameLoader::subjects`] — a test drives it with an in-process
/// [`AssetSource`] serving known-good bytes, with no container, no runtime and
/// no network.
#[must_use]
pub fn load_scene(source: &dyn AssetSource, chapter_pref: u32) -> SceneGeometry {
    let desc = crate::scene::pregame_scene(chapter_pref);

    // The draw list's ORDER is the algorithm, so it is walked as it is and
    // never sorted. An empty list is `DrawOrder::Unlisted` -- the chapter's
    // per-frame update is not known -- and the creation order is the available
    // approximation, not a licence to reorder.
    //
    // Each id is carried with the list and condition of the FIRST step that
    // names it, which is the same "first row wins" rule the role below uses
    // and for the same reason: a repeated id is additional instances of one
    // model, not a second model with its own gate. On the `Unlisted` fallback
    // there are no steps to read, so every model is unconditional and primary
    // -- the creation order approximated, with the gate approximated the same
    // way.
    //
    // **Keyed on the variant, not on emptiness.** `DrawOrder::Listed(&[])`
    // is an empty list too, and means the opposite of `Unlisted`: the chapter
    // appends nothing, so the creation-order fallback must not draw every
    // model.
    let ordered: Vec<(u32, DrawList, DrawCondition)> = if matches!(desc.draw, DrawOrder::Unlisted) {
        desc.models
            .iter()
            .map(|model| (model.file_id, DrawList::Primary, DrawCondition::Always))
            .collect()
    } else {
        desc.draw
            .steps()
            .iter()
            .map(|step| (step.file_id, step.list, step.condition))
            .collect()
    };

    // **Every id this loop will ask for, asked for now, in this order.**
    // The decode below still reads one model at a time; what changes is that
    // the requests are already outstanding when it starts, so a chapter costs
    // one round trip instead of one per model. The order is the draw order
    // because `NetworkSource` answers a batch in submission order, which is
    // what lets the first model decode while the rest are still arriving.
    //
    // **Role-gated, exactly as the loop is.** A model `not_drawn` refuses is
    // never fetched, so warming it would spend bandwidth to remove a latency
    // nobody pays. Deduplicated by `with_prefetch` itself, which keeps the
    // order.
    // The stand-point model leads the batch: the stand point (where
    // the `Prop` decals are placed) is read inside it, so it costs no round
    // trip of its own. A `Prop` model is warmed whether or not the stand
    // point then reads.
    let placement = crate::scene::placement::placement_model(chapter_pref);
    let warm: Vec<AssetId> = placement
        .into_iter()
        .chain(
            ordered
                .iter()
                .map(|(file_id, _, _)| *file_id)
                .filter(|file_id| {
                    let role = model_role(&desc, *file_id);
                    not_drawn(role).is_none() || role == ModelRole::Prop
                }),
        )
        // The bird model, which the rig's role does not warm.
        .chain(birds::bird_model(chapter_pref))
        .map(|file_id| AssetId::from_raw(u64::from(file_id)))
        .collect();

    let mut out = SceneGeometry {
        ambient: chapter_ambient(&desc),
        animation: crate::props::animation::PropAnimation::scene(),
        ..SceneGeometry::default()
    };
    eden_store::with_prefetch(source, warm, |source| {
        let stand = crate::character_placement(source, chapter_pref).map(|p| p.position);
        for (file_id, list, condition) in ordered {
            // Once per DISTINCT id. The repeats in a draw list are additional
            // *instances*, and an instance is distinguished from its original only
            // by a per-frame transform this path does not have -- so uploading the
            // same geometry a second time would draw a second copy in exactly the
            // same place, at exactly the same cost, for no pixels.
            if out.models.iter().any(|seen| seen.file_id == file_id) {
                continue;
            }

            let role = model_role(&desc, file_id);
            let at = stand_drawn(role, stand);

            let outcome = if let Some(reason) = not_drawn(role).filter(|_| at.is_none()) {
                tracing::info!(
                    file_id,
                    role = role_name(role),
                    reason,
                    "scene model skipped"
                );
                SceneModelOutcome {
                    file_id,
                    role: role_name(role),
                    geosets: 0,
                    skipped: Some(reason),
                }
            } else {
                draw_scene_model(
                    source,
                    &mut out,
                    &desc,
                    chapter_pref,
                    (file_id, list, condition),
                    at,
                    role,
                )
            };
            out.models.push(outcome);
        }

        // The ten birds, after every other model (their row and
        // parts come last; `scene/geometry/birds.rs`).
        birds::load_birds(source, &desc, chapter_pref, &mut out);

        // After every model, not per model: two backdrops can name one texture, and
        // the decode is keyed on the id rather than on the model that reached it
        // first. It warms its own batch, because a texture id is not knowable
        // until the model naming it has decoded.
        out.textures = load_base_textures(source, &out.parts, true);
    });

    let (min, max) = out.union_bounds().unwrap_or_default();
    tracing::info!(
        chapter = ?desc.chapter,
        models_drawn = out.drawn_models(),
        models_skipped = out.skipped_models(),
        parts = out.len(),
        ambient = ?out.ambient,
        omni_lights = out.omni.len(),
        textures = out.textures.len(),
        min = ?min,
        max = ?max,
        "pregame scene geometry decoded"
    );
    out
}

/// Decodes one scene model's parts into `parts` and reads the omni lights it
/// declares, or says why it drew nothing.
///
/// Lights read from the raw bytes of a model served in the download form light
/// nothing.
///
/// Lights only for a model that DREW: a model that did not decode lights
/// nothing, which keeps a half-decoded chapter from lighting itself with a
/// model it is not drawing.
fn decode_scene_model(
    source: &dyn AssetSource,
    file_id: u32,
    parts: &mut Vec<GeometryPart>,
) -> Result<
    (
        usize,
        Vec<SceneOmniLight>,
        crate::props::animation::ModelRig,
        ModelLightTables,
    ),
    &'static str,
> {
    let form = fetch_runtime_form(source, file_id).map_err(|error| error.reason())?;
    // The backdrop and its props are posed, not only placed: every Chapter 3
    // and 4 scene model carries a `0x0FA1`, and
    // 164364 (Chapter 3's swordfish, geoset 13, 27 groups), 229377, 229431,
    // 301007, 301016 and 301026 move in sequence 0. The rig (no cloth, no
    // effects, no hidden geosets: the parts are the same) keeps the skeleton
    // and the group tables for [`SceneGeometry::animation`]; the parts still
    // decode at the rest pose (`None`).
    let mut rig = crate::props::animation::ModelRig::default();
    let geosets = decode_model_parts(source, file_id, &form, None, parts, Some(&mut rig))?;
    // One material parse feeds the omni list and the animation.
    let section = material_section_in(&form);
    let omni = section
        .as_ref()
        .map_or_default(|section| omni_lights_of(&form, section));
    let animated = section.map_or_default(|section| (section.lights, section.light_anims));
    Ok((geosets, omni, rig, animated))
}

/// A model's whole light table and its mdl light anim records.
type ModelLightTables = (
    Vec<eden_assets::material::ModelLight>,
    Vec<eden_assets::material::LightAnim>,
);

/// The model flags the chapter gives one file id, from the first row that
/// names it ([`model_role`]'s rule); `0` for an id it does not create.
fn model_create_flags(desc: &SceneDesc, file_id: u32) -> u32 {
    desc.models
        .iter()
        .find(|model| model.file_id == file_id)
        .map_or(0, |model| model.create_flags)
}

/// The role the chapter created one file id for.
///
/// **The FIRST row that names it.** A chapter can list one id twice with two
/// roles — Chapter 1's `386736` is both the bird rig and its ten instances —
/// and taking the first is what makes the reason reported the reason the model
/// was *created* for. Both of those are skipped either way.
///
/// Extracted so the warm list and the decode loop cannot disagree about which
/// ids are going to be fetched: a warm list built on a different rule would
/// download models nothing draws.
pub(crate) fn model_role(desc: &SceneDesc, file_id: u32) -> ModelRole {
    desc.models
        .iter()
        .find(|model| model.file_id == file_id)
        .map_or(ModelRole::Unspecified, |model| model.role)
}

/// Decodes every distinct base texture the decoded parts name.
///
/// **`pub(crate)` because [`crate::geometry`] decodes a CHARACTER's base
/// textures through this same walk**, and for the reason that module gives for
/// sharing `load_model_parts` and `load_rgba`: a part naming a `.dat` id it
/// wants expanded to `R8G8B8A8` is one operation, and a second copy of it would
/// be a second chance to key the de-duplication on the part rather than on the
/// id. It reads `GeometryPart::base_texture` and nothing about a scene.
///
/// One [`SceneTexture`] per **distinct** `.dat` file id, in first-named order.
/// Chapter 1's backdrop names 31 table entries across 22 materials and six of
/// its materials share one detail image, so de-duplicating here is what stops
/// the same texels being decoded and uploaded several times — and it is keyed
/// on the id precisely because the id is what a part names.
///
/// **Total: every failure yields no texture for that id, and nothing else.**
/// The part that named it then draws untextured, exactly as a part naming no
/// texture at all does. Three distinct causes reach this and none is a defect
/// in this crate: an id that is not in the archive; an id that resolves to
/// something that is **not an ATEX**; and an ATEX whose dimensions or format
/// the decoder refuses. They are counted together and logged once, because the log line
/// beside each one already carries what it was.
///
/// The walk is `Vec::contains` over ids rather than a set: the list is bounded
/// by the number of *layer-0 references in one chapter* — 24 on Chapter 1 —
/// and a `BTreeSet` here would order the decodes by id instead of by the
/// chapter's own draw order, which is the order the log should read in.
///
/// `programs`: also every texture the part's material programs name
/// (`MaterialStages::texture_ids`: the stage program's other layers, its later
/// passes, its `DX9S` technique), as a map prop's are
/// (`crate::map_content::geometry`). The pregame scene draws those programs, and a
/// layer missing here refuses its whole program (`eden-cli` `stage_map`). A
/// pregame character's parts draw theirs too (`true`); a UI doll's NPC keeps
/// its base textures alone (`false`).
pub(crate) fn load_base_textures(
    source: &dyn AssetSource,
    parts: &[GeometryPart],
    programs: bool,
) -> Vec<SceneTexture> {
    let mut wanted: Vec<u32> = Vec::new();
    for part in parts {
        let program_ids = programs
            .then(|| part.stages.texture_ids())
            .into_iter()
            .flatten();
        for file_id in part.base_texture.into_iter().chain(program_ids) {
            if !wanted.contains(&file_id) {
                wanted.push(file_id);
            }
        }
    }

    let (out, refused) = decode_base_textures(source, wanted);
    tracing::info!(
        textures = out.len(),
        refused,
        parts = parts.len(),
        "pregame scene base textures decoded"
    );
    out
}

/// Decodes each of `wanted` to `R8G8B8A8`, in the order given, and says how
/// many were refused.
///
/// **Split out of [`load_base_textures`] so that [`crate::map_content::geometry`] can
/// reach it without holding a `&[GeometryPart]`.** A map's props are decoded
/// once per distinct *model* and then baked once per *instance*, so the ids are
/// known from the model cache — 250 of them on Divine Coast — while the parts
/// are the 1,974 baked copies. Walking the parts would ask the same question
/// eight times over and key nothing differently.
///
/// **It emits no event**, because the two callers count different populations
/// and a shared line would have to name one of them wrongly. Each logs its own.
///
/// **Total: every failure yields no texture for that id, and nothing else.**
/// The part that named it then draws untextured, exactly as a part naming no
/// texture at all does. Three distinct causes reach this and none is a defect
/// in this crate: an id that is not in the archive; an id that resolves to
/// something that is **not an ATEX**; and an ATEX whose dimensions or format
/// the decoder refuses.
///
/// **`wanted` must already be de-duplicated.** This function does not do it, so
/// that the caller's de-duplication is keyed on the id where the caller can see
/// it — a duplicate here would decode and upload the same texels twice rather
/// than being silently absorbed.
pub(crate) fn decode_base_textures(
    source: &dyn AssetSource,
    wanted: Vec<u32>,
) -> (Vec<SceneTexture>, usize) {
    let began = std::time::Instant::now();
    let count = u64::try_from(wanted.len()).unwrap_or(u64::MAX);
    let out = decode_base_textures_untimed(source, wanted);
    let wall = u64::try_from(began.elapsed().as_nanos()).unwrap_or(u64::MAX);
    DECODE_TOTALS[0].fetch_add(wall, std::sync::atomic::Ordering::Relaxed);
    DECODE_TOTALS[1].fetch_add(count, std::sync::atomic::Ordering::Relaxed);
    out
}

/// [`decode_base_textures`]' wall nanoseconds and textures asked for, summed
/// over the process (measurement only).
static DECODE_TOTALS: [std::sync::atomic::AtomicU64; 2] =
    [const { std::sync::atomic::AtomicU64::new(0) }; 2];

/// Scene-texture decode totals so far: wall time spent in the (threaded)
/// decoder, and how many textures it was asked for.
#[must_use]
pub fn texture_decode_totals() -> (std::time::Duration, u64) {
    let [wall, count] = DECODE_TOTALS
        .each_ref()
        .map(|n| n.load(std::sync::atomic::Ordering::Relaxed));
    (std::time::Duration::from_nanos(wall), count)
}

fn decode_base_textures_untimed(
    source: &dyn AssetSource,
    wanted: Vec<u32>,
) -> (Vec<SceneTexture>, usize) {
    // The whole list, asked for before the first decode. These ids are not
    // knowable earlier -- a base texture is named by a material inside a model
    // that has to be decoded first -- so this is a second batch rather than
    // part of the models'. Chapter 1 names 24 of them.
    let warm: Vec<AssetId> = wanted
        .iter()
        .map(|file_id| AssetId::from_raw(u64::from(*file_id)))
        .collect();

    eden_store::with_prefetch(source, warm, |source| {
        // Decoded side by side (a map's prop textures were ~300 ms of its
        // load in one thread), then taken in `wanted` order.
        let threads = std::thread::available_parallelism().map_or(1, std::num::NonZeroUsize::get);
        let per_thread = wanted.len().div_ceil(threads).max(1);
        let images: Vec<Option<_>> = std::thread::scope(|scope| {
            let workers: Vec<_> = wanted
                .chunks(per_thread)
                .map(|run| {
                    scope.spawn(move || {
                        run.iter()
                            .map(|&file_id| load_scene_image(source, file_id))
                            .collect::<Vec<_>>()
                    })
                })
                .collect();
            workers
                .into_iter()
                .flat_map(|worker| {
                    worker
                        .join()
                        .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
                })
                .collect()
        });
        let mut out = Vec::new();
        let mut refused = 0usize;
        for (file_id, image) in wanted.into_iter().zip(images) {
            let Some(image) = image else {
                refused = refused.saturating_add(1);
                tracing::warn!(
                    file_id,
                    "scene texture skipped: the id did not resolve to a decodable ATEX, \
                 so the parts naming it draw untextured"
                );
                continue;
            };
            out.push(SceneTexture::new(file_id, image));
        }
        (out, refused)
    })
}

/// The chapter's own ambient colour, or `None` when it sets none.
///
/// **The GLOBAL zone:** a model's own lights are in it, so they and the
/// chapter's global ambient are two sources feeding *one* zone. An
/// environment-zone ambient (Chapters 3 and 4 have one) belongs to a zone the
/// models are not in, and taking it would light the backdrop with a number the
/// client never applies to it.
fn chapter_ambient(desc: &SceneDesc) -> Option<[f32; 3]> {
    desc.lights_in(LightZone::Global)
        .find_map(|light| light.ambient)
        .map(eden_assets::pregame::Ambient::rgb)
}

/// The omni lights declared by one model file's `0x0FA0` geometry chunk.
///
/// **`form` is the runtime form** ([`crate::geometry::fetch_runtime_form`]),
/// and the type says so: a model served in the `0x0BB8` download form, read
/// raw, lights nothing. [`load_scene`] hands it the form it already decoded
/// the parts from: one fetch, one expansion.
///
/// A free function over bytes so the decode is provable with no archive, no
/// runtime and no network — the same seam the role gate is proved through.
///
/// Total: every failure yields no lights. A model that will not decode its
/// lights still draws, unlit by itself, which is the failure policy applied to
/// a light rather than to a mesh.
///
/// [`decode_scene_model`] parses once for the omni list and the light
/// animation; this wrapper is the tests' seam.
#[cfg(test)]
fn omni_lights_in(form: &RuntimeForm) -> Vec<SceneOmniLight> {
    material_section_in(form).map_or_default(|section| omni_lights_of(form, &section))
}

/// The model's geometry-chunk material section (its lights and
/// their animation), or `None` when it will not decode.
fn material_section_in(form: &RuntimeForm) -> Option<MaterialSection> {
    let bytes: &[u8] = form;
    let chunks = MapChunks::parse(bytes).ok()?;

    let mut geometry: Option<&[u8]> = None;
    let mut texture_names = 0u32;
    for chunk in chunks.iter() {
        match raw_chunk_id(chunk.id) {
            GEOMETRY_CHUNK_ID => geometry = Some(chunk.bytes),
            TEXTURE_TABLE_CHUNK_ID => {
                texture_names = chunk
                    .bytes
                    .get(..4)
                    .and_then(|head| <[u8; 4]>::try_from(head).ok())
                    .map_or(0, u32::from_le_bytes);
            }
            _ => {}
        }
    }

    MaterialSection::parse(geometry?, texture_names).ok()
}

/// [`omni_lights_in`] over an already parsed `section` of `form`.
fn omni_lights_of(form: &RuntimeForm, section: &MaterialSection) -> Vec<SceneOmniLight> {
    // `as_omni` drops a directional record rather than manufacturing a
    // position for it. No retail model declares one; a file that did would
    // contribute nothing here rather than a light in an invented place.
    // Positions go through their owning transform first (`scene::placement`).
    let placed = crate::scene::placement::placed_light_vectors(form, &section.lights);
    section
        .lights
        .iter()
        .enumerate()
        .filter_map(|(i, light)| {
            let vector = placed.as_ref().and_then(|p| p.get(i)).copied();
            let light = eden_assets::material::ModelLight {
                vector: vector.unwrap_or(light.vector),
                ..*light
            };
            // The client uses the record's colour bytes as they are, so they
            // are B, G, R like every other light's (`device_rgb`).
            light.as_omni().map(|(at, colour, intensity, cutoff)| {
                (
                    at,
                    eden_assets::pregame::device_rgb(colour),
                    intensity,
                    cutoff,
                )
            })
        })
        .collect()
}

/// Reassembles a chunk record's 32-bit id from its decoded fields.
///
/// `eden-assets` splits the raw id into `(baseId, variant, stage)` because the
/// **map** chunk space needs the split; a model's chunk ids are compared whole,
/// so this puts it back — the same reconstruction `geometry.rs` and
/// `mesh_picture_tests` perform, and for the same reason.
fn raw_chunk_id(id: eden_assets::map::ChunkId) -> u32 {
    id.base.id() | (u32::from(id.variant) << 24) | (u32::from(id.stage) << 28)
}

/// Why a model with this role is not uploaded, or `None` if it is.
///
/// The split is *"is this backdrop geometry the client draws where the asset
/// puts it?"* — which is the only case placement is free for. Everything else
/// gets its transform from the model's action coordinates per frame, is not geometry at
/// all, or is released before the first frame.
pub(crate) const fn not_drawn(role: ModelRole) -> Option<&'static str> {
    match role {
        // Baked layout, placed at the origin, in the draw list.
        ModelRole::Backdrop | ModelRole::SlowSky | ModelRole::Unspecified => None,
        ModelRole::BirdRig => {
            Some("a bird flight-path rig: animated to be sampled, not to be seen")
        }
        ModelRole::BirdInstance | ModelRole::Prop => Some(
            "placed per frame from the model's action coordinates, which needs the pose \
             evaluator",
        ),
        ModelRole::CameraTrack => Some("a baked camera track, not drawable geometry"),
        ModelRole::StandPoints => Some("a stand-point source: sampled for coordinates, not drawn"),
        ModelRole::CreatedAndReleased => Some("created and released inside the map's load"),
    }
}

/// One word for a role, so this crate's report can cross to a crate that may
/// not name `ModelRole`.
const fn role_name(role: ModelRole) -> &'static str {
    match role {
        ModelRole::Backdrop => "backdrop",
        ModelRole::BirdRig => "bird rig",
        ModelRole::BirdInstance => "bird instance",
        ModelRole::CameraTrack => "camera track",
        ModelRole::StandPoints => "stand points",
        ModelRole::SlowSky => "slow sky",
        ModelRole::Prop => "prop",
        ModelRole::CreatedAndReleased => "created and released",
        ModelRole::Unspecified => "unspecified",
    }
}

// The ten birds' load.
mod birds;

#[cfg(test)]
#[allow(
    clippy::indexing_slicing,
    reason = "the light fixtures index a 0x54 header and a 0x1C record at the \
              offsets this module's own decode reads them from; an out-of-range \
              index here would be a bug in the TEST"
)]
mod tests;
