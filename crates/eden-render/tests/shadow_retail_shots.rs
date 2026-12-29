//! Terrain-only shots of two of the game's maps in each shadow mode, and the
//! shadow pass's GPU cost by timestamp queries. No props, sky, water or fog.
//! The terrain is built the way `eden-cli` builds it (map rect origin, bordered
//! heights, the tile palette, the lightmap plate from tags 7 and 9) and seen
//! through the viewer's own camera (`EDEN_CAMERA` semantics).
//!
//! Needs the game's own archive (`EDEN_GAME_DAT`) and a Vulkan device.
//!
//! ```text
//! EDEN_GAME_DAT="<install>/Gw.dat" EDEN_SHADOW_SHOTS=<dir> \
//!   cargo test -p eden-render --test all -- shadow_retail_shots:: --ignored --nocapture
//! ```
//!
//! Writes `<map>_{dynamic,baked,off}.png` into `EDEN_SHADOW_SHOTS` (default
//! `target/shadow-shots`, relative to this package).

#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::integer_division,
    clippy::too_many_lines,
    // 3.1416 is the `EDEN_CAMERA` literal, kept verbatim.
    clippy::approx_constant
)]

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use eden_assets::map::sky::EnvironmentChunk;
use eden_assets::map::{ChunkTag, MapChunks, MapParameters, TerrainChunk, TerrainTextureTable};
use eden_assets::texture::{AtexImage, DEFAULT_DIMENSION_CAP, expand_into};
use eden_container::legacy::LegacyArchive;
use eden_core::SourceKey;
use eden_render::controls::{Orbit, OrbitBasis};
use eden_render::light::{TerrainEnv, terrain_light};
use eden_render::shadow::{ShadowMap, settings::ShadowMode, settings::ShadowSettings};
use eden_render::terrain::lightmap::{ChunkBake, bake_map};
use eden_render::terrain::pass::{CameraRelative, TerrainScene, TileLevels};
use eden_render::terrain::texture::{TerrainSurface, TerrainTextureLayout};
use eden_render::terrain::{GridPlacement, HeightGrid, build_textured};
use eden_render::{OffscreenTarget, camera, png};
use vulkano::query::{QueryPool, QueryPoolCreateInfo, QueryResultFlags, QueryType};
use vulkano::sync::PipelineStage;

use crate::common;
use crate::shared::plaintext;
use common::device_or_skip;

const EXTENT: [u32; 2] = [1280, 720];
const CLEAR: [f32; 4] = [0.45, 0.55, 0.7, 1.0];
const FOV_Y: f32 = std::f32::consts::FRAC_PI_6;
/// Rows toward -y, one cell 96 units (`eden_client::map_content::geometry`).
const CELL: f32 = 96.0;
/// `MapParameters::flags`' mod2x bit.
const MOD2X: u32 = 0x20;

/// (map, focus, yaw, pitch, distance), as `EDEN_CAMERA` values.
const SHOTS: [(u32, [f32; 3], f32, f32, f32); 2] = [
    (
        113_021,
        [-13_204.718, -6_231.337, -1_283.126_3],
        5.498_788_4,
        0.325_001_06,
        1536.0,
    ),
    (292_251, [0.0, 0.0, -6157.0], 3.1416, 0.35, 4500.0),
];

#[test]
#[ignore = "requires the retail archive and a Vulkan device"]
fn terrain_shots_in_each_shadow_mode() {
    let Some(path) = eden_core::retail::game_dat_path() else {
        let required = std::env::var_os("EDEN_REQUIRE_GAME_DAT").is_some_and(|v| v == "1");
        assert!(
            !required,
            "EDEN_REQUIRE_GAME_DAT=1 but EDEN_GAME_DAT is not set"
        );
        eprintln!("skipping: EDEN_GAME_DAT not set");
        return;
    };
    let file = match std::fs::File::open(&path) {
        Ok(f) => f,
        Err(e) => {
            let required = std::env::var_os("EDEN_REQUIRE_GAME_DAT").is_some_and(|v| v == "1");
            assert!(
                !required,
                "EDEN_REQUIRE_GAME_DAT=1 but {}: {e}",
                path.display()
            );
            eprintln!("skipping: {}: {e}", path.display());
            return;
        }
    };
    let mut archive = LegacyArchive::open(file).expect("parse the archive");
    let Some(device) = device_or_skip("the retail shadow shots") else {
        return;
    };
    let out = std::env::var_os("EDEN_SHADOW_SHOTS")
        .map_or_else(|| PathBuf::from("target/shadow-shots"), PathBuf::from);
    std::fs::create_dir_all(&out).expect("the shot directory");
    let stream_of: BTreeMap<u32, u16> = archive
        .directory_records()
        .filter_map(|r| {
            archive
                .entry(r.mft_index)
                .map(|e| (r.file_id, u16::from(e.stream_index)))
        })
        .collect();

    for (map, focus, yaw, pitch, distance) in SHOTS {
        let stream = *stream_of.get(&map).expect("the map is in the archive");
        let raw = archive
            .read_raw(SourceKey::Archive {
                file_id: map,
                stream,
            })
            .expect("read the map");
        let plain = plaintext(raw).expect("decompress the map");
        let chunks = MapChunks::parse(&plain).expect("walk the map");
        let data = chunks
            .by_tag(ChunkTag::Terrain)
            .filter(|c| !c.id.is_path_table())
            .last()
            .expect("terrain");
        let table = chunks
            .by_tag(ChunkTag::Terrain)
            .find(|c| c.id.is_path_table())
            .expect("texture table");
        let terrain = TerrainChunk::parse(data.bytes).expect("parse terrain");
        let table = TerrainTextureTable::parse(table.bytes).expect("parse the table");
        let params = chunks
            .by_tag(ChunkTag::MapParameters)
            .filter(|c| !c.id.is_path_table())
            .filter_map(|c| MapParameters::parse(c.bytes).ok())
            .last();
        let env_chunk = chunks
            .by_tag(ChunkTag::Environment)
            .find(|c| !c.id.is_path_table())
            .and_then(|c| EnvironmentChunk::parse(c.bytes).ok())
            .expect("an environment");

        let dim_x = terrain.dim_x.get();
        let dim_y = terrain.dim_y.get();
        let types = terrain.tile_type_count();
        let mut ids = Vec::with_capacity(types);
        let mut priorities = Vec::with_capacity(types);
        for tile in 0..types {
            let tile = u8::try_from(tile).expect("a tile index");
            ids.push(
                table
                    .texture_for(tile, types)
                    .map_or(0, eden_assets::map::FileId::get),
            );
            priorities.push(terrain.blend_priority(tile).unwrap_or(0));
        }
        let layout = TerrainTextureLayout::new(&ids, &priorities).expect("a palette");
        let mut tiles = Vec::new();
        let mut variations = Vec::new();
        for y in 0..dim_y {
            for x in 0..dim_x {
                tiles.push(terrain.tile_type(x, y).unwrap_or(0));
                variations.push(terrain.variation(x, y).unwrap_or(0));
            }
        }
        let surface =
            TerrainSurface::new(layout, &tiles, &variations, dim_x, dim_y).expect("a surface");
        let mut heights = Vec::new();
        for y in 0..=dim_y {
            for x in 0..=dim_x {
                heights.push(terrain.height_bordered(x, y).unwrap_or(0.0));
            }
        }
        let (origin, mod2x) = params.map_or(([0.0, 0.0], false), |p| {
            ([p.rect.min_x, p.rect.max_y], p.flags & MOD2X != 0)
        });
        let grid = HeightGrid::new(&heights, dim_x + 1, dim_y + 1).expect("a grid");
        let placement = GridPlacement::new(
            [origin[0], origin[1], 0.0],
            [CELL, 0.0, 0.0],
            [0.0, -CELL, 0.0],
            [0.0, 0.0, 1.0],
        )
        .expect("a placement");
        let mesh = build_textured(&grid, &placement, &surface, 64).expect("a mesh");
        let mut levels = Vec::new();
        for id in surface.layout().slices() {
            levels.push(decode_tile(&mut archive, &stream_of, *id).unwrap_or_else(flat_tile));
        }

        // The plate, as eden-client hands it over: ceil(dim / 32) chunks,
        // 33x33 bordered intensity corners, tag 7's 128 shadow bytes.
        let chunks_x = dim_x.div_ceil(32);
        let chunks_y = dim_y.div_ceil(32);
        let mut corners = Vec::new();
        let mut shadows = Vec::new();
        for by in 0..chunks_y {
            for bx in 0..chunks_x {
                let mut c = Vec::with_capacity(33 * 33);
                for cy in 0..33 {
                    for cx in 0..33 {
                        c.push(
                            terrain
                                .intensity_bordered(bx * 32 + cx, by * 32 + cy)
                                .unwrap_or(255),
                        );
                    }
                }
                corners.push(c);
                let index = (by * chunks_x + bx) as usize;
                shadows.push(
                    terrain
                        .blocks
                        .get(index)
                        .filter(|b| b.shadow.len() == 128)
                        .map_or_else(|| vec![0_u8; 128], |b| b.shadow.to_vec()),
                );
            }
        }
        let bakes: Vec<ChunkBake<'_>> = corners
            .iter()
            .zip(&shadows)
            .map(|(corners, shadow)| ChunkBake { corners, shadow })
            .collect();
        let plate = bake_map(chunks_x, chunks_y, &bakes).expect("bake the plate");

        let light_record = env_chunk.global_light().expect("a global light");
        let sun = env_chunk.defaults.sun_direction();
        let light = terrain_light(
            light_record.color_bgr,
            light_record.intensity,
            light_record.ambient_bgr,
            light_record.ambient_intensity,
            sun,
        );
        let env = TerrainEnv::unfogged(light).with_mod2x(mod2x).with_lightmap(
            origin,
            [1.0 / (32.0 * CELL), -1.0 / (32.0 * CELL)],
            [chunks_x as f32, chunks_y as f32],
        );

        let basis = OrbitBasis::new([0.0, 0.0, -1.0], [0.0, 1.0, 0.0]).expect("the map basis");
        let orbit = Orbit::new(basis, focus, yaw, pitch, distance).expect("an orbit");
        let eye = orbit.eye();
        let toward = [focus[0] - eye[0], focus[1] - eye[1], focus[2] - eye[2]];
        let [near, far] = camera::CLIENT_NEAR_FAR;
        let cam = camera::camera(
            [0.0; 3],
            toward,
            [0.0, 0.0, -1.0],
            FOV_Y,
            EXTENT[0] as f32 / EXTENT[1] as f32,
            near,
            far,
        )
        .expect("a camera");
        let mut view_proj = [[0.0_f32; 4]; 4];
        for (column, chunk) in view_proj
            .iter_mut()
            .zip(cam.to_col_major_array().as_chunks::<4>().0.iter())
        {
            column.copy_from_slice(chunk);
        }
        let camera = CameraRelative::new(view_proj, eye);
        println!(
            "map {map}: {dim_x}x{dim_y} cells, {} patches, {chunks_x}x{chunks_y} plate chunks, \
             sun {sun:?}, mod2x {mod2x}, eye {eye:?}",
            mesh.patches().len()
        );

        // A low sun on the same azimuth, as a diagnostic: at the maps' own
        // elevations terrain barely occludes itself, so this is what shows the
        // map works on real relief. Labelled `_lowsun`; not a game value.
        let low = [0.94_f32, 0.0, 0.342];
        let low_sun = [low[0] * sun[0].signum(), 0.0, low[2]];
        let low_env = TerrainEnv::unfogged(terrain_light(
            light_record.color_bgr,
            light_record.intensity,
            light_record.ambient_bgr,
            light_record.ambient_intensity,
            low_sun,
        ))
        .with_mod2x(mod2x);
        let variants = [
            (ShadowMode::Dynamic, sun, env, ""),
            (ShadowMode::Baked, sun, env, ""),
            (ShadowMode::Off, sun, env, ""),
            (ShadowMode::Dynamic, low_sun, low_env, "_lowsun"),
            (ShadowMode::Off, low_sun, low_env, "_lowsun"),
        ];
        let mut means = Vec::new();
        for (mode, sun, env, tag) in variants {
            let target = OffscreenTarget::with_depth(&device, EXTENT).expect("a target");
            let mut scene =
                TerrainScene::new(&device, target.subpass(), &mesh, &levels).expect("a scene");
            // The plate is bound in EVERY mode: the mode word must be what
            // decides whether it darkens, not whether it was loaded.
            scene.set_lightmap(&plate).expect("bind the plate");
            let mut shadow =
                ShadowMap::new(&device, mode, ShadowSettings::SHIPPED).expect("a shadow map");
            scene.set_shadow(&shadow).expect("bind the shadow");
            let pool = QueryPool::new(
                Arc::clone(device.device()),
                QueryPoolCreateInfo {
                    query_count: 3,
                    ..QueryPoolCreateInfo::query_type(QueryType::Timestamp)
                },
            )
            .expect("a timestamp pool");

            let mut gpu_ms = Vec::new();
            let mut cpu_ms = Vec::new();
            let mut pixels = Vec::new();
            for _ in 0..6 {
                let mut builder = target.begin_command_buffer().expect("a command buffer");
                // SAFETY: the pool has 3 queries and each is reset before use.
                unsafe {
                    builder
                        .reset_query_pool(Arc::clone(&pool), 0..3)
                        .expect("reset")
                        .write_timestamp(Arc::clone(&pool), 0, PipelineStage::TopOfPipe)
                        .expect("t0");
                }
                let t = std::time::Instant::now();
                shadow.update(&camera, sun).expect("fit");
                let stats = shadow
                    .record(&mut builder, Some(&scene), &[])
                    .expect("casters");
                cpu_ms.push(t.elapsed().as_secs_f64() * 1000.0);
                // SAFETY: as above.
                unsafe {
                    builder
                        .write_timestamp(Arc::clone(&pool), 1, PipelineStage::BottomOfPipe)
                        .expect("t1");
                }
                target.begin(&mut builder, CLEAR).expect("begin");
                scene
                    .record(&mut builder, EXTENT, camera, [1.0, 1.0, 0.0, 0.0], env)
                    .expect("terrain");
                pixels = target.finish(builder).expect("finish");
                let mut stamps = [0_u64; 3];
                let _ = pool
                    .get_results(0..2, &mut stamps[..2], QueryResultFlags::WAIT)
                    .expect("timestamps");
                let period = f64::from(
                    device
                        .device()
                        .physical_device()
                        .properties()
                        .timestamp_period,
                );
                gpu_ms.push((stamps[1].saturating_sub(stamps[0])) as f64 * period / 1.0e6);
                if gpu_ms.len() == 1 {
                    println!(
                        "  {mode:?}{tag}: {stats:?}, box {:?}",
                        shadow.frame().map(|f| (f.radius, f.texel_world))
                    );
                }
            }
            // The first frame builds the caster pipeline; report the steady ones.
            let steady = |v: &[f64]| v[1..].iter().sum::<f64>() / (v.len() - 1) as f64;
            println!(
                "  {mode:?}{tag}: shadow pass GPU {:.3} ms, CPU record {:.3} ms (mean of 5 steady frames)",
                steady(&gpu_ms),
                steady(&cpu_ms)
            );
            let name = format!("{map}_{}{tag}.png", format!("{mode:?}").to_lowercase());
            let mut opaque = pixels.clone();
            for texel in opaque.as_chunks_mut::<4>().0 {
                texel[3] = 255;
            }
            let bytes = png::rgba8_to_png(&opaque, EXTENT).expect("encode");
            std::fs::write(out.join(&name), bytes).expect("write the shot");
            let mean = pixels
                .as_chunks::<4>()
                .0
                .iter()
                .map(|p| (f64::from(p[0]) + f64::from(p[1]) + f64::from(p[2])) / 3.0)
                .sum::<f64>()
                / (pixels.len() / 4) as f64;
            println!(
                "  wrote {} (mean luma {mean:.2})",
                out.join(&name).display()
            );
            means.push(mean);
        }
        // OFF has no occlusion at all, so it can be no darker than either.
        assert!(means[2] + 0.01 >= means[0], "dynamic brighter than off?");
        assert!(means[2] + 0.01 >= means[1], "baked brighter than off?");
        assert!(means[4] > means[3], "a low sun must shadow retail relief");
    }
}

fn decode_tile(
    archive: &mut LegacyArchive<std::fs::File>,
    stream_of: &BTreeMap<u32, u16>,
    file_id: u32,
) -> Option<TileLevels> {
    let stream = *stream_of.get(&file_id)?;
    let raw = archive
        .read_raw(SourceKey::Archive { file_id, stream })
        .ok()?;
    let plain = plaintext(raw)?;
    let image = AtexImage::parse(&plain, DEFAULT_DIMENSION_CAP).ok()?;
    let desc = image.desc();
    if desc.width != 256 || desc.height != 256 {
        return None;
    }
    let mut levels = Vec::with_capacity(usize::from(desc.levels));
    for level in 0..desc.levels {
        let mut blocks = vec![0u8; usize::try_from(desc.level_bytes(level)).ok()?];
        image.decode_level_into(level, &mut blocks).ok()?;
        let (w, h) = desc.level_dimensions(level);
        let mut rgba = vec![0u8; usize::try_from(u64::from(w) * u64::from(h) * 4).ok()?];
        expand_into(desc.format, w, h, &blocks, &mut rgba).ok()?;
        levels.push(rgba);
    }
    TileLevels::new(levels).ok()
}

fn flat_tile() -> TileLevels {
    let mut levels = Vec::with_capacity(9);
    let mut side = 256u32;
    for _ in 0..9 {
        let mut level = vec![0u8; (side * side * 4) as usize];
        for texel in level.as_chunks_mut::<4>().0 {
            texel.copy_from_slice(&[220, 60, 200, 255]);
        }
        levels.push(level);
        side = (side / 2).max(1);
    }
    TileLevels::new(levels).expect("a stand-in")
}
