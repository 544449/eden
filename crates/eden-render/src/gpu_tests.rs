//! Tests that need a real Vulkan device, and the gate that stops them lying.
//!
//! # Why these are unit tests and not in `tests/`
//!
//! An integration test under `tests/` sees only this crate's public API and its
//! `[dev-dependencies]`, and `vulkano` is a normal dependency, not a dev one.
//! Building the render pass and command buffer these tests need would therefore
//! require a `Cargo.toml` edit, so they live in the library instead. Nothing
//! here is compiled into a release build.
//!
//! # The skip, and why it exits loudly rather than passing quietly
//!
//! These tests need a Vulkan loader and an ICD. A headless CI runner has one (a
//! software rasteriser); a container without `vulkan-loader` installed does not.
//! A test that silently succeeds because it never reached a device is the
//! failure of an instrument that reports a pass
//! it did not measure.
//!
//! So [`device_or_skip`] does three things:
//!
//! 1. On success it returns the device and the test runs for real.
//! 2. With `EDEN_REQUIRE_VULKAN=1` set, a missing device **panics**. CI runners
//!    that are supposed to have an ICD set this, and the absence of one is then
//!    a red build rather than a green one.
//! 3. Otherwise it prints a `SKIPPED -- NOT A PASS` line naming the error and
//!    returns `None`. Run with `cargo test -- --nocapture` to see it.
//!
//! Point 2 is the whole design. Without it the skip is indistinguishable from a
//! pass and the suite is decorative; the environment variable is what lets one
//! machine's *absence* of a GPU be a skip and another machine's be a failure.

use std::sync::Arc;

use vulkano::instance::Instance;

use crate::{
    bmp::rgba8_to_bmp,
    capability::PortabilityCapability,
    compose::OffscreenUi,
    device::RenderDevice,
    error::RenderError,
    instance::{headless_instance, physical_devices},
    offscreen::{OffscreenQuad, OffscreenTarget},
    ui::{UiBlend, UiMesh, UiPass, UiRect, UiTextureId, UiTextureUpload, UiVertex},
};

/// Set to `1` to turn a missing Vulkan device into a test failure.
const REQUIRE_ENV: &str = "EDEN_REQUIRE_VULKAN";

/// Returns a headless device, or `None` after announcing a skip.
///
/// # Panics
///
/// If `EDEN_REQUIRE_VULKAN=1` and no device is available.
pub(crate) fn device_or_skip(what: &str) -> Option<RenderDevice> {
    device_on_or_skip(what, headless_instance)
}

/// [`device_or_skip`] on an instance of the test's own.
pub(crate) fn device_on_or_skip(
    what: &str,
    instance: impl Fn() -> Result<Arc<Instance>, RenderError>,
) -> Option<RenderDevice> {
    // With the suite's tests creating instances in parallel, loading
    // the Vulkan loader failed now and then ("the Vulkan loader is
    // unavailable") on a machine that has one. Creation is serialised
    // process-wide and retried a bounded number of times, so a transient
    // failure is not reported as a missing device; a real absence still fails
    // every attempt and is reported below exactly as before.
    static CREATE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    const ATTEMPTS: u32 = 3;
    let mut attempt = Err(RenderError::NoPhysicalDevice);
    for tried in 1..=ATTEMPTS {
        let serial = CREATE
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        attempt = instance().and_then(|instance| {
            // Enumerate first, so "loader present, no ICD" is reported as such
            // rather than as a device-creation failure.
            physical_devices(&instance)?;
            RenderDevice::new(&instance, None)
        });
        if attempt.is_ok() || tried == ATTEMPTS {
            break;
        }
        drop(serial);
        std::thread::sleep(std::time::Duration::from_millis(100));
    }

    match attempt {
        Ok(device) => Some(device),
        Err(error) => {
            let required = std::env::var(REQUIRE_ENV).is_ok_and(|value| value == "1");
            assert!(
                !required,
                "{REQUIRE_ENV}=1 but no Vulkan device is available: {error}"
            );
            println!(
                "SKIPPED -- NOT A PASS: {what} needs a Vulkan device and none is \
                 available ({error}). Set {REQUIRE_ENV}=1 to make this a failure."
            );
            None
        }
    }
}

/// A 2x2 RGBA8 texture with four distinguishable corners.
///
/// Deliberately not a gradient: with linear filtering, a solid 2x2 lets the
/// centre of each quadrant of a large target be asserted exactly, while any
/// pixel-order or channel-order mistake moves a whole quadrant.
const CORNERS: [[u8; 4]; 4] = [
    [255, 0, 0, 255],   // top-left, red
    [0, 255, 0, 255],   // top-right, green
    [0, 0, 255, 255],   // bottom-left, blue
    [255, 255, 0, 255], // bottom-right, yellow
];

fn corner_texture() -> Vec<u8> {
    CORNERS.into_iter().flatten().collect()
}

/// Writes a readback to `target/<stem>.bmp` and returns the path: the one
/// writer the picture tests share (they write unconditionally, so a picture
/// exists for an eye whenever an assertion ran).
pub(crate) fn write_bmp(pixels: &[u8], extent: [u32; 2], stem: &str) -> std::path::PathBuf {
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target")
        .join(format!("{stem}.bmp"));
    let bmp = rgba8_to_bmp(pixels, extent).expect("encode the readback as a BMP");
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).expect("create the target directory");
    }
    std::fs::write(&path, &bmp).expect("write the BMP");
    path
}

/// Reads one RGBA8 texel out of a row-major readback buffer.
///
/// Checked arithmetic rather than `as` and `+`: `arithmetic_side_effects` has no
/// test exemption in `clippy.toml`, and a test helper that silently wraps its
/// offset would read the wrong texel and report a green assertion.
pub(crate) fn texel(pixels: &[u8], extent: [u32; 2], x: u32, y: u32) -> [u8; 4] {
    let width = usize::try_from(extent[0]).expect("a framebuffer width fits usize");
    let row = usize::try_from(y).expect("a row index fits usize");
    let column = usize::try_from(x).expect("a column index fits usize");

    let offset = row
        .checked_mul(width)
        .and_then(|start| start.checked_add(column))
        .and_then(|texel| texel.checked_mul(4))
        .expect("the texel offset fits usize");
    let end = offset.checked_add(4).expect("the texel end fits usize");

    let slice = &pixels[offset..end];
    [slice[0], slice[1], slice[2], slice[3]]
}

#[test]
fn creates_a_device_and_its_capability_profile_is_self_consistent() {
    let Some(device) = device_or_skip("the device profile") else {
        return;
    };

    let profile = device.profile();
    println!(
        "device: {} -- portability_subset={} absent={:?}",
        device.device_name(),
        profile.is_portability_subset(),
        profile.absent()
    );

    if profile.is_portability_subset() {
        // A MoltenVK-class device. Nothing is asserted about *which* capabilities
        // it has: that is the device's answer, not ours. What is asserted is
        // that the probe read the extension's feature struct at all, which the
        // `absent` list being a strict subset of the whole set would show. It
        // may legitimately be the whole set, so there is nothing stronger to
        // check here without a Mac.
        assert!(profile.absent().len() <= PortabilityCapability::ALL.len());
    } else {
        // A conformant device. This is the trap `capability`'s module docs
        // describe: vulkano leaves all fifteen fields `false` because it never
        // chains the struct, and reading them directly would classify an Intel
        // Arc as lacking triangle fans. The profile must report the opposite.
        assert!(
            profile.absent().is_empty(),
            "a fully conformant device must grant every portability capability; \
             absent={:?}",
            profile.absent()
        );
    }
}

#[test]
fn renders_a_textured_quad_offscreen_and_the_pixels_are_right() {
    let Some(device) = device_or_skip("the textured quad") else {
        return;
    };

    let extent = [64, 64];
    let quad = OffscreenQuad::new(&device, extent).expect("build the offscreen quad");
    let pixels = quad.render([2, 2], &corner_texture()).expect("render");

    assert_eq!(pixels.len(), 64 * 64 * 4);

    // The quad's texture coordinates run (0,0) at NDC (-1,-1) to (1,1) at NDC
    // (1,1). Vulkan's clip space has +Y downwards, so V increases downwards too
    // and texel row 0 lands on the top of the image. Sampling the centre of each
    // quadrant is far enough from the bilinear seams that the value is exact.
    for (index, expected) in CORNERS.into_iter().enumerate() {
        let x = if index % 2 == 0 { 8 } else { 56 };
        let y = if index < 2 { 8 } else { 56 };
        assert_eq!(
            texel(&pixels, extent, x, y),
            expected,
            "quadrant {index} at ({x}, {y})"
        );
    }
}

#[test]
fn a_texture_whose_pixels_do_not_match_its_extent_is_refused() {
    let Some(device) = device_or_skip("the short texture case") else {
        return;
    };

    let quad = OffscreenQuad::new(&device, [16, 16]).expect("build the offscreen quad");
    // Claims 2x2 (16 bytes) and supplies 12. A short copy would have the GPU
    // read past the staging buffer.
    let err = quad
        .render([2, 2], &[0u8; 12])
        .expect_err("a short pixel buffer must be refused");
    assert!(
        matches!(err, RenderError::TextureSizeMismatch { .. }),
        "{err}"
    );
}

/// The created image really carries the chain, and the halving blits really
/// execute — including on the extents that break a naive loop.
///
/// `texture::tests` asserts the *arithmetic* with no device. This asserts the
/// thing the arithmetic was for: `Image::mip_levels` on the image vulkano
/// actually allocated, and a submitted command buffer that recorded one blit
/// per level. A blit that violated a subresource rule, ran off the end of the
/// chain, or asked for a filter the device does not offer would fail
/// validation here rather than in a driver later.
///
/// Fails on: `mip_levels` left at its default of 1; `TRANSFER_SRC` missing from
/// the image usage, which makes every blit a validation error; a loop bound of
/// `0..mip_levels` or `1..=mip_levels`, which blits from or to a level that
/// does not exist; `src_offsets` taken from the base extent at every level
/// rather than from `mip_level_extent`, which stretches level 0 over each
/// destination instead of halving it and, on the `1x64` row, addresses a source
/// region taller than the image.
///
/// **(b) Could a CORRECT input make this fail?** Only on a device that cannot
/// blit `R8G8B8A8_UNORM` with a linear filter, and that case is not asserted
/// against — it is the other branch, which expects exactly one level. Every
/// extent is a literal and no decode is involved.
#[test]
fn every_uploaded_atlas_carries_a_mip_chain_that_ends_at_one_texel() {
    use vulkano::{
        command_buffer::{AutoCommandBufferBuilder, CommandBufferUsage},
        sync::GpuFuture as _,
    };

    use crate::texture::{MipChain, mip_level_count, upload_rgba8};

    let Some(device) = device_or_skip("the mipmap chain") else {
        return;
    };

    let chains = device.can_generate_rgba8_mipmaps();
    println!(
        "mipmaps: {} generates R8G8B8A8_UNORM chains: {chains}",
        device.device_name()
    );

    // Square, both single-texel axes, both odd axes, and one of each. The
    // 1xN and Nx1 rows are the ones a naive `while extent > 1 { extent /= 2 }`
    // gets wrong, and 5x3 is the one an exact-halving blit gets wrong.
    let extents: [[u32; 2]; 7] = [
        [1, 1],
        [64, 64],
        [1, 64],
        [64, 1],
        [5, 3],
        [300, 70],
        [256, 256],
    ];

    let mut builder = AutoCommandBufferBuilder::primary(
        device.command_buffer_allocator(),
        device.queue().queue_family_index(),
        CommandBufferUsage::OneTimeSubmit,
    )
    .expect("begin the upload command buffer");

    for extent in extents {
        let pixels = vec![0u8; (extent[0] as usize) * (extent[1] as usize) * 4];

        let generated = upload_rgba8(
            &device,
            &mut builder,
            extent[0],
            extent[1],
            &pixels,
            MipChain::Generated,
        )
        .expect("the mipmapped upload records");
        let expected = if chains {
            mip_level_count(extent[0], extent[1])
        } else {
            1
        };
        assert_eq!(
            generated.image().mip_levels(),
            expected,
            "{extent:?} must carry {expected} levels"
        );

        // The negative control for the same call: `Single` must stay at one
        // level, or the parameter is decorative and the UI pass silently
        // gained a chain it does not sample.
        let single = upload_rgba8(
            &device,
            &mut builder,
            extent[0],
            extent[1],
            &pixels,
            MipChain::Single,
        )
        .expect("the single-level upload records");
        assert_eq!(
            single.image().mip_levels(),
            1,
            "{extent:?} asked for one level"
        );
    }

    // Submitting is the point: every blit above is validated when it is
    // recorded and *executed* here, so a chain that overran its own extents is
    // a failure rather than an unread command buffer.
    let command_buffer = builder.build().expect("build the upload command buffer");
    vulkano::sync::now(Arc::clone(device.device()))
        .then_execute(Arc::clone(device.queue()), command_buffer)
        .expect("submit the uploads")
        .then_signal_fence_and_flush()
        .expect("flush the uploads")
        .wait(None)
        .expect("wait for the uploads");
}

#[test]
fn a_clip_rect_actually_clips() {
    let Some(device) = device_or_skip("the scissor") else {
        return;
    };

    let extent = [32, 32];
    let target = OffscreenTarget::new(&device, extent).expect("build the offscreen target");
    let mut pass = UiPass::new(&device, target.subpass()).expect("build the UI pass");

    let mut builder = target.begin_command_buffer().expect("begin");
    let white = [255u8, 255, 255, 255];
    pass.upload_texture(
        &mut builder,
        &UiTextureUpload {
            id: UiTextureId(7),
            offset: [0, 0],
            size: [1, 1],
            whole: true,
            nearest: false,
            pixels: &white,
        },
    )
    .expect("upload");

    // A mesh covering the whole target, clipped to the top-left 8x8.
    let green = [0u8, 255, 0, 255];
    let corner = |x: f32, y: f32| UiVertex {
        position: [x, y],
        tex_coord: [0.5, 0.5],
        color: green,
    };
    let vertices = [
        corner(0.0, 0.0),
        corner(32.0, 0.0),
        corner(32.0, 32.0),
        corner(0.0, 32.0),
    ];
    let indices = [0u32, 1, 2, 2, 3, 0];

    target
        .begin(&mut builder, [0.0, 0.0, 0.0, 1.0])
        .expect("begin the render pass");
    pass.record(
        &mut builder,
        extent,
        &[UiMesh {
            texture: UiTextureId(7),
            clip_rect: UiRect {
                min: [0.0, 0.0],
                max: [8.0, 8.0],
            },
            vertices: &vertices,
            indices: &indices,
            blend: UiBlend::Premultiplied,
        }],
    )
    .expect("record");
    let pixels = target.finish(builder).expect("submit and read back");

    assert_eq!(texel(&pixels, extent, 4, 4), green, "inside the clip rect");
    assert_eq!(
        texel(&pixels, extent, 20, 20),
        [0, 0, 0, 255],
        "outside the clip rect"
    );
}

/// **ONE `record` CALL, SEVERAL MESHES: EACH DRAWS ITS OWN VERTICES.**
///
/// `record` packs the drawn meshes into one vertex and one index slice,
/// so a mesh's local indices reach its vertices only through the
/// draw's `first_index` / `vertex_offset`.
///
/// Fails on an offset not advanced, advanced by the index count (the red mesh
/// has 4 vertices and 6 indices), or advanced over a mesh that was not packed
/// (the clipped-out and the empty one): the right half then draws other
/// vertices -- red, blue, or nothing.
#[test]
fn meshes_in_one_call_draw_their_own_vertices() {
    let Some(device) = device_or_skip("the packed meshes") else {
        return;
    };

    let extent = [32, 32];
    let target = OffscreenTarget::new(&device, extent).expect("build the offscreen target");
    let mut pass = UiPass::new(&device, target.subpass()).expect("build the UI pass");
    let mut builder = target.begin_command_buffer().expect("begin");
    pass.upload_texture(
        &mut builder,
        &UiTextureUpload {
            id: UiTextureId(0),
            offset: [0, 0],
            size: [1, 1],
            whole: true,
            nearest: false,
            pixels: &[255, 255, 255, 255],
        },
    )
    .expect("upload");

    let [red, green, blue] = [[255u8, 0, 0, 255], [0, 255, 0, 255], [0, 0, 255, 255]];
    let quad = |x0: f32, x1: f32, color: [u8; 4]| {
        [[x0, 0.0], [x1, 0.0], [x1, 32.0], [x0, 32.0]].map(|position| UiVertex {
            position,
            tex_coord: [0.5, 0.5],
            color,
        })
    };
    let whole_blue = quad(0.0, 32.0, blue);
    let left_red = quad(0.0, 16.0, red);
    // Two unused blue vertices lead, so this mesh's indices start at 2.
    let [g0, g1, g2, g3] = quad(16.0, 32.0, green);
    let right_green = [whole_blue[0], whole_blue[2], g0, g1, g2, g3];
    let quad_indices = [0u32, 1, 2, 2, 3, 0];
    let shifted_indices = [2u32, 3, 4, 4, 5, 2];
    let mesh = |vertices, indices, clip_rect| UiMesh {
        texture: UiTextureId(0),
        clip_rect,
        vertices,
        indices,
        blend: UiBlend::Premultiplied,
    };
    let nothing = UiRect {
        min: [0.0, 0.0],
        max: [0.0, 0.0],
    };

    target
        .begin(&mut builder, [0.0, 0.0, 0.0, 1.0])
        .expect("begin the render pass");
    pass.record(
        &mut builder,
        extent,
        &[
            mesh(&whole_blue, &quad_indices, nothing),
            mesh(&left_red, &quad_indices, UiRect::covering(extent)),
            mesh(&whole_blue, &[], UiRect::covering(extent)),
            mesh(&right_green, &shifted_indices, UiRect::covering(extent)),
        ],
    )
    .expect("record");
    let pixels = target.finish(builder).expect("submit and read back");

    assert_eq!(
        texel(&pixels, extent, 4, 16),
        red,
        "the left half is the red mesh"
    );
    assert_eq!(
        texel(&pixels, extent, 28, 16),
        green,
        "the right half is the green mesh"
    );
}

#[test]
fn an_out_of_range_index_is_refused_before_anything_is_recorded() {
    let Some(device) = device_or_skip("the out-of-range index case") else {
        return;
    };

    let target = OffscreenTarget::new(&device, [16, 16]).expect("build the offscreen target");
    let mut pass = UiPass::new(&device, target.subpass()).expect("build the UI pass");

    let mut builder = target.begin_command_buffer().expect("begin");
    let white = [255u8, 255, 255, 255];
    pass.upload_texture(
        &mut builder,
        &UiTextureUpload {
            id: UiTextureId(0),
            offset: [0, 0],
            size: [1, 1],
            whole: true,
            nearest: false,
            pixels: &white,
        },
    )
    .expect("upload");

    target
        .begin(&mut builder, [0.0, 0.0, 0.0, 1.0])
        .expect("begin the render pass");

    let vertices = [UiVertex {
        position: [0.0, 0.0],
        tex_coord: [0.0, 0.0],
        color: white,
    }];
    let err = pass
        .record(
            &mut builder,
            [16, 16],
            &[UiMesh {
                texture: UiTextureId(0),
                clip_rect: UiRect::covering([16, 16]),
                vertices: &vertices,
                indices: &[0, 1, 2],
                blend: UiBlend::Premultiplied,
            }],
        )
        .expect_err("indices 1 and 2 do not address a vertex");
    assert!(
        matches!(err, RenderError::MeshIndexOutOfRange { .. }),
        "{err}"
    );
}

#[test]
fn drawing_with_an_unknown_texture_is_refused() {
    let Some(device) = device_or_skip("the unknown-texture case") else {
        return;
    };

    let target = OffscreenTarget::new(&device, [16, 16]).expect("build the offscreen target");
    let pass = UiPass::new(&device, target.subpass()).expect("build the UI pass");

    let mut builder = target.begin_command_buffer().expect("begin");
    target
        .begin(&mut builder, [0.0, 0.0, 0.0, 1.0])
        .expect("begin the render pass");

    let err = pass
        .record(
            &mut builder,
            [16, 16],
            &[UiMesh {
                texture: UiTextureId(99),
                clip_rect: UiRect::covering([16, 16]),
                vertices: &[],
                indices: &[],
                blend: UiBlend::Premultiplied,
            }],
        )
        .expect_err("texture 99 was never uploaded");
    assert!(matches!(err, RenderError::UnknownUiTexture(99)), "{err}");
}

#[test]
fn patching_a_texture_that_does_not_exist_is_refused() {
    let Some(device) = device_or_skip("the texture-patch case") else {
        return;
    };

    let target = OffscreenTarget::new(&device, [16, 16]).expect("build the offscreen target");
    let mut pass = UiPass::new(&device, target.subpass()).expect("build the UI pass");
    let mut builder = target.begin_command_buffer().expect("begin");

    let err = pass
        .upload_texture(
            &mut builder,
            &UiTextureUpload {
                id: UiTextureId(3),
                offset: [4, 4],
                size: [1, 1],
                whole: false,
                nearest: false,
                pixels: &[1, 2, 3, 4],
            },
        )
        .expect_err("a patch needs a texture to patch");
    assert!(matches!(err, RenderError::UnknownUiTexture(3)), "{err}");
}

#[test]
fn offscreen_ui_renders_and_the_result_encodes_as_a_bmp() {
    // The path `eden-cli` actually uses: no vulkano type appears anywhere in
    // this test, which is the property that makes the composition root able to
    // drive the renderer while still obeying the vulkano confinement.
    let Some(device) = device_or_skip("the offscreen composition") else {
        return;
    };

    let extent = [24, 24];
    let mut ui = OffscreenUi::new(&device, extent).expect("build the offscreen UI");
    assert_eq!(ui.extent(), extent);

    let white = [255u8, 255, 255, 255];
    let blue = [0u8, 0, 255, 255];
    let corner = |x: f32, y: f32| UiVertex {
        position: [x, y],
        tex_coord: [0.5, 0.5],
        color: blue,
    };

    let pixels = ui
        .render(
            [0.0, 0.0, 0.0, 1.0],
            &[UiTextureUpload {
                id: UiTextureId(0),
                offset: [0, 0],
                size: [1, 1],
                whole: true,
                nearest: false,
                pixels: &white,
            }],
            &[UiMesh {
                texture: UiTextureId(0),
                clip_rect: UiRect::covering(extent),
                vertices: &[
                    corner(0.0, 0.0),
                    corner(12.0, 0.0),
                    corner(12.0, 24.0),
                    corner(0.0, 24.0),
                ],
                indices: &[0, 1, 2, 2, 3, 0],
                blend: UiBlend::Premultiplied,
            }],
        )
        .expect("render");

    assert_eq!(ui.texture_count(), 1);
    assert_eq!(texel(&pixels, extent, 4, 12), blue, "inside the mesh");
    assert_eq!(
        texel(&pixels, extent, 20, 12),
        [0, 0, 0, 255],
        "outside the mesh"
    );

    // The file the harness hands to a human. 14-byte BITMAPFILEHEADER plus a
    // 108-byte BITMAPV4HEADER plus 32 bits a pixel.
    let bmp = rgba8_to_bmp(&pixels, extent).expect("encode");
    assert_eq!(&bmp[..2], b"BM");
    assert_eq!(bmp.len(), 14 + 108 + 24 * 24 * 4);

    ui.free_texture(UiTextureId(0));
    assert_eq!(ui.texture_count(), 0);
}

/// **A whole-texture delta that grows the texture replaces it.**
///
/// egui grows its font atlas by re-sending it whole, at the new size, under
/// the same id (`ImageDelta::pos == None`). Treated as a patch at `[0, 0]`
/// into the old image, the copy overruns it (VUID-06224) and every later
/// frame fails: the map viewer's garbled-text failure.
#[test]
fn a_whole_delta_that_grows_a_texture_replaces_it() {
    let Some(device) = device_or_skip("the texture regrow") else {
        return;
    };
    let extent = [8, 8];
    let mut ui = OffscreenUi::new(&device, extent).expect("build the offscreen UI");
    let red = [255u8, 0, 0, 255];
    ui.render(
        [0.0, 0.0, 0.0, 1.0],
        &[UiTextureUpload {
            id: UiTextureId(0),
            offset: [0, 0],
            size: [1, 1],
            whole: true,
            nearest: false,
            pixels: &[255, 255, 255, 255],
        }],
        &[],
    )
    .expect("the first, 1x1 atlas");
    let grown = red.repeat(4);
    let corner = |x: f32, y: f32| UiVertex {
        position: [x, y],
        tex_coord: [0.75, 0.75],
        color: [255, 255, 255, 255],
    };
    let pixels = ui
        .render(
            [0.0, 0.0, 0.0, 1.0],
            &[UiTextureUpload {
                id: UiTextureId(0),
                offset: [0, 0],
                size: [2, 2],
                whole: true,
                nearest: false,
                pixels: &grown,
            }],
            &[UiMesh {
                texture: UiTextureId(0),
                clip_rect: UiRect::covering(extent),
                vertices: &[
                    corner(0.0, 0.0),
                    corner(8.0, 0.0),
                    corner(8.0, 8.0),
                    corner(0.0, 8.0),
                ],
                indices: &[0, 1, 2, 2, 3, 0],
                blend: UiBlend::Premultiplied,
            }],
        )
        .expect("a grown atlas is a replacement, not an overrunning patch");
    assert_eq!(
        texel(&pixels, extent, 4, 4),
        red,
        "sampled from the grown atlas"
    );
    assert_eq!(ui.texture_count(), 1);
}

/// The death tint's last pass (`OffscreenTarget::set_tint`)
/// mixes the frame toward its luminance as the client's
/// desaturating post combine does: saturation 0 is
/// the luminance (red → 0.2125 · 255), 0.4 is 40 % of the way back, `None`
/// leaves the frame; the colour tint blends multiply and screen by lum².
/// **Fails if** the stage is skipped (red stays red), the mix runs the wrong
/// way, or the tint's weight is not lum².
#[test]
fn the_death_tint_mixes_the_frame_toward_its_luminance() {
    let Some(device) = device_or_skip("the death tint's pass") else {
        return;
    };
    let mut target = OffscreenTarget::new(&device, [8, 8]).expect("build the offscreen target");
    let shot = |target: &OffscreenTarget| {
        let mut builder = target.begin_command_buffer().expect("begin");
        target
            .begin(&mut builder, [1.0, 0.0, 0.0, 1.0])
            .expect("begin the render pass");
        texel(&target.finish(builder).expect("finish"), [8, 8], 3, 3)
    };
    assert_eq!(shot(&target), [255, 0, 0, 255], "no tint");
    target.set_tint(Some(crate::post::PostTint {
        saturation: 0.0,
        colour: [0.0; 4],
    }));
    let grey = shot(&target);
    // 0.2125 · 255 = 54.2 (UNORM rounding: 54).
    assert!(grey[..3].iter().all(|&c| c.abs_diff(54) <= 1), "{grey:?}");
    target.set_tint(Some(crate::post::PostTint {
        saturation: 0.4,
        colour: [0.0; 4],
    }));
    // mix(54.2, (255, 0, 0), 0.4) = (134.5, 32.5, 32.5).
    let dead = shot(&target);
    assert!(
        dead[0].abs_diff(134) <= 1 && dead[1].abs_diff(33) <= 1,
        "{dead:?}"
    );
    target.set_tint(None);
    assert_eq!(shot(&target), [255, 0, 0, 255], "off again");
    // The tint post combine on mid grey, red tint, A 1: lum 0.5,
    // w 0.25, mix(multiply (0.5, 0, 0), screen (1, 0.5, 0.5), 0.25) =
    // (0.625, 0.125, 0.125) → (159, 32, 32).
    let shot_grey = |target: &OffscreenTarget| {
        let mut builder = target.begin_command_buffer().expect("begin");
        target
            .begin(&mut builder, [0.5, 0.5, 0.5, 1.0])
            .expect("begin the render pass");
        texel(&target.finish(builder).expect("finish"), [8, 8], 3, 3)
    };
    target.set_tint(Some(crate::post::PostTint {
        saturation: 1.0,
        colour: [1.0, 0.0, 0.0, 1.0],
    }));
    let tinted = shot_grey(&target);
    assert!(
        tinted[0].abs_diff(159) <= 2 && tinted[1].abs_diff(32) <= 2 && tinted[2].abs_diff(32) <= 2,
        "{tinted:?}"
    );
}
