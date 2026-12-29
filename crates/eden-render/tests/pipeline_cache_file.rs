//! The pipeline cache file (`pipeline_cache.rs`): written, read back, refused
//! when it is not this device's, never a panic; and the vendored vulkano that makes it hit.
//!
//! ONE GPU `#[test]`: `pipeline_cache::set_file` and the device list are
//! process-global, and this file is its own test process, so no other test
//! creates a device that loads or saves the file while it runs. Every `save`
//! here is the process's FIRST device's (see
//! `pipeline_cache_device_release.rs` for why that is the only one `save`
//! reaches today). The file is under `CARGO_TARGET_TMPDIR`, never the local
//! data directory.
//!
//! **`SwiftShader`:** its `vkGetPipelineCacheData` returns the 32-byte header
//! alone whatever was built, so "the same pipelines add nothing" cannot fail
//! there; it discriminates on a driver that stores pipelines (the NVIDIA
//! measurement in `eden-cli/src/pipeline_cache_file.rs`'s module doc), by the
//! data's length: after a rebuild that hits only some entries NVIDIA returns
//! the same entries in another order, new bytes of the same length. The
//! vendored sort itself is pinned at the source by
//! [`the_build_uses_the_vendored_vulkano_and_its_vertex_input_sort`].

#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation
)]

use std::path::{Path, PathBuf};

use eden_render::light::{TerrainEnv, TerrainLight};
use eden_render::map_light::MapLighting;
use eden_render::offscreen_map::OffscreenMap;
use eden_render::pipeline_cache::{self, MAX_READ, Saved};
use eden_render::{PartAppearance, PartGeometry, RenderDevice, SceneCamera, Subject, Transform};

use crate::common;
use common::device_or_skip;

/// The frame before the body: magic 8, driver version 4, length 8, XXH3-64 8
/// (`pipeline_cache.rs` module doc).
const FRAME: usize = 28;
const MAGIC: &[u8; 8] = b"EDENPC02";
/// `VkPipelineCacheHeaderVersionOne`: size, version, vendor, device, UUID.
const VK_HEADER: usize = 32;

/// The frame's checksum.
fn xxh3(data: &[u8]) -> u64 {
    xxhash_rust::xxh3::xxh3_64(data)
}

/// A frame around `body` as `save` writes it.
fn framed(driver: u32, body: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(FRAME + body.len());
    bytes.extend_from_slice(MAGIC);
    bytes.extend_from_slice(&driver.to_le_bytes());
    bytes.extend_from_slice(&(body.len() as u64).to_le_bytes());
    bytes.extend_from_slice(&xxh3(body).to_le_bytes());
    bytes.extend_from_slice(body);
    bytes
}

/// The open line of a file that gave the cache `loaded` bytes, timings
/// aside: `"{loaded} bytes from {path} (read {r} ms, checked {c} ms)"`, both
/// timings non-negative decimals. Another count, another path or a refusal
/// fails.
fn assert_loaded(opened: &str, loaded: usize, path: &Path) {
    let head = format!("{loaded} bytes from {} (read ", path.display());
    let timings = opened
        .strip_prefix(&head)
        .and_then(|rest| rest.strip_suffix(" ms)"))
        .and_then(|rest| rest.split_once(" ms, checked "));
    let ms = |t: &str| t.parse::<f64>().is_ok_and(|v| v >= 0.0);
    assert!(
        timings.is_some_and(|(read, checked)| ms(read) && ms(checked)),
        "the open line {opened:?} is not {head:?}<ms> ms, checked <ms> ms)"
    );
}

fn rig() -> eden_render::light::LightRig {
    MapLighting::from_env(
        &TerrainEnv::unfogged(TerrainLight {
            ambient: [0.2, 0.2, 0.2, 1.0],
            diffuse_plus_ambient: [1.0, 1.0, 1.0, 1.0],
            sun_colour: [1.0, 1.0, 1.0],
            sun_direction: [0.6, 0.0, 0.8],
        }),
        Vec::new(),
    )
    .rig()
}

/// A prop with position, normal and two uv sets (four vertex attributes, so
/// the attribute order the driver sees matters), as `f32` bytes.
fn prop() -> (eden_assets::model::MeshDesc, Vec<u8>, Vec<u8>) {
    let mut vertices = Vec::new();
    for (x, y) in [(-1.0_f32, -1.0_f32), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
        for v in [x, y, 0.0, 0.0, 0.0, -1.0, x, y, y, x] {
            vertices.extend_from_slice(&v.to_le_bytes());
        }
    }
    let mut indices = Vec::new();
    for i in [0_u16, 1, 2, 0, 2, 3] {
        indices.extend_from_slice(&i.to_le_bytes());
    }
    let desc = eden_assets::model::MeshDesc {
        normal_offset: std::num::NonZeroU16::new(12),
        texcoord0_offset: std::num::NonZeroU16::new(24),
        texcoord1_offset: std::num::NonZeroU16::new(32),
        ..eden_assets::model::MeshDesc::bare(4, std::num::NonZeroU16::new(40).expect("40"), 6)
    };
    (desc, vertices, indices)
}

/// Builds the same set of pipelines on `device`: a new offscreen map's passes
/// (each builds its pipelines again, from new vertex input maps) and the
/// prop's mesh pipelines, every one through the device's cache.
fn build_pipelines(device: &RenderDevice) {
    let framing = SceneCamera {
        up: [0.0, 0.0, -1.0],
        axis: [0.0, -1.0, 0.0],
        fov_y_radians: std::f32::consts::FRAC_PI_3,
    };
    let mut map = OffscreenMap::new(device, [16, 16], framing, rig()).expect("an offscreen map");
    let (desc, vertices, indices) = prop();
    map.scene()
        .load(
            Subject::Props,
            PartGeometry {
                desc,
                vertices: &vertices,
                indices: &indices,
                min: [-1.0, -1.0, 0.0],
                max: [1.0, 1.0, 0.0],
            },
            Transform::IDENTITY,
            PartAppearance {
                base_colour: [0.8, 0.6, 0.4],
                atlas: None,
                blend: None,
                alpha_test: None,
            },
        )
        .expect("a prop");
    map.prepare_pipelines().expect("prepare the pipelines");
}

/// A fresh device (it opens the file named now) and its `take_opened` line.
fn open_device(what: &str) -> Option<(RenderDevice, String)> {
    let device = device_or_skip(what)?;
    let opened = pipeline_cache::take_opened().expect("a device logs its cache's open");
    Some((device, opened))
}

/// Writes `bytes` to `path`, opens a device on it and asserts the open line
/// is the refusal `why` with an empty start.
fn assert_refused(path: &Path, bytes: &[u8], why: &str) {
    std::fs::write(path, bytes).expect("write the test file");
    let Some((_device, opened)) = open_device(why) else {
        return;
    };
    assert_eq!(
        opened,
        format!("{} refused: {why}; started empty", path.display()),
        "the open line for a file that is {why}"
    );
}

/// Every refusal `unframe` names, from the good file `bytes` written by
/// `driver`, each an empty start and no panic.
fn assert_every_refusal(path: &Path, bytes: &[u8], driver: u32) {
    let body = &bytes[FRAME..];
    assert_refused(path, &bytes[..FRAME - 1], "shorter than its frame");
    assert_refused(path, b"", "shorter than its frame");
    let mut magic = bytes.to_vec();
    magic[7] = b'3';
    assert_refused(path, &magic, "not an Eden pipeline cache");
    let mut older = bytes.to_vec();
    older[7] = b'1';
    assert_refused(path, &older, "an older frame (EDENPC01, a CRC-32): rebuilt");
    let mut other_driver = bytes.to_vec();
    other_driver[8..12].copy_from_slice(&(driver ^ 1).to_le_bytes());
    assert_refused(path, &other_driver, "written by another driver version");
    assert_refused(path, &bytes[..bytes.len() - 1], "its length does not match");
    let mut longer = bytes.to_vec();
    longer.push(0);
    assert_refused(path, &longer, "its length does not match");
    // Past the read limit: refused unread, by the file's own size; else this
    // body, this device's own data with zeros behind it, would load.
    let mut huge = body.to_vec();
    huge.resize(MAX_READ + 1, 0);
    let past = format!(
        "{} bytes, past the {}-byte cap",
        FRAME + MAX_READ + 1,
        FRAME + MAX_READ
    );
    assert_refused(path, &framed(driver, &huge), &past);
    let mut checksum = bytes.to_vec();
    let last = checksum.len() - 1;
    checksum[last] ^= 0xFF;
    assert_refused(path, &checksum, "its checksum does not match");
    // The Vulkan header's version, vendor, device id and UUID.
    for at in [4, 8, 12, 31] {
        let mut foreign = body.to_vec();
        foreign[at] ^= 2;
        assert_refused(
            path,
            &framed(driver, &foreign),
            "written for another device",
        );
    }
    let mut short_header = body.to_vec();
    short_header[..4].copy_from_slice(&31_u32.to_le_bytes());
    assert_refused(
        path,
        &framed(driver, &short_header),
        "written for another device",
    );
}

/// **The file round trip.** A missing file starts empty (no refusal) and the
/// first save writes `EDENPC02` + driver version + length + XXH3-64 + a body
/// that starts with a Vulkan header; a second save with nothing new is
/// `Unchanged`, and one after the SAME pipelines are built again from new
/// vertex input maps adds nothing: `Unchanged`, even when the driver reorders
/// its entries (same length; see the module doc for `SwiftShader`). A new
/// device loads exactly that body. Then every refusal `unframe` names, each
/// an empty start and no panic: shorter than the frame, wrong magic, the
/// older `EDENPC01` frame, another driver version, a body one byte short /
/// long, a body past `MAX_READ`, a bad checksum, and a Vulkan header of
/// another vendor / device / UUID / header
/// version. `set_file(None)`: `save` is `Nothing` and a device logs "off".
#[test]
fn the_pipeline_cache_file_round_trips_and_refuses_what_is_not_this_devices() {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("pipeline_cache_file");
    std::fs::create_dir_all(&dir).expect("the test directory");
    let path = dir.join("pipeline-cache.bin");
    let _gone = std::fs::remove_file(&path);
    pipeline_cache::set_file(Some(path.clone()));

    // Run 1: no file.
    let Some((device, opened)) = open_device("the pipeline cache file") else {
        return;
    };
    assert_loaded(&opened, 0, &path);
    let driver = device
        .device()
        .physical_device()
        .properties()
        .driver_version;
    build_pipelines(&device);
    let written = match pipeline_cache::save().expect("save run 1") {
        Saved::Wrote(bytes) => bytes,
        other => panic!("run 1 writes the file: {other:?}"),
    };
    let bytes = std::fs::read(&path).expect("the written file");
    assert_eq!(bytes.len(), written, "Wrote counts the whole file");
    assert_eq!(&bytes[..8], MAGIC);
    assert_eq!(bytes[8..12], driver.to_le_bytes(), "the driver version");
    let body = bytes[FRAME..].to_vec();
    assert_eq!(
        bytes[12..20],
        (body.len() as u64).to_le_bytes(),
        "the length"
    );
    assert_eq!(bytes[20..28], xxh3(&body).to_le_bytes(), "the XXH3-64");
    assert!(
        body.len() >= VK_HEADER,
        "a Vulkan header version one at least"
    );
    assert_eq!(body[4..8], 1_u32.to_le_bytes(), "header version one");
    assert_eq!(
        pipeline_cache::save().expect("save again"),
        Saved::Unchanged,
        "nothing built since the write"
    );
    build_pipelines(&device);
    // A driver may reorder its entries (NVIDIA does when a rebuild hits only
    // some of them): the same length is unchanged, not rewritten. A missed
    // pipeline grows the data and is written: a failure here.
    let rebuilt = pipeline_cache::save().expect("save after the rebuild");
    assert_eq!(
        rebuilt,
        Saved::Unchanged,
        "the same pipelines from new vertex input maps add nothing to the cache \
         ({written} bytes written before)"
    );
    assert_eq!(
        std::fs::read(&path)
            .expect("the file after the rebuild")
            .len(),
        written,
        "the file keeps its length through the rebuild"
    );

    // Run 2: a new device loads the body.
    {
        let Some((_run2, opened)) = open_device("the pipeline cache file, run 2") else {
            return;
        };
        assert_loaded(&opened, body.len(), &path);
    }

    assert_every_refusal(&path, &bytes, driver);

    // No file: nothing to do, even with a live device.
    pipeline_cache::set_file(None);
    assert_eq!(pipeline_cache::save(), Ok(Saved::Nothing));
    {
        let Some((_off, opened)) = open_device("the pipeline cache file, off") else {
            return;
        };
        assert_eq!(opened, "no file (off)");
    }
    drop(device);
    let _gone = std::fs::remove_file(&path);
}

/// **The build uses the vendored vulkano, and its `to_vk_fields1` sorts the
/// vertex input** (`EDEN PATCH` there): the workspace `[patch.crates-io]` names
/// the copy, `Cargo.lock`'s `vulkano` is a path package (no registry `source`),
/// and the three `EDEN PATCH` sorts are in the function vulkano hands the
/// driver's create-info from. `to_vk_fields1` is `pub(crate)` inside vulkano,
/// so this is the most direct pin reachable here; a vulkano bump that drops the
/// patch fails it.
#[test]
fn the_build_uses_the_vendored_vulkano_and_its_vertex_input_sort() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let read = |rel: &str| {
        std::fs::read_to_string(root.join(rel))
            .unwrap_or_else(|error| panic!("read {rel}: {error}"))
            .replace("\r\n", "\n")
    };
    let manifest = read("Cargo.toml");
    let patch = manifest
        .split("[patch.crates-io]")
        .nth(1)
        .expect("a [patch.crates-io] table");
    let patch = patch.split("\n[").next().unwrap_or_default();
    assert!(
        patch.contains("vulkano = { path = \"vendor/vulkano-0.35.2\" }"),
        "[patch.crates-io] names the vendored vulkano: {patch}"
    );
    let lock = read("Cargo.lock");
    let package = lock
        .split("[[package]]\n")
        .find(|package| package.starts_with("name = \"vulkano\"\n"))
        .expect("vulkano in Cargo.lock");
    assert!(
        package.contains("version = \"0.35.2\"") && !package.contains("source ="),
        "Cargo.lock's vulkano is the path copy: {package}"
    );
    let source = read("vendor/vulkano-0.35.2/src/pipeline/graphics/vertex_input/mod.rs");
    let body = source
        .split("pub(crate) fn to_vk_fields1(&self) -> VertexInputStateFields1Vk {")
        .nth(1)
        .expect("to_vk_fields1");
    let body = body.split("\n    }\n").next().unwrap_or_default();
    for sort in [
        "bindings_vk.sort_unstable_by_key(|binding_vk| binding_vk.binding);",
        "binding_divisors_vk.sort_unstable_by_key(|divisor_vk| divisor_vk.binding);",
        "attributes_vk.sort_unstable_by_key(|attribute_vk| attribute_vk.location);",
    ] {
        assert!(body.contains(sort), "to_vk_fields1 sorts: {sort}");
    }
    let sorted = body
        .find("attributes_vk.sort_unstable_by_key")
        .expect("the attribute sort");
    let returned = body
        .find("VertexInputStateFields1Vk {")
        .expect("the returned fields");
    assert!(
        sorted < returned,
        "the sort runs before the fields are returned"
    );
}
