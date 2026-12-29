#![allow(clippy::integer_division, reason = "test arithmetic on small fixtures")]
use std::sync::Arc;

use vulkano::{
    buffer::{Buffer, BufferCreateInfo, BufferUsage},
    command_buffer::{
        AutoCommandBufferBuilder, BufferImageCopy, ClearColorImageInfo, CopyImageToBufferInfo,
        PrimaryAutoCommandBuffer,
    },
    format::{ClearColorValue, Format},
    image::{Image, ImageAspects, ImageSubresourceLayers, ImageSubresourceRange},
    memory::allocator::{AllocationCreateInfo, MemoryTypeFilter},
};

use super::{EnvProbe, ProbeScene, Shape};
use crate::{
    DepthAttachment, OffscreenTarget, PartAppearance, PartGeometry, Scene, ScenePose, Subject,
    Transform,
    device::RenderDevice,
    env_probe::{CubeFace, DRAWN_FACES, PROBE_HEAD_HEIGHT},
    error::RenderError,
    gpu_tests::device_or_skip,
    light::{PART_COLOURS, rig_uniform},
    scene::tests::{framing, textured_quad},
};

/// The test's readback of the probe's cubes.
impl EnvProbe {
    /// Copies level `mip` of `image`'s six faces (the capture's or the
    /// shown cube's) into a host buffer, read by [`EnvProbe::take_faces`]
    /// once the frame has finished.
    fn record_readback(
        &mut self,
        device: &RenderDevice,
        builder: &mut AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>,
        image: &Arc<Image>,
        mip: u32,
    ) -> Result<(), RenderError> {
        let [size, _, _] = image.extent();
        let edge = (size >> mip).max(1);
        let faces = u32::try_from(super::FACE_COUNT).unwrap_or(6);
        let bytes = u64::from(edge)
            .saturating_mul(u64::from(edge))
            .saturating_mul(4)
            .saturating_mul(u64::from(faces));
        let buffer = Buffer::new_slice::<u8>(
            device.memory_allocator(),
            BufferCreateInfo {
                usage: BufferUsage::TRANSFER_DST,
                ..Default::default()
            },
            AllocationCreateInfo {
                memory_type_filter: MemoryTypeFilter::PREFER_HOST
                    | MemoryTypeFilter::HOST_RANDOM_ACCESS,
                ..Default::default()
            },
            bytes,
        )
        .map_err(RenderError::vulkan("allocate the env probe readback"))?;
        builder
            .copy_image_to_buffer(CopyImageToBufferInfo {
                regions: [BufferImageCopy {
                    image_subresource: ImageSubresourceLayers {
                        aspects: ImageAspects::COLOR,
                        mip_level: mip,
                        array_layers: 0..faces,
                    },
                    image_extent: [edge, edge, 1],
                    ..Default::default()
                }]
                .into(),
                ..CopyImageToBufferInfo::image_buffer(Arc::clone(image), buffer.clone())
            })
            .map_err(RenderError::vulkan("record the env probe readback"))?;
        self.readback = Some((buffer, edge, image.format()));
        Ok(())
    }

    /// The six faces of the read-back level as RGBA8, layer after layer, top
    /// row first, and their side, once the frame that recorded
    /// [`EnvProbe::record_readback`] has finished; `None` when none is pending.
    fn take_faces(&mut self) -> Result<Option<(Vec<u8>, u32)>, RenderError> {
        let Some((buffer, side, format)) = self.readback.take() else {
            return Ok(None);
        };
        let mut texels = buffer
            .read()
            .map_err(RenderError::vulkan("map the env probe readback"))?
            .to_vec();
        if format == Format::B8G8R8A8_UNORM {
            for texel in texels.as_chunks_mut::<4>().0 {
                texel.swap(0, 2);
            }
        }
        Ok(Some((texels, side)))
    }
}

/// A prop draws into the face that looks at it, only there, the right way up,
/// and the alpha is its coverage through the mips.
///
/// Fixture: one red quad (the scene tests' `textured_quad`, x -100..-10,
/// z -100..0 in the plane y = 0) 200 units along +Y from the probe's eye
/// at the origin, all six faces in one command buffer, no terrain and no
/// sky. In +Y (right +X, up -Z) the quad is left of centre and above it.
/// - Each face records through its own spare, so a spare shared between
///   faces puts the quad in other faces or none; a face drawn into the
///   wrong layer, mirrored or turned moves it out of the top-left quarter.
/// - Every texel the quad does not cover has alpha 0 (no sky, cleared
///   transparent; +Z, never drawn, cleared too), the quad's are opaque;
///   at level 4 (8 x 8) +Y keeps some coverage and the other faces none,
///   so the blits carry alpha.
#[test]
#[allow(clippy::too_many_lines, reason = "one scenario, in order")]
fn a_prop_draws_into_the_face_that_looks_at_it() {
    let Some(device) = device_or_skip("draw a prop into the env probe") else {
        return;
    };
    let target = OffscreenTarget::with_depth(&device, [16, 16]).expect("a depth target");
    let depth = target.depth_format().expect("a depth format");
    let mut props = Scene::new(
        &device,
        target.subpass(),
        DepthAttachment::new(&device).expect("a depth format"),
        framing(),
        rig_uniform(),
    )
    .expect("a scene");
    let red = props
        .upload_atlas(1, 1, &[255, 0, 0, 255])
        .expect("the red atlas uploads");
    let (desc, vertices, indices) = textured_quad(-100.0, -10.0);
    props
        .load(
            Subject::Props,
            PartGeometry {
                desc,
                vertices: &vertices,
                indices: &indices,
                min: [-100.0, 0.0, -100.0],
                max: [-10.0, 0.0, 0.0],
            },
            Transform::IDENTITY,
            PartAppearance {
                base_colour: PART_COLOURS[0],
                atlas: Some(red),
                blend: None,
                alpha_test: None,
            },
        )
        .expect("the quad uploads");
    // The eye at the origin's x and z, 200 back along -Y.
    let eye = [0.0, -200.0, 0.0];
    let pose = ScenePose {
        eye: [0.0, -3000.0, -5000.0],
        target: [eye[0], eye[1], eye[2] + PROBE_HEAD_HEIGHT],
    };
    let mut scene = ProbeScene::new(None, Some(pose), Some(&mut props));
    let shape = Shape {
        colour: OffscreenTarget::colour_format(),
        depth,
        samples: vulkano::image::SampleCount::Sample1,
        size: 128,
    };
    let mut probe = EnvProbe::new(&device, shape).expect("the probe builds");
    let mut builder = target.begin_command_buffer().expect("a command buffer");
    let (drawn, prop_draws) = probe
        .record(&mut builder, &mut scene, pose)
        .expect("record the faces");
    assert_eq!(drawn, DRAWN_FACES, "five faces: +Z is skipped");
    // The view the wet surfaces sample is the shown cube, at the capture's
    // level-1 size (the mip skip), never the capture the faces render into.
    let view = probe.view().expect("a complete probe with mips has a view");
    assert_eq!(view.image().extent(), [64, 64, 1]);
    assert!(!std::sync::Arc::ptr_eq(view.image(), &probe.image));
    assert_eq!(view.view_type(), vulkano::image::view::ImageViewType::Cube);
    let capture = std::sync::Arc::clone(&probe.image);
    assert_eq!(
        prop_draws[CubeFace::PosY.layer() as usize],
        1,
        "{prop_draws:?}"
    );
    probe
        .record_readback(&device, &mut builder, &capture, 0)
        .expect("record the readback");
    target
        .begin(&mut builder, [0.0; 4])
        .expect("begin the pass");
    target.finish(builder).expect("submit and wait");
    let (texels, side) = probe.take_faces().expect("map").expect("a readback");
    assert_eq!(side, 128);

    let n = 128_usize;
    let face_bytes = n * n * 4;
    let is_red =
        |t: &[u8]| t[0] > 60 && t[0] > t[1].saturating_add(32) && t[0] > t[2].saturating_add(32);
    for (face, texels) in CubeFace::ALL
        .into_iter()
        .zip(texels.chunks_exact(face_bytes))
    {
        let mut reds = 0;
        for (i, t) in texels.as_chunks::<4>().0.iter().enumerate() {
            let (x, y) = (i % n, i / n);
            if is_red(t) {
                reds += 1;
                assert_eq!(
                    face,
                    CubeFace::PosY,
                    "{face:?} shows the quad at ({x}, {y})"
                );
                assert!(
                    x < n / 2 && y < n / 2,
                    "+Y: the quad at ({x}, {y}), not top-left"
                );
                assert_eq!(t[3], 255, "+Y: the quad is opaque at ({x}, {y})");
            } else {
                assert_eq!(t[3], 0, "{face:?}: uncovered alpha at ({x}, {y})");
            }
        }
        if face == CubeFace::PosY {
            // About 29 x 32 texels: 90 x 100 units at 200 in a 90° face.
            assert!(reds > 500, "+Y shows the quad: {reds}");
        }
    }

    // Level 4: the coverage survives the blits.
    let mut builder = target.begin_command_buffer().expect("a command buffer");
    probe
        .record_readback(&device, &mut builder, &capture, 4)
        .expect("record the level-4 readback");
    target
        .begin(&mut builder, [0.0; 4])
        .expect("begin the pass");
    target.finish(builder).expect("submit and wait");
    let (level, side) = probe.take_faces().expect("map").expect("a readback");
    assert_eq!(side, 8);
    for (face, texels) in CubeFace::ALL
        .into_iter()
        .zip(level.as_chunks::<{ 8 * 8 * 4 }>().0.iter())
    {
        let covered = texels
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|t| t[3] > 0)
            .count();
        if face == CubeFace::PosY {
            assert!(covered > 0, "+Y keeps coverage at level 4");
        } else {
            assert_eq!(covered, 0, "{face:?} has no coverage at level 4");
        }
    }
}

/// A refreshed face fades into the shown cube (what the
/// consumers sample) over `PROBE_FADE_SECONDS`, linearly, and ends
/// exactly on the capture; a full capture snaps; a face not refreshed is
/// untouched although its capture changed; the shown mips follow.
///
/// Fixture: no scene. The capture's level 0 is cleared to a colour
/// directly and its mips rebuilt (what a face draw leaves), so only the
/// fade pass, its weights and its ordering after the blits are under
/// test. Colour A
/// snapped into all six faces; then every layer of the capture changed to
/// B, which differs from A in every channel and both ways, and only +Y
/// refreshed: thirty frames of 1/60 s, the capture's mips rebuilt in the
/// fade's command buffer on every second one, as while moving.
#[test]
#[allow(clippy::too_many_lines, reason = "one scenario, in order")]
fn a_refreshed_face_fades_into_the_shown_cube() {
    let Some(device) = device_or_skip("fade the env probe") else {
        return;
    };
    let target = OffscreenTarget::with_depth(&device, [16, 16]).expect("a depth target");
    let shape = Shape {
        colour: OffscreenTarget::colour_format(),
        depth: target.depth_format().expect("a depth format"),
        samples: vulkano::image::SampleCount::Sample1,
        size: 128,
    };
    let mut probe = EnvProbe::new(&device, shape).expect("the probe builds");
    let shown = Arc::clone(&probe.shown.as_ref().expect("a shown cube").image);
    let capture = Arc::clone(&probe.image);
    // One frame: the fade by `dt`, then shown level `mip` read back.
    // Returns the six faces. With `refresh` the capture is redrawn first,
    // in the same command buffer, as on a frame that draws a face: level
    // 0 cleared to `colour`, the levels below to a decoy, then the mips
    // rebuilt, so a fade that read level 1 before the blits finished
    // would see the decoy. Without, the capture is as last left.
    let frame = |probe: &mut EnvProbe, colour: [f32; 4], dt: f32, mip: u32, refresh: bool| {
        let mut builder = target.begin_command_buffer().expect("a command buffer");
        if refresh {
            for (levels, value) in [
                (0..1, colour),
                (1..capture.mip_levels(), [0.0, 1.0, 1.0, 0.0]),
            ] {
                builder
                    .clear_color_image(ClearColorImageInfo {
                        clear_value: ClearColorValue::Float(value),
                        regions: [ImageSubresourceRange {
                            aspects: ImageAspects::COLOR,
                            mip_levels: levels,
                            array_layers: 0..6,
                        }]
                        .into(),
                        ..ClearColorImageInfo::image(Arc::clone(&capture))
                    })
                    .expect("clear the capture");
            }
            crate::texture::record_mip_chain(&mut builder, &capture).expect("the capture's mips");
        }
        probe
            .record_fade(&mut builder, dt)
            .expect("record the fade");
        probe
            .record_readback(&device, &mut builder, &shown, mip)
            .expect("record the readback");
        target
            .begin(&mut builder, [0.0; 4])
            .expect("begin the pass");
        target.finish(builder).expect("submit and wait");
        probe.take_faces().expect("map").expect("a readback").0
    };
    // Every texel of each face, as one texel (the faces are uniform).
    let faces = |texels: &[u8], side: usize| -> Vec<[u8; 4]> {
        texels
            .chunks_exact(side * side * 4)
            .map(|face| {
                let first: [u8; 4] = face[..4].try_into().expect("a texel");
                assert!(
                    face.as_chunks::<4>().0.iter().all(|t| *t == first),
                    "a uniform face"
                );
                first
            })
            .collect()
    };
    let (a, b) = ([0.2, 0.4, 0.6, 1.0], [1.0, 0.0, 0.2, 0.5]);
    let (a8, b8) = ([51_u8, 102, 153, 255], [255_u8, 0, 51, 128]);

    for face in CubeFace::ALL {
        probe.fade.captured(face, true);
    }
    let snapped = faces(&frame(&mut probe, a, 0.016, 0, true), 64);
    assert_eq!(snapped, vec![a8; 6], "a full capture snaps");

    // 30 frames at 1/60 s, the capture's mips rebuilt on every second
    // one (a moving probe's cadence): each channel moves toward B every
    // frame, never back, along the line from A within 4 of 255.
    probe.fade.captured(CubeFace::PosY, false);
    let y = CubeFace::PosY.layer() as usize;
    let mut last = a8;
    for k in 1..=30_u8 {
        let level = faces(&frame(&mut probe, b, 1.0 / 60.0, 0, k % 2 == 1), 64);
        let t = (f32::from(k) / 30.0).min(1.0);
        for (c, (&got, (&from, &to))) in level[y].iter().zip(a8.iter().zip(&b8)).enumerate() {
            let want = f32::from(from) + (f32::from(to) - f32::from(from)) * t;
            // Each step rounds to 8 bits and the next step's weight
            // corrects it, so the path drifts a few steps off the line
            // mid-fade and lands exactly (measured: 3.03 at frame 13).
            assert!(
                (f32::from(got) - want).abs() <= 4.0,
                "frame {k}, channel {c}: {got}, not ~{want}"
            );
            let (before, toward) = (i16::from(last[c]), i16::from(to) - i16::from(last[c]));
            assert!(
                (i16::from(got) - before) * toward.signum() >= 0,
                "frame {k}, channel {c}: {before} -> {got}, away from {to}"
            );
        }
        last = level[y];
        for (i, texel) in level.iter().enumerate() {
            if i != y {
                assert_eq!(*texel, a8, "frame {k}: layer {i} untouched");
            }
        }
    }
    let level = faces(&frame(&mut probe, b, 1.0 / 60.0, 0, false), 64);
    assert_eq!(level[y], b8, "the fade ends exactly on the capture");
    // Settled: nothing recorded, and the mips are the capture's colour.
    let mut builder = target.begin_command_buffer().expect("a command buffer");
    assert!(
        !probe
            .record_fade(&mut builder, 0.1)
            .expect("a settled fade")
    );
    drop(builder);
    let mip3 = faces(&frame(&mut probe, b, 0.1, 3, false), 8);
    assert_eq!(mip3[y], b8, "the shown mips follow");
}
