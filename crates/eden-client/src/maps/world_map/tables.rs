//! The world map's tables: the world data, the chunk, parchment and
//! satellite file-id grids ([`data`]), and the mission client data columns
//! the maps read from the game executable at run time ([`ZoneMapData`] plus the
//! isolated image `+0x68`).
//!
//! | Field |
//! |---|
//! | World data row: campaign, chunk grid, parchment grid, parchment tile, satellite grid, bounds (campaign assumed) |
//! | A grid cell `(x, y)` is entry `y·cx + x` of the world's cells; 0 = no art |
//! | Mission client data row `0x7c`: `+0x04` world, `+0x0c` kind, `+0x10` flags, `+0x38` challenge, `+0x3c` alias, `+0x40` icon, `+0x48` rect A, `+0x58` rect B, `+0x68` isolated image |
//! | `+0x28` capture column, `+0x2c` static controlling faction |
//! | `+0x14` the mission thumbnail's file id (mission 0: file 164483) |
//!
//! Source: GWCA names, as labels only.

pub mod data;

use std::path::Path;

use crate::maps::transform::Rect4u;

use super::ZoneMapData;

/// The mission data table's row (`crate::ui_missions::STRIDE`).
const MISSION_ROW: usize = crate::ui_missions::STRIDE;
/// The isolated-map image's offset in a mission row.
const ISOLATED_OFFSET: usize = 0x68;
/// The thumbnail's file id in a mission row.
const THUMBNAIL_OFFSET: usize = 0x14;
/// The capture column (the controlling faction: non-zero → the server's
/// capture boundary decides; the info panel's capture text).
const CAPTURE_OFFSET: usize = 0x28;
/// The static controlling faction (4 = none).
const FACTION_OFFSET: usize = 0x2c;
/// The campaign (GWCA `AreaInfo::campaign`, `+0x00`; assumed the same field as
/// the world data's).
const CAMPAIGN_OFFSET: usize = 0x00;
/// The largest party (GWCA `AreaInfo::max_party_size`, `+0x1c`).
const MAX_PARTY_OFFSET: usize = 0x1c;
/// The highest level the map takes (GWCA `AreaInfo::max_level`, `+0x34`).
const LEVEL_CAP_OFFSET: usize = 0x34;
/// The name's string id (`+0x74`, `crate::ui_missions`).
const NAME_OFFSET: usize = 0x74;

/// One world-data row.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WorldData {
    /// Assumed: the campaign.
    pub campaign: u32,
    /// The detail-chunk grid (512-unit cells).
    pub chunk: [u32; 2],
    /// The parchment grid.
    pub parchment: [u32; 2],
    /// The parchment build's argument.
    pub parchment_tile: u32,
    /// The satellite grid.
    pub satellite: [u32; 2],
    /// The continent bounds, world-map units.
    pub bounds: Rect4u,
}

/// One table's cells per world: file ids, `None` for an empty cell.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TileGrid(Vec<(u32, Vec<Option<u32>>)>);

impl TileGrid {
    /// The file of cell `cell` in `world`, whose grid is `cx` wide: entry
    /// `y·cx + x`. `None` for no descriptor, a cell past the grid, or an empty cell.
    #[must_use]
    pub fn file(&self, world: u32, cell: [u32; 2], grid: [u32; 2]) -> Option<u32> {
        if cell[0] >= grid[0] || cell[1] >= grid[1] {
            return None;
        }
        let (_, files) = self.0.iter().find(|(w, _)| *w == world)?;
        let i = cell[1].checked_mul(grid[0])?.checked_add(cell[0])?;
        files.get(usize::try_from(i).ok()?).copied().flatten()
    }

    /// Every file id, in table order.
    pub fn files(&self) -> impl Iterator<Item = u32> + '_ {
        self.0.iter().flat_map(|(_, f)| f.iter().flatten().copied())
    }

    fn from_cells(cells: data::Cells) -> Self {
        Self(
            cells
                .iter()
                .map(|&(world, files)| {
                    (
                        world,
                        files.iter().map(|&f| (f != 0).then_some(f)).collect(),
                    )
                })
                .collect(),
        )
    }
}

/// The maps' exe tables.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MapTables {
    /// The world data, by `EWorld`.
    pub worlds: Vec<WorldData>,
    /// The chunk file cells.
    pub chunk: TileGrid,
    /// The parchment chunk file cells.
    pub parchment: TileGrid,
    /// The satellite chunk file cells.
    pub satellite: TileGrid,
    /// The mission data table, by `EMission`.
    pub zones: Vec<ZoneMapData>,
    /// Mission data `+0x68` by `EMission`: the isolated image (0: none).
    pub isolated: Vec<u32>,
    /// Mission data `+0x14` by `EMission`: the thumbnail (0: none).
    pub thumbnails: Vec<u32>,
    /// Mission data `+0x28, +0x2c` by `EMission`: the capture column
    /// and the static controlling faction.
    pub factions: Vec<[u32; 2]>,
    /// `+0x00, +0x1c, +0x74` by `EMission`: the campaign, the largest party
    /// and the name id (the nearest-outpost rule, `world_map::nearest`).
    pub outposts: Vec<[u32; 3]>,
    /// `+0x34` by `EMission`: the highest level the map takes.
    pub level_caps: Vec<u32>,
}

/// Why [`MapTables::open`] failed. No exe data is carried.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum MapTablesError {
    /// The game executable would not read or parse.
    #[error("Gw.exe: {0}")]
    Exe(String),
    /// A table was not found, or not of the expected shape.
    #[error("Gw.exe: the world-map tables were not found or do not have the expected shape")]
    Shape,
}

fn word(row: &[u8], at: usize) -> u32 {
    row.get(at..)
        .and_then(<[u8]>::first_chunk::<4>)
        .map_or(0, |b| u32::from_le_bytes(*b))
}

fn rect(row: &[u8], at: usize) -> Rect4u {
    Rect4u {
        x0: word(row, at),
        y0: word(row, at.saturating_add(4)),
        x1: word(row, at.saturating_add(8)),
        y1: word(row, at.saturating_add(12)),
    }
}

impl MapTables {
    /// The world tables ([`data`]) with the mission rows read from `game_exe`.
    ///
    /// # Errors
    ///
    /// [`MapTablesError`].
    pub fn open(game_exe: &Path) -> Result<Self, MapTablesError> {
        let program = eden_exedata::program::open(game_exe)
            .map_err(|e| MapTablesError::Exe(e.to_string()))?;
        let missions = program
            .find("s_missionClientData")
            .map_err(|_| MapTablesError::Shape)?;
        if usize::try_from(missions.stride).ok() != Some(MISSION_ROW) {
            return Err(MapTablesError::Shape);
        }
        Ok(Self::from_mission_rows(missions.bytes))
    }

    /// The world tables ([`data`]) with the mission rows' bytes.
    #[must_use]
    pub fn from_mission_rows(mission_rows: &[u8]) -> Self {
        let worlds = data::WORLD_ROWS
            .iter()
            .map(
                |&[campaign, cx, cy, px, py, tile, sx, sy, x0, y0, x1, y1]| WorldData {
                    campaign,
                    chunk: [cx, cy],
                    parchment: [px, py],
                    parchment_tile: tile,
                    satellite: [sx, sy],
                    bounds: Rect4u { x0, y0, x1, y1 },
                },
            )
            .collect();
        let rows = mission_rows.as_chunks::<MISSION_ROW>().0.iter();
        Self {
            worlds,
            chunk: TileGrid::from_cells(data::CHUNK),
            parchment: TileGrid::from_cells(data::PARCHMENT),
            satellite: TileGrid::from_cells(data::SATELLITE),
            zones: rows
                .clone()
                .map(|r| ZoneMapData {
                    world: word(r, 0x04),
                    kind: word(r, 0x0c),
                    flags: word(r, 0x10),
                    challenge: word(r, 0x38),
                    alias: word(r, 0x3c),
                    icon: [word(r, 0x40), word(r, 0x44)],
                    rect_a: rect(r, 0x48),
                    rect_b: rect(r, 0x58),
                })
                .collect(),
            isolated: rows.clone().map(|r| word(r, ISOLATED_OFFSET)).collect(),
            thumbnails: rows.clone().map(|r| word(r, THUMBNAIL_OFFSET)).collect(),
            factions: rows
                .clone()
                .map(|r| [word(r, CAPTURE_OFFSET), word(r, FACTION_OFFSET)])
                .collect(),
            level_caps: rows.clone().map(|r| word(r, LEVEL_CAP_OFFSET)).collect(),
            outposts: rows
                .map(|r| {
                    [
                        word(r, CAMPAIGN_OFFSET),
                        word(r, MAX_PARTY_OFFSET),
                        word(r, NAME_OFFSET),
                    ]
                })
                .collect(),
        }
    }

    /// The world data of `world`.
    #[must_use]
    pub fn world(&self, world: u32) -> Option<&WorldData> {
        self.worlds.get(usize::try_from(world).ok()?)
    }

    /// The chunk file of `(world, cell)`.
    #[must_use]
    pub fn chunk_file(&self, world: u32, cell: [u32; 2]) -> Option<u32> {
        self.chunk.file(world, cell, self.world(world)?.chunk)
    }

    /// The satellite chunk file of `(world, cell)`.
    #[must_use]
    pub fn satellite_file(&self, world: u32, cell: [u32; 2]) -> Option<u32> {
        self.satellite
            .file(world, cell, self.world(world)?.satellite)
    }

    /// The parchment chunk file of `(world, cell)`.
    #[must_use]
    pub fn parchment_file(&self, world: u32, cell: [u32; 2]) -> Option<u32> {
        self.parchment
            .file(world, cell, self.world(world)?.parchment)
    }

    /// The mission's row, if the table has it.
    #[must_use]
    pub fn zone(&self, mission: u32) -> Option<&ZoneMapData> {
        self.zones.get(usize::try_from(mission).ok()?)
    }

    /// Every mission's kind (`+0x0c`) and flags, for the account link's Play
    /// and the summary it writes.
    #[must_use]
    pub fn zone_kinds(&self) -> crate::instance::ZoneKinds {
        crate::instance::ZoneKinds::new(self.zones.iter().map(|z| z.kind).collect())
            .with_flags(self.zones.iter().map(|z| z.flags).collect())
    }

    /// The mission's isolated image (`+0x68`), 0 for none.
    #[must_use]
    pub fn isolated_image(&self, mission: u32) -> u32 {
        usize::try_from(mission)
            .ok()
            .and_then(|m| self.isolated.get(m))
            .copied()
            .unwrap_or(0)
    }

    /// The controlling faction of `mission` with the server's capture
    /// `boundary` (`StoC 283`), `super::icons::NO_FACTION` without a row.
    #[must_use]
    pub fn controlling_faction(&self, mission: u32, boundary: Option<u32>) -> u32 {
        let (Some(zone), Some(&[capture, faction])) = (
            self.zone(mission),
            usize::try_from(mission)
                .ok()
                .and_then(|m| self.factions.get(m)),
        ) else {
            return super::icons::NO_FACTION;
        };
        super::icons::controlling_faction(zone.world, faction, capture, boundary)
    }

    /// The mission's thumbnail file (`+0x14`), 0 for none.
    #[must_use]
    pub fn thumbnail(&self, mission: u32) -> u32 {
        usize::try_from(mission)
            .ok()
            .and_then(|m| self.thumbnails.get(m))
            .copied()
            .unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The world tables: 10 worlds, 7 with art; each world's cells fill its
    /// grid exactly; the populations (filled cells) per table.
    #[test]
    fn the_world_tables_fill_their_grids() {
        type Column = (data::Cells, fn(&WorldData) -> [u32; 2]);
        let t = MapTables::from_mission_rows(&[]);
        assert_eq!(t.worlds.len(), 10);
        assert_eq!(t.chunk.files().count(), 409);
        assert_eq!(t.parchment.files().count(), 58);
        assert_eq!(t.satellite.files().count(), 25);
        assert_eq!(t.world(0).map(|w| w.chunk), Some([16, 32]));
        let tables: [Column; 3] = [
            (data::CHUNK, |w| w.chunk),
            (data::PARCHMENT, |w| w.parchment),
            (data::SATELLITE, |w| w.satellite),
        ];
        for (cells, grid) in tables {
            for &(world, files) in cells {
                let [cx, cy] = t.world(world).map(grid).unwrap();
                let cells = cx.checked_mul(cy).and_then(|n| usize::try_from(n).ok());
                assert_eq!(cells, Some(files.len()), "world {world}");
            }
        }
        assert_eq!(t.chunk_file(0, [10, 1]), None, "an empty cell");
        assert_eq!(t.chunk_file(0, [11, 1]), Some(50797));
        assert_eq!(t.satellite_file(0, [1, 3]), Some(338_431));
        assert_eq!(t.parchment_file(7, [0, 0]), None, "no cells for world 7");
    }

    #[test]
    fn a_cell_past_the_grid_or_world_is_none() {
        let g = TileGrid(vec![(2, vec![Some(7), None, Some(9), Some(10)])]);
        assert_eq!(g.file(2, [0, 0], [2, 2]), Some(7));
        assert_eq!(g.file(2, [1, 0], [2, 2]), None);
        assert_eq!(g.file(2, [0, 1], [2, 2]), Some(9));
        assert_eq!(g.file(2, [2, 0], [2, 2]), None, "x past cx");
        assert_eq!(g.file(3, [0, 0], [2, 2]), None, "no descriptor");
    }
}
