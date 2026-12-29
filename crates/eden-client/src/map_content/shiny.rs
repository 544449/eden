//! Terrain shiny: the client's second, additive terrain pass on a shiny chunk,
//! `cube(R)` times the diffuse colour.
//!
//! What the map gives it:
//! * the parameters: the optional second terrain tag-3 record
//!   (`eden_assets::map::TerrainExtra`): `(strength @0x0d, scale @0x09, nscale
//!   @0x01, height @0x05)`;
//! * the bump plate: the terrain texture table's first entry when
//!   `MapParameters::flags & 8` (`crate::map_content::textures::MapSurface::shiny_plate`);
//!   none = the flat normal `(0, 0, 1)`;
//! * which chunks shine: those with `strength != 0 && !(height < -peak)`, where `peak` is the chunk's largest height sample (Assumed: over the chunk's 33 x 33 bordered window, the window its plate bakes from);
//! * each chunk's cube: the nearest cube-map sample to `(origin_x, origin_y, peak)` by squared 3-D distance, the earliest on a tie.
//!   A map with no sample gets no gloss (the client's grey fallback cube is
//!   not read: a known divergence).

use eden_assets::map::{ChunkTag, CubeMapChunk, MapChunks, TerrainChunk};
use eden_store::AssetSource;

use crate::geometry::fetch;
use crate::map_content::geometry::MapTerrain;

/// Cells a chunk spans per side.
const CHUNK_CELLS: u32 = 32;

/// One shiny chunk's cube: an index into [`TerrainShiny::cubes`], or none.
pub const NO_CUBE: i32 = -1;

/// A decoded cube: side, side, six `R8G8B8A8` faces (+X, -X, +Y, -Y, +Z, -Z).
pub type CubeFaces = (u32, u32, Vec<Vec<u8>>);

/// A map's terrain shiny pass.
#[derive(Debug, Clone)]
pub struct TerrainShiny {
    /// The shader constants: `x = -1 / (2 height)`, `y = strength`, `z = 1 /
    /// scale` (0 for scale 0), `w = nscale`.
    pub params: [f32; 4],
    /// The bump plate, `(width, height, RGBA8)`; `None` = the flat normal.
    pub bump: Option<(u32, u32, Vec<u8>)>,
    /// The cube samples the chunks name, decoded, in first-named order.
    pub cubes: Vec<CubeFaces>,
    /// Per chunk, row-major (`cy * chunks_x + cx`, the lightmap slice order):
    /// its cube in [`TerrainShiny::cubes`], or [`NO_CUBE`] for a chunk the
    /// client keeps on the normal material.
    pub chunk_cube: Vec<i32>,
}

/// The map's shiny pass, or `None` when it has no shiny record, no strength
/// or no chunk that shines.
#[must_use]
#[allow(
    clippy::cast_precision_loss,
    reason = "chunk counts and CHUNK_CELLS, far below 2^23"
)]
pub fn load_terrain_shiny(
    source: &dyn AssetSource,
    file_id: u32,
    terrain: &MapTerrain,
    plate: Option<u32>,
) -> Option<TerrainShiny> {
    let bytes = fetch(source, file_id).ok()?;
    let container = MapChunks::parse(&bytes).ok()?;
    let extra = container
        .by_tag(ChunkTag::Terrain)
        .find(|chunk| !chunk.id.is_path_table())
        .and_then(|chunk| TerrainChunk::parse(chunk.bytes).ok())
        .and_then(|chunk| chunk.extra)?;
    let (nscale, height, scale, strength) = (extra.a, extra.b, extra.c, extra.d);
    if strength == 0.0 {
        return None;
    }
    let samples = container
        .by_tag(ChunkTag::CubeMap)
        .find_map(|chunk| CubeMapChunk::parse(chunk.bytes).ok())
        .map_or_default(|chunk| chunk.samples);
    let mut picked: Vec<usize> = Vec::new();
    let [chunks_x, chunks_y] = terrain.chunks();
    let origin = terrain.origin();
    let side = CHUNK_CELLS as f32 * terrain.column_step()[0];
    let mut chunk_cube = Vec::new();
    for cy in 0..chunks_y {
        for cx in 0..chunks_x {
            let peak = chunk_peak(terrain, [cx, cy]);
            // `height < -peak` keeps the normal material.
            if height < -peak || samples.is_empty() {
                chunk_cube.push(NO_CUBE);
                continue;
            }
            let probe = [
                origin[0] + cx as f32 * side,
                origin[1] - cy as f32 * side,
                peak,
            ];
            let nearest = samples
                .iter()
                .enumerate()
                .map(|(i, s)| {
                    let d: f32 = s
                        .position
                        .iter()
                        .zip(probe)
                        .map(|(a, b)| (a - b) * (a - b))
                        .sum();
                    (i, d)
                })
                .fold(None, |best: Option<(usize, f32)>, (i, d)| match best {
                    Some((_, bd)) if bd <= d => best,
                    _ => Some((i, d)),
                })
                .map(|(i, _)| i);
            let Some(sample) = nearest else {
                chunk_cube.push(NO_CUBE);
                continue;
            };
            let slot = picked.iter().position(|&p| p == sample).unwrap_or_else(|| {
                picked.push(sample);
                picked.len().saturating_sub(1)
            });
            chunk_cube.push(i32::try_from(slot).unwrap_or(NO_CUBE));
        }
    }
    let cubes = decode_picked(&picked, &mut chunk_cube, |sample| {
        samples
            .get(sample)
            .and_then(|s| eden_assets::material::dx9s::dds::decode_cube_level0(s.texture))
    });
    if cubes.is_empty() {
        return None;
    }
    let bump = plate.and_then(|id| {
        let (decoded, _) = crate::scene::geometry::decode_base_textures(source, vec![id]);
        decoded
            .into_iter()
            .next()
            .map(|t| (t.width(), t.height(), t.pixels().to_vec()))
    });
    Some(TerrainShiny {
        params: [
            if height == 0.0 {
                0.0
            } else {
                -1.0 / (height + height)
            },
            strength,
            if scale == 0.0 { 0.0 } else { 1.0 / scale },
            nscale,
        ],
        bump,
        cubes,
        chunk_cube,
    })
}

/// Each picked sample's cube (`decode(sample)`), with every chunk pointed at
/// its cube's place in the result: a chunk whose cube will not decode keeps
/// the normal material ([`NO_CUBE`]); the other chunks keep their gloss.
fn decode_picked<T>(
    picked: &[usize],
    chunk_cube: &mut [i32],
    decode: impl Fn(usize) -> Option<T>,
) -> Vec<T> {
    let mut cubes = Vec::with_capacity(picked.len());
    let mut remap = vec![NO_CUBE; picked.len()];
    for (to, &sample) in remap.iter_mut().zip(picked) {
        if let Some(cube) = decode(sample) {
            *to = i32::try_from(cubes.len()).unwrap_or(NO_CUBE);
            cubes.push(cube);
        }
    }
    for cube in chunk_cube {
        if let Some(&to) = usize::try_from(*cube).ok().and_then(|slot| remap.get(slot)) {
            *cube = to;
        }
    }
    cubes
}

/// The largest stored height in chunk `[cx, cy]`'s 33 x 33 window of the
/// bordered grid (clamped at the grid's edge).
#[allow(
    clippy::arithmetic_side_effects,
    reason = "chunk index × 32 cells within a map grid; the u64 index product cannot overflow"
)]
fn chunk_peak(terrain: &MapTerrain, [cx, cy]: [u32; 2]) -> f32 {
    let (columns, rows) = (terrain.columns(), terrain.rows());
    let heights = terrain.heights();
    let mut peak = f32::NEG_INFINITY;
    for y in cy * CHUNK_CELLS..=(cy * CHUNK_CELLS + CHUNK_CELLS).min(rows.saturating_sub(1)) {
        for x in cx * CHUNK_CELLS..=(cx * CHUNK_CELLS + CHUNK_CELLS).min(columns.saturating_sub(1))
        {
            let at = usize::try_from(u64::from(y) * u64::from(columns) + u64::from(x)).ok();
            if let Some(h) = at.and_then(|at| heights.get(at)) {
                peak = peak.max(*h);
            }
        }
    }
    if peak.is_finite() { peak } else { 0.0 }
}

/// Map `file_id`'s environment cube, the one in a player's blit slot 4: the
/// first `CubeMap` chunk's first sample's inline `DDS ` cube, level 0, keyed
/// [`crate::dx9s_material::ENVIRONMENT_CUBE_SLOT`]. `None` when the map has no
/// sample or it will not decode: the player then takes
/// [`crate::dx9s_material::ENVIRONMENT_CUBE_FALLBACK`], as the client.
#[must_use]
pub fn environment_cube(
    source: &dyn AssetSource,
    file_id: u32,
) -> Option<crate::agent_model::model::CubeTexture> {
    let bytes = fetch(source, file_id).ok()?;
    let container = MapChunks::parse(&bytes).ok()?;
    let chunk = container
        .by_tag(ChunkTag::CubeMap)
        .find_map(|chunk| CubeMapChunk::parse(chunk.bytes).ok())?;
    let sample = chunk.samples.first()?;
    let (width, height, faces) =
        eden_assets::material::dx9s::dds::decode_cube_level0(sample.texture)?;
    Some(crate::agent_model::model::CubeTexture {
        file_id: crate::dx9s_material::ENVIRONMENT_CUBE_SLOT,
        width,
        height,
        faces,
    })
}

#[cfg(test)]
mod tests {
    use super::NO_CUBE;

    /// One sample whose cube will not decode takes the gloss from its own
    /// chunks only, not from every chunk on the map.
    #[test]
    fn one_undecodable_cube_leaves_the_other_chunks_their_gloss() {
        let mut chunk_cube = vec![0, 1, NO_CUBE, 2, 1];
        let cubes = super::decode_picked(&[7, 8, 9], &mut chunk_cube, |s| (s != 8).then_some(s));
        assert_eq!(cubes, [7, 9]);
        assert_eq!(chunk_cube, [0, NO_CUBE, NO_CUBE, 1, NO_CUBE]);
    }

    /// Over the archive's maps, which carry an environment
    /// cube for a player's blit slot 4 (their first cube-map sample, 128²
    /// DXT1 in every retail sample), and which do not (the 296939 fallback).
    #[test]
    #[ignore = "requires the real Gw.dat (4.2 GB)"]
    fn the_maps_environment_cube_is_its_first_cube_map_sample() {
        let Some(path) = crate::retail_dat::game_dat() else {
            return;
        };
        let provisioning = eden_store::bootstrap_legacy_archive(&path).expect("the archive opens");
        let source = provisioning.source();
        // The archive's own map list (no checked-in table).
        let ids: Vec<u32> = crate::map_content::sweep::SweepArchive::open(&path)
            .expect("the archive opens")
            .sweep(&|| false)
            .expect("not cancelled")
            .into_iter()
            .map(|m| m.file_id)
            .collect();
        let mut with = Vec::new();
        for &id in &ids {
            if let Some(cube) = super::environment_cube(source.as_ref(), id) {
                assert_eq!(cube.file_id, crate::dx9s_material::ENVIRONMENT_CUBE_SLOT);
                assert_eq!(
                    (cube.width, cube.height, cube.faces.len()),
                    (128, 128, 6),
                    "map {id}"
                );
                with.push(id);
            }
        }
        println!(
            "{} of {} maps carry an environment cube; first: {:?}",
            with.len(),
            ids.len(),
            with.iter().take(8).collect::<Vec<_>>()
        );
        assert!(!with.is_empty(), "some maps carry one");
        assert!(with.len() < ids.len(), "and some take the fallback");
    }
}
