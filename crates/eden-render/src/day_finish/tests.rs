//! The finish against GWToolbox's formulas, worked out here on the CPU.

#![allow(
    clippy::many_single_char_names,
    clippy::suboptimal_flops,
    reason = "the source's formulas, term for term"
)]
#![allow(
    clippy::arithmetic_side_effects,
    clippy::integer_division,
    reason = "test arithmetic on small fixtures"
)]

use vulkano::command_buffer::{ClearAttachment, ClearRect};

use super::DayFinish;
use super::air::AirView;
use crate::antialias::AntiAlias;
use crate::camera::{Camera, camera};
use crate::device::RenderDevice;
use crate::gpu_tests::device_or_skip;
use crate::offscreen::OffscreenTarget;
use crate::post::PostTint;
use crate::render_scale::{FinishDepth, FinishInputs, RenderScale};
use crate::terrain::pass::CameraRelative;

const EXTENT: [u32; 2] = [32, 32];
/// GWToolbox's grade at its defaults.
const GRADE: [f32; 4] = [1.0, 0.12, 0.02, 0.006];

/// [`looking`]'s projection.
pub(super) const FOV: f32 = 1.2;
pub(super) const NEAR: f32 = 1_000.0;
pub(super) const FAR: f32 = 30_000.0;

pub(super) type Texel = [f32; 3];

/// A camera along `look`, Z down.
pub(super) fn looking(look: [f32; 3]) -> Camera {
    camera([0.0; 3], look, [0.0, 0.0, -1.0], FOV, 1.0, NEAR, FAR).expect("a camera")
}

/// A frame drawn through `view` in a map's fog that leaves `clear` of
/// everything.
pub(super) fn seen(view: &Camera, clear: f32) -> AirView {
    AirView {
        camera: CameraRelative::new(view.view_projection().cols, [0.0; 3]),
        map_fog: [[0.0, clear, 0.0, 0.0], [0.10, 0.15, 0.20, 0.0]],
        air_fog: None,
    }
}

/// Blocks of several colours, light and dark ones side by side, drawn at
/// `scale` and finished.
fn shot(
    device: &RenderDevice,
    scale: RenderScale,
    finish: Option<DayFinish>,
    tint: Option<PostTint>,
) -> Vec<u8> {
    shot_over(device, scale, (finish, tint), None)
}

/// [`shot`] with a camera prepass under it.
pub(super) fn shot_over(
    device: &RenderDevice,
    scale: RenderScale,
    finish: (Option<DayFinish>, Option<PostTint>),
    depth: Option<FinishDepth>,
) -> Vec<u8> {
    let inputs = FinishInputs {
        depth,
        ..FinishInputs::default()
    };
    shot_with(device, scale, finish, inputs)
}

/// [`shot`] over `inputs`.
pub(super) fn shot_with(
    device: &RenderDevice,
    scale: RenderScale,
    (finish, tint): (Option<DayFinish>, Option<PostTint>),
    inputs: FinishInputs,
) -> Vec<u8> {
    let mut target = OffscreenTarget::with_depth_aa_scaled(device, EXTENT, AntiAlias::None, scale)
        .expect("a target");
    target.set_day_finish(finish);
    target.set_finish_inputs(inputs);
    target.set_tint(tint);
    let mut builder = target.begin_command_buffer().expect("a command buffer");
    target
        .begin(&mut builder, [0.42, 0.47, 0.36, 1.0])
        .expect("the pass begins");
    // The second five on the ground of `half_sky`, one of them near black; a
    // world drawn at half the size has no room for them.
    let [width, _] = scale.world_extent(EXTENT, u32::MAX);
    let blocks: [([u32; 2], [f32; 4]); 10] = [
        ([2, 2], [0.62, 0.55, 0.40, 1.0]),
        ([6, 2], [0.12, 0.16, 0.22, 1.0]),
        ([2, 7], [0.93, 0.90, 0.71, 1.0]),
        ([9, 8], [0.75, 0.15, 0.10, 1.0]),
        ([7, 11], [0.31, 0.52, 0.18, 1.0]),
        ([18, 3], [0.12, 0.16, 0.22, 1.0]),
        ([22, 4], [0.93, 0.90, 0.71, 1.0]),
        ([27, 9], [0.04, 0.05, 0.03, 1.0]),
        ([19, 17], [0.75, 0.15, 0.10, 1.0]),
        ([25, 24], [0.31, 0.52, 0.18, 1.0]),
    ];
    for (offset, colour) in blocks.into_iter().filter(|([x, _], _)| x + 3 <= width) {
        let clear = ClearAttachment::Color {
            color_attachment: 0,
            clear_value: colour.into(),
        };
        let rect = ClearRect {
            offset,
            extent: [3, 3],
            array_layers: 0..1,
        };
        builder
            .clear_attachments([clear].into_iter().collect(), [rect].into_iter().collect())
            .expect("a block");
    }
    target.finish(builder).expect("read back")
}

pub(super) fn texels(pixels: &[u8]) -> Vec<Texel> {
    pixels
        .as_chunks::<4>()
        .0
        .iter()
        .map(|&[r, g, b, _]| [r, g, b].map(|v| f32::from(v) / 255.0))
        .collect()
}

pub(super) fn brightness([r, g, b]: Texel) -> f32 {
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

pub(super) fn smooth(low: f32, high: f32, v: f32) -> f32 {
    let t = ((v - low) / (high - low)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The source's `sharpen` of one channel and its four neighbours.
fn sharpened(c: f32, around: [f32; 4], strength: f32) -> f32 {
    let low = around.into_iter().fold(c, f32::min);
    let high = around.into_iter().fold(c, f32::max);
    let room = (low.min(1.0 - high) / high.max(0.0001)).clamp(0.0, 1.0);
    let weight = room.sqrt() * -0.2 * strength;
    ((around.iter().sum::<f32>() * weight + c) / (1.0 + 4.0 * weight)).clamp(0.0, 1.0)
}

/// The source's `grade`.
fn graded(c: Texel, [exposure, contrast, vibrance, warmth]: [f32; 4]) -> Texel {
    let c = c.map(|v| v * exposure);
    let c = c.map(|v| v + contrast * (v - 0.5) * v * (1.0 - v));
    let lum = brightness(c);
    let spread = c.into_iter().fold(f32::MIN, f32::max) - c.into_iter().fold(f32::MAX, f32::min);
    let more = 1.0 + vibrance * (1.0 - spread.clamp(0.0, 1.0));
    let light = smooth(0.35, 0.9, lum);
    let dark = 1.0 - smooth(0.1, 0.55, lum);
    let [r, g, b] = c.map(|v| lum + (v - lum) * more);
    [
        r * (1.0 + warmth * (light * 0.8 - dark * 0.25)),
        g * (1.0 + warmth * light * 0.18),
        b * (1.0 + warmth * (dark * 0.3 - light * 0.6)),
    ]
}

/// The source's finish of a whole picture.
fn expected(picture: &[Texel], finish: DayFinish) -> Vec<Texel> {
    let [w, h] = EXTENT.map(|side| usize::try_from(side).unwrap_or(0));
    let at = |x: usize, y: usize| {
        picture
            .chunks(w)
            .nth(y.min(h - 1))
            .and_then(|row| row.get(x.min(w - 1)))
            .copied()
            .unwrap_or_default()
    };
    (0..h)
        .flat_map(|y| (0..w).map(move |x| (x, y)))
        .map(|(x, y)| {
            let around = [
                at(x, y.saturating_sub(1)),
                at(x, y + 1),
                at(x + 1, y),
                at(x.saturating_sub(1), y),
            ];
            let mut c = at(x, y);
            for (channel, v) in c.iter_mut().enumerate() {
                let near = around.map(|n| n.get(channel).copied().unwrap_or_default());
                *v = sharpened(*v, near, finish.sharpen);
            }
            finish.grade.map_or(c, |grade| graded(c, grade))
        })
        .collect()
}

/// The largest difference of any channel, in 255ths.
pub(super) fn apart(a: &[Texel], b: &[Texel]) -> f32 {
    assert_eq!(a.len(), b.len());
    a.iter()
        .flatten()
        .zip(b.iter().flatten())
        .map(|(a, b)| (a.clamp(0.0, 1.0) - b.clamp(0.0, 1.0)).abs() * 255.0)
        .fold(0.0, f32::max)
}

/// Each part alone and both together are the source's; a world drawn at half
/// the size is sharpened half as much.
///
/// Fails when any constant of `day_finish.frag` or the order of its two parts
/// changes, with a neighbour half a pixel off, or with no `scale` in the pass.
#[test]
fn the_finish_is_gwtoolboxs() {
    let Some(device) = device_or_skip("the day's finish") else {
        return;
    };
    let plain = texels(&shot(&device, RenderScale::Off, None, None));
    let strong = [1.1, 0.9, 0.6, 0.4];
    for (sharpen, grade) in [
        (0.3, None),
        (1.0, None),
        (0.0, Some(GRADE)),
        (0.0, Some(strong)),
        (1.0, Some(strong)),
    ] {
        let finish = DayFinish {
            sharpen,
            grade,
            paint: None,
            air: None,
            glow: 0.0,
            light: 0.0,
        };
        let got = texels(&shot(&device, RenderScale::Off, Some(finish), None));
        let off = apart(&got, &expected(&plain, finish));
        assert!(off <= 1.01, "{finish:?}: {off} off");
        assert!(apart(&got, &plain) > 1.5, "{finish:?} changes nothing");
    }

    let plain = texels(&shot(&device, RenderScale::X50, None, None));
    let full = DayFinish {
        sharpen: 1.0,
        grade: None,
        paint: None,
        air: None,
        glow: 0.0,
        light: 0.0,
    };
    let half = DayFinish {
        sharpen: 0.5,
        ..full
    };
    let got = texels(&shot(&device, RenderScale::X50, Some(full), None));
    let off = apart(&got, &expected(&plain, half));
    assert!(off <= 1.01, "at 50 %: {off} off");
}

/// Settings that change nothing change no byte.
///
/// Fails when the colour is clamped to 0.8, or graded by a constant.
#[test]
fn neutral_settings_copy_the_frame() {
    let Some(device) = device_or_skip("the neutral finish") else {
        return;
    };
    let neutral = DayFinish {
        sharpen: 0.0,
        grade: Some([1.0, 0.0, 0.0, 0.0]),
        paint: None,
        air: None,
        glow: 0.0,
        light: 0.0,
    };
    for scale in [RenderScale::Off, RenderScale::X50, RenderScale::X200] {
        let plain = shot(&device, scale, None, None);
        assert_eq!(
            shot(&device, scale, Some(neutral), None),
            plain,
            "{scale:?}"
        );
    }
}

/// The client's tint is drawn after the finish: a dead player's world is grey
/// with it too.
///
/// Fails when the finish gets no tint, or tints before the grade.
#[test]
fn the_death_tint_survives_the_finish() {
    let Some(device) = device_or_skip("the finish under the death tint") else {
        return;
    };
    let finish = DayFinish {
        sharpen: 0.3,
        // Warm enough to colour a grey.
        grade: Some([1.0, 0.12, 0.02, 0.4]),
        paint: None,
        air: None,
        glow: 0.0,
        light: 0.0,
    };
    let grey = PostTint {
        saturation: 0.0,
        colour: [0.0; 4],
    };
    let pixels = shot(&device, RenderScale::Off, Some(finish), Some(grey));
    for &[r, g, b, _] in pixels.as_chunks::<4>().0 {
        assert!(r.abs_diff(g) <= 1 && g.abs_diff(b) <= 1, "{r} {g} {b}");
    }
    let tinted = shot(&device, RenderScale::Off, None, Some(grey));
    assert_ne!(pixels, tinted, "the finish is drawn under it");
}

/// An image of `side` by `side` `texels`.
fn picture(
    device: &RenderDevice,
    side: u32,
    texels: &[u8],
) -> std::sync::Arc<vulkano::image::view::ImageView> {
    let target = OffscreenTarget::new(device, EXTENT).expect("a target");
    let mut builder = target.begin_command_buffer().expect("a command buffer");
    let mips = crate::texture::MipChain::Single;
    let view = crate::texture::upload_rgba8(device, &mut builder, side, side, texels, mips)
        .expect("a picture");
    target
        .begin(&mut builder, [0.0; 4])
        .expect("the pass begins");
    target.finish(builder).expect("the upload");
    view
}

/// The glow is laid over the sharpened picture, sky and ground, after the
/// hour has painted it, so it keeps its colour, and before the grading, each
/// pixel its own; without one the picture is as before.
///
/// Fails when added instead of laid over, or laid before the sharpening, before
/// the paint, or after the grading.
#[test]
fn the_glow_lies_between_the_hours_light_and_the_grading() {
    let Some(device) = device_or_skip("the glow in the finish") else {
        return;
    };
    let plain = texels(&shot(&device, RenderScale::Off, None, None));
    // Brighter to the right and down.
    let bytes: Vec<u8> = (0..32_u8)
        .flat_map(|y| (0..32_u8).flat_map(move |x| [6 * x, 3 * y, x, 255]))
        .collect();
    let glow = picture(&device, 32, &bytes);
    let over = |under: &[Texel]| -> Vec<Texel> {
        let glow = texels(&bytes);
        let laid = |(&[r, g, b], [gr, gg, gb]): (&Texel, Texel)| {
            [
                gr + r * (1.0 - gr),
                gg + g * (1.0 - gg),
                gb + b * (1.0 - gb),
            ]
        };
        under.iter().zip(glow).map(laid).collect()
    };
    let alone = DayFinish {
        sharpen: 0.0,
        grade: None,
        paint: None,
        air: None,
        glow: 0.8,
        light: 0.0,
    };
    let both = DayFinish {
        sharpen: 1.0,
        grade: Some([1.1, 0.9, 0.6, 0.4]),
        ..alone
    };
    for finish in [alone, both] {
        let shot = |glow| {
            let inputs = FinishInputs {
                glow,
                ..FinishInputs::default()
            };
            let finish = (Some(finish), None);
            texels(&shot_with(&device, RenderScale::Off, finish, inputs))
        };
        let sharp = DayFinish {
            grade: None,
            ..finish
        };
        let graded = DayFinish {
            sharpen: 0.0,
            ..finish
        };
        let want = expected(&over(&expected(&plain, sharp)), graded);
        let off = apart(&shot(Some(glow.clone())), &want);
        assert!(off <= 1.01, "{finish:?}: {off} off");
        let off = apart(&shot(None), &expected(&plain, finish));
        assert!(off <= 1.01, "{finish:?}, no glow: {off} off");
    }

    let paint = [[0.95, 0.80, 0.65, 0.95], [0.3, 0.9, 0.2, 1.0], [1.0; 4]];
    let inputs = FinishInputs {
        depth: Some(half_sky(&device, 32, seen(&looking([1.0, 0.0, 0.0]), 1.0))),
        glow: Some(glow),
        ..FinishInputs::default()
    };
    let finish = DayFinish {
        paint: Some(paint),
        ..alone
    };
    let got = shot_with(&device, RenderScale::Off, (Some(finish), None), inputs);
    let painted: Vec<Texel> = plain
        .iter()
        .zip(0..)
        .map(|(&c, at)| {
            if at % 32 < 16 {
                return c;
            }
            looked(c, ([0.0; 3], 1.0), paint, |c| c)
        })
        .collect();
    let off = apart(&texels(&got), &over(&painted));
    assert!(off <= 1.01, "painted: {off} off");
}

/// A prepass drawn into the `drawn` corner of a 64 x 64 image: the ground,
/// and sky over the left half. The rest of the image is sky.
pub(super) fn half_sky(device: &RenderDevice, drawn: u32, seen: AirView) -> FinishDepth {
    let ground = |x: u32, y: u32| (drawn / 2..drawn).contains(&x) && y < drawn;
    let texels: Vec<u8> = (0..64)
        .flat_map(|y| (0..64).map(move |x| (x, y)))
        .flat_map(|(x, y)| [if ground(x, y) { 200 } else { 255 }; 4])
        .collect();
    let side = f32::from(u16::try_from(drawn).unwrap_or(0));
    FinishDepth {
        view: picture(device, 64, &texels),
        cloth: None,
        sampler: crate::texture::linear_clamped_sampler(device).expect("a sampler"),
        size: [side; 2],
        seen,
    }
}

/// The source's `paintLight`, of a colour whose brightness was `lum`.
pub(super) fn painted(c: Texel, lum: f32, [day, warmth, night, strength]: [f32; 4]) -> Texel {
    let lum = lum.clamp(0.0, 1.0);
    let middle = 4.0 * lum * (1.0 - lum);
    let own = brightness(c);
    let low = smooth(0.10, 0.71, lum);
    let mix = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let channel = |v: f32, edge: [f32; 2], sun: [f32; 2], moon: f32| {
        let mut out = v + (v - own) * 0.20 * day;
        out += warmth
            * (1.0 - night)
            * middle
            * mix(edge[0], edge[1], low)
            * (1.0 - v.clamp(0.0, 1.0));
        out += day * (1.0 - warmth) * middle * (sun[0] + sun[1] * lum);
        out += night * middle * moon;
        mix(v, out, strength)
    };
    let [r, g, b] = c;
    [
        channel(r, [0.087, 0.32], [-0.024, 0.056], -0.011),
        channel(g, [-0.016, 0.107], [0.045, 0.009], 0.005),
        channel(b, [0.134, -0.084], [0.02, -0.062], 0.028),
    ]
}

/// `c` seen through fogs that add `veil` and leave `clear` of it: what stands
/// behind them greyed, painted and put through `haze`, but for the share that
/// is brighter than `white`.
pub(super) fn looked(
    c: Texel,
    (veil, clear): (Texel, f32),
    [[lr, lg, lb, keep], hour, [wr, wg, wb, _]]: [[f32; 4]; 3],
    haze: impl Fn(Texel) -> Texel,
) -> Texel {
    let ([r, g, b], [vr, vg, vb]) = (c, veil);
    let behind = |v: f32, veil: f32| (v - veil).max(0.0) / clear.max(0.001);
    let bare = [behind(r, vr), behind(g, vg), behind(b, vb)];
    let [br, bg, bb] = bare;
    let n = [br / lr, bg / lg, bb / lb];
    let [nr, ng, nb] = n;
    let lum = brightness(n);
    let lamp = smooth(0.6, 2.0, (nr / wr).max(ng / wg).max(nb / wb));
    let [gr, gg, gb] = n.map(|v| lum + (v - lum) * keep);
    let [pr, pg, pb] = haze(painted([gr * lr, gg * lg, gb * lb], lum, hour));
    let share = clear * (1.0 - lamp);
    [
        r + (pr - br) * share,
        g + (pg - bg) * share,
        b + (pb - bb) * share,
    ]
}

/// **What keeps its colour is not finished**, by how much of a pixel it
/// covers, and only inside its rectangle: past that its picture is old.
///
/// Fails when the picture is not handed over, is read everywhere, or is mixed
/// in before the grading.
#[test]
fn what_keeps_its_colour_is_not_finished() {
    let Some(device) = device_or_skip("what keeps its colour in the finish") else {
        return;
    };
    let finish = DayFinish {
        sharpen: 1.0,
        grade: Some([0.6, 0.9, 0.6, 0.4]),
        paint: None,
        air: None,
        glow: 0.0,
        light: 0.0,
    };
    let plain = texels(&shot(&device, RenderScale::Off, None, None));
    let finished = expected(&plain, finish);
    // None, half and all of a pixel, in columns; its colour does not matter.
    let covers = |x: usize| [0_u8, 128, 255][x % 3];
    let bytes: Vec<u8> = (0..32 * 32)
        .flat_map(|at| [200, 0, 90, covers(at % 32)])
        .collect();
    let kept =
        crate::marker_layer::KeptColours::new(picture(&device, 32, &bytes), [[8, 4], [24, 20]]);
    let inputs = FinishInputs {
        kept: Some(kept),
        ..FinishInputs::default()
    };
    let got = texels(&shot_with(
        &device,
        RenderScale::Off,
        (Some(finish), None),
        inputs,
    ));
    let want: Vec<Texel> = plain
        .iter()
        .zip(&finished)
        .enumerate()
        .map(|(at, (own, finished))| {
            let (x, y) = (at % 32, at / 32);
            let inside = (8..24).contains(&x) && (4..20).contains(&y);
            let share = if inside {
                f32::from(covers(x)) / 255.0
            } else {
                0.0
            };
            std::array::from_fn(|c| {
                let finished = finished[c].clamp(0.0, 1.0);
                finished + (own[c] - finished) * share
            })
        })
        .collect();
    let off = apart(&got, &want);
    assert!(off <= 1.01, "{off} off");
    let off = apart(&got, &finished);
    assert!(
        off > 10.0,
        "the finish changes what it does not keep: {off}"
    );
}

/// The ground is painted as the source paints it and loses its share of
/// colour; the sky beside it changes in no byte, sharpened neither; what is
/// brighter than the hour makes white keeps its colour, and so does the fog in
/// front of a pixel; and with no depth nothing is painted. A prepass larger
/// than the picture (a render scale) or smaller is read at the picture's own
/// places.
///
/// Fails with any constant of `paint` changed, `lum` taken from the darkened
/// colour, the sky test dropped, no `lamp`, `white` left out of it, or the
/// pixel's own number as the texel.
#[test]
fn the_ground_is_painted_and_the_sky_is_not() {
    let Some(device) = device_or_skip("the painted light") else {
        return;
    };
    let plain = shot(&device, RenderScale::Off, None, None);
    let finish = |paint: [[f32; 4]; 3]| DayFinish {
        sharpen: 0.0,
        grade: None,
        paint: Some(paint),
        air: None,
        glow: 0.0,
        light: 0.0,
    };
    let day = [1.0, 1.0, 1.0, 0.9];
    let dusk = [0.95, 0.80, 0.65, 0.95];
    // So bright a night that only the red block is well over its light.
    let night = [0.52, 0.93, 1.1, 0.34];
    let moon = [1.2, 1.35, 1.45, 0.0];
    let view = looking([1.0, 0.0, 0.0]);
    // Every prepass size with the first paint; reading it does not depend on
    // the paint.
    let mut sizes = 3;
    for (light, hour, white, clear) in [
        (day, [1.0, 0.0, 0.0, 0.8], [1.0; 4], 1.0),
        (dusk, [0.3, 0.9, 0.2, 1.0], [1.0; 4], 1.0),
        (night, [0.0, 0.0, 1.0, 0.7], [1.0; 4], 1.0),
        (night, [0.0, 0.0, 1.0, 0.7], moon, 1.0),
        (night, [0.0, 0.0, 1.0, 0.0], moon, 0.4),
    ] {
        let paint = [light, hour, white];
        let seen = seen(&view, clear);
        let [_, [fr, fg, fb, _]] = seen.map_fog;
        let veil = [fr, fg, fb].map(|v| v * (1.0 - clear));
        let want: Vec<Texel> = texels(&plain)
            .into_iter()
            .map(|c| looked(c, (veil, clear), paint, |c| c))
            .collect();
        for drawn in [32, 64, 16].into_iter().take(sizes) {
            let got = shot_over(
                &device,
                RenderScale::Off,
                (Some(finish(paint)), None),
                Some(half_sky(&device, drawn, seen)),
            );
            let got = texels(&got);
            let was = texels(&plain);
            for (((row, was), want), y) in got
                .chunks(32)
                .zip(was.chunks(32))
                .zip(want.chunks(32))
                .zip(0..)
            {
                let ((sky, ground), (sky_was, _), (_, want)) =
                    (row.split_at(16), was.split_at(16), want.split_at(16));
                assert_eq!(sky, sky_was, "the sky of row {y}, {drawn} drawn");
                let off = apart(ground, want);
                assert!(off <= 1.01, "{paint:?} {drawn}, row {y}: {off} off");
            }
        }
        let none = shot(&device, RenderScale::Off, Some(finish(paint)), None);
        assert_eq!(none, plain, "no depth, no paint");
        sizes = 1;
    }

    let sharp = DayFinish {
        sharpen: 1.0,
        grade: None,
        paint: None,
        air: None,
        glow: 0.0,
        light: 0.0,
    };
    let all = texels(&shot(&device, RenderScale::Off, Some(sharp), None));
    let got = texels(&shot_over(
        &device,
        RenderScale::Off,
        (Some(sharp), None),
        Some(half_sky(&device, 32, seen(&view, 1.0))),
    ));
    let was = texels(&plain);
    for ((got, was), all) in got.chunks(32).zip(was.chunks(32)).zip(all.chunks(32)) {
        let ((sky, ground), (sky_was, _), (_, sharpened)) =
            (got.split_at(16), was.split_at(16), all.split_at(16));
        assert_eq!(sky, sky_was, "the sky is not sharpened");
        assert_eq!(ground, sharpened, "the ground is");
    }
}
