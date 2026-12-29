//! One map's water, decoded and turned into what a renderer can draw.
//!
//! # Why this crate and not the renderer
//!
//! `eden-render` may name `eden-assets` only for the declared seam set,
//! and neither `WaterRecord` nor `WindRecord`
//! is in it. So the disc, the colours and the flow direction are resolved here,
//! where naming `eden_assets::map::sky` is ordinary, and what crosses into the
//! renderer is a handful of scalars and one decoded texture.
//!
//! # ⚠ THE DISC IS NOT BUILT HERE, AND THAT IS NOT SYMMETRY WITH THE SKY
//!
//! [`crate::map_content::sky`] returns the shell's vertex and index bytes, because
//! `eden_assets::map::sky_shell` builds it and this crate may name
//! `eden-assets`. **Water's generator lives in `eden_render::water::disc`, and
//! `eden-client` has no `eden-render` edge at all** — measured off
//! `crates/eden-client/Cargo.toml`, which names `eden-core`, `eden-store`,
//! `eden-assets`, `eden-text`, `eden-locale`, `eden-portal`, `eden-account`,
//! `eden-container`, `eden-compress` and `eden-compat`, and not `eden-render`.
//!
//! So this module cannot call `build_water_disc`, and it does not duplicate it
//! either: **the composition root builds the disc.** `eden-cli` is the one
//! crate that names both sides, and the three lines it needs are
//!
//! ```text
//! let placement = PlanePlacement::game_water(0.0)?; // eden_render
//! let disc = build_water_disc(WATER_DISC_RADIUS, &placement)?;
//! let mesh = pass.upload(disc.vertices, disc.indices)?;
//! ```
//!
//! **The radius is the client's own constant and takes no input from the map**
//! — `eden_render::water::disc::WATER_DISC_RADIUS`, 33941 — so nothing about
//! the geometry depends on anything in this file, which is what makes the
//! split cost nothing. `MapWater` is the parameters; the disc is geometry the
//! renderer already owns. `crate::map_content::sky`'s own tests note the same division
//! for the sky: a test that draws the real shell through the real pass belongs
//! in `eden-cli`.
//!
//! # ⚠ Two different sixes
//!
//! **The water is `Environment` (`baseId 9`) sub-record tag 6**, the 57-byte
//! the environment's water record `eden_assets::map::sky` decodes. The top-level chunk
//! *named* `Water` (`baseId 6`, `eden_assets::map::water_shore`) is a
//! reflection-detail flag and 32 noise textures, and carries **no water at
//! all**. This module reads the first and never touches the second.
//!
//! # What is drawn, and what is deliberately absent
//!
//! Zone selection: [`WaterZones`] blends the volumes' records at the look-at point and the map
//! viewer applies it every frame (`eden-cli` `map_view::upload::zone_water`). [`surface`] keeps a
//! map whose defaults record draws nothing but whose volumes select water (map 388994), and the
//! viewer draws the surface only where the blend is drawn. Every volume is weighed by its own
//! shape, a polygon's too ([`crate::map_content::sky::ZoneShape`]).
//!
//! Absent, each for a reason:
//!
//! * **The perturbation texture.** `WaterRecord::perturb_texture` resolves the
//!   same way and is not fetched, because the pass has nothing to distort with
//!   it: stage 0 feeds only the `texbem` on the reflection, and Eden renders no
//!   reflection. Resolving it would be a decoded image with no consumer.
//!   `eden_render::water`'s module docs carry the argument.
//! * **`mode`.** Character VFX only (which liquid you splash in): the renderer
//!   ignores it.

use eden_assets::map::{
    ChunkTag, MapChunks,
    sky::{EnvironmentChunk, StringIndex, WaterRecord, WaterTechnique, WindRecord},
    terrain_textures::TerrainTextureTable,
};
use eden_assets::texture::{AtexImage, DEFAULT_DIMENSION_CAP, expand_into};
use eden_store::AssetSource;

use crate::geometry::fetch;

/// The largest decoded water texture this module will produce, in bytes.
///
/// The same cap and the same argument as [`crate::map_content::sky`]'s: `AtexImage`
/// bounds a *dimension*, not a total, and a hostile header must be refused
/// before the allocation rather than by whatever runs out of memory first.
const MAX_WATER_TEXTURE_BYTES: u64 = 16 * 1024 * 1024;

/// The flow direction the client falls back to when the map authors no wind.
///
/// The client starts the flow from this pair: a unit vector at 45°. It is a
/// real fallback rather than a zero, because a zero flow would freeze both
/// scrolling layers rather than leave them drifting.
pub const DEFAULT_FLOW: [f32; 2] = [0.707_106_77, 0.707_106_77];

/// One map's water, ready for `eden_render::water::WaterPass`.
#[derive(Clone, PartialEq, Debug)]
pub struct MapWater {
    /// **The plane's height, negated**.
    ///
    /// Feed it, with [`MapWater::bob_amplitude`], to
    /// `eden_render::water::disc::WaterBob::sea_level`, whose result is the
    /// `plane_z` the frame carries. The minus is the client's: the sea is at `2·sum·amplitude −
    /// base_height`.
    pub base_height: f32,
    /// Half the peak vertical swing.
    pub bob_amplitude: f32,
    /// Which of the client's four materials this map's floats select.
    ///
    /// It picks the per-technique work around the one programmable pass Eden
    /// draws: technique 1 ([`WaterTechnique::Pattern`]) puts the animated
    /// noise frame ([`MapWater::noise_textures`], [`NoisePhase`]) in the
    /// perturb slot; 2 to 4 scroll the map's perturb layer; 4 adds the
    /// glitter pass (not drawn).
    pub technique: WaterTechnique,
    /// The **body** colour as straight RGBA in `0..=1`.
    pub pattern: [f32; 4],
    /// The reflection tint as straight RGBA in `0..=1`, whose alpha scales the
    /// Fresnel coverage.
    ///
    /// **The authored value, unclamped.** The client clamps this alpha to `[1, 254]/255` before
    /// upload, and `eden_render::water::WaterShading::new` is where that happens — in the
    /// constructor the renderer requires, so it cannot be skipped. Clamping here as well would put
    /// two copies of one rule in two crates.
    pub absorption: [f32; 4],
    /// The pattern layer's UV scale.
    pub pattern_uv_scale: f32,
    /// The pattern layer's scroll speed.
    pub pattern_scroll_speed: f32,
    /// The Fresnel constant.
    pub fresnel_const: f32,
    /// The perturbation (du/dv) layer's UV scale.
    pub perturb_uv_scale: f32,
    /// The perturbation layer's scroll speed.
    pub perturb_scroll_speed: f32,
    /// The bump-env scale (drawn times `0.04`).
    pub bump_env_scale: f32,
    /// The water record's flags: what the reflection draws besides the sky -- bit 0 agents, 1
    /// props, 2 terrain.
    pub reflect_flags: u32,
    /// Whether the client renders the reflection at all (`technique != 0 && absorption.A != 0 &&
    /// pattern.A != 0xFF`).
    pub reflected: bool,
    /// The perturbation (du/dv) layer, decoded to RGBA8; `None` when it does
    /// not resolve (the shader then takes no offset).
    pub perturb_texture: Option<WaterTexture>,
    /// The map's 32 noise frames (the `Water` chunk's noise list, as-is, in
    /// list order; [`noise_fallback`] where none loads): technique 1's perturb
    /// slot shows frame [`NoisePhase::frame`]. Empty until
    /// [`load_map_water`] fills it.
    pub noise_textures: Vec<WaterTexture>,
    /// The flow direction: a unit vector derived from the map's **wind**.
    ///
    /// It is not in the water record, which is why a caller holding only a `WaterRecord`
    /// cannot produce it. See [`flow_direction`].
    pub flow: [f32; 2],
    /// The pattern layer, decoded to RGBA8. `None` when the map authors no
    /// pattern name, or when the name will not resolve or decode.
    ///
    /// `eden_render::water::WaterPass` binds the client's own 1×1 **opaque** black in its place, as
    /// the client does for a null name — and which is *not* the transparent black the sky uses.
    pub pattern_texture: Option<WaterTexture>,
    /// The map's shore foam ribbons (`baseId 16`), or `None` with no chains.
    ///
    /// Carried here because the ribbons ride this water's sea level and draw in the band right
    /// after it. ⚠ **A map whose water does not draw loses its shore** — 7 of the 217 shore maps on
    /// the 361-map archive (`map_content::shore` survey).
    pub shore: Option<crate::map_content::shore::MapShore>,
    /// The environment volumes' water blend ([`MapWater::zoned`]); empty on a
    /// map whose volumes select no water.
    pub zones: WaterZones,
    /// The textures of every record [`WaterZones::records`] names, for the
    /// winner a lookup reports.
    pub variants: Vec<WaterVariant>,
    /// The map's wind, which [`MapWater::zoned`] rebuilds the flow from.
    pub wind: Option<WindRecord>,
    /// The record's `mode` (`0..4`): the liquid a character wades in
    /// ([`crate::wading`]).
    pub mode: u8,
    /// Whether THIS record draws ([`is_drawn`]). Always true from
    /// [`MapWater::new`]; false for a map's defaults record that draws
    /// nothing while one of its volumes selects water that does
    /// ([`load_map_water`]): such a surface draws only where
    /// [`MapWater::zoned`]'s blend is drawn.
    pub drawn: bool,
}

/// One decoded water texture: level 0, RGBA8, row-major.
///
/// ⚠ **Identical in shape to [`crate::map_content::sky`]'s `SkyTexture`, and that is a
/// duplicate rather than a design.** Both are the three things
/// `eden_render`'s `set_*` doors take. They are not unified: `map_content::sky` owns
/// its type, and sharing one is a change to both modules.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct WaterTexture {
    /// Level 0's width in texels.
    pub width: u32,
    /// Level 0's height in texels.
    pub height: u32,
    /// `width * height * 4` bytes.
    pub rgba: Vec<u8>,
}

impl MapWater {
    /// Builds the disc and carries the record's scalars across, with no
    /// texture resolved.
    ///
    /// `wind` is the map's wind record, or `None` on a map that authors none;
    /// see [`flow_direction`].
    ///
    /// # Errors
    ///
    /// `None` when the record draws nothing — see [`is_drawn`]. Every other
    /// input produces water, because every other input does in the client.
    #[must_use]
    pub fn new(water: WaterRecord, wind: Option<WindRecord>) -> Option<Self> {
        is_drawn(water).then(|| Self::ungated(water, wind))
    }

    /// [`MapWater::new`] without its [`is_drawn`] gate: a map whose DEFAULTS
    /// record draws nothing but whose volumes select water that does
    /// ([`load_map_water`]); [`MapWater::drawn`] says which.
    fn ungated(water: WaterRecord, wind: Option<WindRecord>) -> Self {
        Self {
            drawn: is_drawn(water),
            mode: water.mode,
            base_height: water.base_height,
            bob_amplitude: water.bob_amplitude,
            technique: water.technique(),
            pattern: bgra_to_rgba(water.pattern_bgra),
            absorption: bgra_to_rgba(water.absorption_bgra),
            pattern_uv_scale: water.pattern_uv_scale,
            pattern_scroll_speed: water.pattern_scroll_speed,
            fresnel_const: water.fresnel_const,
            perturb_uv_scale: water.perturb_uv_scale,
            perturb_scroll_speed: water.perturb_scroll_speed,
            bump_env_scale: water.bump_env_scale,
            reflect_flags: water.flags,
            // `technique != 0` always holds here (the enum starts at 1).
            reflected: water.absorption_bgra[3] != 0 && water.pattern_bgra[3] != u8::MAX,
            flow: flow_direction(wind),
            pattern_texture: None,
            perturb_texture: None,
            noise_textures: Vec::new(),
            shore: None,
            zones: WaterZones::default(),
            variants: Vec::new(),
            wind,
        }
    }
}

/// Whether the client draws this water at all.
///
/// The client skips the whole surface when `absorption.A == 0 && pattern.A ==
/// 0`. Both alphas zero leaves the pixel program returning `rgb = 0` with `a =
/// 0` at every angle, so the surface is a draw call that cannot change a pixel.
///
/// ⚠ **The reflection has its own test**, `(technique != 0) && (absorption.A != 0) && (pattern.A !=
/// 0xFF)`, which gates the **reflection**, not the surface. The two differ on exactly the maps with
/// an opaque pattern: those get water and no reflection, and using the reflection gate here would
/// delete their ocean.
#[must_use]
pub fn is_drawn(water: WaterRecord) -> bool {
    water.absorption_bgra[3] != 0 || water.pattern_bgra[3] != 0
}

/// The flow direction the two scrolling layers slide along.
///
/// The wind's direction is `dir = (cos(el)·cos(az), cos(el)·sin(az), sin(el))` and the flow is the
/// normalised `xy` pair. Since normalising `(cos(el)cos(az), cos(el)sin(az))` gives `sign(cos
/// el)·(cos az, sin az)`, the elevation survives only as a **sign** — and that sign is per-map
/// data, not an error.
///
/// `cos(el) < 0` for any raw elevation byte in `(64, 192)`. `eden_assets`' `WindRecord` already
/// applies the `> π/2 ⇒ −2π` wrap that produces those negatives, so nothing here re-derives it.
#[must_use]
pub fn flow_direction(wind: Option<WindRecord>) -> [f32; 2] {
    let Some(wind) = wind else {
        return DEFAULT_FLOW;
    };
    let cos_elevation = wind.elevation.cos();
    let x = cos_elevation * wind.azimuth.cos();
    let y = cos_elevation * wind.azimuth.sin();
    let length = x.hypot(y);
    // The client's own threshold, not an epsilon: below it the wind is
    // straight up or down and has no horizontal direction to scroll along.
    if length > 1e-3 {
        [x / length, y / length]
    } else {
        DEFAULT_FLOW
    }
}

/// `B, G, R, A` bytes to straight `R, G, B, A` in `0..=1`.
///
/// The record's byte order is B, G, R, A. Undoing it is asset semantics and
/// belongs on this side of the seam.
fn bgra_to_rgba(bgra: [u8; 4]) -> [f32; 4] {
    [
        f32::from(bgra[2]) / 255.0,
        f32::from(bgra[1]) / 255.0,
        f32::from(bgra[0]) / 255.0,
        f32::from(bgra[3]) / 255.0,
    ]
}

/// The map-wide water and wind: the records the tag-8 defaults select.
///
/// `None` when the map authors no water — every interior — which the client
/// expresses by never creating a water model at all.
///
/// **Selector `0` is not treated as "none" here**, and that asymmetry is the client's: for the
/// defaults record `waters[0]` really is the map's global water.
/// [`crate::map_content::sky::global_sky`] documents the same rule.
#[must_use]
pub fn global_water(env: &EnvironmentChunk) -> Option<(WaterRecord, Option<WindRecord>)> {
    let water = *env.waters.get(usize::from(env.defaults.selectors.water))?;
    // The wind is optional where the water is not: a map may author water and
    // no wind, and the flow falls back rather than the water vanishing.
    let wind = env
        .winds
        .get(usize::from(env.defaults.selectors.wind))
        .copied();
    Some((water, wind))
}

/// A two's complement byte's sign bit: `x ^ SIGN_BIT` is its offset-binary form
/// (`0` -> `128`).
const SIGN_BIT: u8 = 0x80;

/// Resolves one water record string index to a decoded RGBA8 texture.
///
/// The entries of the `Environment` chunk's path table are two-`u16` encoded
/// **file ids**, not filenames (see [`crate::map_content::sky`]'s module docs).
fn resolve_texture(
    source: &dyn AssetSource,
    table: &TerrainTextureTable,
    index: Option<StringIndex>,
) -> Option<WaterTexture> {
    let index = index?;
    let id = table.ids().get(usize::from(index.get()))?.get();
    water_texture(source, id)
}

/// Water texture file `id`, decoded to level 0 RGBA8: a `DDS ` (a signed du/dv
/// one turned offset-binary) or an `ATEX`. `None` (logged) when it will not
/// fetch or decode. Also the pregame's two
/// ([`crate::scene::water`]), which name file ids, not a map's string table.
#[must_use]
pub fn water_texture(source: &dyn AssetSource, id: u32) -> Option<WaterTexture> {
    let bytes = fetch(source, id)
        .inspect_err(|error| tracing::warn!(id, %error, "water texture would not fetch"))
        .ok()?;
    // An enabled texture pack's replacement (`texmod_hook`). Never for a
    // signed du/dv file: its texels are not a plain expansion.
    if !eden_assets::material::dx9s::dds::is_bump_dudv(&bytes)
        && let Some(image) = crate::texmod_hook::swap(&bytes)
    {
        let (width, height) = (image.width, image.height);
        if let Some(rgba) = crate::texmod_hook::level0_at(image, width, height) {
            return Some(WaterTexture {
                width,
                height,
                rgba,
            });
        }
    }
    // A water texture may be a `DDS ` file (157020 on map 165811), as a DX9S sampler's may.
    if let Some((width, height, mut rgba)) = eden_assets::material::dx9s::dds::decode_level0(&bytes)
    {
        // A signed du/dv file (`DDPF_BUMPDUDV`, the perturbation layer's `V8U8`) holds two's
        // complement bytes, which the client samples signed. Eden's RGBA8 is unsigned and
        // `water.frag` decodes `v - 128`, so the sign bit is flipped to offset binary here:
        // filtered and mipped as stored raw, `-1` (0xFF) beside `+1` (0x01) would blend through
        // `+-1`.
        if eden_assets::material::dx9s::dds::is_bump_dudv(&bytes) {
            for px in rgba.as_chunks_mut::<4>().0 {
                px[0] ^= SIGN_BIT;
                px[1] ^= SIGN_BIT;
            }
        }
        return Some(WaterTexture {
            width,
            height,
            rgba,
        });
    }
    let image = AtexImage::parse(&bytes, DEFAULT_DIMENSION_CAP)
        .inspect_err(|error| tracing::warn!(id, ?error, "water texture is neither DDS nor ATEX"))
        .ok()?;

    let desc = image.desc();
    let (width, height) = desc.level_dimensions(0);
    let blocks_len = desc.level_bytes(0);
    let rgba_len = u64::from(width)
        .saturating_mul(u64::from(height))
        .saturating_mul(4);
    if blocks_len.saturating_add(rgba_len) > MAX_WATER_TEXTURE_BYTES {
        tracing::warn!(id, width, height, "water texture is larger than the cap");
        return None;
    }

    let mut blocks = vec![0_u8; usize::try_from(blocks_len).ok()?];
    image
        .decode_level_into(0, &mut blocks)
        .inspect_err(|error| tracing::warn!(id, ?error, "water texture level 0 would not decode"))
        .ok()?;
    let mut rgba = vec![0_u8; usize::try_from(rgba_len).ok()?];
    expand_into(desc.format, width, height, &blocks, &mut rgba)
        .inspect_err(|error| tracing::warn!(id, ?error, "water texture would not expand to RGBA"))
        .ok()?;

    Some(WaterTexture {
        width,
        height,
        rgba,
    })
}

/// The map's water surface with its volumes and no texture: the defaults
/// record's ([`global_water`]), or `None` when neither it nor any record a
/// volume selects draws ([`is_drawn`]).
///
/// The client builds the surface whatever the defaults record says and draws it per frame only
/// while `absorption.A | pattern.A` of the BLENDED record at the look-at point is non-zero. So a
/// map whose defaults draw nothing still has water where a volume selects some -- map 388994's
/// plaza: defaults record 0 has both alphas 0, zone 6 selects record 5 -- and such a surface comes
/// back with [`MapWater::drawn`] false.
#[must_use]
pub fn surface(env: &EnvironmentChunk) -> Option<MapWater> {
    let (water, wind) = global_water(env)?;
    let zones = WaterZones::new(env);
    let mut out = MapWater::new(water, wind).or_else(|| {
        zones
            .records()
            .iter()
            .any(|(_, record)| is_drawn(*record))
            .then(|| MapWater::ungated(water, wind))
    })?;
    out.zones = zones;
    Some(out)
}

/// The map's 32 noise textures: the `Water` chunk's noise list, each file
/// loaded as-is as [`water_texture`] loads the perturb layer, frame `n` =
/// list entry `n`. With no list (missing or malformed, logged) every frame is
/// [`noise_fallback`]; so is a file that will not load.
fn noise_textures(
    source: &dyn AssetSource,
    file_id: u32,
    container: &MapChunks<'_>,
) -> Vec<WaterTexture> {
    let (mut data, mut table) = (None, None);
    for chunk in container.by_tag(ChunkTag::Water) {
        if chunk.id.is_path_table() {
            table = Some(chunk.bytes);
        } else {
            data = Some(chunk.bytes);
        }
    }
    let parsed = table
        .map(|table| eden_assets::map::water_shore::WaterChunk::parse(data.unwrap_or(&[]), table));
    match parsed {
        Some(Ok(chunk)) => chunk
            .noise_textures
            .iter()
            .map(|id| water_texture(source, id.get()).unwrap_or_else(noise_fallback))
            .collect(),
        Some(Err(error)) => {
            tracing::warn!(file_id, %error, "water noise list would not decode");
            vec![noise_fallback(); usize::from(NOISE_FRAMES)]
        }
        None => vec![noise_fallback(); usize::from(NOISE_FRAMES)],
    }
}

/// A noise frame with no file: one solid texel `0xFF808080` (ARGB), which the
/// perturb sampling reads as no offset.
#[must_use]
pub fn noise_fallback() -> WaterTexture {
    WaterTexture {
        width: 1,
        height: 1,
        rgba: vec![0x80, 0x80, 0x80, 0xFF],
    }
}

/// Technique 1's noise animation: a phase in `0..32` frames that runs at
/// `32 / 3` frames a second while the perturb scale is not 0.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct NoisePhase {
    phase: f32,
}

/// Noise frames: 32.
pub const NOISE_FRAMES: u8 = 32;

/// Noise frames a second: `32 / 3`.
pub const NOISE_RATE: f32 = 32.0 / 3.0;

impl NoisePhase {
    /// One frame of `dt` seconds: `phase = fmod(phase + dt * 32 / 3, 32)`.
    /// A perturb scale of 0 stops it.
    pub fn advance(&mut self, dt: f32, perturb_uv_scale: f32) {
        if perturb_uv_scale != 0.0 {
            self.phase = (self.phase + dt * NOISE_RATE) % f32::from(NOISE_FRAMES);
        }
    }

    /// One frame of `dt` seconds for `water`: the frame its perturb slot
    /// shows, or `None` (the perturb layer) for any technique but 1.
    pub fn step(&mut self, dt: f32, water: &MapWater) -> Option<u8> {
        if water.technique != WaterTechnique::Pattern {
            return None;
        }
        self.advance(dt, water.perturb_uv_scale);
        Some(self.frame())
    }

    /// The phase, in frames.
    #[must_use]
    pub const fn phase(&self) -> f32 {
        self.phase
    }

    /// The frame shown: `floor(phase) & 31`.
    #[must_use]
    pub fn frame(&self) -> u8 {
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "floor of a phase in 0..32 (negative dt saturates to 0)"
        )]
        let whole = self.phase.floor() as u8;
        whole & (NOISE_FRAMES - 1)
    }
}

/// Loads one map's water, or `None` if it has none.
///
/// Every failure is a `None` with a `warn!`, not an error: a map with no water
/// is ordinary — every interior — and the answer to all of them is the same,
/// which is to draw the world and no surface.
#[must_use]
pub fn load_map_water(source: &dyn AssetSource, file_id: u32) -> Option<MapWater> {
    let bytes = fetch(source, file_id)
        .inspect_err(|error| tracing::warn!(file_id, %error, "map fetch failed"))
        .ok()?;
    let container = MapChunks::parse(&bytes)
        .inspect_err(|error| tracing::warn!(file_id, %error, "map container would not walk"))
        .ok()?;

    // The same split `map_content::sky::load_map_sky` makes, and for the same reason:
    // the variant-1 sibling with this tag is the FILENAME TABLE and is last in
    // most maps, so "the last chunk with this tag" silently gets the names.
    // Both halves are wanted here, so they are separated rather than filtered.
    let mut data = None;
    let mut paths = None;
    for chunk in container.by_tag(ChunkTag::Environment) {
        if chunk.id.is_path_table() {
            paths = Some(chunk);
        } else {
            data = Some(chunk);
        }
    }
    let env = EnvironmentChunk::parse(data?.bytes)
        .inspect_err(|error| tracing::warn!(file_id, %error, "environment would not decode"))
        .ok()
        .map(|env| crate::map_content::sky::faded(file_id, env))?;

    let (water, _) = global_water(&env)?;
    let mut out = surface(&env)?;

    // A missing or malformed filename table costs the texture and not the water: an unresolvable
    // name draws 1x1 opaque black, and this reaches the renderer as the same `None`.
    if let Some(table) = paths.and_then(|chunk| {
        TerrainTextureTable::parse(chunk.bytes)
            .inspect_err(|error| {
                tracing::warn!(file_id, ?error, "water filename table would not walk");
            })
            .ok()
    }) {
        out.pattern_texture = resolve_texture(source, &table, water.pattern_texture);
        out.perturb_texture = resolve_texture(source, &table, water.perturb_texture);
        out.variants = out
            .zones
            .records()
            .into_iter()
            .map(|(record, water)| WaterVariant {
                record,
                pattern_texture: resolve_texture(source, &table, water.pattern_texture),
                perturb_texture: resolve_texture(source, &table, water.perturb_texture),
            })
            .collect();
    }
    out.noise_textures = noise_textures(source, file_id, &container);
    let light = crate::map_content::sky::global_terrain_light(&env);
    out.shore = crate::map_content::shore::shore_from_container(
        source,
        file_id,
        &container,
        light.as_ref(),
    );
    Some(out)
}

/// One environment volume of the water blend ([`WaterZones`]).
#[derive(Clone, PartialEq, Debug)]
struct WaterVolume {
    /// Its weight shape: one weight per volume, shared by everything the volume blends.
    shape: crate::map_content::sky::ZoneShape,
    /// The water record the volume selects, with its index; `None` adds the defaults' at its weight
    /// and never wins.
    water: Option<(usize, WaterRecord)>,
}

/// The map's water as the environment volumes blend it, from the camera's look-at point, x and y.
///
/// The client's rule:
/// * at the volume's weight it sums the record's nine floats (bob, perturb UV scale, bump-env
///   scale, perturb scroll, pattern UV scale, pattern scroll, Fresnel, specular, glitter) and the
///   absorption and pattern colours per byte; a volume that selects no water adds the defaults'
///   instead.
/// * The mode, the flags, the base height and the two texture names are the **winner's**: the
///   highest-weight volume that selects water, the defaults when none.
/// * Below a total weight of 1 the defaults fill the rest, as the haze does
///   ([`crate::map_content::sky::HazeZones`]); the colours go back to bytes (assumed: to nearest,
///   as the haze's).
///
/// Each volume is weighed by [`crate::map_content::sky::ZoneShape`], as the haze's are: a polygon
/// by its outline and feather, a volume tagged disabled at load not at all.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct WaterZones {
    defaults: Option<(usize, WaterRecord)>,
    volumes: Vec<WaterVolume>,
}

impl WaterZones {
    /// The volumes of `env` over its defaults' water. Empty (every lookup
    /// `None`) when no volume selects a water record.
    #[must_use]
    pub fn new(env: &EnvironmentChunk) -> Self {
        let at = usize::from(env.defaults.selectors.water);
        let Some(defaults) = env.waters.get(at).copied() else {
            return Self::default();
        };
        if !env.zones.iter().any(|zone| zone.selectors.water != 0) {
            return Self::default();
        }
        let volumes = env
            .zones
            .iter()
            .enumerate()
            .map(|(volume, zone)| WaterVolume {
                shape: crate::map_content::sky::ZoneShape::of(env, volume),
                water: match zone.selectors.water {
                    0 => None,
                    index => {
                        let index = usize::from(index);
                        env.waters.get(index).map(|water| (index, *water))
                    }
                },
            })
            .collect();
        Self {
            defaults: Some((at, defaults)),
            volumes,
        }
    }

    /// The water records a lookup can name (the defaults' and every
    /// volume's), each once, for their textures.
    #[must_use]
    pub fn records(&self) -> Vec<(usize, WaterRecord)> {
        let mut out: Vec<(usize, WaterRecord)> = Vec::new();
        for entry in self.defaults.iter().chain(
            self.volumes
                .iter()
                .filter_map(|volume| volume.water.as_ref()),
        ) {
            if !out.iter().any(|(index, _)| *index == entry.0) {
                out.push(*entry);
            }
        }
        out
    }

    /// The blended water at world `at` (x, y) and the winner's record index,
    /// or `None` when no volume selects water.
    #[must_use]
    pub fn at(&self, at: [f32; 2]) -> Option<(WaterRecord, usize)> {
        let (default_index, defaults) = self.defaults?;
        let mut sum = WaterSum::default();
        let mut winner = (-1.0_f32, default_index, defaults);
        for volume in &self.volumes {
            let Some(weight) = volume.shape.weight(at).filter(|&w| w > 0.0) else {
                continue;
            };
            match volume.water {
                Some((index, water)) => {
                    sum.add(water, weight);
                    if winner.0 < weight {
                        winner = (weight, index, water);
                    }
                }
                None => sum.add(defaults, weight),
            }
        }
        if sum.weight < 1.0 {
            sum.add(defaults, 1.0 - sum.weight);
        }
        let (_, index, won) = winner;
        Some((sum.get(won), index))
    }
}

/// The water accumulator: the weighted sums of the water record's blended
/// fields.
#[derive(Default)]
struct WaterSum {
    weight: f32,
    floats: [f32; WATER_FLOATS],
    absorption: [f32; 4],
    pattern: [f32; 4],
}

/// The number of blended floats.
const WATER_FLOATS: usize = 9;

impl WaterSum {
    fn floats(water: WaterRecord) -> [f32; WATER_FLOATS] {
        [
            water.bob_amplitude,
            water.perturb_uv_scale,
            water.bump_env_scale,
            water.perturb_scroll_speed,
            water.pattern_uv_scale,
            water.pattern_scroll_speed,
            water.fresnel_const,
            water.specular_intensity,
            water.glitter_width,
        ]
    }

    fn add(&mut self, water: WaterRecord, weight: f32) {
        self.weight += weight;
        for (sum, value) in self.floats.iter_mut().zip(Self::floats(water)) {
            *sum = value.mul_add(weight, *sum);
        }
        for (sum, byte) in self.absorption.iter_mut().zip(water.absorption_bgra) {
            *sum = f32::from(byte).mul_add(weight, *sum);
        }
        for (sum, byte) in self.pattern.iter_mut().zip(water.pattern_bgra) {
            *sum = f32::from(byte).mul_add(weight, *sum);
        }
    }

    /// The blend, with `winner`'s unblended fields.
    fn get(&self, winner: WaterRecord) -> WaterRecord {
        let total = self.weight.max(1.0);
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a weighted mean of bytes, clamped to 0..=255"
        )]
        let byte = |sum: f32| (sum / total).round().clamp(0.0, 255.0) as u8;
        let [
            bob,
            perturb_uv,
            bump,
            perturb_scroll,
            pattern_uv,
            pattern_scroll,
            fresnel,
            specular,
            glitter,
        ] = self.floats.map(|sum| sum / total);
        WaterRecord {
            bob_amplitude: bob,
            perturb_uv_scale: perturb_uv,
            bump_env_scale: bump,
            perturb_scroll_speed: perturb_scroll,
            pattern_uv_scale: pattern_uv,
            pattern_scroll_speed: pattern_scroll,
            fresnel_const: fresnel,
            specular_intensity: specular,
            glitter_width: glitter,
            absorption_bgra: self.absorption.map(byte),
            pattern_bgra: self.pattern.map(byte),
            ..winner
        }
    }
}

/// One water record's decoded textures ([`MapWater::variants`]).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct WaterVariant {
    /// The record's index in the environment's water array.
    pub record: usize,
    /// Its pattern texture, `None` when absent or undecodable.
    pub pattern_texture: Option<WaterTexture>,
    /// Its perturbation texture, likewise.
    pub perturb_texture: Option<WaterTexture>,
}

/// The water at one look-at point ([`MapWater::zoned`]).
#[derive(Clone, PartialEq, Debug)]
pub struct ZonedWater {
    /// The blended water's scalars and colours (no textures, no shore);
    /// `None` when the blend is not drawn (both alphas 0, the client's gate).
    pub water: Option<MapWater>,
    /// The winner's record index: whose textures draw
    /// ([`MapWater::variant`]).
    pub record: usize,
}

impl MapWater {
    /// The water at world `at` (x, y) through the environment volumes
    /// ([`WaterZones`]), or `None` on a map whose volumes select no water.
    #[must_use]
    pub fn zoned(&self, at: [f32; 2]) -> Option<ZonedWater> {
        let (record, index) = self.zones.at(at)?;
        let water = Self::new(record, self.wind).map(|water| Self {
            flow: self.flow,
            ..water
        });
        Some(ZonedWater {
            water,
            record: index,
        })
    }

    /// Record `index`'s textures, when it is one a lookup can name.
    #[must_use]
    pub fn variant(&self, index: usize) -> Option<&WaterVariant> {
        self.variants.iter().find(|variant| variant.record == index)
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod zone_tests {
    #![allow(clippy::float_cmp)]

    use eden_assets::map::sky::{
        EnvironmentChunk, GlobalRecord, Selectors, UndecodedCounts, WaterRecord, ZoneRecord,
    };

    use super::WaterZones;

    fn water(colour: u8, flags: u32, fresnel: f32) -> WaterRecord {
        WaterRecord {
            mode: 1,
            flags,
            base_height: f32::from(colour),
            bob_amplitude: 0.0,
            perturb_uv_scale: 1.0,
            bump_env_scale: 0.5,
            perturb_scroll_speed: 0.25,
            pattern_uv_scale: 0.5,
            pattern_scroll_speed: 0.5,
            fresnel_const: fresnel,
            specular_intensity: 0.0,
            glitter_width: 0.5,
            absorption_bgra: [colour, 0, 0, 200],
            pattern_bgra: [0, colour, 0, 100],
            pattern_texture: None,
            perturb_texture: None,
        }
    }

    fn zone(water: u16, centre: [f32; 2], inner: u32, outer: u32) -> ZoneRecord {
        ZoneRecord {
            selectors: Selectors {
                water,
                ..Selectors::default()
            },
            centre_x: centre[0],
            centre_y: centre[1],
            inner_radius: inner,
            outer_radius: outer,
        }
    }

    fn env(zones: Vec<ZoneRecord>) -> EnvironmentChunk {
        EnvironmentChunk {
            version: 0x0001_0010,
            skies: Vec::new(),
            clouds: Vec::new(),
            hazes: Vec::new(),
            lights: Vec::new(),
            waters: vec![water(100, 4, 0.25), water(200, 6, 0.75)],
            winds: Vec::new(),
            effects: Vec::new(),
            undecoded: UndecodedCounts::default(),
            defaults: GlobalRecord {
                selectors: Selectors::default(),
                sun_angle_raw: 0,
            },
            zone_polygons: vec![Vec::new(); zones.len()],
            zone_disabled: vec![false; zones.len()],
            zone_tags: Vec::new(),
            zones,
            consumed_bytes: 0,
        }
    }

    /// Inside a volume's core its record is the whole answer and the winner;
    /// past it the defaults; halfway (`d²` midway) the floats and the
    /// colour bytes are the mean while the flags and base height are still
    /// the winner's. **Fails if** the unblended fields are blended, the
    /// winner ignores weight, or a volume with no water bit can win.
    #[test]
    fn the_water_blends_its_floats_and_colours_and_takes_the_winners_rest() {
        let zones = WaterZones::new(&env(vec![zone(1, [0.0, 0.0], 3000, 5000)]));
        let (core, winner) = zones.at([0.0, 0.0]).expect("a zone selects water");
        assert_eq!((winner, core.flags, core.fresnel_const), (1, 6, 0.75));
        let (open, winner) = zones.at([9000.0, 0.0]).expect("blended");
        assert_eq!((winner, open.flags, open.absorption_bgra[0]), (0, 4, 100));
        // d² = 17e6, midway between 9e6 and 25e6: weight 0.5.
        let (half, winner) = zones.at([4000.0, 1000.0]).expect("blended");
        assert_eq!(winner, 1);
        assert_eq!(half.fresnel_const, 0.5);
        assert_eq!(half.absorption_bgra[0], 150);
        assert_eq!(half.pattern_bgra[1], 150);
        assert_eq!((half.flags, half.base_height), (6, 200.0));
        let bare = WaterZones::new(&env(vec![zone(0, [0.0, 0.0], 3000, 5000)]));
        assert_eq!(bare.at([0.0, 0.0]), None, "no volume selects water");
    }

    /// **A map whose DEFAULTS water draws nothing keeps its surface when a volume selects water
    /// that does, and that surface draws only where the blend does** (map 388994: defaults record 0
    /// has both alphas 0, zone 6 selects record 5). Fixture: the defaults record with both alphas
    /// 0, one volume selecting a drawn record. Fails on `surface` gating on the defaults record
    /// (`MapWater::new(..)?`, the plaza's missing water), or the defaults' own `drawn` reported
    /// true.
    #[test]
    fn a_volume_water_keeps_the_surface_when_the_defaults_draw_nothing() {
        let mut env = env(vec![zone(1, [0.0, 0.0], 3000, 5000)]);
        env.waters[0].absorption_bgra[3] = 0;
        env.waters[0].pattern_bgra[3] = 0;
        let surface = super::surface(&env).expect("the volume's water keeps the surface");
        assert!(!surface.drawn, "the defaults record itself draws nothing");
        let inside = surface.zoned([0.0, 0.0]).expect("a volume selects water");
        assert!(
            inside.water.is_some_and(|water| water.drawn),
            "drawn inside the volume"
        );
        let outside = surface
            .zoned([9000.0, 0.0])
            .expect("a volume selects water");
        assert_eq!(
            outside.water, None,
            "the defaults' blend: hidden outside it"
        );
        env.waters[1].absorption_bgra[3] = 0;
        env.waters[1].pattern_bgra[3] = 0;
        assert_eq!(super::surface(&env), None, "no record draws: no surface");
    }

    /// **A polygon water volume is weighed by its outline** (the shape
    /// `map_content::sky::ZoneShape` already gives the haze). Fixture: a
    /// 2000-unit square around the origin, feather (inner radius) 2000,
    /// whose record radii (3000 / 5000) would weigh it as a disc. Outside
    /// the square the defaults win; at the centre (1000 from every edge) the
    /// weight is `1e6 / 4e6` = 0.25; tagged disabled at load it weighs
    /// nothing. **Fails if** (1) the volume is weighed as its circle
    /// (`zone_weight` on the record radii: weight 1 at both points) or (2) the
    /// disabled tag is ignored.
    #[test]
    fn a_polygon_water_volume_is_weighed_by_its_outline() {
        let mut square = env(vec![zone(1, [0.0, 0.0], 2000, 5000)]);
        square.zone_polygons[0] = vec![
            [-1000.0, -1000.0],
            [1000.0, -1000.0],
            [1000.0, 1000.0],
            [-1000.0, 1000.0],
        ];
        let zones = WaterZones::new(&square);
        let (outside, winner) = zones.at([2000.0, 0.0]).expect("a zone selects water");
        assert_eq!((winner, outside.flags, outside.fresnel_const), (0, 4, 0.25));
        let (centre, winner) = zones.at([0.0, 0.0]).expect("blended");
        assert_eq!(winner, 1, "a weight of 0.25 still beats the defaults' -1");
        assert_eq!(centre.fresnel_const, 0.375);
        assert_eq!(centre.absorption_bgra[0], 125);
        square.zone_disabled[0] = true;
        let (off, winner) = WaterZones::new(&square)
            .at([0.0, 0.0])
            .expect("a zone still selects water");
        assert_eq!((winner, off.fresnel_const), (0, 0.25), "disabled at load");
    }
}
