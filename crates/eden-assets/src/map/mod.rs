//! Game map container: chunk-level parsing only.
//!
//! Scope, deliberately: this module walks the top-level container — its
//! header, the sequence of chunk records, their sizes and bounds — and
//! decodes each chunk's id into `(base_tag, variant, stage)`. It does
//! **not** decode most chunks' payloads (`Terrain`, `Props`, `Collision`, ...
//! bytes stay opaque `&[u8]`); each of those formats is separate work
//! against real extracted bytes, attacked in isolation once the container
//! is right. See [`container`] for the parser and the five parser
//! questions, and [`tag`] for the 23 known tags and how an id naming none
//! of them is carried.
//!
//! Some payloads *are* decoded, each in its own module. [`sky`] reads the
//! [`ChunkTag::Environment`] chunk's sky, cloud, haze and wind records and
//! the per-zone volumes that select between them; [`zones`] reads the zone
//! definitions; [`terrain`] reads the block-tiled heightmap and its tile
//! tables; [`path`] reads the trapezoidal decomposition that is the map's
//! **real** collision geometry (the chunk named `Collision` is empty in every
//! retail map); [`props`] reads the authored prop instances (`baseId 4`) —
//! **not** foliage, which is `baseId 3` and generated at load from zone
//! polygons plus a seeded RNG, and is a different system entirely.
//!
//! # Fuzz coverage
//!
//! Every module here that reads untrusted bytes has a fuzz target in
//! `fuzz/fuzz_targets/`: `fuzz_target_1` walks the container, and
//! `map_path`, `map_terrain`, `map_props`, `map_sky`, `map_zones`,
//! `map_metadata`, `map_placement`, `map_visibility`, `map_water_shore` and
//! `map_terrain_textures` cover the payload parsers. Most go past `parse` and re-resolve the indices
//! and borrowed views the module docs claim are range-checked, because that
//! is where an out-of-bounds read would surface rather than in the walk.
//!
//! `map_terrain_textures` draws its tile-type count from the fuzz data rather
//! than from the table, because that count comes from a *different chunk* and
//! disagreeing with the table is the retail shape, not a malformed one.
//!
//! Two modules have **no** target, each for a stated reason. [`tag`] decodes a
//! `u32` the container has already read into an enum — total, allocation-free,
//! and already exercised by the container's own target; its module docs carry
//! the reason. This file (`mod.rs`) is re-exports and documentation: it holds
//! no parser and consumes no input. [`sweep`] has none of its own either: it
//! reads five header bytes itself and hands the rest to [`MapChunks::parse`]
//! and [`TerrainChunk::parse`], which the targets above already cover.
//!
//! `fuzz/corpus/` is gitignored, so the seeding that survives a clone is
//! `fuzz/dictionaries/map.dict` (every magic, version word and sub-record tag)
//! and the fuzz crate's `seed` binary, which regenerates a minimum-valid payload per parser.
//! Without one or the other a run spends its budget discovering a four-byte
//! magic and never reaches a parser body.

pub mod bloat;
pub mod container;
pub mod explore;
pub mod metadata;
pub mod path;
pub mod placement;
pub mod prop_lightmaps;
pub mod props;
pub mod sky;
pub mod sky_shell;
pub mod sweep;
pub mod tag;
pub mod terrain;
pub mod terrain_textures;
pub mod visibility;
pub mod water_shore;
pub mod zones;

pub use container::{ChunkId, MAGIC, MapChunkError, MapChunks, RawChunk, write_container};
pub use metadata::{
    LocationPoint, Locations, LocationsError, LocationsFraming, MapParameters, MapParametersError,
    Mission, MissionError, StartPoint, WorldRect,
};
pub use path::{
    IndexKind, NodeRef, Obstacle, ObstacleCell, ObstacleGrid, PathChunk, PathError, Plane,
    PlaneBinding, Portal, SinkNode, Trapezoid, XNode, YNode,
};
pub use placement::{
    CUBE_MAP_MAGIC, CUBE_MAP_MIN_PAYLOAD_LEN, CUBE_MAP_RECORD_LEN, CUBE_MAP_VERSION, CubeMapChunk,
    CubeMapError, CubeMapSample, DDS_MAGIC, LIGHT_HEADER_LEN, LIGHT_MAGIC, LIGHT_MIN_PAYLOAD_LEN,
    LIGHT_RECORD_LEN, LIGHT_VERSION, LightChunk, LightError, LightPlacement, SOUND_MAGIC,
    SOUND_MIN_PAYLOAD_LEN, SOUND_NAME_ABSENT, SOUND_RECORD_LEN, SOUND_VERSION, SoundChunk,
    SoundError, SoundPlacement,
};
pub use props::{PropInstance, PropsChunk, PropsError};
pub use tag::ChunkTag;
pub use terrain::{GridDim, TerrainBlock, TerrainChunk, TerrainError, TerrainExtra, TileFlags};
pub use terrain_textures::{TerrainTextureError, TerrainTextureTable};
pub use visibility::{
    DEFAULT_CLASS_MASK, Hull, HullList, HullPlane, KdNode, MAX_VIS_CELLS, Occluder, OccludersChunk,
    OccludersError, SightChunk, SightError, SightInstance, SightOffsetKind, SightRegion, VisCell,
    VisDataChunk, VisDataError, VisGrid,
};
pub use water_shore::{
    FileId, ShoreChain, ShoreChunk, ShoreError, WaterChunk, WaterError, WaterHeader,
};
pub use zones::{Zone, ZoneDef, ZoneLayer, ZonesChunk, ZonesError, parse_zone_model_names};
