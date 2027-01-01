//! Building a [`MapPick`] from a map container and its prop models.

use std::collections::BTreeMap;

use eden_assets::map::{ChunkTag, MapChunks, PropInstance, SightChunk, TerrainChunk, TileFlags};
use eden_store::AssetSource;

use super::MapPick;

/// Cell size in world units.
const CELL_SIZE: f32 = eden_compat::intersect::CELL_SIZE;

impl MapPick {
    /// Map `file_id`'s pick world: the Map Parameters rect and sea bit, the
    /// terrain, the Path chunk's prop-plane bindings, and every prop in
    /// `props` (the Props instances and their path table) whose model has
    /// collision geosets.
    ///
    /// The terrain's rect is `{r.x0, r.y1 − dimY·96, r.x0 + dimX·96, r.y1}` from
    /// the map rect `r`, not the map rect itself.
    ///
    /// # Errors
    ///
    /// A short reason when the map itself will not read; a prop model that
    /// will not is skipped (it is logged at `debug`).
    pub(crate) fn load(
        source: &dyn AssetSource,
        file_id: u32,
        props: Option<(&[PropInstance], &[Option<u32>])>,
    ) -> Result<Self, &'static str> {
        let bytes = crate::geometry::fetch(source, file_id).map_err(|_| "fetch failed")?;
        let container = MapChunks::parse(&bytes).map_err(|_| "not a map container")?;
        let params =
            eden_pathing::navmesh::map_parameters(&container).ok_or("no map parameters")?;
        let r = params.rect;
        let mut pick = Self::new([r.min_x, r.min_y, r.max_x, r.max_y]);

        let terrain = container
            .by_tag(ChunkTag::Terrain)
            .find(|chunk| !chunk.id.is_path_table())
            .and_then(|chunk| TerrainChunk::parse(chunk.bytes).ok());
        if let Some(terrain) = terrain {
            let (dim_x, dim_y) = (terrain.dim_x.get(), terrain.dim_y.get());
            let (columns, rows) = (dim_x.saturating_add(1), dim_y.saturating_add(1));
            let mut heights = Vec::new();
            let mut unreadable = 0_usize;
            for row in 0..rows {
                for column in 0..columns {
                    let height = terrain.height_bordered(column, row);
                    unreadable = unreadable.saturating_add(usize::from(height.is_none()));
                    heights.push(height.unwrap_or(0.0));
                }
            }
            if unreadable > 0 {
                // Eden's choice: a hole reads as ground at 0, and is said.
                tracing::debug!(
                    file_id,
                    unreadable,
                    "pick terrain: unreadable heights read as 0"
                );
            }
            let rect = terrain_rect([r.min_x, r.min_y, r.max_x, r.max_y], dim_x, dim_y);
            let water = crate::map_content::foliage::sea_clamp(params.flags);
            let land = (0..dim_y)
                .flat_map(|y| (0..dim_x).map(move |x| (x, y)))
                .map(|(x, y)| terrain.tile_flags_at(x, y).map_or(0, TileFlags::land_type))
                .collect();
            pick = pick
                .with_terrain(heights, columns, rows, rect, water)
                .with_land(land);
        }

        // The `Sight` chunk the camera pulls in against: the last data chunk that parses (a stage-1
        // stub does not); none gives no pull-in (OURS: the client expects one).
        let sight = container
            .by_tag(ChunkTag::Sight)
            .filter(|chunk| !chunk.id.is_path_table())
            .filter_map(|chunk| SightChunk::parse(chunk.bytes).ok())
            .last();
        if let Some(sight) = sight {
            pick.set_sight(sight);
        } else {
            tracing::debug!(file_id, "no Sight chunk: no camera pull-in");
        }

        // The navmesh's record (`map_content::path::path_chunk`); none binds nothing.
        let path = eden_pathing::navmesh::path_chunk(&container).ok();
        for (plane, binding) in path
            .iter()
            .flat_map(|p| p.planes.iter().enumerate())
            .filter_map(|(i, plane)| Some((u32::try_from(i).ok()?, plane.binding?)))
        {
            // The path map's key is `(prop, layer)`, the layer being the run-local
            // counter the Path chunk stores (Assumed: the client fills it from
            // these bindings).
            pick.bind_plane(u32::from(binding.prop), binding.layer, plane);
        }

        let Some((instances, table)) = props else {
            return Ok(pick);
        };
        let mut models: BTreeMap<u32, Option<usize>> = BTreeMap::new();
        for (index, prop) in instances.iter().enumerate() {
            let Some(Some(model_id)) = table.get(usize::from(prop.filename_index)).copied() else {
                continue;
            };
            let slot = *models.entry(model_id).or_insert_with(|| {
                match crate::geometry::load_collision_geosets(source, model_id) {
                    Ok(geosets) if !geosets.is_empty() => Some(pick.add_model(geosets)),
                    Ok(_) => None,
                    Err(reason) => {
                        tracing::debug!(file_id, model_id, reason, "prop collision skipped");
                        None
                    }
                }
            });
            let (Some(model), Ok(index)) = (slot, u32::try_from(index)) else {
                continue;
            };
            let [up, forward] = prop.basis;
            pick.add_prop(index, model, prop.position, forward, up, prop.scale);
        }
        Ok(pick)
    }
}

/// The terrain rect from the map rect `r` and the grid's cell counts: anchored at
/// `r`'s west and NORTH edges, `{r.x0, r.y1 − dimY·96, r.x0 + dimX·96, r.y1}` — not
/// the map rect, which a grid need not fill.
pub(crate) fn terrain_rect(r: [f32; 4], dim_x: u32, dim_y: u32) -> [f32; 4] {
    #[allow(
        clippy::cast_precision_loss,
        reason = "a grid dimension is at most 32,768, exact in f32"
    )]
    let (dx, dy) = (dim_x as f32, dim_y as f32);
    [r[0], r[3] - dy * CELL_SIZE, r[0] + dx * CELL_SIZE, r[3]]
}
