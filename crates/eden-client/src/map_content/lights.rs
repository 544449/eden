//! One map's placed point lights (`LITE`, `baseId 15`) as plain primitives
//! for the renderer's per-draw omni path (`eden_render::map_light`).
//!
//! Every record becomes an omni light at its **unmodified** file position:
//! The client applies no region filter and makes each record an omni light.
//! Colour is `byte * intensity / 255`, BGR in, RGB out
//! ([`LightPlacement::linear_colour`]); `far` is record `+0x10`, the attenuation
//! cutoff. `near` (`+0x0C`, zero in all retail records) never reaches the shader.

use eden_assets::map::{ChunkTag, LightChunk, LightPlacement, MapChunks};
use eden_store::AssetSource;

use crate::geometry::fetch;

/// One placed omni light, world space.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct MapPointLight {
    /// World position, the file's signed integers as `f32`.
    pub position: [f32; 3],
    /// `rgb * intensity / 255`, **RGB**, signed (a negative lamp subtracts).
    pub radiance: [f32; 3],
    /// The hard cutoff distance; `None` for a `0` far. Assumed: the unbounded
    /// sentinel model lights use; no retail `LITE` record has it.
    pub far: Option<f32>,
}

impl From<LightPlacement> for MapPointLight {
    #[allow(clippy::cast_precision_loss)] // the client's own u32->f32
    fn from(light: LightPlacement) -> Self {
        let [x, y, z] = light.position;
        Self {
            position: [x as f32, y as f32, z as f32],
            radiance: light.linear_colour(),
            far: (light.radius_b != 0).then_some(light.radius_b as f32),
        }
    }
}

/// Every light of a decoded `LITE` chunk, in file order.
#[must_use]
pub fn point_lights(chunk: &LightChunk) -> Vec<MapPointLight> {
    chunk
        .lights
        .iter()
        .copied()
        .map(MapPointLight::from)
        .collect()
}

/// Loads one map's point lights. Empty when the map has none or its `Light`
/// chunk will not decode (logged).
#[must_use]
pub fn load_map_point_lights(source: &dyn AssetSource, file_id: u32) -> Vec<MapPointLight> {
    let Ok(bytes) = fetch(source, file_id)
        .inspect_err(|error| tracing::warn!(file_id, %error, "map fetch failed"))
    else {
        return Vec::new();
    };
    let Ok(container) = MapChunks::parse(&bytes)
        .inspect_err(|error| tracing::warn!(file_id, %error, "map container would not walk"))
    else {
        return Vec::new();
    };
    let Some(data) = light_data(&container) else {
        return Vec::new();
    };
    LightChunk::parse(data)
        .inspect_err(|error| tracing::warn!(file_id, %error, "light chunk would not decode"))
        .map_or_default(|chunk| point_lights(&chunk))
}

/// The map's `Light` record: the LAST data (not path-table) one, the rule
/// the terrain load picks its records by, so a container with duplicates
/// lights the ground it places.
fn light_data<'a>(container: &MapChunks<'a>) -> Option<&'a [u8]> {
    container
        .by_tag(ChunkTag::Light)
        .filter(|chunk| !chunk.id.is_path_table())
        .last()
        .map(|chunk| chunk.bytes)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::float_cmp)] // exact integer-valued floats

    use super::MapPointLight;
    use eden_assets::map::LightPlacement;

    /// The lights come from the last data `Light` record (the terrain load's
    /// rule), not a path-table one after it, nor the first record.
    #[test]
    fn the_lights_take_the_last_light_record() {
        use eden_assets::map::{ChunkId, ChunkTag, MapChunks, write_container};
        let id = |variant: u8| ChunkId {
            base: ChunkTag::Light,
            variant,
            stage: 2,
        };
        let records = [
            (id(0), &b"one"[..]),
            (id(0), &b"two"[..]),
            (id(1), &b"tbl"[..]),
        ];
        let bytes = write_container(3, &records).expect("a small container");
        let container = MapChunks::parse(&bytes).expect("it walks");
        assert_eq!(super::light_data(&container), Some(&b"two"[..]));
    }

    /// Integer position to float, BGR to RGB, `+0x10` as the cutoff.
    #[test]
    fn a_lite_record_becomes_an_rgb_omni_at_its_file_position() {
        let light = MapPointLight::from(LightPlacement {
            position: [11_682, 14_609, -1_667],
            radius_a: 0,
            radius_b: 640,
            colour_bgr: [255, 0, 0],
            // 255 * 15/64 - 30 = 29.765625
            intensity_raw: 255,
        });
        assert_eq!(light.position, [11_682.0, 14_609.0, -1_667.0]);
        assert_eq!(light.far, Some(640.0));
        assert_eq!(light.radiance[0], 0.0, "byte 2 (red) is 0");
        assert!(
            (light.radiance[2] - 29.765_625).abs() < 1e-4,
            "byte 0 is blue"
        );
    }
}
