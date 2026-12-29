//! What loading a map does to whatever it is drawn on ([`MapSurface`], one
//! body for the window and the offscreen frame), and the switches that body
//! reads.

use eden_client::map_content::shore::MapShore;
use eden_client::map_content::sky::{MapSky, SkyBlend, SkySource, SkyTexture};
use eden_client::map_content::water::MapWater;
use eden_render::sky::SkySelect;
use eden_render::terrain::TerrainMesh;
use eden_render::terrain::pass::TileLevels;
use eden_render::water::WaterShading;
use eden_render::water::disc::WaterDisc;
use eden_render::water::shore::{ShoreDraw, ShoreTexture, ShoreUpload};
use eden_render::{RenderError, WorldFrame};

pub mod markers;

/// What loading a map does to whatever it is drawn on beyond the
/// [`WorldFrame`] calls themselves.
///
/// One body for both renderers (`WindowUi`, `OffscreenMap`): both are
/// [`WorldFrame`]s, and a second impl is exactly where the two would drift.
pub trait MapSurface: WorldFrame + Sized {
    /// Uploads the ground, unless `EDEN_SKIP` leaves it out.
    fn load_map_terrain(
        &mut self,
        mesh: &TerrainMesh,
        tiles: &[TileLevels],
    ) -> Result<(), RenderError> {
        if skip().terrain() {
            return Ok(());
        }
        self.load_terrain(mesh, tiles)
    }
    /// The map's sky shell, every sky's layers and the overhead cloud sheets,
    /// unless `EDEN_SKY` leaves the sky out.
    fn load_map_sky(&mut self, sky: &MapSky) -> Result<(), RenderError> {
        if !sky_enabled() {
            self.clear_sky();
            return Ok(());
        }
        self.load_sky(sky.desc, &sky.vertices, &sky.indices)?;
        // Every sky's layers (the defaults' and each
        // volume's), selected per frame (`sky_select::apply`).
        upload(sky, self)?;
        // The overhead cloud sheets, slot `i` = `sky.sheets[i]`;
        // `EDEN_CLOUD_SHEET=0` leaves them out.
        if !sky.sheets.is_empty() && crate::map_frame::cloud_sheet_enabled() {
            let (desc, vertices, indices) =
                eden_client::map_content::sky::MapCloudSheet::geometry();
            let images: Vec<eden_render::sky::SheetImages<'_>> = sky
                .sheets
                .iter()
                .map(|sheet| eden_render::sky::SheetImages {
                    texture: (
                        sheet.texture.width,
                        sheet.texture.height,
                        &sheet.texture.rgba,
                    ),
                    cut: sheet
                        .cut
                        .as_ref()
                        .map(|c| (c.width, c.height, c.rgba.as_slice())),
                    canopy: sheet.texture.is_canopy(),
                })
                .collect();
            self.load_cloud_sheet(desc, (&vertices, &indices), &images)?;
        }
        Ok(())
    }
    /// The sun billboard `blend` draws (`MapSky::sun_at`), or
    /// none.
    fn set_sun(&mut self, sky: &MapSky, blend: &SkyBlend) -> Result<(), RenderError> {
        let Some((desc, vertices, indices, texture)) = sky.sun_at(blend) else {
            self.clear_sun();
            return Ok(());
        };
        self.load_sun(desc, &vertices, &indices)?;
        self.set_sun_texture(texture.width, texture.height, &texture.rgba)
    }
    /// The disc with its shading, then the pattern layer.
    fn load_map_water(
        &mut self,
        water: &MapWater,
        disc: &WaterDisc,
        shading: WaterShading,
    ) -> Result<(), RenderError> {
        if skip().water() {
            self.clear_water();
            return Ok(());
        }
        self.load_water(disc.desc(), disc.vertices(), disc.indices(), shading)?;
        if let Some(pattern) = water.pattern_texture.as_ref() {
            self.set_water_pattern(pattern.width, pattern.height, &pattern.rgba)?;
        }
        if let Some(perturb) = water.perturb_texture.as_ref() {
            self.set_water_perturb(Some((perturb.width, perturb.height, &perturb.rgba)))?;
        }
        // Technique 1's 32 noise frames (`WaterFrame::noise_frame`).
        let noise: Vec<(u32, u32, &[u8])> = water
            .noise_textures
            .iter()
            .map(|t| (t.width, t.height, t.rgba.as_slice()))
            .collect();
        self.set_water_noise(&noise)?;
        // The shore rides the water pass; `world_order` splices it at band 6.
        if let Some(shore) = water.shore.as_ref().filter(|_| shore_enabled()) {
            let (vertices, indices, draws) = shore_parts(shore);
            let textures: Vec<ShoreTexture<'_>> = shore
                .textures
                .iter()
                .map(|t| ShoreTexture {
                    width: t.width,
                    height: t.height,
                    rgba: &t.rgba,
                    // The file's own levels.
                    blocks: t
                        .blocks
                        .as_ref()
                        .map(|(kind, levels)| eden_render::BlockImage {
                            format: crate::scene_texture::block_format(*kind),
                            width: t.width,
                            height: t.height,
                            levels,
                        }),
                })
                .collect();
            if !draws.is_empty() {
                self.set_water_shore(Some(&ShoreUpload {
                    vertices: &vertices,
                    indices: &indices,
                    draws: &draws,
                    textures: &textures,
                    tint: shore.tint,
                    ambient: shore.ambient,
                }))?;
            }
        }
        Ok(())
    }
    /// The water's pattern and perturbation textures, when the zone blend's
    /// winner changes record (`None` pattern: the client's opaque black).
    fn set_water_textures(
        &mut self,
        pattern: Option<&eden_client::map_content::water::WaterTexture>,
        perturb: Option<&eden_client::map_content::water::WaterTexture>,
    ) -> Result<(), RenderError> {
        // The water's stand-in for an absent pattern name:
        // a solid texture `0xff000000`, opaque black.
        const OPAQUE_BLACK: [u8; 4] = [0, 0, 0, u8::MAX];
        match pattern {
            Some(t) => self.set_water_pattern(t.width, t.height, &t.rgba)?,
            None => self.set_water_pattern(1, 1, &OPAQUE_BLACK)?,
        }
        self.set_water_perturb(perturb.map(|t| (t.width, t.height, t.rgba.as_slice())))
    }
}

impl<T: WorldFrame> MapSurface for T {}

/// `EDEN_SKIP=terrain,water,props,foliage` (any subset, comma-separated):
/// load the map without those parts. The comparison tool renders a frame once
/// per part left out and calls a pixel a part's when only that removal
/// changes it (its class masks). Unset draws
/// everything; the sky has its own switch, `EDEN_SKY`.
pub const SKIP_ENV: &str = "EDEN_SKIP";

/// What `EDEN_SKIP` leaves out: one bit per part, in [`SKIP_PARTS`] order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Skip(u8);

impl Skip {
    fn has(self, bit: u8) -> bool {
        self.0 & (1 << bit) != 0
    }
    /// The ground.
    pub fn terrain(self) -> bool {
        self.has(0)
    }
    /// The sea disc and its shore.
    pub fn water(self) -> bool {
        self.has(1)
    }
    /// The authored props.
    pub fn props(self) -> bool {
        self.has(2)
    }
    /// The generated foliage.
    pub fn foliage(self) -> bool {
        self.has(3)
    }

    /// `none`, or the skipped parts joined by `+`, for the camera line.
    pub fn label(self) -> String {
        let parts: Vec<&str> = (0_u8..)
            .zip(SKIP_PARTS)
            .filter_map(|(bit, name)| self.has(bit).then_some(name))
            .collect();
        if parts.is_empty() {
            "none".to_owned()
        } else {
            parts.join("+")
        }
    }
}

/// The parts `EDEN_SKIP` names, in bit order.
const SKIP_PARTS: [&str; 4] = ["terrain", "water", "props", "foliage"];

/// `EDEN_SKIP`, parsed.
///
/// # Errors
///
/// A name that is not one of the four, so a typo fails the shot instead of
/// drawing the part the tool asked to be absent.
pub fn skip_setting(value: Option<&str>) -> Result<Skip, String> {
    let mut skip = Skip::default();
    for name in value.into_iter().flat_map(|text| text.split(',')) {
        let name = name.trim();
        if name.is_empty() {
            continue;
        }
        let bit = (0_u8..)
            .zip(SKIP_PARTS)
            .find_map(|(bit, part)| (part == name).then_some(bit))
            .ok_or_else(|| {
                format!("{SKIP_ENV} names terrain, water, props or foliage; got {name:?}")
            })?;
        skip.0 |= 1 << bit;
    }
    Ok(skip)
}

/// The window's reading, read once per process: a malformed value skips
/// nothing and says so once at WARN, so a typo cannot silently draw the part
/// the user meant to leave out. A shot has already refused one through
/// [`skip_setting`].
pub fn skip() -> Skip {
    static SKIP: std::sync::OnceLock<Skip> = std::sync::OnceLock::new();
    *SKIP.get_or_init(|| {
        skip_setting(std::env::var(SKIP_ENV).ok().as_deref()).unwrap_or_else(|error| {
            tracing::warn!(%error, "EDEN_SKIP ignored: every part is drawn");
            Skip::default()
        })
    })
}

/// `EDEN_SHORE=0` turns the shore foam off, for an A/B.
pub const SHORE_ENV: &str = "EDEN_SHORE";

fn shore_enabled() -> bool {
    eden_render::switches::on(SHORE_ENV)
}

/// `EDEN_SKY=0` loads no sky, so its pixels keep the clear colour. `1` or
/// unset draws it.
pub const SKY_ENV: &str = "EDEN_SKY";

/// `EDEN_SKY`, parsed: whether the sky is drawn.
///
/// # Errors
///
/// A value other than `0` or `1`. A shot refuses it rather than drawing a sky
/// the comparison tool asked to be absent.
pub fn sky_setting(value: Option<&str>) -> Result<bool, String> {
    match value.map(str::trim) {
        None | Some("1") => Ok(true),
        Some("0") => Ok(false),
        Some(other) => Err(format!("{SKY_ENV} wants 0 or 1; got {other:?}")),
    }
}

/// The window's reading: a malformed value draws the sky. A shot has already
/// refused one through [`sky_setting`].
pub fn sky_enabled() -> bool {
    sky_setting(eden_render::switches::var(SKY_ENV).as_deref()).unwrap_or(true)
}

/// A map's ribbons as the renderer's three buffers, and one report line.
fn shore_parts(shore: &MapShore) -> (Vec<u8>, Vec<u16>, Vec<ShoreDraw>) {
    let draws: Vec<ShoreDraw> = shore
        .draw_ranges()
        .into_iter()
        .map(
            |(first_index, index_count, vertex_offset, texture, period)| ShoreDraw {
                first_index,
                index_count,
                vertex_offset,
                texture: u32::try_from(texture).unwrap_or(u32::MAX),
                period,
            },
        )
        .collect();
    // Where the first ribbon starts, so a repro camera can be aimed at a shore.
    let first = shore
        .ribbons
        .first()
        .and_then(|r| r.geometry.vertices.first())
        .map(|v| [v.position[0], v.position[1]]);
    eden_base::report(&format_args!(
        "shore: {} ribbons, {} foam textures, tint {:?}, ambient share {:?}, {} chains without a \
         texture, first ribbon at {first:?}",
        draws.len(),
        shore.textures.len(),
        shore.tint,
        shore.ambient,
        shore.chains_without_texture,
    ));
    (shore.vertex_bytes(), shore.indices(), draws)
}

/// A texture's key in the renderer's sky library: its pixels' heap address,
/// which moving the `MapSky` does not change (a volume sharing a file shares
/// the `Arc`, so one upload).
pub fn key(texture: &SkyTexture) -> u64 {
    u64::try_from(texture.rgba.as_ptr().addr()).unwrap_or(u64::MAX)
}

/// `source`'s layers as library keys.
pub fn select_of(sky: &MapSky, source: SkySource) -> SkySelect {
    sky.sky_layers(source)
        .map_or_else(SkySelect::default, |layers| SkySelect {
            ramp: layers.ramp.map(key),
            cloud: layers.cloud.map(key),
            cloud_shell: layers.cloud_shell.map(key),
            canopy: layers.cloud_shell.is_some_and(SkyTexture::is_canopy),
        })
}

/// Uploads the defaults' and every volume's layers, then selects the
/// defaults alone (the map-wide sky until the first frame's `sky_select::apply`).
///
/// # Errors
///
/// The renderer's upload or descriptor error.
pub fn upload(sky: &MapSky, renderer: &mut impl MapSurface) -> Result<(), RenderError> {
    let sources = std::iter::once(SkySource::Defaults)
        .chain(sky.volume_skies.iter().map(|(k, _)| SkySource::Volume(*k)));
    for source in sources {
        let Some(layers) = sky.sky_layers(source) else {
            continue;
        };
        for texture in [layers.ramp, layers.cloud, layers.cloud_shell]
            .into_iter()
            .flatten()
        {
            renderer.add_sky_texture(key(texture), texture.width, texture.height, &texture.rgba)?;
        }
    }
    renderer.select_skies([Some(select_of(sky, SkySource::Defaults)), None])
}
