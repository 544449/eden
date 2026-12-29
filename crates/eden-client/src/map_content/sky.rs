//! One map's sky, decoded and turned into what a renderer can draw.
//!
//! # Why this crate and not the renderer
//!
//! `eden-render` may name `eden-assets` only for the declared seam set
//! — `TextureDesc`, `TextureFormat`,
//! `MeshDesc` — and neither `SkyShell` nor `SkyRecord` is in it. So the shell
//! is generated here, where naming `eden_assets::map::sky_shell` is ordinary,
//! and what crosses into the renderer is a [`MeshDesc`], two byte blocks and
//! six scalars. `eden_render::sky::SkyPass` takes exactly those.
//!
//! # The texture names
//!
//! The `Environment` chunk's variant-1 sibling is a table of two-`u16` encoded file ids, not
//! filenames (`eden_assets::map::water_shore::FileId`, which `TerrainTextureTable` walks). Every
//! sky ramp is `DXTL`, which `expand_into` expands (`eden_assets::texture::rgba`).
//!
//! # What is drawn, and what is absent
//!
//! The shell geometry, the haze scale and the haze colour are the client's; the mesh is `eden_assets::map::sky_shell`. What is **not** here:
//!
//! The second cloud shell ([`MapSky::cloud_shell`]) and the sun sprite
//! ([`MapSky::sun`]) are drawn by `eden_render::sky`.
//!
//! * **Zone selection of the textures.** The client re-blends
//!   the current environment every frame from the camera's look-at point
//!   against the map's environment volumes, and keeps its own resolved list of
//!   one or two skies and weights for the textures. Eden takes the **map-wide
//!   defaults'** textures ([`global_sky`]), so they do not change as the camera
//!   crosses a zone boundary. That is a known divergence. **The floats follow
//!   the volumes** ([`SkyZones`], [`MapSky::sky_at`]: the shell scale, the sky
//!   haze and the two cloud rates), and so does the haze ([`HazeZones`],
//!   [`MapSky::haze_at`]): its seven scalars are blended per frame, so the fog
//!   and the shell's rim follow the volumes. **The light likewise**
//!   ([`LightZones`]): the load takes its blend at the load's anchor point and
//!   the frame loop re-blends it at the look-at point.

use eden_assets::map::{
    ChunkTag, MapChunks,
    sky::{CloudRecord, EnvironmentChunk, HazeRecord, LightRecord, SkyRecord, StringIndex},
    sky_shell::{CloudSheet, ShellKind, SkyShell, SunSprite},
    terrain_textures::TerrainTextureTable,
};
use std::collections::BTreeMap;
use std::sync::Arc;

use eden_assets::model::MeshDesc;
use eden_assets::texture::{AtexImage, DEFAULT_DIMENSION_CAP, TextureFormat, expand_into};
use eden_store::AssetSource;

use crate::geometry::fetch;

/// A terrain cut: its texture and its world rectangle.
type TerrainCut = (SkyTexture, [f32; 4]);

mod clouds;
pub use clouds::{
    CloudKey, CloudPick, CloudZones, MAX_CUTS, SHEET_FADE_DISTANCE, alpha_byte, cut_altitudes,
    fade, rank,
};

/// The largest decoded sky texture this module will produce, in bytes.
///
/// `AtexImage::parse` already caps a *dimension* at
/// [`DEFAULT_DIMENSION_CAP`] (8,192), but 8,192² RGBA8 is 256 MiB and the
/// cap is a limit on the declared header, not on what a caller should be made
/// to hold. Retail ramps are 1,024 × 256 — 1 MiB — so 16 MiB is four doublings
/// of headroom and still refuses a hostile header.
const MAX_SKY_TEXTURE_BYTES: u64 = 16 * 1024 * 1024;

/// The shell radius the client hard-codes, `33941.0`.
///
/// **Not cosmetic.** The camera's altitude divided by this is what makes the
/// horizon drop as the camera climbs, so a smaller shell is a lower sky.
pub const SHELL_RADIUS: f32 = 33941.0;

/// The global haze multiplier under the "maximum detail" preference
/// ([`super::detail`]).
pub use super::detail::MAX_DETAIL_HAZE_MULTIPLIER;

/// What the client multiplies the authored sun size by to get world units: the
/// product is **both** the width and the height of the sun quad.
pub const SUN_SIZE_SCALE: f32 = 25000.0;

/// One map's sky, ready for `eden_render::sky::SkyPass`.
#[derive(Clone, PartialEq, Debug)]
pub struct MapSky {
    /// The shell's renderer-neutral shape.
    pub desc: MeshDesc,
    /// The shell's vertex bytes, in the client's 24-byte layout.
    pub vertices: Vec<u8>,
    /// The shell's little-endian `u16` indices.
    pub indices: Vec<u8>,
    /// The radius the shell was built at.
    pub radius: f32,
    /// The haze record's colour, **reversed out of its on-disk B, G, R order**
    /// and scaled to `0..=1`.
    ///
    /// **The world's fog must use this same value.** The client's sky and its fog meet
    /// at the horizon by construction: the shell's bottom rim *is* this
    /// colour. Sourcing the two separately shows a seam immediately
    /// — which is why [`MapSky::fog_params`] sits beside it
    /// rather than the world's fog reading the record again.
    ///
    /// # ⚠ The bytes are BGR, not RGB
    ///
    /// Byte 0 is blue (`HazeRecord::color_bgr`).
    pub haze_color: [f32; 3],
    /// `xy`: the pair the world's fog multiply-adds against **view-space
    /// depth**, `f = z * x + y`, clamped to `0..=1`, with `1` = clear and `0` =
    /// fully fogged. `zw`: the height haze's operands, `[0, 0]` when it is not
    /// armed.
    ///
    /// `eden_assets::map::sky::HazeRecord::fog_params` of the record with
    /// [`MapSky::haze_multiplier`] applied to its end, including its
    /// `[0, 1, 0, 0]` for a record the client would refuse, which is its haze-off value, so a
    /// consumer needs no branch and no `Option`.
    ///
    /// **Not to be confused with [`MapSky::haze_scale`]**, which is a
    /// different pair for a different surface: that one drives the *sky
    /// shell's* own fog from the shell's baked per-vertex haze weight, and it
    /// has no meaning on a terrain fragment — which carries no such weight. Two
    /// pairs out of one haze record, and swapping them produces fog that is a
    /// function of nothing.
    pub fog_params: [f32; 4],
    /// The sky shell's haze scale, straight from [`SkyRecord::haze_scale`] —
    /// including its `1e8` substitution for a zero height, which is the
    /// authored *"clear sky"* switch rather than a guard.
    pub haze_scale: [f32; 2],
    /// The sky record's first cloud layer's azimuthal scroll **rate**.
    ///
    /// A rate, not a phase. The client integrates
    /// `accumulator += rate * dt * 0.03125` and uploads
    /// `frac(accumulator / 2π)` ([`SkyScroll`]).
    pub cloud_scroll_rate: f32,
    /// The sky record's cloud layer 2 rate (the cloud shell's).
    pub cloud_scroll_rate_2: f32,
    /// The cloud shell's scale, [`cloud_shell_scale`] of the sky record's cloud
    /// shell scale.
    pub cloud_shell_scale: f32,
    /// Cloud layer 2, drawn on its own shell (that shell is drawn only while the
    /// layer's name is present). `None` on maps that author none or whose name
    /// does not resolve.
    pub cloud_shell: Option<SkyTexture>,
    /// The sky floats the environment volumes blend ([`MapSky::sky_at`]).
    pub sky_zones: SkyZones,
    /// Each volume with its own sky (by zone index): its textures
    /// ([`MapSky::sky_layers`]), shared between volumes naming one file.
    pub volume_skies: Vec<(usize, VolumeSky)>,
    /// The atmosphere ramp: a 1-D elevation gradient that carries the zone's
    /// identity, decoded to RGBA8. `None` when the sky authors no ramp name,
    /// or when the name would not resolve or decode.
    ///
    /// `eden_render::sky::SkyPass` binds the client's own 1x1 transparent
    /// black in its place, as the client does for a null name.
    pub ramp: Option<SkyTexture>,
    /// Cloud layer 1, drawn over the ramp on the same shell. `None` on the
    /// many maps that author no cloud layer.
    pub cloud: Option<SkyTexture>,
    /// The sun's **direction of travel**, `(cos a, 0, sin a)`, from the map's
    /// single authored angle byte.
    ///
    /// **The sprite goes at `-sun_direction`, and the same vector lights the
    /// terrain.** The client derives it from the light record that
    /// [`MapTerrainLight`] carries. **The sky's sun and the scene's lighting
    /// sun are one vector by construction**, so a consumer that sourced them
    /// separately would let them drift apart — the same argument
    /// [`MapSky::haze_color`] makes for the horizon.
    pub sun_direction: [f32; 3],
    /// The sprite's half-extent in world units, in **both** axes:
    /// the sky record's sun size × [`SUN_SIZE_SCALE`].
    ///
    /// One value is both the width and the height, so the quad is square in
    /// world units before projection. Zero is the authored *"no sun"* switch —
    /// see [`MapSky::draws_sun`].
    pub sun_half_extent: f32,
    /// The sun sprite's texture, decoded to RGBA8. `None` when the sky authors
    /// no sun name, or when the name would not resolve or decode.
    ///
    /// **⚠ A deliberate divergence lives in that last clause.** A map whose sun texture Eden cannot
    /// decode draws no sun where the client draws one. That is a missing sprite rather than a wrong
    /// one.
    pub sun: Option<SkyTexture>,
    /// The overhead cloud sheets: every cloud record whose texture resolves
    /// (a record with no texture draws none).
    pub sheets: Vec<MapCloudSheet>,
    /// Which clouds a frame draws, and at what weight ([`MapSky::clouds_at`]).
    pub cloud_zones: CloudZones,
    /// The haze the environment volumes blend over the map
    /// ([`MapSky::haze_at`]); [`HazeZones::default`] when none override it.
    pub haze_zones: HazeZones,
    /// The haze multiplier [`Self::fog_params`] and [`MapSky::haze_at`] apply
    /// ([`super::detail::haze_multiplier`] at the build).
    pub haze_multiplier: f32,
}

/// The sky layers' scroll step: `accumulator += rate * dt * 0.03125`.
pub const SHELL_SCROLL_STEP: f32 = 0.031_25;
/// The overhead sheet's scroll step: `scroll += wind * dt * rate * 0.01`.
pub const SHEET_SCROLL_STEP: f32 = 0.01;

/// The cloud shell's scale halves: `s * 0.5 + 0.5`.
pub const CLOUD_SHELL_HALF: f32 = 0.5;
/// The cap on the sky record's cloud shell scale: above it the scale is `0.975`.
pub const CLOUD_SHELL_SCALE_CAP: f32 = 0.95;

/// The cloud shell's uniform scale for the sky record's value `raw`: `0.975` above
/// [`CLOUD_SHELL_SCALE_CAP`], else `raw * 0.5 + 0.5`.
#[must_use]
#[allow(
    clippy::suboptimal_flops,
    reason = "unfused, as the client's multiply then add"
)]
pub fn cloud_shell_scale(raw: f32) -> f32 {
    raw.min(CLOUD_SHELL_SCALE_CAP) * CLOUD_SHELL_HALF + CLOUD_SHELL_HALF
}

/// The sky's two scroll accumulators, advanced per frame:
///
/// - the shell's cloud layer: `acc += rate * dt * 0.03125`, uploaded as `frac(acc / 2π)` in U
///   alone, so the layer turns about the sky;
/// - the overhead sheet: `(u, v) += wind_dir.xy * dt * rate * 0.01`, `wind_dir` the map's unit
///   wind.
///
/// The shell rates are the zone-blended ones ([`MapSky::sky_at`]); the sheet's rate is the
/// drawn clouds' weighted speeds ([`CloudZones::scroll_rate`]).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct SkyScroll {
    /// Layer 1 and layer 2.
    shell: [f32; 2],
    sheet: [f32; 2],
}

impl SkyScroll {
    /// One frame, `dt` seconds: the two shell layers at `shell_rates`, the
    /// sheet at `sheet_rate` along `wind_dir`.
    pub fn advance(
        &mut self,
        dt: f32,
        (shell_rates, sheet_rate): ([f32; 2], f32),
        wind_dir: [f32; 3],
    ) {
        for (acc, rate) in self.shell.iter_mut().zip(shell_rates) {
            *acc += rate * dt * SHELL_SCROLL_STEP;
        }
        let step = dt * sheet_rate * SHEET_SCROLL_STEP;
        self.sheet[0] += wind_dir[0] * step;
        self.sheet[1] += wind_dir[1] * step;
    }

    /// Layer 1's phase: `frac(acc / 2π)`, floor-wrapped (a negative rate turns
    /// the other way without a jump at the wrap); 0 when not finite.
    #[must_use]
    pub fn shell_phase(&self) -> f32 {
        phase(self.shell[0])
    }

    /// Layer 2's phase on the cloud shell, by the same rule
    /// ([`SkyScroll::shell_phase`]).
    #[must_use]
    pub fn shell_phase_2(&self) -> f32 {
        phase(self.shell[1])
    }

    /// The sheet's `(u, v)` accumulators.
    #[must_use]
    pub const fn sheet(&self) -> [f32; 2] {
        self.sheet
    }
}

/// `frac(acc / 2π)`, floor-wrapped; 0 when not finite.
fn phase(acc: f32) -> f32 {
    let turns = acc / std::f32::consts::TAU;
    if turns.is_finite() {
        turns - turns.floor()
    } else {
        0.0
    }
}

/// One overhead cloud sheet (a map cloud record): its record's
/// scalars and its texture. The disc itself is [`CloudSheet`], built the same
/// for every map.
#[derive(Clone, PartialEq, Debug)]
pub struct MapCloudSheet {
    /// The cloud record's index in the map's cloud list.
    pub record: u16,
    /// The sheet's height above sea level; it sits at world `z = -altitude`.
    pub altitude: f32,
    /// Peak alpha before the camera-altitude fade.
    pub max_opacity: f32,
    /// The cloud record's byte 1, the terrain cut band (GWCA's `terrain_cut_band`, a label; the
    /// alpha cut fades over `2 * altitude * band`).
    pub cut_band: f32,
    /// The texture transform's scale.
    pub uv_scale: f32,
    /// The scroll rate along the map's wind.
    pub scroll_rate: f32,
    /// The sheet texture, level 0 RGBA8.
    pub texture: SkyTexture,
    /// The terrain alpha cut (white, alpha only) registered at this sheet's
    /// altitude ([`MapSky::apply_terrain_cuts`]), `None` when none is or
    /// before that runs.
    pub cut: Option<SkyTexture>,
    /// The cut's world rectangle: `[min_x, min_y, extent_x, extent_y]`.
    pub cut_rect: [f32; 4],
}

impl MapCloudSheet {
    /// The disc's descriptor and bytes, the seam the shell and the sun cross.
    #[must_use]
    pub fn geometry() -> (MeshDesc, Vec<u8>, Vec<u8>) {
        let sheet = CloudSheet::build();
        (sheet.mesh_desc(), sheet.vertex_bytes(), sheet.index_bytes())
    }

    fn new(index: u16, record: &CloudRecord, texture: SkyTexture) -> Self {
        Self {
            record: index,
            altitude: record.altitude,
            max_opacity: record.max_opacity,
            cut_band: record.unknown_1,
            uv_scale: record.uv_scale,
            scroll_rate: record.scroll_rate,
            texture,
            cut: None,
            cut_rect: [0.0; 4],
        }
    }
}

impl MapSky {
    /// Gives each sheet the terrain cut registered at its altitude
    /// ([`clouds::cut_altitudes`]: at most five, keyed by altitude alone, each
    /// built from the cloud that registered it), or none.
    pub fn apply_terrain_cuts(&mut self, terrain: &crate::map_content::geometry::MapTerrain) {
        self.assign_cuts(&|altitude, band| terrain_cut(altitude, band, terrain));
    }

    /// [`MapSky::apply_terrain_cuts`] with `build(altitude, band)` the cut
    /// texture and its world rectangle.
    fn assign_cuts(&mut self, build: &dyn Fn(f32, f32) -> Option<TerrainCut>) {
        let sheet = |record: u16| self.sheets.iter().find(|s| s.record == record);
        let slots = clouds::cut_altitudes(self.cloud_zones.cut_sources(), &|record| {
            sheet(record).map(|s| (s.altitude, s.cut_band))
        });
        let cuts: Vec<(f32, Option<TerrainCut>)> = slots
            .iter()
            .map(|&(altitude, record)| {
                let band = sheet(record).map_or(0.0, |s| s.cut_band);
                (altitude, build(altitude, band))
            })
            .collect();
        for sheet in &mut self.sheets {
            #[allow(
                clippy::float_cmp,
                reason = "altitudes match exactly, as the client compares them"
            )]
            let cut = cuts
                .iter()
                .find(|(altitude, _)| *altitude == sheet.altitude)
                .and_then(|(_, cut)| cut.clone());
            (sheet.cut, sheet.cut_rect) = match cut {
                Some((texture, rect)) => (Some(texture), rect),
                None => (None, [0.0; 4]),
            };
        }
    }
}

/// The terrain alpha cut of a cloud at `altitude` with cut band `band` over
/// `terrain` (the cloud's alpha texture) and its world rectangle
/// `[min_x, min_y, extent_x, extent_y]`: a `pow2ceil(n) / 2` texture per axis
/// over the bordered vertex grid, texel `(x, y)` reading vertex
/// `(x * W / w, y * H / h)`; elevation `e = -z`, `lo = alt * (1 - 2 band)`,
/// alpha `1 - min((e - lo) / (2 alt band), 1)` above `lo`, else 1. Colour
/// white. `None` for a zero band.
#[allow(
    clippy::arithmetic_side_effects,
    clippy::integer_division,
    reason = "u64 products of u32 grid sizes (no overflow), the integer texel → vertex map; cols, rows ≥ 2"
)]
fn terrain_cut(
    altitude: f32,
    band: f32,
    terrain: &crate::map_content::geometry::MapTerrain,
) -> Option<TerrainCut> {
    let span = 2.0 * altitude * band;
    let (cols, rows) = (terrain.columns(), terrain.rows());
    if span <= 0.0 || !span.is_finite() || cols < 2 || rows < 2 {
        return None;
    }
    let half_pow2 = |n: u32| n.checked_next_power_of_two().map_or(1, |p| (p / 2).max(1));
    let (w, h) = (half_pow2(cols), half_pow2(rows));
    let lo = altitude - span;
    let heights = terrain.heights();
    let mut rgba =
        Vec::with_capacity(usize::try_from(u64::from(w) * u64::from(h) * 4).unwrap_or(0));
    for y in 0..h {
        let vy = u64::from(y) * u64::from(rows) / u64::from(h);
        for x in 0..w {
            let vx = u64::from(x) * u64::from(cols) / u64::from(w);
            let at = usize::try_from(vy * u64::from(cols) + vx).unwrap_or(usize::MAX);
            let e = heights.get(at).map_or(f32::NAN, |z| -z);
            let alpha = if e > lo {
                1.0 - ((e - lo) / span).min(1.0)
            } else {
                1.0
            };
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "a clamped 0..=255"
            )]
            let a = (alpha * 255.0).round().clamp(0.0, 255.0) as u8;
            rgba.extend_from_slice(&[255, 255, 255, a]);
        }
    }
    let [x0, top, _] = terrain.origin();
    #[expect(clippy::cast_precision_loss, reason = "vertex counts")]
    let (ex, ey) = (
        (cols - 1) as f32 * crate::map_content::geometry::COLUMN_STEP[0],
        (rows - 1) as f32 * -crate::map_content::geometry::ROW_STEP[1],
    );
    Some((
        SkyTexture {
            width: w,
            height: h,
            rgba,
        },
        [x0, top - ey, ex, ey],
    ))
}

/// One decoded sky texture: level 0, RGBA8, row-major.
///
/// Level 0 only. The file carries a full mip chain — every retail ramp has
/// eleven levels — and the renderer regenerates one on upload rather than
/// carrying ten more allocations through this seam for a texture that is
/// mostly magnified.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct SkyTexture {
    /// Level 0's width in texels.
    pub width: u32,
    /// Level 0's height in texels.
    pub height: u32,
    /// `width * height * 4` bytes.
    pub rgba: Vec<u8>,
}

impl SkyTexture {
    /// Whether it is branches across the sky, not clouds: those are near
    /// white, branches far darker.
    ///
    /// Source: GWToolbox++ `Windows/GwForever/GameSky.cpp`
    /// (`MeasureSilhouette`) (MIT); it reads a level at most 64 wide, this
    /// about as many texels of the first.
    #[must_use]
    pub fn is_canopy(&self) -> bool {
        const DARK: f32 = 0.35;
        let step = usize::try_from(self.width).map_or(1, |width| width.div_ceil(64).max(1));
        let row = usize::try_from(self.width).unwrap_or(0).max(1);
        let (mut luma, mut coverage) = (0.0_f32, 0.0_f32);
        for row in self.rgba.as_chunks::<4>().0.chunks(row).step_by(step) {
            for texel in row.iter().step_by(step) {
                let [r, g, b, a] = texel.map(|v| f32::from(v) / 255.0);
                luma += a * (0.3 * r + 0.59 * g + 0.11 * b);
                coverage += a;
            }
        }
        coverage > 0.0 && luma / coverage < DARK
    }
}

impl MapSky {
    /// Whether any layer that is laid over the sky is branches
    /// ([`SkyTexture::is_canopy`]).
    #[must_use]
    pub fn has_canopy(&self) -> bool {
        let volumes = self.volume_skies.iter().map(|(_, sky)| &sky.cloud_shell);
        let shells = (self.cloud_shell.as_ref().into_iter()).chain(volumes.flatten().map(|t| &**t));
        let sheets = self.sheets.iter().map(|sheet| &sheet.texture);
        shells.chain(sheets).any(SkyTexture::is_canopy)
    }

    /// Builds the shell and carries the two records' scalars across, with no
    /// textures resolved.
    ///
    /// Texture resolution needs the map's *sibling* filename chunk and an
    /// asset source, neither of which a caller holding two records has, so it
    /// belongs to [`load_map_sky`] rather than here.
    ///
    /// # `sun_direction` is a fourth argument because it is in a fourth place
    ///
    /// It is **not** in the sky record. The map's single sun angle is the tag-8
    /// defaults record's trailing byte, never written per zone, which is the
    /// format-level reason the game has exactly one fixed sun per map. So the only
    /// correct source is `EnvironmentChunk::defaults.sun_direction`, whatever sky
    /// record is passed beside it. Taken as a plain `[f32; 3]` rather than as a
    /// `GlobalRecord` so that a caller cannot supply a per-zone angle that does not
    /// exist.
    #[must_use]
    pub fn new(sky: SkyRecord, haze: HazeRecord, sun_direction: [f32; 3], radius: f32) -> Self {
        let haze_multiplier = super::detail::haze_multiplier();
        // `Full`: the client never uses the six-ring variant.
        let shell = SkyShell::build(radius, ShellKind::Full);
        let (x, y) = sky.haze_scale();
        Self {
            desc: shell.mesh_desc(),
            vertices: shell.vertex_bytes(),
            indices: shell.index_bytes(),
            radius,
            // BYTE 2 IS RED. The record is B, G, R on disk -- see
            // `haze_color`'s docs.
            haze_color: haze_rgb(haze),
            fog_params: haze.with_haze_multiplier(haze_multiplier).fog_params(),
            haze_scale: [x, y],
            cloud_scroll_rate: sky.cloud_scroll_0,
            cloud_scroll_rate_2: sky.cloud_scroll_1,
            cloud_shell_scale: cloud_shell_scale(sky.cloud_shell_scale),
            cloud_shell: None,
            sky_zones: SkyZones::default(),
            volume_skies: Vec::new(),
            ramp: None,
            cloud: None,
            sun_direction,
            sun_half_extent: sky.sun_size * SUN_SIZE_SCALE,
            sun: None,
            sheets: Vec::new(),
            cloud_zones: CloudZones::default(),
            haze_zones: HazeZones::default(),
            haze_multiplier,
        }
    }

    /// The haze colour and fog operands the client draws with when the
    /// camera looks at world `at` (x, y): [`HazeZones::at`] over this map's
    /// volumes, or [`MapSky::haze_color`] and [`MapSky::fog_params`] on a
    /// map whose volumes override nothing.
    #[must_use]
    pub fn haze_at(&self, at: [f32; 2]) -> ([f32; 3], [f32; 4]) {
        self.haze_zones
            .at(at)
            .map_or((self.haze_color, self.fog_params), |haze| {
                (
                    haze_rgb(haze),
                    haze.with_haze_multiplier(self.haze_multiplier).fog_params(),
                )
            })
    }

    /// The clouds drawn when the camera looks at world `at` (x, y), heaviest
    /// first ([`CloudZones::at`]).
    #[must_use]
    pub fn clouds_at(&self, at: [f32; 2]) -> [Option<CloudPick>; 2] {
        self.cloud_zones.at(at)
    }

    /// The loaded sheet of cloud record `record` and its slot in
    /// [`MapSky::sheets`], `None` when its texture did not resolve.
    #[must_use]
    pub fn sheet(&self, record: u16) -> Option<(usize, &MapCloudSheet)> {
        self.sheets
            .iter()
            .enumerate()
            .find(|(_, s)| s.record == record)
    }

    /// The sky floats the client draws with when the camera looks at world
    /// `at` (x, y): [`SkyZones::at`] over this map's volumes, or the map-wide
    /// record's on a map whose volumes select no sky.
    #[must_use]
    pub fn sky_at(&self, at: [f32; 2]) -> SkyBlend {
        self.sky_zones.at(at).unwrap_or(SkyBlend {
            cloud_shell_scale: self.cloud_shell_scale,
            haze_scale: self.haze_scale,
            cloud_scroll_rates: [self.cloud_scroll_rate, self.cloud_scroll_rate_2],
            sun_half_extent: self.sun_half_extent,
            sun_sky: SkySource::Defaults,
            skies: [Some((SkySource::Defaults, 1.0)), None],
        })
    }

    /// The textures sky `source` draws with (the three layers and the sun
    /// sprite): the map-wide fields for [`SkySource::Defaults`], else that
    /// volume's own, or `None` for a volume this map did not resolve.
    #[must_use]
    pub fn sky_layers(&self, source: SkySource) -> Option<SkyLayers<'_>> {
        match source {
            SkySource::Defaults => Some(SkyLayers {
                ramp: self.ramp.as_ref(),
                cloud: self.cloud.as_ref(),
                cloud_shell: self.cloud_shell.as_ref(),
                sun: self.sun.as_ref(),
            }),
            SkySource::Volume(k) => {
                self.volume_skies
                    .iter()
                    .find(|(index, _)| *index == k)
                    .map(|(_, own)| SkyLayers {
                        ramp: own.ramp.as_deref(),
                        cloud: own.cloud.as_deref(),
                        cloud_shell: own.cloud_shell.as_deref(),
                        sun: own.sun.as_deref(),
                    })
            }
        }
    }

    /// The sun billboard `blend` draws, as the client rebuilds it whenever its
    /// size or texture changes: the blended size and the dominant sky volume's
    /// texture ([`SkyBlend::sun_sky`]). `None` with no texture or a zero size.
    #[must_use]
    pub fn sun_at(&self, blend: &SkyBlend) -> Option<(MeshDesc, Vec<u8>, Vec<u8>, &SkyTexture)> {
        let texture = self.sky_layers(blend.sun_sky)?.sun?;
        if blend.sun_half_extent == 0.0 {
            return None;
        }
        let sprite = SunSprite::build(self.sun_direction, blend.sun_half_extent, self.radius)?;
        Some((
            sprite.mesh_desc(),
            sprite.vertex_bytes(),
            sprite.index_bytes(),
            texture,
        ))
    }

    /// Whether this map gets a sun sprite.
    ///
    /// No sun texture or a zero size gives none. Both are authored switches: each means *"this map
    /// has no sun"*, and there is no fallback sprite.
    #[must_use]
    pub fn draws_sun(&self) -> bool {
        self.sun.is_some() && self.sun_half_extent != 0.0
    }
}

/// Resolves one sky record string index to a decoded RGBA8 texture.
///
/// # The two steps
///
/// The `Environment` chunk's variant-1 sibling is an ordinary path load table whose entries are
/// two-`u16` encoded id pairs, the same shape [`eden_assets::map::water_shore::FileId`] already
/// decodes for the Water, Shore and Terrain tables, through the same `PathTableWalk`. There are no
/// text filenames in it. So a `StringIndex` is an index into that table and the entry is the file
/// id.
///
/// ⚠ **The walk is spelled `TerrainTextureTable`, and that is a name rather
/// than a semantics.** `TerrainTextureTable::parse` is a bare header check
/// plus the shared walk, with nothing terrain-specific in it; it has three
/// tags' tables going through it. Reusing it is deliberate: two copies of one
/// format would drift.
fn resolve_texture(
    source: &dyn AssetSource,
    table: &TerrainTextureTable,
    index: Option<StringIndex>,
) -> Option<SkyTexture> {
    resolve_layer(source, table, index, Layer::Other)
}

/// Which sky program samples a texture: whether a `DXTL` file reaches it as
/// the D3D9 device holds it ([`sky_format`]).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Layer {
    /// The atmosphere's ramp and cloud layer and the cloud shell's layer.
    Shell,
    /// The sun sprite and the cloud sheet (their programs are not known).
    Other,
}

/// The format a sky layer's blocks are expanded as.
///
/// A `DXTL` layer is sampled as `DXT5`, `(r, g, b, L)` UNMULTIPLIED: the atmosphere multiplies the
/// RAMP by its own alpha but lerps the CLOUD by its alpha with its raw colour, and the shell
/// premultiplies by the texel alpha. Eden's general expansion folds `L` into the colour and writes
/// alpha 255 (`eden_assets::texture::rgba`), which would draw a `DXTL` cloud layer opaque and
/// darkened.
const fn sky_format(format: TextureFormat, layer: Layer) -> TextureFormat {
    match (format, layer) {
        (TextureFormat::Dxtl, Layer::Shell) => TextureFormat::Dxt5,
        (format, _) => format,
    }
}

/// [`resolve_texture`] for one [`Layer`].
fn resolve_layer(
    source: &dyn AssetSource,
    table: &TerrainTextureTable,
    index: Option<StringIndex>,
    layer: Layer,
) -> Option<SkyTexture> {
    let index = index?;
    let id = table.ids().get(usize::from(index.get()))?.get();
    let bytes = fetch(source, id)
        .inspect_err(|error| tracing::warn!(id, %error, "sky texture would not fetch"))
        .ok()?;
    let image = AtexImage::parse(&bytes, DEFAULT_DIMENSION_CAP)
        .inspect_err(|error| tracing::warn!(id, ?error, "sky texture is not an ATEX"))
        .ok()?;

    let desc = image.desc();
    let (width, height) = desc.level_dimensions(0);
    // Both allocations are bounded BEFORE they are made, and against one
    // running total rather than per level: a header declaring a huge image is
    // stopped here rather than by whatever runs out of memory first.
    let blocks_len = desc.level_bytes(0);
    let rgba_len = u64::from(width)
        .saturating_mul(u64::from(height))
        .saturating_mul(4);
    if blocks_len.saturating_add(rgba_len) > MAX_SKY_TEXTURE_BYTES {
        tracing::warn!(id, width, height, "sky texture is larger than the cap");
        return None;
    }
    // An enabled texture pack's replacement (`texmod_hook`), with the
    // channels this layer's expansion gives: `sky_format`'s.
    if let Some((mut image, _)) = crate::texmod_hook::swap_device(&bytes) {
        crate::texmod_hook::as_expanded(sky_format(desc.format, layer), &mut image);
        let (width, height) = (image.width, image.height);
        if let Some(rgba) = crate::texmod_hook::level0_at(image, width, height) {
            return Some(SkyTexture {
                width,
                height,
                rgba,
            });
        }
    }

    let mut blocks = vec![0_u8; usize::try_from(blocks_len).ok()?];
    image
        .decode_level_into(0, &mut blocks)
        .inspect_err(|error| tracing::warn!(id, ?error, "sky texture level 0 would not decode"))
        .ok()?;
    let mut rgba = vec![0_u8; usize::try_from(rgba_len).ok()?];
    expand_into(
        sky_format(desc.format, layer),
        width,
        height,
        &blocks,
        &mut rgba,
    )
    .inspect_err(|error| tracing::warn!(id, ?error, "sky texture would not expand to RGBA"))
    .ok()?;

    Some(SkyTexture {
        width,
        height,
        rgba,
    })
}

/// The five scalars of one map's terrain light.
///
/// # Why a struct of primitives and not an `eden-render` type
///
/// `eden-client` does not depend on `eden-render` and must not: the render
/// crate is the only one that may name vulkano, and the dependency runs the
/// other way through the composition root. So the map side decodes and the
/// **caller** — `eden-cli`, which names both — turns these into the two
/// material constants with `eden_render::light::terrain_light`. That is the
/// same rule `eden_render::light::rig_uniform_from_scene` states for a
/// directional light: *"a light crosses as plain primitives"*.
///
/// # The colours are BGR, and the field names say so
///
/// Byte 0 is blue (**B, G, R**). The bytes are carried in their on-disk order
/// and `terrain_light` does the reversal, which keeps exactly one place in the
/// workspace responsible for it.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct MapTerrainLight {
    /// The directional light's colour, on-disk order.
    pub sun_bgr: [u8; 3],
    /// The directional light's scale, decoded `b / 256`.
    pub sun_intensity: f32,
    /// The ambient colour, on-disk order.
    pub ambient_bgr: [u8; 3],
    /// The ambient scale, decoded `b / 256`.
    pub ambient_intensity: f32,
    /// The sun's direction of travel, `(cos a, 0, sin a)`, from the map's
    /// single authored angle byte.
    ///
    /// **Only `[2]` reaches the terrain constants.** The client multiplies the
    /// sun colour by `sun_intensity * dir.z` — a single scalar, not a
    /// `dot(N, L)` — so a sun at zero elevation contributes nothing at all and
    /// terrain falls back to its ambient. The whole vector is carried because
    /// the sun *sprite* is placed along `-dir` and must be the same vector by
    /// construction.
    pub sun_direction: [f32; 3],
}

/// The map-wide terrain light: the tag-3 record the tag-8 defaults select,
/// paired with the map's single sun angle.
///
/// `None` when the map's light selector names no record, which
/// [`EnvironmentChunk::parse`] already refuses for a well-formed payload — so
/// in practice this is `Some` for every map that decodes at all. It is an
/// `Option` rather than a panic because the selector is file data.
///
/// **The angle and the record come from different sub-chunks and this is the
/// only correct pairing.** The sun angle is authored once per map, in the tag-8
/// record, never per zone; that is why `EnvironmentChunk` exposes `zone_light_full`
/// rather than letting a caller assemble the struct itself.
#[must_use]
pub fn global_terrain_light(env: &EnvironmentChunk) -> Option<MapTerrainLight> {
    let light = env.global_light()?;
    Some(MapTerrainLight {
        sun_bgr: light.color_bgr,
        sun_intensity: light.intensity,
        ambient_bgr: light.ambient_bgr,
        ambient_intensity: light.ambient_intensity,
        sun_direction: env.defaults.sun_direction(),
    })
}

/// Loads one map's terrain light, or `None` if its environment will not decode.
///
/// [`load_map_sky`]'s sibling, and **separate from it deliberately**: a map
/// with no sky record still has a light record, so folding this into
/// [`MapSky`] would leave every interior unlit. `MapLoader::water` walks the
/// same container a third time for the same reason.
#[must_use]
pub fn load_map_terrain_light(source: &dyn AssetSource, file_id: u32) -> Option<MapTerrainLight> {
    global_terrain_light(&load_environment(source, file_id)?)
}

/// [`load_map_terrain_light`] as the environment volumes blend it at world `at` (x, y),
/// [`zone_light_at`]. `None` for `at` is the defaults'.
#[must_use]
pub fn load_map_terrain_light_at(
    source: &dyn AssetSource,
    file_id: u32,
    at: Option<[f32; 2]>,
) -> Option<MapTerrainLight> {
    let env = load_environment(source, file_id)?;
    match at {
        Some(at) => zone_light_at(&env, at),
        None => global_terrain_light(&env),
    }
}

/// The map light the volumes blend at `at`: every volume of positive weight
/// ([`ZoneShape::weight`]) adds its light record (the defaults' when its
/// selector is 0) at that weight, the defaults fill a total below 1, and the
/// sum is divided by `max(total, 1)`: ambient and sun colour per byte, both
/// intensities (the sun angle is never blended). Bytes go back to nearest (assumed, as
/// [`HazeZones`]).
#[must_use]
pub fn zone_light_at(env: &EnvironmentChunk, at: [f32; 2]) -> Option<MapTerrainLight> {
    LightZones::new(env).at(at)
}

/// Loads one map's light volumes ([`LightZones`]), or `None` if its
/// environment will not decode.
#[must_use]
pub fn load_map_light_zones(source: &dyn AssetSource, file_id: u32) -> Option<LightZones> {
    Some(LightZones::new(&load_environment(source, file_id)?))
}

/// The environment volumes' light, built once per map and blended at the camera's look-at point
/// **every frame**, from position alone, with no temporal filter. [`zone_light_at`] has the rule.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct LightZones {
    /// The defaults' light record; `None` when it will not resolve.
    defaults: Option<LightRecord>,
    /// The map's one sun direction (never blended).
    sun_direction: [f32; 3],
    /// Each volume's shape and the light record it adds.
    volumes: Vec<(ZoneShape, LightRecord)>,
}

impl LightZones {
    /// The volumes of `env` over its defaults' light.
    #[must_use]
    pub fn new(env: &EnvironmentChunk) -> Self {
        let Some(defaults) = env.global_light().copied() else {
            return Self::default();
        };
        let volumes = env
            .zones
            .iter()
            .enumerate()
            .filter_map(|(index, zone)| {
                let shape = ZoneShape::of(env, index);
                let light = match zone.selectors.light {
                    0 => defaults,
                    index => env
                        .lights
                        .get(usize::from(index))
                        .copied()
                        .unwrap_or(defaults),
                };
                (shape != ZoneShape::Disabled).then_some((shape, light))
            })
            .collect();
        Self {
            defaults: Some(defaults),
            sun_direction: env.defaults.sun_direction(),
            volumes,
        }
    }

    /// Whether any volume can move the light off the defaults'.
    #[must_use]
    pub fn varies(&self) -> bool {
        !self.volumes.is_empty()
    }

    /// The blended light at world `at` (x, y), `None` when the defaults'
    /// light will not resolve.
    #[must_use]
    pub fn at(&self, at: [f32; 2]) -> Option<MapTerrainLight> {
        let defaults = self.defaults?;
        let mut weight = 0.0_f32;
        let mut sum = [0.0_f32; 8];
        let add = |(weight, sum): (&mut f32, &mut [f32; 8]), light: &LightRecord, w: f32| {
            *weight += w;
            let values = [
                f32::from(light.ambient_bgr[0]),
                f32::from(light.ambient_bgr[1]),
                f32::from(light.ambient_bgr[2]),
                light.ambient_intensity,
                f32::from(light.color_bgr[0]),
                f32::from(light.color_bgr[1]),
                f32::from(light.color_bgr[2]),
                light.intensity,
            ];
            for (total, value) in sum.iter_mut().zip(values) {
                *total = value.mul_add(w, *total);
            }
        };
        for (shape, light) in &self.volumes {
            if let Some(w) = shape.weight(at).filter(|&w| w > 0.0) {
                add((&mut weight, &mut sum), light, w);
            }
        }
        if weight < 1.0 {
            let rest = 1.0 - weight;
            add((&mut weight, &mut sum), &defaults, rest);
        }
        let total = weight.max(1.0);
        let mean = |i: usize| sum.get(i).copied().unwrap_or(0.0) / total;
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a weighted mean of bytes, clamped to 0..=255"
        )]
        let byte = |i: usize| mean(i).round().clamp(0.0, 255.0) as u8;
        Some(MapTerrainLight {
            ambient_bgr: [byte(0), byte(1), byte(2)],
            ambient_intensity: mean(3),
            sun_bgr: [byte(4), byte(5), byte(6)],
            sun_intensity: mean(7),
            sun_direction: self.sun_direction,
        })
    }
}

/// The environment fades `(a, b)` a cinematic made on each map file since it
/// loaded ([`push_env_fade`]), replayed onto its environment every time a
/// loader decodes it ([`faded`]), so the sky, haze, light, post and water all
/// see the faded sets.
static ENV_FADES: std::sync::Mutex<Vec<(u32, u16, u16)>> = std::sync::Mutex::new(Vec::new());

/// Cinematic statement 20 on map file `file_id`
/// (`EnvironmentChunk::env_fade`); the caller then reloads the map's
/// environment.
pub fn push_env_fade(file_id: u32, a: u16, b: u16) {
    if let Ok(mut fades) = ENV_FADES.lock() {
        fades.push((file_id, a, b));
    }
}

/// Drops `file_id`'s fades (a map load).
pub fn clear_env_fades(file_id: u32) {
    if let Ok(mut fades) = ENV_FADES.lock() {
        fades.retain(|&(file, ..)| file != file_id);
    }
}

/// `env` with `file_id`'s fades replayed in order.
pub(crate) fn faded(file_id: u32, mut env: EnvironmentChunk) -> EnvironmentChunk {
    if let Ok(fades) = ENV_FADES.lock() {
        for &(_, a, b) in fades.iter().filter(|(file, ..)| *file == file_id) {
            env.env_fade(a, b);
        }
    }
    env
}

/// One map's `Environment` data chunk, decoded, or `None` with a `warn!`.
fn load_environment(source: &dyn AssetSource, file_id: u32) -> Option<EnvironmentChunk> {
    let bytes = fetch(source, file_id)
        .inspect_err(|error| tracing::warn!(file_id, %error, "map fetch failed"))
        .ok()?;
    let container = MapChunks::parse(&bytes)
        .inspect_err(|error| tracing::warn!(file_id, %error, "map container would not walk"))
        .ok()?;
    // The DATA half, not the variant-1 filename sibling -- the same predicate
    // `load_map_sky` uses and for the same reason.
    let data = container
        .by_tag(ChunkTag::Environment)
        .find(|chunk| !chunk.id.is_path_table())?;
    EnvironmentChunk::parse(data.bytes)
        .inspect_err(|error| tracing::warn!(file_id, %error, "environment would not decode"))
        .ok()
        .map(|env| faded(file_id, env))
}

/// The client's last full-frame draw with post effects off, for one map.
///
/// With post effects disabled or unsupported and a positive bloom amount: one white full-screen
/// quad whose model colour is [`MapPost::grey`], blended `DST_COLOR / SRC_COLOR` — the frame times
/// `2 * grey / 255`, saturating.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct MapPost {
    /// The environment's bloom amount, [`EffectRecord::bloom`].
    ///
    /// [`EffectRecord::bloom`]: eden_assets::map::sky::EffectRecord::bloom
    pub bloom: f32,
    /// The quad's grey, or `None` when the client draws no quad (bloom `0`).
    pub grey: Option<u8>,
    /// The environment's tint (the record's `tint_a` / `tint_b`), which the death override lerps
    /// from (`crate::post_override`).
    pub tint: crate::post_override::EnvTint,
}

/// The grey of the post-off quad: `min(255, floor(bloom * s * 255 + 128))` with `s = 0.25`, or
/// `0.125` when `halved` (the pregame's Chapter 1). `None` when `bloom <= 0`, where the client
/// skips the draw.
#[must_use]
pub fn post_grey(bloom: f32, halved: bool) -> Option<u8> {
    // Written so a NaN takes the no-quad branch too.
    if bloom.is_nan() || bloom <= 0.0 {
        return None;
    }
    let scale = if halved { 0.125 } else { 0.25 };
    let grey = (bloom * scale * 255.0 + 128.0).floor().min(255.0);
    // `grey` is in `128..=255` here: bloom > 0 and the `min` above.
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a floored value already clamped to 128..=255"
    )]
    Some(grey as u8)
}

/// The map-wide post block: the effect record the tag-8 defaults select.
///
/// **The defaults, like every other environment field Eden reads today.** The client blends the
/// environments of the (at most two) zones around the camera every frame, and the post block with
/// them; a camera inside a zone whose effect differs from the defaults' sees the blend, which Eden
/// does not model.
#[must_use]
pub fn global_post(env: &EnvironmentChunk) -> Option<MapPost> {
    let effect = env.effect(&env.defaults.selectors)?;
    let bloom = effect.bloom;
    Some(MapPost {
        bloom,
        grey: post_grey(bloom, false),
        tint: crate::post_override::EnvTint::from_record(
            effect.tint_a,
            effect.tint_b,
            effect.tint_colour_bgr,
        ),
    })
}

/// Loads one map's post block, or `None` if its environment will not decode.
#[must_use]
pub fn load_map_post(source: &dyn AssetSource, file_id: u32) -> Option<MapPost> {
    global_post(&load_environment(source, file_id)?)
}

/// The map-wide sky and haze: the records the tag-8 defaults select.
///
/// `None` when the map authors no sky — interiors — where the client leaves its
/// clear colour visible.
///
/// **This does not treat selector `0` as "none", and that asymmetry is the client's.**
/// [`EnvironmentChunk::zone_sky`] does, for a *zone*; for the defaults record `skies[0]` really is
/// the map's global sky. [`EnvironmentChunk::global_light`] documents the same rule for lighting.
#[must_use]
pub fn global_sky(env: &EnvironmentChunk) -> Option<(SkyRecord, HazeRecord)> {
    let sky = *env.skies.get(usize::from(env.defaults.selectors.sky))?;
    let haze = *env.hazes.get(usize::from(env.defaults.selectors.haze))?;
    Some((sky, haze))
}

/// `haze`'s colour, **reversed out of its on-disk B, G, R order** and scaled
/// to `0..=1` -- see [`MapSky::haze_color`] for what the straight read cost.
pub(crate) fn haze_rgb(haze: HazeRecord) -> [f32; 3] {
    // BYTE 2 IS RED.
    [
        f32::from(haze.color_bgr[2]) / 255.0,
        f32::from(haze.color_bgr[1]) / 255.0,
        f32::from(haze.color_bgr[0]) / 255.0,
    ]
}

/// One environment volume's weight shape and the haze it contributes
/// ([`HazeZones`]).
#[derive(Clone, PartialEq, Debug)]
struct HazeVolume {
    shape: ZoneShape,
    /// The zone's own haze when its selector names one, else the defaults', so a volume that
    /// overrides nothing still adds its weight.
    haze: HazeRecord,
}

impl HazeVolume {
    /// [`ZoneShape::weight`] of this volume.
    fn weight(&self, at: [f32; 2]) -> Option<f32> {
        self.shape.weight(at)
    }
}

/// An environment volume's weight shape, weighed at the look-at point.
#[derive(Clone, PartialEq, Debug)]
pub enum ZoneShape {
    /// No polygon: a circle `(centre, inner², outer²)`.
    Circle([f32; 2], f32, f32),
    /// A sub-chunk 12 polygon: rejected outside, else `min(d² / feather², 1)` with `d²` the squared
    /// distance to the nearest edge of the closed polygon, `1` for a zero feather. The feather² is
    /// the record's inner radius squared.
    Polygon(Vec<[f32; 2]>, f32),
    /// Tagged and disabled at load (sub-chunk 11 flag bit 0): skipped.
    Disabled,
}

impl ZoneShape {
    /// Zone `index` of `env`.
    #[must_use]
    pub fn of(env: &EnvironmentChunk, index: usize) -> Self {
        let Some(zone) = env.zones.get(index) else {
            return Self::Disabled;
        };
        if env.zone_disabled.get(index).copied().unwrap_or(false) {
            return Self::Disabled;
        }
        match env.zone_polygons.get(index) {
            Some(points) if !points.is_empty() => {
                Self::Polygon(points.clone(), zone.inner_radius_sq())
            }
            _ => Self::Circle(
                [zone.centre_x, zone.centre_y],
                zone.inner_radius_sq(),
                zone.outer_radius_sq(),
            ),
        }
    }

    /// The weight at world `at` (x, y), `None` when the volume rejects it.
    #[must_use]
    pub fn weight(&self, at: [f32; 2]) -> Option<f32> {
        match self {
            Self::Circle(centre, inner_sq, outer_sq) => {
                zone_weight((*centre, *inner_sq, *outer_sq), at)
            }
            Self::Polygon(points, feather_sq) => {
                if !polygon_contains(points, at) {
                    return None;
                }
                if *feather_sq == 0.0 {
                    return Some(1.0);
                }
                let d2 = closed_edges(points)
                    .map(|(a, b)| dist_sq_to_segment(at, a, b))
                    .fold(f32::INFINITY, f32::min);
                Some((d2 / feather_sq).min(1.0))
            }
            Self::Disabled => None,
        }
    }
}

/// The closed polygon's edges, the last back to the first.
fn closed_edges(points: &[[f32; 2]]) -> impl Iterator<Item = ([f32; 2], [f32; 2])> + '_ {
    points
        .iter()
        .copied()
        .zip(points.iter().copied().cycle().skip(1))
}

/// An even-odd crossing test. The client's edge convention (a point exactly on an edge) is not
/// known.
fn polygon_contains(points: &[[f32; 2]], at: [f32; 2]) -> bool {
    let mut inside = false;
    for (a, b) in closed_edges(points) {
        if (a[1] > at[1]) != (b[1] > at[1]) {
            let x = (b[0] - a[0]) * (at[1] - a[1]) / (b[1] - a[1]) + a[0];
            if at[0] < x {
                inside = !inside;
            }
        }
    }
    inside
}

/// The squared distance from `p` to segment `ab`.
fn dist_sq_to_segment(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let len_sq = dx.mul_add(dx, dy * dy);
    let t = if len_sq > 0.0 {
        (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / len_sq).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let (ex, ey) = (p[0] - t.mul_add(dx, a[0]), p[1] - t.mul_add(dy, a[1]));
    ex.mul_add(ex, ey * ey)
}

/// An environment volume's circle weight at world `at`: rejected (`None`) past the outer radius,
/// `1` inside the inner, linear in `d²` between. `(centre, inner², outer²)` with the radii squared.
pub(crate) fn zone_weight(
    (centre, inner_sq, outer_sq): ([f32; 2], f32, f32),
    at: [f32; 2],
) -> Option<f32> {
    let dx = at[0] - centre[0];
    let dy = at[1] - centre[1];
    let d2 = dx.mul_add(dx, dy * dy);
    if d2 > outer_sq {
        return None;
    }
    if d2 < inner_sq {
        return Some(1.0);
    }
    let span = outer_sq - inner_sq;
    (span > 0.0).then_some((outer_sq - d2) / span)
}

/// The map's haze as the environment volumes blend it, every frame, from the camera's **look-at**
/// point, x and y only.
///
/// * Every volume of positive weight adds its haze (or the defaults') at that weight: all seven
///   scalars, the colour per byte. No two-zone truncation; that is the sky's and the cloud's.
/// * Below a total weight of 1 the defaults fill the rest, so open ground fades to the map's global
///   haze.
/// * The result is the sum over `max(total, 1)`; the colour goes back to bytes (assumed: to
///   nearest).
///
/// Polygon volumes and the volumes tagged disabled at load weigh as [`ZoneShape`] says. `EnvFade`
/// (cinematic statement 20) does not turn a volume on; it copies one tagged environment into
/// another ([`push_env_fade`], `EnvironmentChunk::env_fade`). The global haze multiplier is applied
/// after the blend ([`MapSky::haze_at`]), as the client does.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct HazeZones {
    defaults: Option<HazeRecord>,
    volumes: Vec<HazeVolume>,
}

impl HazeZones {
    /// The volumes of `env` over its defaults' haze. Empty (every lookup
    /// `None`) when no volume overrides the haze: the blend of the defaults
    /// with itself is the defaults.
    #[must_use]
    pub fn new(env: &EnvironmentChunk) -> Self {
        let Some(defaults) = env
            .hazes
            .get(usize::from(env.defaults.selectors.haze))
            .copied()
        else {
            return Self::default();
        };
        if !env.zones.iter().any(|zone| zone.selectors.haze != 0) {
            return Self::default();
        }
        let volumes = env
            .zones
            .iter()
            .enumerate()
            .map(|(index, zone)| HazeVolume {
                shape: ZoneShape::of(env, index),
                haze: match zone.selectors.haze {
                    0 => defaults,
                    index => env
                        .hazes
                        .get(usize::from(index))
                        .copied()
                        .unwrap_or(defaults),
                },
            })
            .collect();
        Self {
            defaults: Some(defaults),
            volumes,
        }
    }

    /// The blended haze at world `at` (x, y), or `None` when no volume
    /// overrides the map's haze.
    #[must_use]
    pub fn at(&self, at: [f32; 2]) -> Option<HazeRecord> {
        let defaults = self.defaults?;
        let mut sum = HazeSum::default();
        for volume in &self.volumes {
            if let Some(weight) = volume.weight(at).filter(|&w| w > 0.0) {
                sum.add(volume.haze, weight);
            }
        }
        if sum.weight < 1.0 {
            sum.add(defaults, 1.0 - sum.weight);
        }
        Some(sum.get())
    }
}

/// The haze accumulator: the weighted sums of a haze record's seven scalars.
#[derive(Default)]
struct HazeSum {
    weight: f32,
    colour_bgr: [f32; 3],
    start: f32,
    end: f32,
    height_0: f32,
    height_1: f32,
}

impl HazeSum {
    fn add(&mut self, haze: HazeRecord, weight: f32) {
        self.weight += weight;
        for (sum, byte) in self.colour_bgr.iter_mut().zip(haze.color_bgr) {
            *sum = f32::from(byte).mul_add(weight, *sum);
        }
        self.start = haze.start.mul_add(weight, self.start);
        self.end = haze.end.mul_add(weight, self.end);
        self.height_0 = haze.height_0.mul_add(weight, self.height_0);
        self.height_1 = haze.height_1.mul_add(weight, self.height_1);
    }

    fn get(&self) -> HazeRecord {
        let total = self.weight.max(1.0);
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a weighted mean of bytes, clamped to 0..=255"
        )]
        let byte = |sum: f32| (sum / total).round().clamp(0.0, 255.0) as u8;
        HazeRecord {
            color_bgr: self.colour_bgr.map(byte),
            start: self.start / total,
            end: self.end / total,
            height_0: self.height_0 / total,
            height_1: self.height_1 / total,
        }
    }
}

/// One frame's blended sky floats ([`MapSky::sky_at`]).
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct SkyBlend {
    /// The cloud shell's scale, [`cloud_shell_scale`] of the blended sky value.
    pub cloud_shell_scale: f32,
    /// The haze scale of the blended haze bias and height
    /// (`SkyRecord::haze_scale`'s rule).
    pub haze_scale: [f32; 2],
    /// The blended layer 1 and layer 2 scroll rates.
    pub cloud_scroll_rates: [f32; 2],
    /// The sun sprite's half-extent: the blended sun size times
    /// [`SUN_SIZE_SCALE`].
    pub sun_half_extent: f32,
    /// Whose sun texture the sprite takes: that of the heaviest volume with its own sky (strictly
    /// heavier than any before it), else the defaults'.
    pub sun_sky: SkySource,
    /// The skies whose textures draw, heaviest first, their weights summing to 1: each volume adds
    /// its weight to its own sky or the defaults', the defaults take the rest below 1, then the two
    /// heaviest are kept and normalised. Both two-sky shaders lerp by `skies[0]`'s weight.
    pub skies: [Option<(SkySource, f32)>; 2],
}

/// A sky a selection names: the defaults', or an environment volume's.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum SkySource {
    /// The map-wide sky.
    Defaults,
    /// Zone `k`'s own sky.
    Volume(usize),
}

/// One volume's own sky textures ([`MapSky::volume_skies`]).
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct VolumeSky {
    /// The ramp.
    pub ramp: Option<Arc<SkyTexture>>,
    /// Cloud layer 1.
    pub cloud: Option<Arc<SkyTexture>>,
    /// Cloud layer 2 (the cloud shell's).
    pub cloud_shell: Option<Arc<SkyTexture>>,
    /// The sun sprite's.
    pub sun: Option<Arc<SkyTexture>>,
}

/// A sky's textures by reference ([`MapSky::sky_layers`]); `None` is the
/// client's 1x1 transparent black for the three layers and no sun for the
/// sprite.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct SkyLayers<'a> {
    /// The ramp.
    pub ramp: Option<&'a SkyTexture>,
    /// Cloud layer 1.
    pub cloud: Option<&'a SkyTexture>,
    /// Cloud layer 2.
    pub cloud_shell: Option<&'a SkyTexture>,
    /// The sun sprite's.
    pub sun: Option<&'a SkyTexture>,
}

/// The sky floats as the environment volumes blend them. Every volume of positive weight adds its
/// own sky (a non-zero sky selector) or the defaults' at that weight: the cloud shell scale, haze
/// bias and height, both scroll rates and the sun size. Below a total of 1 the defaults fill the
/// rest; the result is the sum over the total. The same rule as [`HazeZones`]; no two-sky
/// truncation, which is the texture selection's ([`SkyBlend::skies`]), not the floats'.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct SkyZones {
    defaults: Option<SkyRecord>,
    /// Each volume's shape and its own sky (`None`: it adds the defaults').
    volumes: Vec<(ZoneShape, Option<SkyRecord>)>,
}

/// A source already selected takes the weight on top, else it is appended.
fn select_add(selects: &mut Vec<(SkySource, f32)>, source: SkySource, weight: f32) {
    if let Some((_, w)) = selects.iter_mut().find(|(s, _)| *s == source) {
        *w += weight;
    } else {
        selects.push((source, weight));
    }
}

/// Heaviest first, at most two, each over their sum. Assumed: equal weights keep the order they
/// were added in.
fn top_two(mut selects: Vec<(SkySource, f32)>) -> [Option<(SkySource, f32)>; 2] {
    selects.sort_by(|a, b| b.1.total_cmp(&a.1));
    selects.truncate(2);
    let sum: f32 = selects.iter().map(|(_, w)| w).sum();
    let scale = if sum > 0.0 { 1.0 / sum } else { 1.0 };
    let mut out = [None; 2];
    for (slot, (source, w)) in out.iter_mut().zip(selects) {
        *slot = Some((source, w * scale));
    }
    out
}

impl SkyZones {
    /// The volumes of `env` over its defaults' sky. Empty (every lookup
    /// `None`) when no volume selects a sky.
    #[must_use]
    pub fn new(env: &EnvironmentChunk) -> Self {
        // `global_sky`'s record, without its haze.
        let Some(&defaults) = env.skies.get(usize::from(env.defaults.selectors.sky)) else {
            return Self::default();
        };
        if !env.zones.iter().any(|zone| env.zone_sky(zone).is_some()) {
            return Self::default();
        }
        let volumes = env
            .zones
            .iter()
            .enumerate()
            .map(|(index, zone)| (ZoneShape::of(env, index), env.zone_sky(zone).copied()))
            .collect();
        Self {
            defaults: Some(defaults),
            volumes,
        }
    }

    /// The blended floats at world `at` (x, y), or `None` when no volume
    /// selects a sky.
    #[must_use]
    pub fn at(&self, at: [f32; 2]) -> Option<SkyBlend> {
        let defaults = self.defaults?;
        let floats = |sky: &SkyRecord| {
            [
                sky.cloud_shell_scale,
                sky.haze_bias,
                sky.haze_height,
                sky.cloud_scroll_0,
                sky.cloud_scroll_1,
                sky.sun_size,
            ]
        };
        let mut weight = 0.0_f32;
        let mut sum = [0.0_f32; 6];
        let mut selects = Vec::new();
        // The sun-texture pick starts at the defaults, weight -1.
        let (mut sun_sky, mut sun_weight) = (SkySource::Defaults, -1.0_f32);
        for (index, (shape, own)) in self.volumes.iter().enumerate() {
            // A volume on its outer edge weighs 0 and still selects.
            let Some(w) = shape.weight(at) else {
                continue;
            };
            let source = own.map_or(SkySource::Defaults, |_| SkySource::Volume(index));
            select_add(&mut selects, source, w);
            if own.is_some() && sun_weight < w {
                (sun_sky, sun_weight) = (source, w);
            }
            weight += w;
            for (s, v) in sum
                .iter_mut()
                .zip(floats(own.as_ref().unwrap_or(&defaults)))
            {
                *s = v.mul_add(w, *s);
            }
        }
        if weight < 1.0 {
            let w = 1.0 - weight;
            weight += w;
            select_add(&mut selects, SkySource::Defaults, w);
            for (s, v) in sum.iter_mut().zip(floats(&defaults)) {
                *s = v.mul_add(w, *s);
            }
        }
        // Multiplied by the reciprocal.
        let inverse = 1.0 / weight.max(1.0);
        let [shell, bias, height, rate_0, rate_1, sun_size] = sum.map(|s| s * inverse);
        let (x, y) = SkyRecord {
            haze_bias: bias,
            haze_height: height,
            ..defaults
        }
        .haze_scale();
        Some(SkyBlend {
            cloud_shell_scale: cloud_shell_scale(shell),
            haze_scale: [x, y],
            cloud_scroll_rates: [rate_0, rate_1],
            sun_half_extent: sun_size * SUN_SIZE_SCALE,
            sun_sky,
            skies: top_two(selects),
        })
    }
}

/// Loads one map's sky, or `None` if it has none.
///
/// Every failure is a `None` with a `warn!`, not an error: a map with no sky
/// is ordinary, and the viewer's answer to all of them is the same — draw the
/// world and leave the clear colour where the sky would be, which is what the
/// client does on an interior.
#[must_use]
pub fn load_map_sky(source: &dyn AssetSource, file_id: u32) -> Option<MapSky> {
    let bytes = fetch(source, file_id)
        .inspect_err(|error| tracing::warn!(file_id, %error, "map fetch failed"))
        .ok()?;
    let container = MapChunks::parse(&bytes)
        .inspect_err(|error| tracing::warn!(file_id, %error, "map container would not walk"))
        .ok()?;

    // The same variant predicate `map_content::geometry::load_map` uses, and for the
    // same reason: the variant-1 sibling with this tag is the FILENAME TABLE,
    // and it is last in most maps. Selecting "the last chunk with this tag"
    // gets the filenames and never sees the environment data. Here BOTH
    // halves are wanted, so they are separated rather than filtered.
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
        .map(|env| faded(file_id, env))?;

    let (sky, haze) = global_sky(&env)?;
    let mut out = MapSky::new(sky, haze, env.defaults.sun_direction(), SHELL_RADIUS);
    out.haze_zones = HazeZones::new(&env);
    out.sky_zones = SkyZones::new(&env);

    // A missing or malformed filename table costs the textures and not the sky: an unresolvable
    // name draws the 1x1 fallback, and this reaches the renderer as the same `None`.
    if let Some(table) = paths.and_then(|chunk| {
        TerrainTextureTable::parse(chunk.bytes)
            .inspect_err(|error| {
                tracing::warn!(file_id, ?error, "sky filename table would not walk");
            })
            .ok()
    }) {
        out.ramp = resolve_layer(source, &table, sky.ramp_texture, Layer::Shell);
        out.cloud = resolve_layer(source, &table, sky.cloud_texture_0, Layer::Shell);
        out.cloud_shell = resolve_layer(source, &table, sky.cloud_texture_1, Layer::Shell);
        // The sun goes through the SAME resolver as the other two -- it is a sky record string
        // index like them, and `resolve_texture` takes any index. An unresolved sun stays `None`
        // and `draws_sun` says so.
        out.sun = resolve_texture(source, &table, sky.sun_texture);
        // Each volume's own sky (the selected skies' three layers and sun), one decode per string
        // index.
        let mut cache: BTreeMap<(u16, bool), Option<Arc<SkyTexture>>> = BTreeMap::new();
        let mut shared = |index: Option<StringIndex>, layer: Layer| {
            let index = index?;
            cache
                .entry((index.get(), layer == Layer::Shell))
                .or_insert_with(|| resolve_layer(source, &table, Some(index), layer).map(Arc::new))
                .clone()
        };
        for (k, zone) in env.zones.iter().enumerate() {
            if let Some(own) = env.zone_sky(zone) {
                out.volume_skies.push((
                    k,
                    VolumeSky {
                        ramp: shared(own.ramp_texture, Layer::Shell),
                        cloud: shared(own.cloud_texture_0, Layer::Shell),
                        cloud_shell: shared(own.cloud_texture_1, Layer::Shell),
                        sun: shared(own.sun_texture, Layer::Other),
                    },
                ));
            }
        }
        // Every cloud record's sheet; the frame picks the drawn ones
        // (`MapSky::clouds_at`). No texture name means no sheet.
        out.cloud_zones = CloudZones::new(&env);
        for (index, cloud) in env.clouds.iter().enumerate() {
            let Ok(index) = u16::try_from(index) else {
                break;
            };
            if let Some(texture) = resolve_texture(source, &table, cloud.texture) {
                out.sheets.push(MapCloudSheet::new(index, cloud, texture));
            }
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests;

// ---------------------------------------------------------------------------
// The ramp resolves on real bytes
// ---------------------------------------------------------------------------

#[cfg(test)]
mod retail;

#[cfg(test)]
mod haze_zone_tests;

#[cfg(test)]
mod light_zone_tests;

#[cfg(test)]
mod scroll_tests;

#[cfg(test)]
mod sky_zone_tests;
