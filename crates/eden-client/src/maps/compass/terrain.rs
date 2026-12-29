//! The compass terrain disc's data: the
//! 32-tile window around the origin, refilled only when it leaves the last
//! filled one, with each texel copied 1:1 from the world-map detail chunks,
//! the isolated-map image, or the fill pattern; and the texture transform
//! the disc samples it through.
//!
//! | Rule | Source | Status |
//! |---|---|---|
//! | Window: `x0 = floor((p.x − r.x0 − 4500)/96) & ~31`, `x1 = (ceil((p.x − r.x0 + 4500)/96) + 31) & ~31`, `y` the same on `r.y1 − p.y` | | |
//! | No refill while the new window lies inside the last filled one | | |
//! | Source: an isolated map's image, tiled modulo its size; else the zone rect (rect A when the map type is 0, else rect B, **no fallback**) offsets tiles into world-map units, one 512-unit chunk per the world's chunk file cell | | |
//! | Outside the map's tile extent, an empty zone rect, a missing chunk: the fill pattern 9153, tiled | | Assumed: the pattern's tiling origin (tile coordinates here) |
//! | Texture transform: transform 3 rows `U = {s, c, 0, (o.x − r.x0)/(128·96)}`, `V = {c, −s, 0, (r.y1 − o.y)/(128·96)}`, scale `4500/(128·96)` | `crate::maps::transform::compass_terrain_transform` | |
//!
//! **Eden's buffer is not the client's ring.** The client copies DXT1 blocks
//! into a 128 × 128 **toroidal** buffer and samples it with wrap
//! addressing. Eden keeps an **unwrapped** RGBA image of exactly the filled
//! window (≤ 160 × 160 texels: 93.75 + two 31-tile alignments) and rescales
//! the client's transform onto it ([`CompassTerrain::transform`]), so the
//! renderer needs no wrap sampler. The texels a disc shows are the same; the
//! window, the refill cadence and the sources are the client's. The whole
//! window is refilled rather than the exposed strips (the strips' texels
//! are the same).

use std::sync::Arc;

use crate::maps::transform::{
    COMPASS_REACH, COMPASS_TERRAIN_DIM, CompassBasis, GamePos, Rect4f, Rect4u, WORLD_MAP_UNIT,
    compass_terrain_transform,
};

use crate::ui_art::UiImage;

/// The fill pattern.
pub const FILL_PATTERN: u32 = 9153;
/// The window's alignment, tiles.
pub const WINDOW_ALIGN: i32 = 32;
/// A detail chunk's side, world-map units (= texels).
pub const CHUNK_SIDE: u32 = 512;

/// A window in tiles (`(x − r.x0)/96`, `(r.y1 − y)/96`), half-open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TileWindow {
    /// Left tile.
    pub x0: i32,
    /// Top tile.
    pub y0: i32,
    /// One past the right.
    pub x1: i32,
    /// One past the bottom.
    pub y1: i32,
}

impl TileWindow {
    /// The window for origin `p` on map rect `r`.
    #[must_use]
    pub fn around(p: GamePos, r: Rect4f) -> Self {
        let tx = p.x - r.x0;
        let ty = r.y1 - p.y;
        let lo =
            |d: f32| to_int(((d - COMPASS_REACH) / WORLD_MAP_UNIT).floor()) & !(WINDOW_ALIGN - 1);
        let hi = |d: f32| {
            to_int(((d + COMPASS_REACH) / WORLD_MAP_UNIT).ceil()).saturating_add(WINDOW_ALIGN - 1)
                & !(WINDOW_ALIGN - 1)
        };
        Self {
            x0: lo(tx),
            y0: lo(ty),
            x1: hi(tx),
            y1: hi(ty),
        }
    }

    /// Whether `self` lies inside `other`.
    #[must_use]
    pub fn inside(&self, other: &Self) -> bool {
        self.x0 >= other.x0 && self.y0 >= other.y0 && self.x1 <= other.x1 && self.y1 <= other.y1
    }

    /// Width and height, tiles (0 for an inverted window).
    #[must_use]
    pub fn size(&self) -> [u32; 2] {
        let d = |a: i32, b: i32| u32::try_from(b.saturating_sub(a)).unwrap_or(0);
        [d(self.x0, self.x1), d(self.y0, self.y1)]
    }
}

/// Float → int for the window, of a value already floored or ceiled; NaN and
/// out-of-range saturate.
fn to_int(v: f32) -> i32 {
    #[allow(clippy::cast_possible_truncation, reason = "integral and saturating")]
    let i = v as i32;
    i
}

/// Where the zone's texels come from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TerrainSource {
    /// An isolated map: one image, tiled.
    Isolated {
        /// Its file id.
        image: u32,
    },
    /// World-map chunks of `world` at the zone rect.
    World {
        /// The world.
        world: u32,
        /// The rect picks (no fallback); empty → blank.
        rect: Rect4u,
    },
}

impl TerrainSource {
    /// The source for a zone row: `isolated`, else `world` with rect A when
    /// `mission_map == 0`, else B (unlike the mission world rect there is no
    /// fallback).
    #[must_use]
    pub fn for_zone(
        isolated: u32,
        world: u32,
        rect_a: Rect4u,
        rect_b: Rect4u,
        mission_map: u32,
    ) -> Self {
        if isolated != 0 {
            return Self::Isolated { image: isolated };
        }
        Self::World {
            world,
            rect: if mission_map == 0 { rect_a } else { rect_b },
        }
    }
}

/// What the terrain reads: chunk files by cell, images by file id.
pub trait TerrainArt {
    /// The chunk file of `(world, cell)`.
    fn chunk_file(&self, world: u32, cell: [u32; 2]) -> Option<u32>;
    /// The decoded image of `file_id`.
    fn image(&mut self, file_id: u32) -> Option<Arc<UiImage>>;
}

/// The filled window and its RGBA texels (row-major, top row first).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TerrainImage {
    /// The window the texels cover.
    pub window: TileWindow,
    /// `window.size`.
    pub size: [u32; 2],
    /// `4 · w · h` bytes.
    pub rgba: Arc<[u8]>,
}

/// The compass terrain: the last filled window, refilled when the origin's
/// window leaves it.
#[derive(Clone, Debug, Default)]
pub struct CompassTerrain {
    image: Option<TerrainImage>,
    /// Bumped on every refill (the client creates a new texture each time).
    generation: u64,
}

impl CompassTerrain {
    /// The current image, if filled.
    #[must_use]
    pub const fn image(&self) -> Option<&TerrainImage> {
        self.image.as_ref()
    }

    /// The refill count (a new texture per refill).
    #[must_use]
    pub const fn generation(&self) -> u64 {
        self.generation
    }

    /// Forgets the window (a new map).
    pub fn reset(&mut self) {
        self.image = None;
    }

    /// Refills when the window around `origin` leaves the last filled one.
    /// Returns whether it refilled.
    pub fn update(
        &mut self,
        origin: GamePos,
        map: Rect4f,
        source: TerrainSource,
        art: &mut dyn TerrainArt,
    ) -> bool {
        let window = TileWindow::around(origin, map);
        if self
            .image
            .as_ref()
            .is_some_and(|i| window.inside(&i.window))
        {
            return false;
        }
        self.image = Some(fill(window, map, source, art));
        self.generation = self.generation.wrapping_add(1);
        true
    }

    /// The disc's texture transform onto [`Self::image`] (`None` before the
    /// first fill): the client's (`compass_terrain_transform`, onto its
    /// 128-texel ring) rescaled to the unwrapped window. Input: the unit
    /// circle, y up (`eden_ui::game::content`'s convention).
    #[must_use]
    pub fn transform(
        &self,
        origin: GamePos,
        basis: CompassBasis,
        map: Rect4f,
    ) -> Option<TerrainTransform> {
        let image = self.image.as_ref()?;
        let t = compass_terrain_transform(origin, basis, map);
        #[allow(clippy::cast_precision_loss, reason = "128 and window sizes")]
        let (n, [w, h]) = (
            COMPASS_TERRAIN_DIM as f32,
            [image.size[0] as f32, image.size[1] as f32],
        );
        #[allow(clippy::cast_precision_loss, reason = "tile indices")]
        let (x0, y0) = (image.window.x0 as f32, image.window.y0 as f32);
        if w <= 0.0 || h <= 0.0 {
            return None;
        }
        Some(TerrainTransform {
            u: [t.u[0] * n / w, t.u[1] * n / w, 0.0, (t.u[3] * n - x0) / w],
            v: [t.v[0] * n / h, t.v[1] * n / h, 0.0, (t.v[3] * n - y0) / h],
            scale: t.scale,
        })
    }
}

/// [`CompassTerrain::transform`]'s rows and scale (the texture transform 3 shape).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TerrainTransform {
    /// Row `U`.
    pub u: [f32; 4],
    /// Row `V`.
    pub v: [f32; 4],
    /// The input scale.
    pub scale: f32,
}

/// One texel's colour: `[r, g, b, a]`.
type Texel = [u8; 4];

/// Fills `window`.
fn fill(
    window: TileWindow,
    map: Rect4f,
    source: TerrainSource,
    art: &mut dyn TerrainArt,
) -> TerrainImage {
    let size = window.size();
    let [w, h] = size;
    let bytes = u64::from(w)
        .checked_mul(u64::from(h))
        .and_then(|n| n.checked_mul(4))
        .and_then(|n| usize::try_from(n).ok())
        .unwrap_or(0);
    let mut rgba = vec![0u8; bytes];
    let pattern = art.image(FILL_PATTERN);
    // The map's tile extent.
    #[allow(clippy::cast_possible_truncation, reason = "a tile count")]
    let extent = [
        ((map.x1 - map.x0) / WORLD_MAP_UNIT).ceil() as i32,
        ((map.y1 - map.y0) / WORLD_MAP_UNIT).ceil() as i32,
    ];
    let isolated = match source {
        TerrainSource::Isolated { image } => art.image(image),
        TerrainSource::World { .. } => None,
    };
    let mut chunks: Vec<([u32; 2], Option<Arc<UiImage>>)> = Vec::new();
    let mut px = rgba.as_chunks_mut::<4>().0.iter_mut();
    for ty in window.y0..window.y1 {
        for tx in window.x0..window.x1 {
            let inside = (0..extent[0]).contains(&tx) && (0..extent[1]).contains(&ty);
            let texel = inside
                .then(|| match source {
                    TerrainSource::Isolated { .. } => {
                        isolated.as_deref().and_then(|i| tiled(i, tx, ty))
                    }
                    TerrainSource::World { world, rect } => {
                        world_texel(world, rect, tx, ty, art, &mut chunks)
                    }
                })
                .flatten()
                .or_else(|| pattern.as_deref().and_then(|p| tiled(p, tx, ty)))
                .unwrap_or([0, 0, 0, 0xff]);
            if let Some(out) = px.next() {
                out.copy_from_slice(&texel);
            }
        }
    }
    TerrainImage {
        window,
        size,
        rgba: Arc::from(rgba),
    }
}

/// `image` tiled at tile `(tx, ty)`.
fn tiled(image: &UiImage, tx: i32, ty: i32) -> Option<Texel> {
    let w = i32::try_from(image.width).ok().filter(|&w| w > 0)?;
    let h = i32::try_from(image.height).ok().filter(|&h| h > 0)?;
    texel(
        image,
        u32::try_from(tx.rem_euclid(w)).ok()?,
        u32::try_from(ty.rem_euclid(h)).ok()?,
    )
}

fn texel(image: &UiImage, x: u32, y: u32) -> Option<Texel> {
    if x >= image.width || y >= image.height {
        return None;
    }
    let i = u64::from(y)
        .checked_mul(u64::from(image.width))?
        .checked_add(u64::from(x))?
        .checked_mul(4)?;
    let i = usize::try_from(i).ok()?;
    image.rgba.get(i..i.checked_add(4)?)?.try_into().ok()
}

/// The world-chunk texel for tile `(tx, ty)`: world-map `(rect.x0 + tx,
/// rect.y0 + ty)`, its 512-unit cell's file, 1:1. An empty rect (`x0 ==
/// x1`), a NULL cell or an image that will not load is `None` (blank).
fn world_texel(
    world: u32,
    rect: Rect4u,
    tx: i32,
    ty: i32,
    art: &mut dyn TerrainArt,
    chunks: &mut Vec<([u32; 2], Option<Arc<UiImage>>)>,
) -> Option<Texel> {
    if rect.x0 == rect.x1 {
        return None;
    }
    let wx = rect.x0.checked_add(u32::try_from(tx).ok()?)?;
    let wy = rect.y0.checked_add(u32::try_from(ty).ok()?)?;
    let cell = [wx.checked_div(CHUNK_SIDE)?, wy.checked_div(CHUNK_SIDE)?];
    let image = if let Some((_, image)) = chunks.iter().find(|(c, _)| *c == cell) {
        image.clone()
    } else {
        let image = art.chunk_file(world, cell).and_then(|id| art.image(id));
        chunks.push((cell, image.clone()));
        image
    }?;
    // A chunk not 512 × 512 (world 3's four small ones) reads as blank.
    if image.width != CHUNK_SIDE || image.height != CHUNK_SIDE {
        return None;
    }
    texel(
        &image,
        wx.checked_rem(CHUNK_SIDE)?,
        wy.checked_rem(CHUNK_SIDE)?,
    )
}

#[cfg(test)]
mod tests;
