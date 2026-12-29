use super::{
    COLOUR_OFFSET, DebugLine, DebugLinePass, DepthMode, LINE_VERTEX_STRIDE, POSITION_OFFSET,
    VERTICES_PER_LINE, vertex_bytes,
};

// ------------------------------------------------------------------
// CPU tests — these run in CI with no device
//
// Everything here pins something a PICTURE CANNOT SEE. A straight segment
// rasterises identically with its endpoints swapped, so no rendered frame
// can catch that transposition; these can, and say so.
// ------------------------------------------------------------------

/// **Each line is two vertices, `from` then `to`, every component and channel
/// at its own offset, and the stride is the two attributes and nothing else.**
///
/// Fails on: `vertex_bytes` emitting `[to, from]`, which the GPU tests below
/// **cannot** catch (a line from A to B occupies exactly the pixels of a line
/// from B to A, and it matters the moment anything reads a line's direction);
/// an axis permutation; a channel order such as BGRA, which looks entirely
/// plausible; and padding introduced into the vertex without the pipeline's
/// `stride` following it, where the first vertex reads correctly and every
/// later one is offset. The stride is asserted as a **sum**, not as the literal
/// 28, so restating the number cannot agree with a wrong constant.
#[test]
fn a_line_becomes_two_vertices_with_every_value_at_its_own_offset() {
    assert_eq!(
        LINE_VERTEX_STRIDE,
        COLOUR_OFFSET.checked_add(16).expect("no overflow"),
        "the stride must be the colour offset plus a vec4"
    );
    assert_eq!(
        COLOUR_OFFSET,
        POSITION_OFFSET.checked_add(12).expect("no overflow"),
        "the colour must begin immediately after a vec3 position"
    );

    // Every value distinct: a grey or `[1, 1, 1]` passes any permutation.
    let lines = [
        DebugLine {
            from: [1.0, 2.0, 3.0],
            to: [4.0, 5.0, 6.0],
            colour: [0.25, 0.5, 0.75, 1.0],
        },
        DebugLine {
            from: [10.0, 20.0, 30.0],
            to: [-1.0, -2.0, -3.0],
            colour: [0.1, 0.2, 0.3, 0.4],
        },
    ];
    let bytes = vertex_bytes(&lines);
    let vertex_len = usize::try_from(LINE_VERTEX_STRIDE).expect("a stride fits usize");
    assert_eq!(
        Some(bytes.len()),
        lines
            .len()
            .checked_mul(VERTICES_PER_LINE)
            .and_then(|vertices| vertices.checked_mul(vertex_len))
    );
    // COMPARED AS BITS: the round trip is bit-exact, and `to_bits` also
    // separates `0.0` from `-0.0`.
    let words = |vertex: &[u8], offset: u32, count: usize| -> Vec<u32> {
        let start = usize::try_from(offset).expect("a shader offset fits usize");
        let (floats, _) = vertex[start..].as_chunks::<4>();
        floats
            .iter()
            .take(count)
            .map(|w| u32::from_le_bytes(*w))
            .collect()
    };
    let want = lines
        .iter()
        .flat_map(|line| [(line.from, line.colour), (line.to, line.colour)]);
    for (i, (vertex, (position, colour))) in bytes.chunks(vertex_len).zip(want).enumerate() {
        assert_eq!(
            words(vertex, POSITION_OFFSET, 3),
            position.map(f32::to_bits),
            "vertex {i}: position"
        );
        assert_eq!(
            words(vertex, COLOUR_OFFSET, 4),
            colour.map(f32::to_bits),
            "vertex {i}: colour"
        );
    }
}

// ------------------------------------------------------------------
// GPU tests
//
// `EDEN_REQUIRE_VULKAN=1 cargo test -p eden-render` is the only thing that
// reaches a pipeline at all: topology, depth state and the vertex input are
// driver-validated and no CPU test in this crate can see them.
// ------------------------------------------------------------------

use crate::{
    camera::camera,
    device::RenderDevice,
    error::RenderError,
    gpu_tests::{device_or_skip, texel, write_bmp},
    mesh::{GpuMesh, MeshDraw, MeshPass, Transform},
    offscreen::OffscreenTarget,
    terrain::pass::CameraRelative,
};
use eden_assets::model::MeshDesc;

/// A square target: the centroid assertions below are in pixels and a
/// square keeps the aspect out of them.
const EXTENT: [u32; 2] = [128, 128];

/// Black, opaque. Nothing else in these frames is black, so "differs from
/// the clear" is an exact test for "something was drawn here".
const CLEAR: [f32; 4] = [0.0, 0.0, 0.0, 1.0];

/// The clear colour as it lands in an `R8G8B8A8_UNORM` readback.
const CLEAR_TEXEL: [u8; 4] = [0, 0, 0, 255];

/// **Deliberately far from the world origin.** Every GPU fixture here is
/// built around this point, so a shader that dropped `- camera_pos` (or
/// read the endpoints as view space) projects from the world origin
/// instead, 24,000-odd units away and behind the eye, and draws **nothing**.
/// A fixture at the origin cannot tell world space from view space at all.
const ORIGIN: [f32; 3] = [20_000.0, -13_000.0, 5_000.0];

/// How far the eye sits from [`ORIGIN`], along world `−Y`.
const EYE_DISTANCE: f32 = 100.0;

/// A line long enough to cross most of the frame at this fov and distance.
const AXIS_LENGTH: f32 = 30.0;

/// `ORIGIN + offset`.
fn from_origin(offset: [f32; 3]) -> [f32; 3] {
    [
        ORIGIN[0] + offset[0],
        ORIGIN[1] + offset[1],
        ORIGIN[2] + offset[2],
    ]
}

/// The test camera, and **the whole basis it pins**.
///
/// Eye at `ORIGIN + (0, −100, 0)`, aimed at `ORIGIN`, world up `−Z`.
/// Through `eden_math::look_at` — `right = up × forward`,
/// `up_view = forward × right` — and `camera::perspective`'s single `Y`
/// negation for Vulkan's NDC, that gives:
///
/// | world | screen |
/// |---|---|
/// | `+X` | right |
/// | `−Z` | up |
/// | `+Y` | into the frame |
///
/// Returned as the camera-relative pair the pass actually takes: a
/// rotation-only matrix (the eye at the origin, aimed along the same
/// direction) plus the eye that was removed from it.
fn test_camera() -> (CameraRelative, [f32; 3]) {
    let eye = from_origin([0.0, -EYE_DISTANCE, 0.0]);
    let toward = [0.0, EYE_DISTANCE, 0.0];
    let built = camera(
        [0.0; 3],
        toward,
        [0.0, 0.0, -1.0],
        std::f32::consts::FRAC_PI_4,
        1.0,
        1.0,
        1_000.0,
    )
    .expect("the test camera is a valid frustum");
    (
        CameraRelative::new(col_major(&built.to_col_major_array()), eye),
        eye,
    )
}

/// The same camera as one **folded** full world-to-clip matrix, for the
/// tests whose subject is depth rather than precision.
///
/// `MeshPass::record` takes a full [`crate::camera::Camera`], so the depth
/// tests below must hand both passes **one** matrix — anything else would
/// reproduce the two-frustums-one-buffer
/// defect inside the test written to rule it out.
fn folded_camera() -> (crate::camera::Camera, CameraRelative) {
    let eye = from_origin([0.0, -EYE_DISTANCE, 0.0]);
    let built = camera(
        eye,
        ORIGIN,
        [0.0, 0.0, -1.0],
        std::f32::consts::FRAC_PI_4,
        1.0,
        1.0,
        1_000.0,
    )
    .expect("the test camera is a valid frustum");
    (
        built,
        CameraRelative::folded(col_major(&built.to_col_major_array())),
    )
}

/// `[f32; 16]` column-major to `[[f32; 4]; 4]`, which is what the push
/// block wants.
fn col_major(flat: &[f32; 16]) -> [[f32; 4]; 4] {
    core::array::from_fn(|column| {
        core::array::from_fn(|row| {
            let at = column
                .checked_mul(4)
                .and_then(|base| base.checked_add(row))
                .expect("a matrix index fits usize");
            flat[at]
        })
    })
}

/// Renders `lines` into a fresh depth target and returns the RGBA8 texels.
fn render(
    device: &RenderDevice,
    camera: CameraRelative,
    mode: DepthMode,
    lines: &[DebugLine],
) -> Vec<u8> {
    let target = OffscreenTarget::with_depth(device, EXTENT).expect("a target with depth");
    let pass = DebugLinePass::new(device, target.subpass()).expect("the debug-line pass builds");
    let mut builder = target.begin_command_buffer().expect("a command buffer");
    target
        .begin(&mut builder, CLEAR)
        .expect("the render pass begins");
    pass.record(device, &mut builder, EXTENT, camera, mode, lines)
        .expect("the debug lines record");
    target.finish(builder).expect("the frame reads back")
}

/// Every texel that differs from the clear colour, as `(x, y)`.
fn drawn(pixels: &[u8]) -> Vec<(u32, u32)> {
    let mut found = Vec::new();
    for y in 0..EXTENT[1] {
        for x in 0..EXTENT[0] {
            if texel(pixels, EXTENT, x, y) != CLEAR_TEXEL {
                found.push((x, y));
            }
        }
    }
    found
}

/// The drawn texels' bounding box, `(min_x, min_y, max_x, max_y)`.
///
/// **A bounding box rather than a centroid, and the difference is
/// discriminating power.** These fixtures draw from the frame's centre
/// outward, so a centroid sits at the midpoint of the visible run — for the
/// `+X` line, pixel 87 of 128 — and any threshold far enough from centre to
/// mean something is one the correct picture also fails. The box's *far*
/// edge is the quantity the fixture actually controls: 110 for the same
/// line, 64 under a sign flip, 65 under an `x`/`z` transposition.
fn bbox(pixels: &[u8]) -> (u32, u32, u32, u32) {
    let found = drawn(pixels);
    assert!(
        !found.is_empty(),
        "nothing was drawn, so a bounding box would be a statement about an empty set"
    );
    found.into_iter().fold(
        (u32::MAX, u32::MAX, 0, 0),
        |(min_x, min_y, max_x, max_y), (x, y)| {
            (min_x.min(x), min_y.min(y), max_x.max(x), max_y.max(y))
        },
    )
}

/// The frame's centre pixel on each axis.
fn centre() -> (u32, u32) {
    (
        EXTENT[0].checked_div(2).expect("a non-zero extent"),
        EXTENT[1].checked_div(2).expect("a non-zero extent"),
    )
}

/// World `+X` goes right and world `−Z` goes up, measured in pixels.
///
/// Fails on: an axis permutation in the packer or the shader (an `x`/`z`
/// transposition turns the `+X` line from horizontal to vertical), a sign flip
/// on either axis (the line extends from centre the wrong way), a missing `Y`
/// negation in the projection reaching this pass, and on any failure to draw at
/// all — the fixture is 24,000 units from the world origin, so a view-space
/// reading of the endpoints leaves the frame empty and `bbox` panics naming
/// that.
///
/// **Two separate renders, one axis each**, rather than one triad: with
/// both lines in one frame a permutation that exchanges them produces the
/// same set of lit pixels and the check divides itself out.
///
/// The wrong readings land at **64** (a sign flip: the line goes the other
/// way and its far edge is the centre) and **65** (an `x`/`z`
/// transposition: it is vertical and spans two columns). The perpendicular
/// tolerance is 2 texels against a wrong reading's 46.
#[test]
fn a_world_axis_line_lands_on_the_screen_axis_it_should() {
    let Some(device) = device_or_skip("the debug-line axis test") else {
        return;
    };
    let (camera, _) = test_camera();
    let (cx, cy) = centre();
    let quarter = EXTENT[0].checked_div(4).expect("a non-zero extent");
    let far = cx.checked_add(quarter).expect("a screen bound fits u32");
    let high = cy.checked_sub(quarter).expect("a screen bound fits u32");
    let below_centre = cy.checked_add(2).expect("a screen bound fits u32");

    let along_x = render(
        &device,
        camera,
        DepthMode::Always,
        &[DebugLine {
            from: ORIGIN,
            to: from_origin([AXIS_LENGTH, 0.0, 0.0]),
            colour: [1.0, 0.0, 0.0, 1.0],
        }],
    );
    let picture = write_bmp(&along_x, EXTENT, "debug-lines-axis-x");
    let (min_x, min_y, max_x, max_y) = bbox(&along_x);
    println!("world +X: {picture:?}, x {min_x}..={max_x}, y {min_y}..={max_y}");
    assert!(
        max_x > far,
        "world +X must go RIGHT: the line reaches x {max_x}, not past {far}"
    );
    assert!(
        min_x.checked_add(2).is_some_and(|edge| edge >= cx),
        "world +X must start AT the centre and not extend left: min x {min_x} \
         against centre {cx}"
    );
    assert!(
        max_y.checked_sub(min_y).is_some_and(|span| span <= 2),
        "world +X must be horizontal: y spans {min_y}..={max_y}"
    );

    let along_z = render(
        &device,
        camera,
        DepthMode::Always,
        &[DebugLine {
            from: ORIGIN,
            to: from_origin([0.0, 0.0, -AXIS_LENGTH]),
            colour: [0.0, 0.0, 1.0, 1.0],
        }],
    );
    let picture = write_bmp(&along_z, EXTENT, "debug-lines-axis-z");
    let (min_x, min_y, max_x, max_y) = bbox(&along_z);
    println!("world -Z: {picture:?}, x {min_x}..={max_x}, y {min_y}..={max_y}");
    assert!(
        min_y < high,
        "world -Z is UP: the line reaches y {min_y}, not above {high}"
    );
    assert!(
        max_y <= below_centre,
        "world -Z must start AT the centre and not extend down: max y {max_y} \
         against centre {cy}"
    );
    assert!(
        max_x.checked_sub(min_x).is_some_and(|span| span <= 2),
        "world -Z must be vertical: x spans {min_x}..={max_x}"
    );
}

/// The camera-relative subtraction is load-bearing.
///
/// `CameraRelative::new(rotation_only, eye)` and
/// `CameraRelative::new(rotation_only, [0, 0, 0])` differ **only** in the
/// eye the shader subtracts. The second is what a `line.vert` missing its
/// `- push.camera_pos.xyz` computes, reproduced exactly rather than
/// approximated — the same one-code-path-two-inputs device
/// [`CameraRelative::folded`] already provides for the terrain pass.
///
/// Fails on: `line.vert` dropping the subtraction, or applying it after the
/// multiply. Either makes the two renders identical and the inequality below
/// fails.
#[test]
fn the_eye_is_subtracted_before_the_projection() {
    let Some(device) = device_or_skip("the debug-line camera-relative test") else {
        return;
    };
    let (matched, _) = test_camera();
    let mismatched = CameraRelative::new(matched.view_proj, [0.0; 3]);
    let line = [DebugLine {
        from: ORIGIN,
        to: from_origin([AXIS_LENGTH, 0.0, 0.0]),
        colour: [1.0, 0.0, 0.0, 1.0],
    }];

    let correct = render(&device, matched, DepthMode::Always, &line);
    let unmatched = render(&device, mismatched, DepthMode::Always, &line);

    assert!(
        !drawn(&correct).is_empty(),
        "the matched pair must draw the line, or the comparison below compares two \
         empty frames and passes for the wrong reason"
    );
    assert!(
        drawn(&unmatched).is_empty(),
        "with the eye NOT subtracted, geometry 24,000 units from the world origin \
         is behind the camera and must not appear; {} texels were drawn",
        drawn(&unmatched).len()
    );
}

/// The requested colour reaches the framebuffer unchanged.
///
/// Fails on: any channel permutation in the vertex format, the shader or the
/// readback, and on a gamma encode creeping into `line.frag`. The three
/// channels are **deliberately far apart and deliberately not grey or green**:
/// green is the fixed point of an `R↔B` swap, so a green line renders
/// identically under the defect and under its absence and would prove nothing.
#[test]
fn the_requested_colour_reaches_the_framebuffer_unchanged() {
    let Some(device) = device_or_skip("the debug-line colour test") else {
        return;
    };
    let (camera, _) = test_camera();
    // 255, 153, 51 — three well-separated values, one per channel.
    let colour = [1.0, 0.6, 0.2, 1.0];
    let pixels = render(
        &device,
        camera,
        DepthMode::Always,
        &[DebugLine {
            from: ORIGIN,
            to: from_origin([AXIS_LENGTH, 0.0, 0.0]),
            colour,
        }],
    );

    println!(
        "colour: {:?}",
        write_bmp(&pixels, EXTENT, "debug-lines-colour")
    );
    let found = drawn(&pixels);
    assert!(!found.is_empty(), "the coloured line must be drawn");
    let (x, y) = found[found.len().checked_div(2).unwrap_or(0)];
    let got = texel(&pixels, EXTENT, x, y);
    // Compared in floats, so nothing here needs a cast: `f32::from(u8)` is
    // a `From` impl. The tolerance is two of 255 for `UNORM` rounding,
    // against the at-least-100 a channel moves under any permutation.
    for (channel, expected) in colour.into_iter().enumerate() {
        let have = f32::from(got[channel]) / 255.0;
        assert!(
            (have - expected).abs() <= 2.0 / 255.0,
            "channel {channel} of texel ({x}, {y}) read back as {have}, expected \
             {expected}; whole texel {got:?}"
        );
    }
}

/// A position-only quad, as an occluder for the two depth tests.
///
/// Two triangles in the plane `y = ORIGIN.y + depth`, spanning far more
/// than the frame, so "in front of the line" is unambiguous.
fn occluder(pass: &MeshPass, depth: f32) -> crate::mesh::GpuMesh {
    let half = 400.0_f32;
    let y = ORIGIN[1] + depth;
    let corners: [[f32; 3]; 4] = [
        [ORIGIN[0] - half, y, ORIGIN[2] - half],
        [ORIGIN[0] + half, y, ORIGIN[2] - half],
        [ORIGIN[0] + half, y, ORIGIN[2] + half],
        [ORIGIN[0] - half, y, ORIGIN[2] + half],
    ];
    let mut vertices = Vec::new();
    for corner in corners {
        for component in corner {
            vertices.extend_from_slice(&component.to_le_bytes());
        }
    }
    let mut indices = Vec::new();
    for index in [0_u16, 1, 2, 0, 2, 3] {
        indices.extend_from_slice(&index.to_le_bytes());
    }
    let desc = MeshDesc::bare(4, std::num::NonZeroU16::new(12).expect("12 is not zero"), 6);
    pass.upload_mesh(desc, &vertices, &indices)
        .expect("the occluder uploads")
}

/// The draw of [`occluder`]'s quad: opaque green.
fn occluder_draw(mesh: &GpuMesh) -> MeshDraw<'_> {
    MeshDraw {
        cull: crate::FaceCull::None,
        mesh,
        transform: Transform::IDENTITY,
        base_colour: [0.0, 1.0, 0.0],
        atlas: None,
        blend: None,
        alpha_test: None,
        palette: None,
        stages: None,
        depth: crate::DepthRule::OPAQUE,
        band: crate::DrawBand::OPAQUE,
        pass: 0,
        alpha: crate::DrawAlpha::FULL,
        lights: crate::NO_LIGHTS,
    }
}

/// `Tested` is occluded by geometry in front of it; `Always` is not.
///
/// Fails on: both pipelines compiled with the same compare op (the two renders
/// become identical), a `DepthMode` that never reaches the pipeline selection,
/// and a depth attachment that is not being tested at all. **This is the only
/// check in the file that can see the modes are two things** — every CPU test
/// passes with one pipeline.
#[test]
fn tested_is_occluded_and_always_is_not() {
    let Some(device) = device_or_skip("the debug-line depth-mode test") else {
        return;
    };
    let (full, relative) = folded_camera();
    let line = [DebugLine {
        from: from_origin([-AXIS_LENGTH, 0.0, 0.0]),
        to: from_origin([AXIS_LENGTH, 0.0, 0.0]),
        colour: [1.0, 0.0, 0.0, 1.0],
    }];

    let with_mode = |mode: DepthMode| -> Vec<u8> {
        let target = OffscreenTarget::with_depth(&device, EXTENT).expect("a target with depth");
        let mut mesh_pass = MeshPass::new(&device, target.subpass()).expect("the mesh pass");
        let quad = occluder(&mesh_pass, -EYE_DISTANCE / 2.0);
        let lines = DebugLinePass::new(&device, target.subpass()).expect("the debug-line pass");
        let mut builder = target.begin_command_buffer().expect("a command buffer");
        target
            .begin(&mut builder, CLEAR)
            .expect("the render pass begins");
        mesh_pass
            .record(&mut builder, EXTENT, &full, &[occluder_draw(&quad)])
            .expect("the occluder records");
        lines
            .record(&device, &mut builder, EXTENT, relative, mode, &line)
            .expect("the debug lines record");
        target.finish(builder).expect("the frame reads back")
    };

    let tested = with_mode(DepthMode::Tested);
    let always = with_mode(DepthMode::Always);
    println!(
        "depth modes: {:?}",
        write_bmp(&tested, EXTENT, "debug-lines-depth-tested")
    );
    println!(
        "depth modes: {:?}",
        write_bmp(&always, EXTENT, "debug-lines-depth-always")
    );

    let red = |pixels: &[u8]| -> usize {
        drawn(pixels)
            .into_iter()
            .filter(|&(x, y)| {
                let t = texel(pixels, EXTENT, x, y);
                t[0] > 128 && t[1] < 128
            })
            .count()
    };

    assert_eq!(
        red(&tested),
        0,
        "a depth-TESTED line behind a full-frame occluder must be hidden"
    );
    assert!(
        red(&always) > 0,
        "a DepthMode::Always line must survive the same occluder; {} red texels",
        red(&always)
    );
}

/// A debug line does not write depth, so it cannot occlude anything drawn
/// after it.
///
/// Draws the line **near** and the occluder **far**, then compares against
/// the occluder alone. If either pipeline had `write_enable: true`, the
/// quad's fragments along the line's path would fail `LESS_OR_EQUAL` and
/// the line's colour would survive as a one-pixel scar across the quad.
///
/// Fails on: `write_enable: true` in either pipeline — the instrument
/// perturbing the frame it is measuring.
#[test]
fn a_line_does_not_write_depth() {
    let Some(device) = device_or_skip("the debug-line depth-write test") else {
        return;
    };
    let (full, relative) = folded_camera();
    let line = [DebugLine {
        from: from_origin([-AXIS_LENGTH, 0.0, 0.0]),
        to: from_origin([AXIS_LENGTH, 0.0, 0.0]),
        colour: [1.0, 0.0, 0.0, 1.0],
    }];

    // `lines_first`: line near, then quad far. `lines_last`: quad far, then
    // the same line, which must be visible — that is the positive control.
    let frame = |lines_first: bool, with_line: bool| -> Vec<u8> {
        let target = OffscreenTarget::with_depth(&device, EXTENT).expect("a target with depth");
        let mut mesh_pass = MeshPass::new(&device, target.subpass()).expect("the mesh pass");
        let quad = occluder(&mesh_pass, 0.0);
        let debug = DebugLinePass::new(&device, target.subpass()).expect("the debug-line pass");
        let mut builder = target.begin_command_buffer().expect("a command buffer");
        target
            .begin(&mut builder, CLEAR)
            .expect("the render pass begins");

        // The line sits at half the eye distance: NEARER than the quad.
        let near = [DebugLine {
            from: from_origin([-AXIS_LENGTH, -EYE_DISTANCE / 2.0, 0.0]),
            to: from_origin([AXIS_LENGTH, -EYE_DISTANCE / 2.0, 0.0]),
            ..line[0]
        }];
        let batch: &[DebugLine] = if with_line { &near } else { &[] };

        if lines_first {
            debug
                .record(
                    &device,
                    &mut builder,
                    EXTENT,
                    relative,
                    DepthMode::Tested,
                    batch,
                )
                .expect("the debug lines record");
        }
        mesh_pass
            .record(&mut builder, EXTENT, &full, &[occluder_draw(&quad)])
            .expect("the occluder records");
        if !lines_first {
            debug
                .record(
                    &device,
                    &mut builder,
                    EXTENT,
                    relative,
                    DepthMode::Tested,
                    batch,
                )
                .expect("the debug lines record");
        }
        target.finish(builder).expect("the frame reads back")
    };

    let line_then_quad = frame(true, true);
    let quad_alone = frame(true, false);
    assert_eq!(
        line_then_quad, quad_alone,
        "a line drawn BEFORE nearer-tested geometry must leave no trace, or it \
         wrote depth and is perturbing the frame it exists to measure"
    );

    // The control. Without this, the equality above is equally consistent
    // with the line never having been drawn at all.
    let quad_then_line = frame(false, true);
    assert_ne!(
        quad_then_line, quad_alone,
        "the same line drawn AFTER the quad must be visible; if it is not, the \
         assertion above is comparing two frames that never contained a line"
    );
}

/// A frame with the instrument off is byte-for-byte the frame from before
/// the instrument existed.
///
/// Fails on: any state `record` sets on the empty path — a viewport, a pipeline
/// bind, a zero-vertex draw, a cleared attachment — and on an empty batch being
/// packed into a one-vertex buffer and drawn.
///
/// **The positive control is the second half and it is not optional**: a
/// byte-equality assertion with nothing that must differ is green for a
/// comparison that can never fail.
#[test]
fn no_lines_is_byte_identical_to_never_recording_the_pass() {
    let Some(device) = device_or_skip("the debug-line disabled test") else {
        return;
    };
    let (camera, _) = test_camera();

    let without_the_pass = {
        let target = OffscreenTarget::with_depth(&device, EXTENT).expect("a target with depth");
        let mut builder = target.begin_command_buffer().expect("a command buffer");
        target
            .begin(&mut builder, CLEAR)
            .expect("the render pass begins");
        target.finish(builder).expect("the frame reads back")
    };
    let with_an_empty_batch = render(&device, camera, DepthMode::Always, &[]);
    assert_eq!(
        with_an_empty_batch, without_the_pass,
        "recording an empty debug-line batch must change no byte of the frame"
    );

    let with_one_line = render(
        &device,
        camera,
        DepthMode::Always,
        &[DebugLine {
            from: ORIGIN,
            to: from_origin([AXIS_LENGTH, 0.0, 0.0]),
            colour: [1.0, 0.0, 0.0, 1.0],
        }],
    );
    assert_ne!(
        with_one_line, without_the_pass,
        "one line must change the frame, or the equality above is a statement \
         about a comparison that cannot fail"
    );
}

/// The pass refuses a depth-less subpass **with its own diagnosis**.
///
/// vulkano refuses the pipeline regardless — `depth_stencil_state: Some(..)` against a subpass with no depth attachment is `VUID-VkGraphicsPipelineCreateInfo-renderPass-06043`, which `offscreen.rs`'s own docs already name. **What the guard buys is the message** — a caller who hands this pass a
/// colour-only subpass gets a sentence naming `DepthMode` and
/// `OffscreenTarget::with_depth` instead of a driver VUID about an
/// attachment they were not thinking about.
///
/// So the assertion is on the **diagnosis**, not on the failure: a check that
/// only reads "it failed" passes identically whether the guard fired or
/// something else rejected the input.
///
/// Fails on: the guard being dropped (vulkano's `context` is then a different
/// string), and on the guard's message being reworded without this test
/// following it.
#[test]
fn a_subpass_without_depth_is_refused_rather_than_silently_flattened() {
    let Some(device) = device_or_skip("the debug-line depth-attachment guard") else {
        return;
    };
    let colour_only = OffscreenTarget::new(&device, EXTENT).expect("a colour-only target");
    let built = DebugLinePass::new(&device, colour_only.subpass());

    let Err(RenderError::Vulkan { context, .. }) = built else {
        panic!("a subpass with no depth attachment must be refused");
    };
    assert_eq!(
        context, "build the debug-line pipelines",
        "the refusal must be THIS pass's guard, naming DepthMode; vulkano \
         rejects the pipeline anyway, so `is_err()` alone cannot tell the two \
         apart"
    );
}
