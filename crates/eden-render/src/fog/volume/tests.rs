#![allow(
    clippy::arithmetic_side_effects,
    reason = "test arithmetic on small fixtures"
)]
#![allow(
    clippy::cast_precision_loss,
    reason = "slice and column indices under 2^23"
)]
use super::*;

/// A view-projection for the tests' single frames: a first frame keeps
/// no history, so it is never read.
const IDENTITY: [[f32; 4]; 4] = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
    [0.0, 0.0, 0.0, 1.0],
];

/// The slices run from [`NEAR`] at 0 to [`FAR`] at [`SLICES`],
/// exponentially (each slice the same ratio deeper than the last), and
/// [`depth_slice`] inverts [`slice_depth`] over the range (clamped
/// outside it).
///
/// Linear slices (`NEAR + (FAR − NEAR)·k/SLICES`) fail the ratio check.
#[test]
fn the_slices_are_exponential_and_invert() {
    #[allow(clippy::cast_precision_loss, reason = "a small slice count")]
    let slices = SLICES as f32;
    assert!((slice_depth(0.0) - NEAR).abs() < 1e-3);
    assert!((slice_depth(slices) - FAR).abs() / FAR < 1e-4);
    let ratio = slice_depth(1.0) / slice_depth(0.0);
    for k in 1..SLICES {
        #[allow(clippy::cast_precision_loss, reason = "a small slice count")]
        let k = k as f32;
        let r = slice_depth(k + 1.0) / slice_depth(k);
        assert!((r - ratio).abs() < 1e-3, "slice {k}: {r} vs {ratio}");
    }
    for z in [NEAR, 80.0, 500.0, 3000.0, FAR] {
        assert!((slice_depth(depth_slice(z)) - z).abs() / z < 1e-4, "{z}");
    }
    assert_eq!(depth_slice(1.0), 0.0);
    assert_eq!(depth_slice(1.0e6), slices);
}

/// What a draw after the apply reads (`air_fog.glsl` `air_volume_at`): the
/// apply's own slice coordinate from one logarithm; past the ends the sampler's
/// edge clamp holds both to the first and the last slice's centre.
#[test]
fn a_draw_reads_the_slice_the_apply_reads() {
    let slices = 64.0_f32;
    let [w, h, scale, from] = air_volume_at([1720, 1392]);
    assert!((w * 1720.0 - 1.0).abs() < 1e-6 && (h * 1392.0 - 1.0).abs() < 1e-6);
    let edge = |at: f32| at.clamp(0.5 / slices, 1.0 - 0.5 / slices);
    for z in [
        1.0, 20.0, NEAR, 51.0, 300.0, 900.0, 5000.0, 20_000.0, FAR, 1.0e6,
    ] {
        let apply = edge((depth_slice(z) - 0.5) / slices);
        let draw = edge(z.ln() * scale + from);
        assert!((apply - draw).abs() < 1e-5, "{z}: {apply} {draw}");
    }
}

/// An IEEE half's bits as an `f32` (the volume's texels).
fn half(bits: u16) -> f32 {
    let exp = i32::from((bits >> 10) & 0x1f);
    let man = f32::from(bits & 0x3ff);
    let mag = if exp == 0 {
        man * 2f32.powi(-24)
    } else {
        (1.0 + man / 1024.0) * 2f32.powi(exp - 15)
    };
    if bits & 0x8000 == 0 { mag } else { -mag }
}

/// Records `block`'s inject and integrate under `shadow`, runs them, and
/// reads back every slice of the integrated volume at `columns`, decoded:
/// `(S.r, S.g, S.b, T)` per slice, column after column.
#[allow(clippy::cast_possible_truncation, reason = "a few columns")]
#[allow(
    clippy::large_types_passed_by_value,
    reason = "the block is written by value into its uniform buffer"
)]
fn integrated_columns(
    device: &RenderDevice,
    volume: &mut FogVolume,
    block: InjectUniform,
    view_proj: [[f32; 4]; 4],
    shadow: &ShadowReceiver,
    columns: &[[u32; 2]],
) -> Vec<f32> {
    use vulkano::{
        command_buffer::{BufferImageCopy, CommandBufferUsage, CopyImageToBufferInfo},
        sync::GpuFuture as _,
    };
    let texel = 8_u64; // RGBA16F
    let readback = crate::host_buffer::read_back::<u16>(
        device.memory_allocator(),
        u64::from(SLICES) * 4 * columns.len() as u64,
        "a readback buffer",
    )
    .expect("a readback buffer");
    let mut builder = AutoCommandBufferBuilder::primary(
        device.command_buffer_allocator(),
        device.queue().queue_family_index(),
        CommandBufferUsage::OneTimeSubmit,
    )
    .expect("a command buffer");
    volume
        .record(&mut builder, block, view_proj, shadow)
        .expect("records");
    let image = Arc::clone(volume.integrated().image());
    let mut copy = CopyImageToBufferInfo::image_buffer(Arc::clone(&image), readback.clone());
    copy.regions = columns
        .iter()
        .enumerate()
        .map(|(n, c)| BufferImageCopy {
            buffer_offset: n as u64 * u64::from(SLICES) * texel,
            image_subresource: image.subresource_layers(),
            image_offset: [c[0], c[1], 0],
            image_extent: [1, 1, SLICES],
            ..Default::default()
        })
        .collect();
    builder
        .copy_image_to_buffer(copy)
        .expect("records the copy");
    let commands = builder.build().expect("build");
    vulkano::sync::now(Arc::clone(device.device()))
        .then_execute(Arc::clone(device.queue()), commands)
        .expect("submit")
        .then_signal_fence_and_flush()
        .expect("flush")
        .wait(None)
        .expect("wait");
    let texels = readback.read().expect("read back");
    texels.iter().map(|&b| half(b)).collect()
}

/// GPU: in a uniform fog (`σ` everywhere, no noise, no glow), the
/// integrated `(S, T)` down a column is the closed form: at slice `i`,
/// `T = exp(−σ · z_{i+1} / along)` from the eye to the slice's far edge,
/// and `S = lit · (1 − T)`. Read back at the centre column (`along` ≈ 1)
/// and the corner one (`along` ≈ 0.58), every slice.
///
/// Fails with the first slice from [`NEAR`] instead of the eye
/// (`fog_integrate.comp`'s `z0`): slice 0's `T` 0.9976 for 0.9731. Should also
/// fail with the ray length without `/ along` (the corner column's `T`); `S`
/// without the transmittance in front (`S` past `lit · (1 − T)`).
#[test]
#[allow(clippy::cast_precision_loss, reason = "small grid indices")]
fn the_integrate_matches_the_closed_form_in_a_uniform_fog() {
    let Some(device) = crate::gpu_tests::device_or_skip("the fog integrate") else {
        return;
    };
    let grid = grid([1280, 720]);
    let Some(mut volume) = FogVolume::new(&device, grid).expect("builds") else {
        println!("SKIPPED -- the device cannot hold the volume");
        return;
    };
    let sigma = 0.0005_f32;
    let colour = [0.5_f32, 0.25, 0.125];
    let mut block = InjectUniform {
        inv_view_proj: [[0.0; 4]; 4],
        eye: [0.0; 4],
        size: [160.0, 90.0, 64.0, 0.0],
        slices: [NEAR, FAR, 64.0, 0.0],
        fwd: [0.0, 0.0, 1.0, 0.0],
        // Falloff 0: the density is `σ` at every height.
        air: [sigma, 0.0, 0.0, 0.0],
        // The key light's share 0: `lit` is `colour · 0.7`.
        colour: [colour[0], colour[1], colour[2], 0.0],
        sun_dir: [0.0, 0.0, -1.0, 0.0],
        sun: [0.0; 4],
        wind: [0.0, 0.0, 1.0 / 420.0, 0.0],
        drift: [0.0; 4],
        shafts: [0.0; 4],
        tone: [0.0; 4],
        billow: [0.0; 4],
    };
    for (i, row) in block.inv_view_proj.iter_mut().enumerate() {
        if let Some(v) = row.get_mut(i) {
            *v = 1.0;
        }
    }
    let columns = [[80_u32, 45], [0, 0]];
    let shadow = ShadowReceiver::placeholder(&device).expect("a placeholder receiver");
    let texels = integrated_columns(&device, &mut volume, block, IDENTITY, &shadow, &columns);
    let lit = colour.map(|c| c * 0.7);
    for (n, c) in columns.iter().enumerate() {
        let ndc = [
            (c[0] as f32 + 0.5) / 160.0 * 2.0 - 1.0,
            (c[1] as f32 + 0.5) / 90.0 * 2.0 - 1.0,
        ];
        // `along` is `1 / |(ndc, 1)|`: the ray is that much longer than
        // the view depth.
        let stretch = (ndc[0] * ndc[0] + ndc[1] * ndc[1] + 1.0).sqrt();
        for i in 0..SLICES {
            let at = (n * SLICES as usize + i as usize) * 4;
            let got = &texels[at..at + 4];
            let t = (-sigma * slice_depth(i as f32 + 1.0) * stretch).exp();
            assert!(
                (got[3] - t).abs() < 2e-3,
                "column {c:?} slice {i}: T {} vs {t}",
                got[3]
            );
            for ch in 0..3 {
                let s = lit[ch] * (1.0 - t);
                assert!(
                    (got[ch] - s).abs() < 2e-3,
                    "column {c:?} slice {i} channel {ch}: S {} vs {s}",
                    got[ch]
                );
            }
        }
    }
}

/// GPU: the history is clamped to this frame's neighbourhood.
/// Two frames under a still camera (the identity view, so the tests'
/// `IDENTITY` is its true inverse), a uniform fog of `σ` then of `4σ`:
/// the second frame's history (all `σ`) lies outside its neighbourhood
/// (all `4σ`), so the second frame integrates `4σ` alone, the closed
/// form's `T` at every slice of the centre column.
///
/// Without the clamp in `fog_integrate.comp` the density is `0.9σ + 0.1·4σ` =
/// 1.3σ and `T` far above.
#[test]
fn a_change_in_the_fog_is_taken_at_once_under_a_still_camera() {
    let Some(device) = crate::gpu_tests::device_or_skip("the fog history") else {
        return;
    };
    let Some(mut volume) = FogVolume::new(&device, grid([1280, 720])).expect("builds") else {
        println!("SKIPPED -- the device cannot hold the volume");
        return;
    };
    let sigma = 0.0005_f32;
    let mut block = InjectUniform {
        inv_view_proj: IDENTITY,
        eye: [0.0; 4],
        size: [160.0, 90.0, 64.0, 0.0],
        slices: [NEAR, FAR, 64.0, 0.0],
        fwd: [0.0, 0.0, 1.0, 0.0],
        air: [sigma, 0.0, 0.0, 0.0],
        colour: [0.5, 0.25, 0.125, 0.0],
        sun_dir: [0.0, 0.0, -1.0, 0.0],
        sun: [0.0; 4],
        wind: [0.0, 0.0, 1.0 / 420.0, 0.0],
        drift: [0.0; 4],
        shafts: [0.0; 4],
        tone: [0.0; 4],
        billow: [0.0; 4],
    };
    let shadow = ShadowReceiver::placeholder(&device).expect("a placeholder receiver");
    let centre = [[80_u32, 45]];
    let _ = integrated_columns(&device, &mut volume, block, IDENTITY, &shadow, &centre);
    block.air[0] = 4.0 * sigma;
    let texels = integrated_columns(&device, &mut volume, block, IDENTITY, &shadow, &centre);
    let stretch = ((0.5_f32 / 160.0 * 2.0).powi(2) + (0.5_f32 / 90.0 * 2.0).powi(2) + 1.0).sqrt();
    for i in 0..SLICES {
        let got = texels[i as usize * 4 + 3];
        let t = (-4.0 * sigma * slice_depth(i as f32 + 1.0) * stretch).exp();
        assert!((got - t).abs() < 2e-3, "slice {i}: T {got} vs {t}");
    }
}

/// A perspective camera at `eye` looking along `+x` (right `+y`, up
/// `-z`, the game's up), its view-projection over camera-relative world and
/// that matrix's inverse (column-major, Vulkan depth 0..1, far 12,000).
fn perspective(eye: [f32; 3]) -> (InjectUniform, [[f32; 4]; 4]) {
    let (a, b) = (1.0 / (1.6 * 0.6), 1.0 / 0.6);
    let (near, far) = (10.0_f32, FAR);
    let big_a = far / (far - near);
    let big_b = -far * near / (far - near);
    // Rows: a·right, b·up, A·fwd + B, fwd; right (0,1,0), up (0,0,-1),
    // fwd (1,0,0).
    let view_proj = [
        [0.0, 0.0, big_a, 1.0],
        [a, 0.0, 0.0, 0.0],
        [0.0, -b, 0.0, 0.0],
        [0.0, 0.0, big_b, 0.0],
    ];
    // The inverse: clip (cx, cy, cz, cw) -> cx/a·right + cy/b·up +
    // cw·fwd, homogeneous (cz − A·cw) / B.
    let inverse = [
        [0.0, 1.0 / a, 0.0, 0.0],
        [0.0, 0.0, -1.0 / b, 0.0],
        [0.0, 0.0, 0.0, 1.0 / big_b],
        [1.0, 0.0, 0.0, -big_a / big_b],
    ];
    let block = InjectUniform {
        inv_view_proj: inverse,
        eye: [eye[0], eye[1], eye[2], 0.0],
        size: [160.0, 90.0, 64.0, 0.0],
        slices: [NEAR, FAR, 64.0, 0.0],
        fwd: [1.0, 0.0, 0.0, 1.0],
        air: [0.0; 4],
        colour: [0.5, 0.25, 0.125, 0.0],
        sun_dir: [0.0, 0.0, -1.0, 0.0],
        sun: [0.0; 4],
        wind: [0.0, 0.0, 1.0 / 420.0, 0.0],
        drift: [0.0; 4],
        shafts: [0.0; 4],
        tone: [0.0; 4],
        billow: [0.0; 4],
    };
    (block, view_proj)
}

/// GPU: the billows evolve through the warp, not by
/// moving. A perspective camera in a uniform fog fully modulated by the
/// billows (`air.w` 1), the drift held: the integrated columns change
/// when only the warp's morph phase moves, and do not when there is no
/// warp (the phase alone does nothing); a contrast above 1 changes them
/// too. Each frame on a fresh volume (no history).
///
/// Fails when `warp` ignores the phase (`t` = 0): the warped columns do not
/// change with it.
#[test]
#[allow(clippy::float_cmp, reason = "the same inputs, the same texels")]
fn the_billows_evolve_through_the_warp() {
    let Some(device) = crate::gpu_tests::device_or_skip("the fog billows") else {
        return;
    };
    let shadow = ShadowReceiver::placeholder(&device).expect("a placeholder receiver");
    let (mut block, view_proj) = perspective([0.0; 3]);
    block.air = [0.0005, 0.0, 0.0, 1.0];
    let columns = [[20_u32, 45], [80, 45], [140, 45], [80, 20], [80, 70]];
    let frame = |billow: [f32; 4]| {
        let mut volume = FogVolume::new(&device, grid([1280, 720])).expect("builds")?;
        let block = InjectUniform { billow, ..block };
        Some(integrated_columns(
            &device,
            &mut volume,
            block,
            view_proj,
            &shadow,
            &columns,
        ))
    };
    let Some(still) = frame([0.0, 300.0, 0.0, 0.0]) else {
        println!("SKIPPED -- the device cannot hold the volume");
        return;
    };
    let moved = frame([0.5, 300.0, 0.0, 0.0]).expect("the same device");
    let no_warp = frame([0.0; 4]).expect("the same device");
    let no_warp_moved = frame([0.5, 0.0, 0.0, 0.0]).expect("the same device");
    let contrast = frame([0.0, 0.0, 0.7, 0.0]).expect("the same device");
    let most = |a: &[f32], b: &[f32]| {
        a.iter()
            .zip(b)
            .map(|(x, y)| (x - y).abs())
            .fold(0.0_f32, f32::max)
    };
    println!(
        "warp phase: {}, no warp phase: {}, contrast: {}",
        most(&still, &moved),
        most(&no_warp, &no_warp_moved),
        most(&no_warp, &contrast)
    );
    assert!(
        most(&still, &moved) > 1e-3,
        "the warp evolves with its phase"
    );
    assert_eq!(
        no_warp, no_warp_moved,
        "no warp: the phase alone moves nothing"
    );
    assert!(
        most(&no_warp, &contrast) > 1e-3,
        "the contrast changes the billows"
    );
}

/// GPU: the history is read where last frame saw the same
/// point. A perspective camera 300 units above the fog's base looks down
/// a row whose ray falls 0.33 a unit, through a fog thinning with height
/// (falloff 100), so the density varies along the ray and across rows.
/// Frame 1 at `E1` with `σ`; frame 2 from 200 units further on (`E2`),
/// unjittered (the test zeroes the frame count), the fog 5 % thicker.
/// Over the slices 300..800 units deep (where the neighbourhood spans
/// more than 5 %, so the clamp keeps the history), frame 2's optical
/// depth per slice sits about `1 − HISTORY` of the way from a fresh
/// frame at `E2` with `σ` to one with `1.05σ`: the mean of that fraction
/// is within −0.2..0.4 (0.1 expected).
///
/// A history never read, or reprojected without last frame's eye (off screen),
/// gives 1; a slice taken at this frame's depth (200 units short, past the
/// clamp) is far from 0.1.
#[test]
fn the_history_is_reprojected_by_the_camera_move() {
    let Some(device) = crate::gpu_tests::device_or_skip("the fog reprojection") else {
        return;
    };
    let fresh = || FogVolume::new(&device, grid([1280, 720])).expect("builds");
    let Some(mut volume) = fresh() else {
        println!("SKIPPED -- the device cannot hold the volume");
        return;
    };
    let shadow = ShadowReceiver::placeholder(&device).expect("a placeholder receiver");
    let sigma = 0.01_f32;
    let fog = |eye: [f32; 3], density: f32| {
        let (mut block, _) = perspective(eye);
        // Base z 0, falloff 100: the eye at z −300 is 300 above it.
        block.air = [density, 1.0 / 100.0, 0.0, 0.0];
        block
    };
    let vp = |eye: [f32; 3]| perspective(eye).1;
    let e1 = [1000.0, 2000.0, -300.0];
    let e2 = [1200.0, 2000.0, -300.0];
    // Row 20: ndc y −0.54, the ray falls toward the base.
    let column = [[80_u32, 20]];
    let _ = integrated_columns(
        &device,
        &mut volume,
        fog(e1, sigma),
        vp(e1),
        &shadow,
        &column,
    );
    volume.frame = 0;
    let moved = integrated_columns(
        &device,
        &mut volume,
        fog(e2, 1.05 * sigma),
        vp(e2),
        &shadow,
        &column,
    );
    let mut c = fresh().expect("held once already");
    let still = integrated_columns(&device, &mut c, fog(e2, sigma), vp(e2), &shadow, &column);
    let mut d = fresh().expect("held once already");
    let thick = integrated_columns(
        &device,
        &mut d,
        fog(e2, 1.05 * sigma),
        vp(e2),
        &shadow,
        &column,
    );
    let tau = |t: &[f32], i: usize| (t[(i - 1) * 4 + 3] / t[i * 4 + 3]).ln();
    let slices: Vec<usize> = (1..SLICES as usize)
        .filter(|&i| (300.0..800.0).contains(&slice_depth(i as f32)))
        .collect();
    assert!(slices.len() >= 8, "{slices:?}");
    let fractions: Vec<f32> = slices
        .iter()
        .map(|&i| (tau(&moved, i) - tau(&still, i)) / (tau(&thick, i) - tau(&still, i)))
        .collect();
    let mean = fractions.iter().sum::<f32>() / fractions.len() as f32;
    assert!(
        (-0.2..0.4).contains(&mean),
        "mean {mean}, per slice {fractions:?}"
    );
}

/// The jitter is none on frame 0 (a reset frame is the
/// un-jittered volume); after it every offset lies within the froxel
/// (`-0.5..0.5`, the turn `0..1`), the first [`JITTER_FRAMES`] are all
/// different, average near the centre (within 0.07 per axis), and the
/// sequence repeats.
///
/// Halton without the `- 0.5` puts the mean 0.5 off.
#[test]
fn the_jitter_covers_the_froxel_and_starts_at_its_centre() {
    assert_eq!(jitter(0), [0.0; 4]);
    let cycle: Vec<[f32; 4]> = (1..=JITTER_FRAMES).map(jitter).collect();
    for j in &cycle {
        for v in &j[..3] {
            assert!((-0.5..0.5).contains(v), "{j:?}");
        }
        assert!((0.0..1.0).contains(&j[3]), "{j:?}");
    }
    for (a, j) in cycle.iter().enumerate() {
        for k in &cycle[a + 1..] {
            assert_ne!(j, k);
        }
    }
    for axis in 0..3 {
        #[allow(clippy::cast_precision_loss, reason = "a small cycle")]
        let mean = cycle.iter().map(|j| j[axis]).sum::<f32>() / JITTER_FRAMES as f32;
        assert!(mean.abs() < 0.07, "axis {axis}: mean {mean}");
    }
    assert_eq!(jitter(1), jitter(1 + JITTER_FRAMES));
}

/// No history on the first frame or after a cut (the eye moved
/// past [`CUT_DISTANCE`], or a non-finite eye); [`HISTORY`] otherwise.
///
/// Without the distance test the teleport keeps 0.9.
#[test]
fn the_history_is_dropped_on_the_first_frame_and_on_a_cut() {
    let eye = [100.0, -200.0, 50.0];
    assert_eq!(history_weight(None, eye), 0.0);
    assert_eq!(history_weight(Some(eye), eye), HISTORY);
    assert_eq!(
        history_weight(Some([100.0 + CUT_DISTANCE * 0.9, -200.0, 50.0]), eye),
        HISTORY
    );
    assert_eq!(
        history_weight(Some([100.0, -200.0 - CUT_DISTANCE * 1.1, 50.0]), eye),
        0.0
    );
    assert_eq!(history_weight(Some([f32::NAN, 0.0, 0.0]), eye), 0.0);
}

/// GPU: the inject's key light is shadowed by the sun shadow's cascades. Under
/// a receiver in full shadow about world `(-1, -1)`
/// (`ShadowReceiver::shadowed_for_test`; the eye there, looking down `+z`),
/// with the volume's key light share 0.5 and an isotropic phase, the centre
/// column's first slice scatters about `0.5 · colour` (the rest alone, plus the
/// ~4 % of the key light the map's bilinear lets through there). Under the
/// inactive placeholder it scatters `1.0 · colour`. `T` is the same under both:
/// the shadow darkens the light, never the density.
///
/// Without `vis` in the inject both read `1.0 · colour`.
#[test]
fn the_inject_darkens_the_key_light_in_the_sun_shadow() {
    let Some(device) = crate::gpu_tests::device_or_skip("the fog inject's shadow") else {
        return;
    };
    let Some(mut volume) = FogVolume::new(&device, grid([1280, 720])).expect("builds") else {
        println!("SKIPPED -- the device cannot hold the volume");
        return;
    };
    let colour = [0.5_f32, 0.25, 0.125];
    let mut block = InjectUniform {
        inv_view_proj: [[0.0; 4]; 4],
        // The volume's key light share 0.5.
        eye: [-1.0, -1.0, 0.0, 0.5],
        // g 0: isotropic.
        size: [160.0, 90.0, 64.0, 0.0],
        // The phase uncapped and unnormalised.
        slices: [NEAR, FAR, 64.0, 100.0],
        fwd: [0.0, 0.0, 1.0, 1.0],
        air: [0.0005, 0.0, 0.0, 0.0],
        // The analytic share 1: the level 1.0.
        colour: [colour[0], colour[1], colour[2], 1.0],
        sun_dir: [0.0, 0.0, -1.0, 0.0],
        sun: [0.0; 4],
        wind: [0.0, 0.0, 1.0 / 420.0, 0.0],
        drift: [0.0; 4],
        shafts: [0.0; 4],
        tone: [0.0; 4],
        billow: [0.0; 4],
    };
    for (i, row) in block.inv_view_proj.iter_mut().enumerate() {
        if let Some(v) = row.get_mut(i) {
            *v = 1.0;
        }
    }
    // Looking at the sun, the shafts at full strength, no floor.
    block.sun_dir = [0.0, 0.0, 1.0, 0.0];
    block.shafts = [-1.0, 0.5, 0.0, 0.0];
    let centre = [[80_u32, 45]];
    let lit = ShadowReceiver::placeholder(&device).expect("a placeholder receiver");
    let open = integrated_columns(&device, &mut volume, block, IDENTITY, &lit, &centre);
    let dark =
        ShadowReceiver::shadowed_for_test(&device, [-1.0, -1.0]).expect("a shadowed receiver");
    // A fresh volume, so this frame is a reset one too (no
    // history, no jitter) and the two compare one frame each.
    let mut volume = FogVolume::new(&device, grid([1280, 720]))
        .expect("builds")
        .expect("held once already");
    let shaded = integrated_columns(&device, &mut volume, block, IDENTITY, &dark, &centre);
    // Slice 0: the fog between the eye and ~54 units, within ~0.3 units
    // of `(-1, -1)` (the 1x1 map's centre: the bilinear's border weight
    // under 2 %).
    let (open, shaded) = (&open[..4], &shaded[..4]);
    assert!(
        (open[3] - shaded[3]).abs() < 1e-3,
        "T {} vs {}",
        open[3],
        shaded[3]
    );
    for ch in 0..3 {
        let ratio = shaded[ch] / open[ch];
        assert!(
            (0.5..=0.54).contains(&ratio),
            "channel {ch}: shadowed S {} over open S {} = {ratio}, not ~0.52",
            shaded[ch],
            open[ch]
        );
    }
}

/// GPU, shafts: the key light scatters by a Henyey-Greenstein lobe
/// of asymmetry [`PHASE_G`]. With the volume's key light share 1 and no
/// shadow, the centre column looking straight at the sun scatters
/// `phase(g, 1)` (10 at g 0.6) times what it scatters with the sun
/// straight behind, within 5 %: behind, the band turns the shafts off, so the
/// light there is the level alone.
///
/// A phase taken as 1 gives ratio 1.
#[test]
fn the_key_light_scatters_forward_by_the_phase() {
    let Some(device) = crate::gpu_tests::device_or_skip("the fog inject's phase") else {
        return;
    };
    let Some(mut volume) = FogVolume::new(&device, grid([1280, 720])).expect("builds") else {
        println!("SKIPPED -- the device cannot hold the volume");
        return;
    };
    let mut block = InjectUniform {
        inv_view_proj: [[0.0; 4]; 4],
        eye: [0.0, 0.0, 0.0, 1.0],
        size: [160.0, 90.0, 64.0, PHASE_G],
        // The phase uncapped and unnormalised.
        slices: [NEAR, FAR, 64.0, 100.0],
        fwd: [0.0, 0.0, 1.0, 1.0],
        air: [0.0005, 0.0, 0.0, 0.0],
        colour: [0.5, 0.25, 0.125, 1.0],
        // The way to the sun: along the view.
        sun_dir: [0.0, 0.0, 1.0, 0.0],
        sun: [0.0; 4],
        wind: [0.0, 0.0, 1.0 / 420.0, 0.0],
        drift: [0.0; 4],
        shafts: [0.0; 4],
        tone: [0.0; 4],
        billow: [0.0; 4],
    };
    for (i, row) in block.inv_view_proj.iter_mut().enumerate() {
        if let Some(v) = row.get_mut(i) {
            *v = 1.0;
        }
    }
    block.shafts = [-1.0, 0.5, 0.0, 0.0];
    let centre = [[80_u32, 45]];
    let shadow = ShadowReceiver::placeholder(&device).expect("a placeholder receiver");
    let toward = integrated_columns(&device, &mut volume, block, IDENTITY, &shadow, &centre);
    block.sun_dir = [0.0, 0.0, -1.0, 0.0];
    let away = integrated_columns(&device, &mut volume, block, IDENTITY, &shadow, &centre);
    // With the sun behind (cos −1, under the band) the shafts are
    // off and the light is the level alone; toward it, the lobe.
    let g = PHASE_G;
    let want = phase(g, 1.0);
    for ch in 0..3 {
        let ratio = toward[ch] / away[ch];
        assert!(
            (ratio / want - 1.0).abs() < 0.05,
            "channel {ch}: toward {} over away {} = {ratio}, want {want}",
            toward[ch],
            away[ch]
        );
    }
}

/// A receiver without shadows whose block holds one fire at `at`, written for
/// a map that doubles its light `doubling` times; `on` as the passes have it.
fn beside_a_fire(
    device: &RenderDevice,
    at: [f32; 3],
    view_proj: [[f32; 4]; 4],
    (doubling, on): (f32, bool),
) -> ShadowReceiver {
    use crate::point_lights::{PointLight, PointLights};
    let mut receiver = ShadowReceiver::placeholder(device).expect("a placeholder receiver");
    let fires = PointLights {
        lights: vec![PointLight {
            position: at,
            radius: REACH,
            colour: FIRE,
            wrap: 0.4,
            share: 1.0,
            size: 0.0,
            narrow: false,
        }],
        night: 1.0,
        ..PointLights::default()
    };
    let camera = crate::terrain::pass::CameraRelative::new(view_proj, [0.0; 3]);
    *receiver.lights.uniform.write().expect("the fires' block") =
        PointLightUniform::new(&fires, (&camera, None), doubling);
    receiver.lights.on = on;
    receiver
}

/// The test fire's reach and colour, bright enough that what the fog scatters
/// of it stands clear of the texels' rounding.
const REACH: f32 = 300.0;
/// See [`REACH`].
const FIRE: [f32; 3] = [6.0, 3.0, 1.0];

/// GPU: **a fire lights the fog around it**, by the falloff it has on the
/// ground, softened by the froxel's depth; not the fog in front of its reach,
/// nor a column that passes it by, nor how dense the fog is. A map that
/// doubles its surfaces' light does not double this. With the lights off the
/// fog is the one without fires, though the block still holds them.
///
/// Fails when `tone[1]` is always [`FIRE_SCATTER`] (the last fire stays), when
/// `fire_scatter` lacks `head.z` (half as bright on the doubling map), or when
/// it lacks `size`.
#[test]
#[allow(clippy::float_cmp, reason = "the same inputs, the same texels")]
fn a_fire_lights_the_fog_around_it() {
    let Some(device) = crate::gpu_tests::device_or_skip("a fire in the fog") else {
        return;
    };
    let sigma = 0.001_f32;
    let (mut block, view_proj) = perspective([0.0; 3]);
    block.air = [sigma, 0.0, 0.0, 0.0];
    let columns = [[80_u32, 45], [2, 45]];
    let frame = |shadow: &ShadowReceiver| {
        // Fresh: no history, no jitter.
        let mut volume = FogVolume::new(&device, grid([1280, 720])).expect("builds")?;
        Some(integrated_columns(
            &device,
            &mut volume,
            block,
            view_proj,
            shadow,
            &columns,
        ))
    };
    let none = ShadowReceiver::placeholder(&device).expect("a placeholder receiver");
    let Some(dark) = frame(&none) else {
        println!("SKIPPED -- the device cannot hold the volume");
        return;
    };
    let slices = SLICES as usize;
    let texel = |t: &[f32], column: usize, i: usize| -> [f32; 4] {
        let at = (column * slices + i) * 4;
        [t[at], t[at + 1], t[at + 2], t[at + 3]]
    };
    for (away, doubling) in [(500.0_f32, 1.0_f32), (500.0, 2.0), (1500.0, 1.0)] {
        let at = [away, 0.0, 0.0];
        let lit = frame(&beside_a_fire(&device, at, view_proj, (doubling, true)))
            .expect("the same device");
        // What the fire adds up to each slice, from the source's formula.
        let mut want = 0.0_f32;
        for i in 0..slices {
            let (near, far) = (slice_depth(i as f32), slice_depth(i as f32 + 1.0));
            let front = if i == 0 { 0.0 } else { near };
            let from = (slice_depth(i as f32 + 0.5) - away).powi(2) + 0.25 * (far - near).powi(2);
            let ratio = from / (REACH * REACH);
            let falloff = (1.0 - ratio).max(0.0).powi(2) / (1.0 + 16.0 * ratio);
            want += FIRE_SCATTER * falloff * ((-sigma * front).exp() - (-sigma * far).exp());
            let (before, after) = (texel(&dark, 0, i), texel(&lit, 0, i));
            assert_eq!(before[3], after[3], "slice {i}: the fire thickens the fog");
            if far < away - REACH {
                assert_eq!(before, after, "slice {i}: light in front of its reach");
            }
            for c in 0..3 {
                let got = after[c] - before[c];
                assert!(
                    (got - FIRE[c] * want).abs() < 0.002,
                    "{away} away, doubled {doubling}, slice {i}, channel {c}: {got}, not {}",
                    FIRE[c] * want
                );
            }
            assert_eq!(
                texel(&dark, 1, i),
                texel(&lit, 1, i),
                "slice {i}: light beside its reach"
            );
        }
        assert!(FIRE[0] * want > 0.02, "{away} away: a glow to see: {want}");
        let off = frame(&beside_a_fire(&device, at, view_proj, (doubling, false)))
            .expect("the same device");
        assert_eq!(off, dark, "{away} away: the last fire is still there");
    }
}

/// The phase's normaliser: 1 for an isotropic phase (`g` 0 or `iso` 1);
/// for a sun straight overhead every horizontal view is at 90 degrees to
/// it, so it is `1 / (iso + (1 − iso) · phase(g, 0))`; for a sun on the
/// horizon the mean is taken around the lobe (finite, under that). The
/// phase averages 1 over the sphere (a 64 x 128 quadrature, within 1 %).
///
/// With `cos` from the elevation instead of its cosine the overhead case is `1
/// / phase(g, 1)`.
#[test]
fn the_phase_is_normalised_around_the_eye() {
    assert!((phase_norm(0.0, 0.0, 0.3) - 1.0).abs() < 1e-5);
    assert!((phase_norm(PHASE_G, 1.0, 0.3) - 1.0).abs() < 1e-5);
    let iso = PHASE_ISOTROPIC;
    let overhead = phase_norm(PHASE_G, iso, 1.0);
    let want = 1.0 / (iso + (1.0 - iso) * phase(PHASE_G, 0.0));
    assert!((overhead - want).abs() < 1e-4, "{overhead} vs {want}");
    let horizon = phase_norm(PHASE_G, iso, 0.0);
    assert!(
        horizon.is_finite() && horizon > 0.0 && horizon < overhead,
        "{horizon}"
    );
    let mut sum = 0.0_f64;
    let (nu, nv) = (64_u16, 128_u16);
    for i in 0..nu {
        let cos = -1.0 + 2.0 * (f32::from(i) + 0.5) / f32::from(nu);
        sum += f64::from(phase(PHASE_G, cos)) * f64::from(nv);
    }
    let mean = sum / (f64::from(nu) * f64::from(nv));
    assert!((mean - 1.0).abs() < 0.01, "{mean}");
}

/// The drift: none at travel 0; [`DRIFT_CALM`] + [`DRIFT_PER_STRENGTH`]
/// times faster in a full wind than in none; the fine octave
/// [`FINE_SPEEDUP`] times as far as the coarse; linear in the travel
/// (shared wind: the gusts are in the travel, tested with
/// `eden_client::weather::wind::travel`).
///
/// Without [`DRIFT_PER_STRENGTH`] the full wind is as slow as the calm.
#[test]
fn the_drift_follows_the_wind_and_the_travel() {
    let wind = [40.0, 0.0];
    assert_eq!(drift(wind, 1.0, 0.0), [0.0; 4]);
    let calm = drift(wind, 0.0, 10.0);
    let full = drift(wind, 1.0, 10.0);
    let want = (DRIFT_CALM + DRIFT_PER_STRENGTH) / DRIFT_CALM;
    assert!(
        (full[0] / calm[0] - want).abs() < 1e-4,
        "{full:?} vs {calm:?}"
    );
    assert!((full[2] / full[0] - FINE_SPEEDUP).abs() < 1e-5);
    assert!(full[1].abs() < 1e-6 && full[3].abs() < 1e-6, "{full:?}");
    let long = drift(wind, 0.0, 119.0)[0];
    assert!((long / (40.0 * 119.0) - 1.0).abs() < 1e-6, "{long}");
}

/// The billow block: the morph phase runs with the
/// travel and the strength's drift factor (a full wind churns
/// `(DRIFT_CALM + DRIFT_PER_STRENGTH) / DRIFT_CALM` times faster than
/// none); the rise displaces upward (`−z`); the contrast is stored less
/// 1, so a block of zeros is the old billows.
///
/// Without the strength factor the phases are equal.
#[test]
#[allow(clippy::float_cmp, reason = "exact binary fractions")]
fn the_billow_block_churns_with_the_wind_and_rises() {
    let calm = billow((100.0, 1.0, 4.0), 0.0, 10.0);
    let full = billow((100.0, 1.0, 4.0), 1.0, 10.0);
    assert_eq!(calm, [MORPH_RATE * 10.0, 100.0, 0.0, -40.0]);
    let want = (DRIFT_CALM + DRIFT_PER_STRENGTH) / DRIFT_CALM;
    assert!(
        (full[0] / calm[0] - want).abs() < 1e-5,
        "{full:?} vs {calm:?}"
    );
    assert_eq!(billow((0.0, 1.7, 0.0), 0.5, 0.0)[2], 1.7 - 1.0);
}

/// The carried offsets start at the closed form,
/// keep it while the rates hold, move by `rate × Δtravel` when a rate
/// changes (not by `Δrate × travel`), and stand still on a travel that
/// does not grow (a held clock, the wind's wrap).
///
/// With `next` as `settled` the strength step moves the offset by `3 · 40 ·
/// 1000`.
#[test]
#[allow(clippy::float_cmp, reason = "exact binary fractions")]
fn the_drift_is_carried_by_the_travel_not_recomputed() {
    let mut terms = crate::fog::FogTerms {
        density: 0.001,
        falloff: 500.0,
        base_z: 0.0,
        tint: [1.0; 3],
        tint_mix: 0.5,
        noise: 0.5,
        wind: [40.0, 0.0],
        time: 1000.0,
        sun: 0.3,
        volume_sun: 0.7,
        wind_strength: 0.0,
        volumetric: true,
        billow_warp: 0.0,
        billow_contrast: 1.0,
        billow_rise: 2.0,
    };
    let start = FogDrift::settled(&terms);
    assert_eq!(start.analytic, [40_000.0, 0.0]);
    assert_eq!(start.volume, drift(terms.wind, 0.0, 1000.0));
    terms.time = 1000.5;
    let (held, closed) = (start.next(&terms), FogDrift::settled(&terms));
    let fields = |d: &FogDrift| {
        let mut v = d.analytic.to_vec();
        v.extend(d.volume);
        v.extend(d.billow);
        v
    };
    for (a, b) in fields(&held).iter().zip(fields(&closed)) {
        assert!((a - b).abs() <= 1e-3, "rates held: {held:?} vs {closed:?}");
    }
    terms.wind_strength = 1.0;
    let gusted = start.next(&terms);
    let full = DRIFT_CALM + DRIFT_PER_STRENGTH;
    assert_eq!(gusted.volume[0] - start.volume[0], 40.0 * full * 0.5);
    assert_eq!(gusted.billow[3] - start.billow[3], -2.0 * 0.5);
    terms.time = 3.0;
    let wrapped = gusted.next(&terms);
    assert_eq!(
        (wrapped.analytic, wrapped.volume),
        (gusted.analytic, gusted.volume)
    );
}

/// The grid is [`COLUMNS`] wide and as tall as the aspect asks: 90 rows
/// at 16:9, 65 at 3440x1392; never 0, never past [`COLUMNS`].
#[test]
fn the_grid_follows_the_aspect() {
    assert_eq!(grid([1280, 720]), [COLUMNS, 90, SLICES]);
    assert_eq!(grid([3440, 1392]), [COLUMNS, 65, SLICES]);
    assert_eq!(grid([10_000, 1]), [COLUMNS, 1, SLICES]);
    assert_eq!(grid([1, 10_000]), [COLUMNS, COLUMNS, SLICES]);
}
