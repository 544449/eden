#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    clippy::arithmetic_side_effects,
    clippy::integer_division,
    reason = "test fixtures: small pictures of small scenes"
)]

use vulkano::command_buffer::CopyImageToBufferInfo;

use super::{
    fires::tests::{SIZE, half, inverse, ray, run, times, upload},
    *,
};

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a.iter().zip(b).map(|(a, b)| a * b).sum()
}

/// A flat card: its middle and the vectors to two of its edges. The eye is at 0
/// and looks along +y; up is -z.
struct Card([f32; 3], [f32; 3], [f32; 3]);

impl Card {
    /// How far along `dir` the eye sees it.
    fn seen(&self, dir: [f32; 3]) -> Option<f32> {
        let Self(at, u, v) = *self;
        let normal = [
            u[1] * v[2] - u[2] * v[1],
            u[2] * v[0] - u[0] * v[2],
            u[0] * v[1] - u[1] * v[0],
        ];
        let t = dot(at, normal) / dot(dir, normal);
        let from: [f32; 3] = std::array::from_fn(|k| dir[k] * t - at[k]);
        let inside = [u, v].iter().all(|e| dot(from, *e).abs() <= dot(*e, *e));
        (t > 0.0 && inside).then_some(t)
    }
}

/// What the march leaves of the sun over `cards`: a value per texel that shows
/// one, with which.
fn lit(device: &RenderDevice, cards: &[Card], toward: [f32; 3]) -> Vec<(usize, [u32; 2], f32)> {
    let view = crate::camera::camera(
        [0.0; 3],
        [0.0, 100.0, 0.0],
        [0.0, 0.0, -1.0],
        0.8,
        4.0 / 3.0,
        1.0,
        12_000.0,
    )
    .expect("a camera");
    let camera = CameraRelative::new(view.view_projection().cols, [0.0; 3]);
    let inverse = inverse(&camera);
    let (mut depth, mut shows) = (Vec::new(), Vec::new());
    for y in 0..SIZE[1] {
        for x in 0..SIZE[0] {
            let dir = ray(&inverse, [x, y]);
            let seen = cards.iter().map(|c| c.seen(dir)).enumerate();
            let near = seen
                .filter_map(|(card, t)| Some((card, t?)))
                .min_by(|a, b| a.1.total_cmp(&b.1));
            let d = near.map_or(1.0, |(_, t)| {
                let [px, py, pz] = dir.map(|v| v * t);
                let clip = times(&camera.view_proj, [px, py, pz, 1.0]);
                clip[2] / clip[3]
            });
            depth.push(d.to_le_bytes());
            shows.push(near.map(|(card, _)| card));
        }
    }
    let depth = upload(device, Format::R32_SFLOAT, &depth);
    let (mask, framebuffer, subpass) =
        mask_target(device, SIZE, ImageUsage::TRANSFER_SRC).expect("a mask");
    let pipeline = march_pipeline(device, subpass).expect("the march");
    let wh = SIZE.map(|v| v as f32);
    let toward = normalize(widen(toward)).expect("a direction").map(narrow);
    let block = MarchUniform::new([camera.view_proj, inverse], toward, wh, (STEPS, STRENGTH));
    let block = crate::shadow::resources::host_uniform(device, block).expect("the numbers");
    let set = DescriptorSet::new(
        device.descriptor_set_allocator(),
        Arc::clone(&pipeline.layout().set_layouts()[0]),
        [
            WriteDescriptorSet::buffer(0, block),
            WriteDescriptorSet::image_view_sampler(
                1,
                depth,
                crate::shadow::resources::plain_sampler(device).expect("a sampler"),
            ),
        ],
        [],
    )
    .expect("the set");
    let read = crate::host_buffer::read_back::<[u16; 4]>(
        device.memory_allocator(),
        SIZE.map(u64::from).iter().product(),
        "a readback buffer",
    )
    .expect("a readback buffer");
    run(device, |builder| {
        // As the prepass before it left it.
        builder.set_depth_bias(0.0, 0.0, 0.0).expect("no bias");
        march(builder, &framebuffer, &pipeline, &set, (SIZE, wh)).expect("records");
        let copy = CopyImageToBufferInfo::image_buffer(Arc::clone(mask.image()), read.clone());
        builder.copy_image_to_buffer(copy).expect("copies");
    });
    let texels = read.read().expect("read back");
    let texel = |i: usize| [i as u32 % SIZE[0], i as u32 / SIZE[0]];
    (0..)
        .zip(shows.iter().zip(texels.iter()))
        .filter_map(|(i, (card, t))| Some(((*card)?, texel(i), half(t[0]))))
        .collect()
}

/// **A leaf lit from behind is as bright in its middle as at its edges**: the
/// side seen is turned from the sun, so nothing in front of it takes the light.
/// Lit from the front it is bright too, and a card just before a wall still
/// darkens the wall beside it.
///
/// Fails when the march starts behind the leaf itself, or takes no shadow.
#[test]
fn a_leaf_lit_from_behind_has_no_dark_middle() {
    let Some(device) = crate::gpu_tests::device_or_skip("a leaf lit from behind") else {
        return;
    };
    let leaf = [Card([0.0, 100.0, 0.0], [20.0, 0.0, 0.0], [0.0, 6.0, 12.0])];
    for toward in [[0.0, 1.0, -1.0], [0.3, 1.0, -0.2], [0.0, -1.0, -1.0]] {
        let texels = lit(&device, &leaf, toward);
        assert!(texels.len() > 1000, "{}", texels.len());
        let dark = texels.iter().filter(|t| t.2 < 1.0).count();
        assert_eq!(dark, 0, "of {} with the sun at {toward:?}", texels.len());
    }
    let wall = [
        Card([0.0, 100.0, 0.0], [30.0, 0.0, 0.0], [0.0, 0.0, 30.0]),
        Card([0.0, 96.0, -5.5], [10.0, 0.0, 0.0], [0.0, 0.0, 2.5]),
    ];
    let texels = lit(&device, &wall, [0.0, -1.0, -1.0]);
    let middle = SIZE[0] / 2;
    let column: Vec<f32> = texels
        .iter()
        .filter(|(card, at, _)| *card == 0 && at[0] == middle && at[1] > SIZE[1] / 2 - 8)
        .map(|t| t.2)
        .collect();
    let dark = column.iter().filter(|v| **v < 0.3).count();
    assert!((3..12).contains(&dark), "under the card: {column:?}");
    assert!(column[column.len() / 2..].iter().all(|v| *v >= 1.0));
}
