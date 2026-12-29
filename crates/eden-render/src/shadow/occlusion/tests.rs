use super::*;
use vulkano::{
    buffer::{Buffer, BufferCreateInfo, BufferUsage},
    memory::allocator::{AllocationCreateInfo, MemoryTypeFilter},
};

const SETTINGS: (f32, u32, f32) = (OCCLUSION_RADIUS, OCCLUSION_SIZE, OCCLUSION_SNAP);

/// The box projects straight down: a point's light `x, y` are its world
/// `x, y` over the radius, and a higher point (smaller `z`, up is `−Z`)
/// is nearer the light. Its centre moves in whole snaps.
///
/// Fails when the depth row is built from `−z`: a higher point is deeper.
#[test]
fn the_box_looks_straight_down() {
    let frame =
        fit_top_down([1000.0, -2000.0, -300.0], SETTINGS, OCCLUSION_PULL, true).expect("a box");
    assert_eq!(frame.origin, [960.0, -1920.0, -320.0], "snapped to 320");
    let below = frame.project([960.0, -1920.0, 0.0]);
    let above = frame.project([960.0, -1920.0, -500.0]);
    assert!(above[2] < below[2], "{above:?} {below:?}");
    let corner = frame.project([960.0 + OCCLUSION_RADIUS, -1920.0 - OCCLUSION_RADIUS, 0.0]);
    assert!((corner[0] - 1.0).abs() < 1e-5 && (corner[1] + 1.0).abs() < 1e-5);
    // The ends of the depth range.
    let top = frame.project([0.0, 0.0, -320.0 - OCCLUSION_RADIUS - OCCLUSION_PULL]);
    let bottom = frame.project([0.0, 0.0, -320.0 + OCCLUSION_RADIUS]);
    assert!(top[2].abs() < 1e-5 && (bottom[2] - 1.0).abs() < 1e-5);
    // Half a snap moves nothing; a whole one moves it by one.
    let near = fit_top_down([1100.0, -2000.0, -300.0], SETTINGS, OCCLUSION_PULL, true);
    assert_eq!(near.map(|f| f.origin), Some(frame.origin));
    let next = fit_top_down([1150.0, -2000.0, -300.0], SETTINGS, OCCLUSION_PULL, true);
    assert_eq!(next.map(|f| f.origin[0]), Some(1280.0));
    assert!(fit_top_down([f32::NAN, 0.0, 0.0], SETTINGS, OCCLUSION_PULL, true).is_none());
}

/// The map is drawn on its first frame, again only when the box moves or
/// the refresh comes round.
///
/// Fails when `due` returns `true` on every frame: the still frames draw.
#[test]
fn the_map_is_drawn_on_a_new_box_or_the_refresh_only() {
    let mut cadence = Cadence::default();
    let a = [0.0, 0.0, 0.0];
    let b = [320.0, 0.0, 0.0];
    assert!(cadence.due(a), "the first frame draws");
    let still = (1..OCCLUSION_REFRESH_FRAMES)
        .filter(|_| cadence.due(a))
        .count();
    assert_eq!(still, 0, "a still box draws nothing until the refresh");
    assert!(cadence.due(a), "the refresh");
    assert!(!cadence.due(a));
    assert!(cadence.due(b), "a moved box");
    assert!(!cadence.due(b));
}

/// A readback's depths become world heights: the clear is no surface, a
/// depth `d` is `d` of the range below the top; the texel holding a
/// point is found by its world `x, y`, row 0 at the box's `−y` edge.
///
/// Fails when `texel` reads rows from the `+y` edge: the roof's texel is
/// missed.
#[test]
#[allow(clippy::float_cmp, reason = "exact binary fractions")]
fn a_readback_gives_heights_at_world_points() {
    let frame = fit_top_down([0.0, 0.0, 0.0], (64.0, 4, 32.0), 64.0, true).expect("a box");
    // 4x4 texels of 32 units over [-64, 64); depth 0 at z = -128, 1 at 64.
    let mut depths = vec![1.0_f32; 16];
    // Row 0 (y in [-64, -32)), column 3 (x in [32, 64)): a roof at z = -80.
    depths[3] = 0.25;
    let heights = OcclusionHeights::from_depths(&frame, 4, &depths).expect("16 depths");
    assert_eq!(heights.height_at([40.0, -40.0]), Some(-80.0));
    assert_eq!(heights.height_at([-40.0, -40.0]), None, "clear: no surface");
    assert_eq!(heights.height_at([40.0, 40.0]), None);
    assert_eq!(heights.height_at([70.0, -40.0]), None, "outside the box");
    assert!(OcclusionHeights::from_depths(&frame, 4, &depths[..15]).is_none());
}

/// The weather shelter is vertical (because otherwise
/// occluded areas move): **the shelter is straight
/// below its roof**. A point and the
/// same point 3000 units higher or lower land on one light `x, y`; the
/// box's slab keeps a caster straight above its centre however high,
/// and drops one beside it; a roof's heights answer for the ground
/// straight under it and never for the ground beside it.
/// No wind or tilt reaches the box (no lean).
///
/// Fails on a leaning box (the ground 32 units downwind of the roof answered,
/// the ground under it was blown in).
#[test]
#[allow(clippy::float_cmp, reason = "exact binary fractions")]
fn the_shelter_is_straight_below_its_roof() {
    let frame =
        fit_top_down([1000.0, -2000.0, -300.0], SETTINGS, OCCLUSION_PULL, true).expect("a box");
    let p = [1200.0, -1900.0, -100.0];
    for t in [-3000.0, -500.0, 400.0, 3000.0] {
        let (a, b) = (frame.project(p), frame.project([p[0], p[1], p[2] + t]));
        assert_eq!((a[0], a[1]), (b[0], b[1]), "one column at {t}");
        assert!((a[2] - b[2]).abs() > 1e-3, "depth still tells them apart");
    }
    let up = [frame.origin[0], frame.origin[1], frame.origin[2] - 4000.0];
    let boxed = |c: [f32; 3]| (c.map(|v| v - 10.0), c.map(|v| v + 10.0));
    let (lo, hi) = boxed(up);
    assert!(frame.overlaps(lo, hi), "a caster straight above casts");
    let (lo, hi) = boxed([up[0] + 3000.0, up[1], up[2]]);
    assert!(!frame.overlaps(lo, hi), "beside the slab");
    // A roof at z = -80 over texel (row 0, column 2) of a 4x4 box: x in
    // [0, 32), y in [-64, -32).
    let small = fit_top_down([0.0, 0.0, 0.0], (64.0, 4, 32.0), 64.0, true).expect("a box");
    let mut depths = vec![1.0_f32; 16];
    depths[2] = 0.25;
    let heights = OcclusionHeights::from_depths(&small, 4, &depths).expect("16 depths");
    assert_eq!(heights.height_at([16.0, -40.0]), Some(-80.0), "under it");
    assert_eq!(heights.height_at([40.0, -40.0]), None, "beside it");
}

/// Every texel asked for has the height of its depth, to the bit, in both
/// formats: `top + depth × range` in `f64`, a depth under 0 as 0, none from 1
/// up or for a non-finite one. A readback of another size or format is none.
///
/// Fails with `surface` in `f32`, or `D16_UNORM` over 65536.
#[test]
#[allow(
    clippy::cast_possible_truncation,
    clippy::float_cmp,
    reason = "the exact value"
)]
#[expect(
    clippy::disallowed_methods,
    reason = "a device readback is in the host's byte order"
)]
fn a_texel_has_the_height_of_its_depth_to_the_bit() {
    let frame = fit_top_down([1000.0, -2000.0, -300.0], (96.0, 3, 64.0), 77.7, true);
    let frame = frame.expect("a box");
    let [near, far] = frame.depth.map(f64::from);
    let want = |d: f32| {
        let z = (f64::from(frame.origin[2]) + near) + f64::from(d.max(0.0)) * (far - near);
        (d.is_finite() && d < 1.0).then_some((z as f32).to_bits())
    };
    let reads = |format, bytes: Vec<u8>, depths: [f32; 9]| {
        let held = OcclusionHeights::from_texels(&frame, 3, format, bytes).expect("9 texels");
        for (at, depth) in depths.into_iter().enumerate() {
            let seen = held.surface(at).map(f32::to_bits);
            assert_eq!(seen, want(depth), "{format:?}, texel {at}: {depth}");
        }
        assert_eq!(held.surface(9), None, "past the last texel");
    };
    let d32 = [
        0.0,
        -0.25,
        0.1,
        1.0 / 3.0,
        0.999_999_94,
        1.0,
        1.5,
        f32::NAN,
        f32::INFINITY,
    ];
    let bytes: Vec<u8> = d32.iter().flat_map(|v| v.to_ne_bytes()).collect();
    reads(Format::D32_SFLOAT, bytes.clone(), d32);
    let d16 = [0_u16, 1, 2, 777, 21_845, 32_768, 65_533, 65_534, u16::MAX];
    let short: Vec<u8> = d16.iter().flat_map(|v| v.to_ne_bytes()).collect();
    let depths = d16.map(|v| f32::from(v) / 65_535.0);
    reads(Format::D16_UNORM, short.clone(), depths);
    let from = |format, bytes| OcclusionHeights::from_texels(&frame, 3, format, bytes);
    assert_eq!(from(Format::D16_UNORM, bytes), None, "another count");
    assert_eq!(from(Format::R8G8_UNORM, short), None, "no depth format");
}

/// A quad caster `side` wide at world `(x, y, z)` over `vertices` and
/// `indices` (a square of corners +-1, scaled by the model).
fn quad<'a>(
    (vertices, indices): (&'a Subbuffer<[u8]>, &'a Subbuffer<[u16]>),
    [x, y, z]: [f32; 3],
    half: f32,
) -> ShadowCaster<'a> {
    ShadowCaster {
        vertices,
        indices,
        index_count: 6,
        stride: 12,
        position_offset: 0,
        model: [
            [half, 0.0, 0.0, 0.0],
            [0.0, half, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [x, y, z, 1.0],
        ],
        bounds: ([x - half, y - half, z], [x + half, y + half, z]),
        cullable: true,
        cutout: None,
        posed: None,
        normal_offset: None,
        agent: false,
        cull: crate::FaceCull::None,
        #[cfg(debug_assertions)]
        model_file: None,
    }
}

/// **A roof near the eye and one far beyond the fine map both read as
/// sheltered, and open ground beside each as open**. Two 200-unit roofs at `z =
/// −80` (up is `−Z`): one in the fine map ahead of the eye, one 20,000 units
/// away, inside the coarse map only; both maps drawn by the sun's caster code
/// and read back.
///
/// Fails when the coarse map is left undrawn: the far roof reads open.
#[test]
#[allow(clippy::too_many_lines, reason = "one scenario, in order")]
#[expect(
    clippy::disallowed_methods,
    reason = "a vertex upload is read by the device in the host's byte order"
)]
fn near_and_far_roofs_both_shelter() {
    use vulkano::{command_buffer::CommandBufferUsage, sync::GpuFuture as _};

    let Some(device) = crate::gpu_tests::device_or_skip("the occlusion map") else {
        return;
    };
    let host = AllocationCreateInfo {
        memory_type_filter: MemoryTypeFilter::PREFER_DEVICE
            | MemoryTypeFilter::HOST_SEQUENTIAL_WRITE,
        ..Default::default()
    };
    let corners: [[f32; 3]; 4] = [
        [-1.0, -1.0, 0.0],
        [1.0, -1.0, 0.0],
        [1.0, 1.0, 0.0],
        [-1.0, 1.0, 0.0],
    ];
    let bytes: Vec<u8> = corners
        .iter()
        .flatten()
        .flat_map(|v| v.to_ne_bytes())
        .collect();
    let vertices = Buffer::from_iter(
        device.memory_allocator(),
        BufferCreateInfo {
            usage: BufferUsage::VERTEX_BUFFER,
            ..Default::default()
        },
        host.clone(),
        bytes,
    )
    .expect("the vertices");
    let indices = Buffer::from_iter(
        device.memory_allocator(),
        BufferCreateInfo {
            usage: BufferUsage::INDEX_BUFFER,
            ..Default::default()
        },
        host,
        [0_u16, 1, 2, 0, 2, 3],
    )
    .expect("the indices");
    let mesh = (&vertices, &indices);
    let eye = [0.0, 0.0, -900.0];
    let forward = [1.0, 0.0, 0.3];
    let near_roof = [1500.0, 0.0, -80.0];
    let far_roof = [-20_000.0, 0.0, -80.0];
    let settings = ShadowSettings::from_env();
    let mut fine = Level::new(&device, &settings, None, Reach::Fine).expect("the fine map");
    let mut coarse = Level::new(&device, &settings, None, Reach::Coarse).expect("the coarse map");
    let fine_box = fine
        .due(fine_centre(eye, forward))
        .expect("the first frame draws");
    // The map's ground spans x, y in -25,000..25,000 at z 0..100.
    let coarse_box = fit_map(
        [-25_000.0, -25_000.0, 0.0],
        [25_000.0, 25_000.0, 100.0],
        settings.pancake,
    )
    .expect("a map box");
    let mut builder = vulkano::command_buffer::AutoCommandBufferBuilder::primary(
        device.command_buffer_allocator(),
        device.queue().queue_family_index(),
        CommandBufferUsage::OneTimeSubmit,
    )
    .expect("a command buffer");
    let roofs = [quad(mesh, near_roof, 100.0), quad(mesh, far_roof, 100.0)];
    fine.draw(&mut builder, &fine_box, None, (&roofs, &[]))
        .expect("the fine map records");
    coarse
        .draw(&mut builder, &coarse_box, None, (&roofs, &[]))
        .expect("the coarse map records");
    let commands = builder.build().expect("build");
    vulkano::sync::now(Arc::clone(device.device()))
        .then_execute(Arc::clone(device.queue()), commands)
        .expect("submit")
        .then_signal_fence_and_flush()
        .expect("flush")
        .wait(None)
        .expect("wait");
    let first = fine
        .pending
        .as_ref()
        .map(|pending| Arc::as_ptr(pending.buffer.buffer()))
        .expect("the fine readback");
    fine.take_readback();
    coarse.take_readback();
    // The next draw copies into the buffer just read: no new allocation.
    let mut again = vulkano::command_buffer::AutoCommandBufferBuilder::primary(
        device.command_buffer_allocator(),
        device.queue().queue_family_index(),
        CommandBufferUsage::OneTimeSubmit,
    )
    .expect("a command buffer");
    fine.draw(&mut again, &fine_box, None, (&roofs, &[]))
        .expect("the fine map records again");
    assert_eq!(
        fine.pending
            .as_ref()
            .map(|pending| Arc::as_ptr(pending.buffer.buffer())),
        Some(first),
        "the second readback reuses the first's buffer"
    );
    let maps: Vec<Arc<OcclusionHeights>> = [fine.heights(), coarse.heights()]
        .into_iter()
        .flatten()
        .collect();
    assert_eq!(maps.len(), 2, "both read back");
    let z = height_at_any(&maps, [1500.0, 0.0]).expect("the near roof");
    assert!((z + 80.0).abs() < 2.0, "the near roof's height: {z}");
    let far = height_at_any(&maps, [-20_000.0, 0.0]).expect("the far roof");
    assert!((far + 80.0).abs() < 40.0, "the far roof's height: {far}");
    for beside in [[1800.0, 0.0], [-20_400.0, 0.0]] {
        assert_eq!(height_at_any(&maps, beside), None, "open at {beside:?}");
    }
}

/// A recorded draw whose frame was not submitted counts for nothing: its
/// readback is not taken for heights, and a still view draws again.
///
/// Fails when `frame_lost` is empty: the unwritten buffer is read as heights.
#[test]
fn a_draw_that_was_never_submitted_is_made_again() {
    let Some(device) = crate::gpu_tests::device_or_skip("the lost occlusion map") else {
        return;
    };
    let settings = ShadowSettings::from_env();
    let mut level = Level::new(&device, &settings, None, Reach::Fine).expect("the map");
    let centre = [0.0; 3];
    let frame = level.due(centre).expect("the first frame draws");
    let mut builder = vulkano::command_buffer::AutoCommandBufferBuilder::primary(
        device.command_buffer_allocator(),
        device.queue().queue_family_index(),
        vulkano::command_buffer::CommandBufferUsage::OneTimeSubmit,
    )
    .expect("a command buffer");
    level
        .draw(&mut builder, &frame, None, (&[], &[]))
        .expect("the map records");
    drop(builder);
    level.frame_lost();
    level.take_readback();
    assert!(level.heights().is_none(), "nothing was drawn to read");
    assert!(level.frame().is_none(), "the map holds no box");
    assert!(level.due(centre).is_some(), "the still view draws again");
}

/// The fine map's centre sits ahead of the eye along the view's
/// horizontal direction, `FORWARD_BIAS` of its side; straight down, at
/// the eye.
///
/// Fails when centred on the eye.
#[test]
fn the_fine_map_sits_ahead_of_the_eye() {
    let ahead = FORWARD_BIAS * 2.0 * OCCLUSION_RADIUS;
    let c = fine_centre([100.0, 0.0, -900.0], [0.0, 2.0, 0.5]);
    assert!(
        (c[0] - 100.0).abs() < 1e-3 && (c[1] - ahead).abs() < 1e-2,
        "{c:?}"
    );
    assert_eq!(
        fine_centre([1.0, 2.0, 3.0], [0.0, 0.0, 1.0]),
        [1.0, 2.0, 3.0]
    );
}
