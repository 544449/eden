//! One map's shore foam: the `Shore` chunk's polylines, extruded into the
//! client's ribbons.
//!
//! The client draws the surf where water meets land as its own shore subsystem:
//! authored coastline polylines (`baseId 16`, parsed by
//! [`eden_assets::map::ShoreChunk`]) extruded at load into a textured band
//! whose foam scrolls up and down the beach. It is not the water plane and it
//! never reads the terrain.
//!
//! # Easy to get wrong
//!
//! * **Closed chains.** Reading the flags word as a float and casting it
//!   (`static_cast<uint32_t>(float0) & 1`) makes a flags word of `1`
//!   (a denormal) read as open, and all 258 retail closed chains draw open.
//!   The client closes them: `count` segments, the last wrapping to point 0
//!   with U continuing.
//! * **Chunks.** The client builds one geoset per `(3072-unit chunk, chain)`
//!   and a segment belongs to the chunk holding its START point. The winding
//!   pass runs per geoset, so the split changes which vertex records it swaps.
//! * **The winding pass is done, not skipped.** It swaps two whole vertex
//!   records (not indices) wherever a quad's second triangle faces down; that
//!   is the client's concave-corner handling.
//! * **A zero side vector is `(0, 0)`**, not `(0, 1)`.
//!
//! # Parser questions
//!
//! This module parses nothing itself; [`eden_assets::map::ShoreChunk`] owns
//! the three answers. Its own allocation is `2 · points` vertices plus
//! `6 · segments` indices per chain, bounded by the parsed chunk.

use eden_assets::map::{ChunkTag, MapChunks, MapParameters, ShoreChunk, WorldRect};
use eden_assets::texture::{AtexImage, DEFAULT_DIMENSION_CAP};
use eden_store::AssetSource;

use crate::geometry::fetch;
use crate::map_content::sky::MapTerrainLight;

/// Side of one shore chunk, world units.
pub const CHUNK_SIZE: f32 = 3072.0;

/// The water-edge vertex colour, `D3DCOLOR` ARGB: black, alpha 1/255.
pub const WATER_EDGE_COLOUR: u32 = 0x0100_0000;

/// Bytes per [`ShoreVertex`] as the GPU reads it: `float3, D3DCOLOR, float2`.
pub const VERTEX_STRIDE: usize = 24;

/// The largest decoded foam texture accepted, the same cap `map_content::water` uses.
const MAX_FOAM_TEXTURE_BYTES: u64 = 16 * 1024 * 1024;

/// One ribbon vertex, in game world space (up is `-Z`).
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct ShoreVertex {
    /// World position.
    pub position: [f32; 3],
    /// `D3DCOLOR` ARGB, `0xAARRGGBB`; little-endian bytes are `B, G, R, A`.
    pub colour: u32,
    /// `u` runs along the shore, `v` is 0 on land and 1 at the water edge.
    pub uv: [f32; 2],
}

impl ShoreVertex {
    /// The 24 bytes the GPU reads.
    #[must_use]
    pub fn to_bytes(&self) -> [u8; VERTEX_STRIDE] {
        let mut out = [0_u8; VERTEX_STRIDE];
        let fields = [
            self.position[0].to_le_bytes(),
            self.position[1].to_le_bytes(),
            self.position[2].to_le_bytes(),
            self.colour.to_le_bytes(),
            self.uv[0].to_le_bytes(),
            self.uv[1].to_le_bytes(),
        ];
        for (slot, field) in out.as_chunks_mut::<4>().0.iter_mut().zip(fields) {
            slot.copy_from_slice(&field);
        }
        out
    }
}

/// One `(chunk, chain)` geoset: a triangle list with `u16` indices.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct ChainGeometry {
    /// Vertex records, after the winding pass.
    pub vertices: Vec<ShoreVertex>,
    /// Six per segment.
    pub indices: Vec<u16>,
}

/// The side vector at point `index`: the normalised left normal of the summed
/// neighbour-segment deltas.
///
/// Half-window `w = 1` only for a closed chain of at most 7 points, else 2.
/// Open chains drop out-of-range segments; closed chains wrap.
#[must_use]
pub fn side_vector(points: &[[f32; 2]], index: usize, closed: bool) -> [f32; 2] {
    let count = points.len();
    let Ok(n) = i64::try_from(count) else {
        return [0.0, 0.0];
    };
    let Ok(i) = i64::try_from(index) else {
        return [0.0, 0.0];
    };
    if n == 0 {
        return [0.0, 0.0];
    }
    let i = if closed { i.rem_euclid(n) } else { i };
    let half = if closed && n <= 7 { 1 } else { 2 };
    let at = |k: i64| usize::try_from(k).ok().and_then(|k| points.get(k)).copied();
    let mut sum_dx = 0.0_f32;
    let mut sum_neg_dy = 0.0_f32;
    for k in i.saturating_sub(half)..i.saturating_add(half) {
        let next = k.saturating_add(1);
        let pair = if closed {
            let a = k.rem_euclid(n);
            let b = a.saturating_add(1).rem_euclid(n);
            at(a).zip(at(b))
        } else if k >= 0 && next < n {
            at(k).zip(at(next))
        } else {
            None
        };
        if let Some((from, to)) = pair {
            sum_dx += to[0] - from[0];
            sum_neg_dy -= to[1] - from[1];
        }
    }
    normalise([sum_neg_dy, sum_dx])
}

/// Zero stays zero.
fn normalise(v: [f32; 2]) -> [f32; 2] {
    if v[0] == 0.0 && v[1] == 0.0 {
        return [0.0, 0.0];
    }
    let length = (v[0] * v[0] + v[1] * v[1]).sqrt();
    [v[0] / length, v[1] / length]
}

/// `true` when `p` is in the half-open rect `[min, max)` on both axes, the test
/// applied to every start point.
fn in_rect(rect: [f32; 4], p: [f32; 2]) -> bool {
    rect[0] <= p[0] && rect[1] <= p[1] && p[0] < rect[2] && p[1] < rect[3]
}

/// The land-edge colour: white, alpha `floor(alpha · 255)`.
#[must_use]
pub fn land_colour(alpha: f32) -> u32 {
    // Floored; the parser holds alpha in [0, 1].
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "alpha is in [0, 1], so the product is in [0, 255]"
    )]
    let byte = (alpha * 255.0).floor().clamp(0.0, 255.0) as u32;
    (byte << 24) | 0x00FF_FFFF
}

/// One chain's ribbon inside one chunk rect.
///
/// `rect` is `{min_x, min_y, max_x, max_y}`; `tex_dims` the foam texture's
/// `(width, height)`. Returns an empty geometry for a chain of fewer than two
/// points or with no start point in `rect`.
#[must_use]
pub fn build_chain_geometry(
    rect: [f32; 4],
    points: &[[f32; 2]],
    land_height: f32,
    closed: bool,
    tex_dims: [u32; 2],
    alpha: f32,
) -> ChainGeometry {
    let mut out = ChainGeometry::default();
    let count = points.len();
    if count < 2 {
        return out;
    }
    #[expect(
        clippy::cast_precision_loss,
        reason = "texture sides are at most 8192, exact in f32"
    )]
    let (tex_w, tex_h) = (tex_dims[0] as f32, tex_dims[1] as f32);
    let land = land_colour(alpha);
    let z_land = land_height - 1.0;
    let band = (tex_h * 96.0) / 112.0;
    // The client's own expression, kept for bit-exactness (== z_land / 2).
    let z_water = z_land + band * ((z_land * 0.5 - z_land) / band);
    let heights = [band, z_land, z_water];
    let segments = if closed {
        count
    } else {
        count.saturating_sub(1)
    };
    let last = segments.saturating_sub(1);
    let mut u = 0.0_f32;

    for i in 0..segments {
        let Some(&start) = points.get(i) else { break };
        if !in_rect(rect, start) {
            continue;
        }
        let after = i.saturating_add(1);
        let next = if closed {
            after.checked_rem(count).unwrap_or(0)
        } else {
            after
        };
        let Some(&end) = points.get(next) else { break };
        let side = side_vector(points, i, closed);
        let Ok(base) = u16::try_from(out.vertices.len()) else {
            break;
        };
        let start_land = if i == 0 && !closed {
            WATER_EDGE_COLOUR
        } else {
            land
        };
        push_pair(&mut out, start, side, heights, u, start_land);
        // [W_cur, L_next, L_cur] + [W_cur, W_next, L_next].
        out.indices.extend([
            base,
            base.wrapping_add(3),
            base.wrapping_add(1),
            base,
            base.wrapping_add(2),
            base.wrapping_add(3),
        ]);
        let dx = start[0] - end[0];
        let dy = start[1] - end[1];
        let length = (0.0_f32 * 0.0 + dx * dx + dy * dy).sqrt();
        u += ((length / 96.0) * 112.0) / tex_w;

        // The end pair is the next segment's start pair unless the run ends.
        if i != last && in_rect(rect, end) {
            continue;
        }
        let end_side = if after < count {
            side_vector(points, after, closed)
        } else {
            let wrapped = after.checked_rem(count).unwrap_or(0);
            if wrapped == i {
                side
            } else {
                side_vector(points, wrapped, closed)
            }
        };
        let end_land = if !closed && i == last {
            WATER_EDGE_COLOUR
        } else {
            land
        };
        push_pair(&mut out, end, end_side, heights, u, end_land);
    }
    if out.vertices.len() > usize::from(u16::MAX) {
        return ChainGeometry::default();
    }
    fix_winding(&mut out);
    out
}

/// Pushes one point's water-edge then land vertex. `heights` is
/// `[band, z_land, z_water]`.
fn push_pair(
    out: &mut ChainGeometry,
    p: [f32; 2],
    side: [f32; 2],
    heights: [f32; 3],
    u: f32,
    land: u32,
) {
    let [band, z_land, z_water] = heights;
    out.vertices.push(ShoreVertex {
        position: [p[0] + band * side[0], p[1] + band * side[1], z_water],
        colour: WATER_EDGE_COLOUR,
        uv: [u, 1.0],
    });
    out.vertices.push(ShoreVertex {
        position: [p[0], p[1], z_land],
        colour: land,
        uv: [u, 0.0],
    });
}

/// The winding pass: for every quad's SECOND triangle, swap its first two
/// vertex RECORDS when its face normal's `z` is `>= 0` (facing down in the
/// game's `-Z`-up world).
fn fix_winding(geometry: &mut ChainGeometry) {
    let mut k = 3_usize;
    while let Some(&[a, b, c]) = geometry.indices.get(k..k.saturating_add(3)) {
        let (i0, i1, i2) = (usize::from(a), usize::from(b), usize::from(c));
        let vertex = |i: usize| geometry.vertices.get(i).map(|v| v.position);
        let (Some(v0), Some(v1), Some(v2)) = (vertex(i0), vertex(i1), vertex(i2)) else {
            break;
        };
        let (ax, ay) = (v2[0] - v1[0], v2[1] - v1[1]);
        let (bx, by) = (v0[0] - v1[0], v0[1] - v1[1]);
        let nz = ax * by - ay * bx;
        let (bz, az) = (v0[2] - v1[2], v2[2] - v1[2]);
        let nx = ay * bz - az * by;
        let ny = az * bx - ax * bz;
        let inv = 1.0 / (nz * nz + nx * nx + ny * ny).sqrt();
        // `0 <= NaN` is false: a fully degenerate triangle is left alone.
        if 0.0 <= nz * inv {
            geometry.vertices.swap(i0, i1);
        }
        k = k.saturating_add(6);
    }
}

/// The map's shore chunk grid: `origin` is the map rect's min corner, `dims` is
/// `round(extent / 3072)` per axis.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct ChunkGrid {
    /// World `(x, y)` of chunk `(0, 0)`'s min corner.
    pub origin: [f32; 2],
    /// Chunks per axis.
    pub dims: [u32; 2],
}

impl ChunkGrid {
    /// The grid over one map rect.
    #[must_use]
    pub fn new(rect: WorldRect) -> Self {
        let side = |extent: f32| {
            let chunks = (extent / CHUNK_SIZE).round();
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "clamped to 0..=4096 first; retail maps are at most 16 chunks"
            )]
            let chunks = chunks.clamp(0.0, 4096.0) as u32;
            chunks
        };
        Self {
            origin: [rect.min_x, rect.min_y],
            dims: [side(rect.max_x - rect.min_x), side(rect.max_y - rect.min_y)],
        }
    }

    /// Chunk `(x, y)`'s rect.
    #[must_use]
    pub fn rect(&self, x: u32, y: u32) -> [f32; 4] {
        #[expect(clippy::cast_precision_loss, reason = "chunk indices are small")]
        let (fx, fy) = (x as f32, y as f32);
        let y0 = fy * CHUNK_SIZE + self.origin[1];
        let x0 = self.origin[0] + fx * CHUNK_SIZE;
        [x0, y0, x0 + CHUNK_SIZE, y0 + CHUNK_SIZE]
    }
}

/// A chain's animation period in seconds: `rate == 0 ? 0 : 1 / rate`. Zero
/// means a still ribbon, drawn at phase 0.5 on both layers.
#[must_use]
pub fn period_seconds(rate: f32) -> f32 {
    if rate == 0.0 { 0.0 } else { 1.0 / rate }
}

/// The foam colour, linear RGB in `0..=1`: it is `min(floor((ambient + sun ·
/// dir.z) · 255), 255)` per channel, with the same sun and ambient the terrain
/// gets. No lower clamp in the client; negative is clamped here.
#[must_use]
pub fn foam_tint(light: &MapTerrainLight) -> [f32; 3] {
    let ndl = light.sun_direction[2];
    let channel = |bgr: usize| {
        let byte_of = |c: [u8; 3]| f32::from(c.get(bgr).copied().unwrap_or(0)) / 255.0;
        let sun = byte_of(light.sun_bgr) * light.sun_intensity;
        let ambient = byte_of(light.ambient_bgr) * light.ambient_intensity;
        let byte = ((ambient + sun * ndl) * 255.0).floor();
        let byte = if byte > 254.0 { 255.0 } else { byte.max(0.0) };
        byte / 255.0
    };
    [channel(2), channel(1), channel(0)]
}

/// The ambient share of [`foam_tint`], linear RGB, unfloored: what a full sun
/// shadow leaves of the tint. Eden's foam shadow (OURS,
/// `eden_render::water::shore`) scales only `tint - ambient`.
/// Read as the ambient colour times intensity.
#[must_use]
pub fn foam_ambient(light: &MapTerrainLight) -> [f32; 3] {
    let channel = |bgr: usize| {
        f32::from(light.ambient_bgr.get(bgr).copied().unwrap_or(0)) / 255.0
            * light.ambient_intensity
    };
    [channel(2), channel(1), channel(0)]
}

/// One decoded foam texture: level 0, RGBA8, and the
/// file's own block levels when its format uploads as blocks.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct FoamTexture {
    /// The `.dat` id.
    pub file_id: u32,
    /// Level 0 width.
    pub width: u32,
    /// Level 0 height.
    pub height: u32,
    /// `width · height · 4` bytes.
    pub rgba: Vec<u8>,
    /// Every level the file stores, level 0 first, as
    /// the scene's textures keep them
    /// ([`crate::scene::geometry::SceneTexture::blocks`]); `None` for a format
    /// only uploaded as RGBA8.
    pub blocks: Option<(crate::scene::geometry::TextureBlocks, Vec<Vec<u8>>)>,
}

/// One `(chunk, chain)` ribbon ready to draw.
#[derive(Clone, PartialEq, Debug)]
pub struct ShoreRibbon {
    /// The chain's index in the file.
    pub chain: usize,
    /// Index into [`MapShore::textures`].
    pub texture: usize,
    /// [`period_seconds`] of the chain's rate.
    pub period: f32,
    /// The geoset.
    pub geometry: ChainGeometry,
}

/// One map's shore, ready for `eden_render::water::shore`.
#[derive(Clone, PartialEq, Debug)]
pub struct MapShore {
    /// Ribbons in chunk-major, chain-minor order.
    pub ribbons: Vec<ShoreRibbon>,
    /// Decoded foam textures, one per distinct table entry that decoded.
    pub textures: Vec<FoamTexture>,
    /// [`foam_tint`], or white when the map's light will not decode.
    pub tint: [f32; 3],
    /// [`foam_ambient`], or zero when the map's light will not decode.
    pub ambient: [f32; 3],
    /// Chains dropped because their foam texture did not decode.
    pub chains_without_texture: usize,
}

impl MapShore {
    /// Every ribbon's vertices, concatenated, as GPU bytes.
    #[must_use]
    pub fn vertex_bytes(&self) -> Vec<u8> {
        self.ribbons
            .iter()
            .flat_map(|r| r.geometry.vertices.iter().flat_map(ShoreVertex::to_bytes))
            .collect()
    }

    /// Every ribbon's indices, concatenated, each still relative to its own
    /// ribbon's first vertex.
    #[must_use]
    pub fn indices(&self) -> Vec<u16> {
        self.ribbons
            .iter()
            .flat_map(|r| r.geometry.indices.iter().copied())
            .collect()
    }

    /// Per ribbon: `(first_index, index_count, vertex_offset, texture,
    /// period)` into [`MapShore::indices`] and [`MapShore::vertex_bytes`].
    #[must_use]
    pub fn draw_ranges(&self) -> Vec<(u32, u32, u32, usize, f32)> {
        let mut first_index = 0_u32;
        let mut first_vertex = 0_u32;
        let mut out = Vec::with_capacity(self.ribbons.len());
        for ribbon in &self.ribbons {
            let count = u32::try_from(ribbon.geometry.indices.len()).unwrap_or(u32::MAX);
            let vertices = u32::try_from(ribbon.geometry.vertices.len()).unwrap_or(u32::MAX);
            out.push((
                first_index,
                count,
                first_vertex,
                ribbon.texture,
                ribbon.period,
            ));
            first_index = first_index.saturating_add(count);
            first_vertex = first_vertex.saturating_add(vertices);
        }
        out
    }
}

/// A chain's index, its points, and its texture slot and dims.
type ChainInput = (usize, Vec<[f32; 2]>, Option<(usize, [u32; 2])>);

/// Builds every ribbon of `chunk` over `grid`. `dims_of(texture_index)` is
/// the foam texture's `(width, height)`, or `None` when it did not decode, in
/// which case that chain draws nothing.
#[must_use]
pub fn build_ribbons(
    chunk: &ShoreChunk<'_>,
    grid: ChunkGrid,
    dims_of: impl Fn(usize) -> Option<(usize, [u32; 2])>,
) -> (Vec<ShoreRibbon>, usize) {
    let mut ribbons = Vec::new();
    let mut dropped = 0_usize;
    let chains: Vec<ChainInput> = chunk
        .chains
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let slot = usize::try_from(c.texture).ok().and_then(&dims_of);
            (i, c.points().collect(), slot)
        })
        .collect();
    dropped = dropped.saturating_add(chains.iter().filter(|c| c.2.is_none()).count());
    // A segment is built in the chunk holding its start point, so only the
    // chunks around a chain point can hold a ribbon: those are visited, in
    // the same chunk-major order, and a map rect far larger than its chains
    // costs nothing.
    let mut cells = std::collections::BTreeSet::new();
    for point in chains.iter().flat_map(|(_, points, _)| points) {
        cells.extend(cells_near(grid, *point));
    }
    for (y, x) in cells {
        let rect = grid.rect(x, y);
        for (index, points, slot) in &chains {
            let (Some((texture, dims)), Some(chain)) = (slot, chunk.chains.get(*index)) else {
                continue;
            };
            let geometry =
                build_chain_geometry(rect, points, chain.land_z, chain.closed, *dims, chain.alpha);
            if geometry.indices.is_empty() {
                continue;
            }
            ribbons.push(ShoreRibbon {
                chain: *index,
                texture: *texture,
                period: period_seconds(chain.foam_rate),
                geometry,
            });
        }
    }
    (ribbons, dropped)
}

/// The map's rect record: the LAST data (not path-table) `MapParameters`
/// record that decodes, the one the terrain load places the map by, so the
/// shore sits on the same rect as the ground in a container with duplicates.
fn map_parameters(container: &MapChunks<'_>) -> Option<MapParameters> {
    container
        .by_tag(ChunkTag::MapParameters)
        .filter(|chunk| !chunk.id.is_path_table())
        .filter_map(|chunk| MapParameters::parse(chunk.bytes).ok())
        .last()
}

/// The grid's chunks `(y, x)` around `p`: its own and its eight neighbours,
/// which absorbs the rounding of [`ChunkGrid::rect`]; none for a point that
/// is not finite.
fn cells_near(grid: ChunkGrid, p: [f32; 2]) -> Vec<(u32, u32)> {
    let [px, py] = p;
    let fx = ((px - grid.origin[0]) / CHUNK_SIZE).floor();
    let fy = ((py - grid.origin[1]) / CHUNK_SIZE).floor();
    if !(fx.is_finite() && fy.is_finite()) {
        return Vec::new();
    }
    #[allow(
        clippy::cast_possible_truncation,
        reason = "a saturating cast; the range is checked against the grid below"
    )]
    let (cx, cy) = (fx as i64, fy as i64);
    let mut out = Vec::with_capacity(9);
    for y in cy.saturating_sub(1)..=cy.saturating_add(1) {
        for x in cx.saturating_sub(1)..=cx.saturating_add(1) {
            if let (Ok(x), Ok(y)) = (u32::try_from(x), u32::try_from(y))
                && x < grid.dims[0]
                && y < grid.dims[1]
            {
                out.push((y, x));
            }
        }
    }
    out
}

/// Loads one map's shore, or `None` when it has no chains or will not decode.
#[must_use]
pub fn load_map_shore(source: &dyn AssetSource, file_id: u32) -> Option<MapShore> {
    let bytes = fetch(source, file_id)
        .inspect_err(|error| tracing::warn!(file_id, %error, "map fetch failed"))
        .ok()?;
    let container = MapChunks::parse(&bytes)
        .inspect_err(|error| tracing::warn!(file_id, %error, "map container would not walk"))
        .ok()?;
    let light = crate::map_content::sky::load_map_terrain_light(source, file_id);
    shore_from_container(source, file_id, &container, light.as_ref())
}

/// [`load_map_shore`] over a container the caller already walked. `light` is
/// the map's terrain light, for [`foam_tint`]; `None` tints white.
#[must_use]
pub fn shore_from_container(
    source: &dyn AssetSource,
    file_id: u32,
    container: &MapChunks<'_>,
    light: Option<&MapTerrainLight>,
) -> Option<MapShore> {
    let params = map_parameters(container)?;
    let mut data = None;
    let mut table = None;
    for chunk in container.by_tag(ChunkTag::Shore) {
        if chunk.id.is_path_table() {
            table = Some(chunk.bytes);
        } else {
            data = Some(chunk.bytes);
        }
    }
    let shore = ShoreChunk::parse(data?, table)
        .inspect_err(|error| tracing::warn!(file_id, ?error, "shore chunk would not decode"))
        .ok()?;
    if shore.chains.is_empty() {
        return None;
    }

    // One decode per table entry; the chain's index maps to the slot.
    let mut textures = Vec::new();
    let mut slots = Vec::with_capacity(shore.foam_textures.len());
    for id in &shore.foam_textures {
        let decoded = decode_foam(source, id.get());
        slots.push(decoded.map(|texture| {
            let slot = textures.len();
            let dims = [texture.width, texture.height];
            textures.push(texture);
            (slot, dims)
        }));
    }
    let grid = ChunkGrid::new(params.rect);
    let (ribbons, dropped) =
        build_ribbons(&shore, grid, |index| slots.get(index).copied().flatten());
    let tint = light.map_or([1.0; 3], foam_tint);
    let ambient = light.map_or([0.0; 3], foam_ambient);
    tracing::debug!(file_id, ribbons = ribbons.len(), "shore built");
    Some(MapShore {
        ribbons,
        textures,
        tint,
        ambient,
        chains_without_texture: dropped,
    })
}

/// Decodes one foam texture through the scene's texture loader
/// ([`crate::scene::geometry::SceneTexture::load`]): its level 0 as RGBA8 and,
/// the file's own block levels, which the client
/// uploads unchanged.
fn decode_foam(source: &dyn AssetSource, id: u32) -> Option<FoamTexture> {
    let peek = fetch(source, id)
        .inspect_err(|error| tracing::warn!(id, %error, "foam texture would not fetch"))
        .ok()?;
    let image = AtexImage::parse(&peek, DEFAULT_DIMENSION_CAP)
        .inspect_err(|error| tracing::warn!(id, ?error, "foam texture is not an ATEX"))
        .ok()?;
    let (width, height) = image.desc().level_dimensions(0);
    let rgba_len = u64::from(width)
        .saturating_mul(u64::from(height))
        .saturating_mul(4);
    if image.desc().level_bytes(0).saturating_add(rgba_len) > MAX_FOAM_TEXTURE_BYTES {
        tracing::warn!(id, width, height, "foam texture is larger than the cap");
        return None;
    }
    let Some(texture) = crate::scene::geometry::SceneTexture::load(source, id) else {
        tracing::warn!(id, "foam texture would not decode");
        return None;
    };
    Some(FoamTexture {
        file_id: id,
        width: texture.width(),
        height: texture.height(),
        rgba: texture.pixels().to_vec(),
        blocks: texture
            .blocks()
            .map(|(kind, levels)| (kind, levels.to_vec())),
    })
}

#[cfg(test)]
mod tests;
