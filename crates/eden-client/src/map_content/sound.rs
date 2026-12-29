//! A map's sound regions: chunk `baseId 18` and its path table, resolved to
//! `.dat` file ids.
//!
//! - The data chunk (`dnsm`, parsed by `eden_assets::map::SoundChunk`) holds
//!   the ambient pair and up to 16 emitters; its variant-1 sibling
//!   (`0x?1000012`) is the path table the name indices point into. Selected by
//!   predicate, never by position (`ChunkId::is_path_table`).
//! - **The two names are (ambience, music)** for the ambient pair and for
//!   every emitter.
//! - Radii: the runtime record is `{ambience, music, x, y, r0², r1², r2²}`
//!   with `r0 ≤ r1 ≤ r2`; on disk they are inner, outer, middle, so r0 =
//!   inner, r1 = middle, r2 = outer (the load filter `inner ≤ middle ≤
//!   outer`). Assumed from that filter and the fade semantics.
//! - A name index past the table resolves to nothing here; the client would
//!   fail the map's load (`SoundChunk::check_name_indices`), which this reader
//!   does not reproduce: no sound is the gentler failure for a view.
//!
//! Eden-original glue over `eden-assets`' parsers.

use eden_assets::map::{ChunkTag, MapChunks, SoundChunk};

/// One emitter, resolved.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct SoundRegion {
    /// The ambience script's file id.
    pub ambience: Option<u32>,
    /// The music director script's file id.
    pub music: Option<u32>,
    /// World X.
    pub x: f32,
    /// World Y.
    pub y: f32,
    /// Inner radius, squared.
    pub r0_sq: f32,
    /// Middle radius, squared.
    pub r1_sq: f32,
    /// Outer radius, squared.
    pub r2_sq: f32,
}

/// A map's sound data, resolved to file ids.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct MapSound {
    /// The map's global ambience.
    pub ambience: Option<u32>,
    /// The map's global music.
    pub music: Option<u32>,
    /// The emitters, in file order.
    pub regions: Vec<SoundRegion>,
}

/// Reads `map` (a whole map container's bytes). `None` when the container or
/// its Sound chunk will not parse.
#[must_use]
pub fn map_sound(map: &[u8]) -> Option<MapSound> {
    let container = MapChunks::parse(map).ok()?;
    let chunk = container
        .by_tag(ChunkTag::Sound)
        .filter(|c| !c.id.is_path_table())
        .last()?;
    let sound = SoundChunk::parse(chunk.bytes).ok()?;
    let table = container
        .by_tag(ChunkTag::Sound)
        .filter(|c| c.id.is_path_table())
        .last()
        .and_then(|c| crate::map_content::geometry::props_path_table(c.bytes))
        .unwrap_or_default();
    let resolve =
        |index: Option<u16>| index.and_then(|i| table.get(usize::from(i)).copied().flatten());
    #[expect(
        clippy::cast_precision_loss,
        reason = "the client converts the i32 coordinates to float"
    )]
    let regions = sound
        .emitters
        .iter()
        .map(|e| SoundRegion {
            ambience: resolve(e.name_a),
            music: resolve(e.name_b),
            x: e.x as f32,
            y: e.y as f32,
            r0_sq: e.inner_sq(),
            r1_sq: e.middle_sq(),
            r2_sq: e.outer_sq(),
        })
        .collect();
    Some(MapSound {
        ambience: resolve(sound.ambient_a),
        music: resolve(sound.ambient_b),
        regions,
    })
}
