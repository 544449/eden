#![allow(
    clippy::float_cmp,
    clippy::indexing_slicing,
    clippy::cast_precision_loss
)]

use super::{MarkerFrame, PUSH_FLOATS, colour_vec4, push_block};
use crate::terrain::pass::CameraRelative;

/// The submodel colour reaches the shader as `rgba` in 0..=1 from
/// `0xAARRGGBB`.
#[test]
fn the_colour_is_argb_unpacked_to_rgba() {
    assert_eq!(colour_vec4(0xFF00_FF00), [0.0, 1.0, 0.0, 1.0]);
    assert_eq!(colour_vec4(0x80FF_0000), [1.0, 0.0, 0.0, 128.0 / 255.0]);
}

/// The push block is the layout both stages declare: matrix, eye + pad,
/// colour.
#[test]
fn the_push_block_is_the_layout_both_shader_stages_declare() {
    let mut view_proj = [[0.0_f32; 4]; 4];
    for (i, v) in view_proj.iter_mut().flatten().enumerate() {
        *v = i as f32;
    }
    let frame = MarkerFrame::new(
        CameraRelative::new(view_proj, [100.0, 200.0, 300.0]),
        &crate::light::TerrainEnv::UNLIT,
    );
    let block = push_block(0xFF00_00FF, &frame);
    assert_eq!(block.len(), PUSH_FLOATS);
    assert_eq!(
        block[..16],
        (0..16).map(|i| i as f32).collect::<Vec<_>>()[..]
    );
    assert_eq!(block[16..20], [100.0, 200.0, 300.0, 0.0]);
    assert_eq!(block[20..24], [0.0, 0.0, 1.0, 1.0]);
}

/// **The pixels the markers cover**: the box round those on the frame, cut to
/// it, a pixel more to each side; none for one off it or behind the eye, all
/// of the frame for one that reaches past the eye.
///
/// Fails when the frame's far side is not asked for, a marker behind the eye is
/// counted, or one past it is left out.
#[test]
fn the_markers_area_is_what_they_cover_of_the_frame() {
    use super::{Marker, MarkerTexture, MarkerVertex, area_of};
    // Looks along +x: x right is the world's y, y down its z; w is x.
    let camera = CameraRelative::new(
        [
            [0.0, 0.0, 0.0, 1.0],
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 0.0, 0.0],
        ],
        [10.0, 0.0, 0.0],
    );
    let marker = |corners: &[[f32; 3]]| Marker {
        texture: MarkerTexture::Bar,
        argb: 0,
        vertices: corners
            .iter()
            .map(|&position| MarkerVertex {
                position,
                ..MarkerVertex::default()
            })
            .collect(),
        indices: vec![0, 1, 2],
    };
    let area = |markers: &[Marker]| area_of(markers, &camera, [200, 100]);
    // 10 from the eye, 1 to a side is a tenth of half the frame.
    let middle = marker(&[[20.0, -1.0, -1.0], [20.0, 1.0, -1.0], [20.0, 1.0, 1.0]]);
    let left = marker(&[[20.0, -11.0, 2.0], [20.0, -9.0, 2.0], [20.0, -9.0, 4.0]]);
    let off = marker(&[[20.0, 12.0, 0.0], [20.0, 14.0, 0.0], [20.0, 14.0, 1.0]]);
    let behind = marker(&[[5.0, 0.0, 0.0], [5.0, 1.0, 0.0], [5.0, 1.0, 1.0]]);
    let past = marker(&[[5.0, 0.0, 0.0], [20.0, 1.0, 0.0], [20.0, 1.0, 1.0]]);
    let near = |got: Option<crate::marker_layer::Area>, want: [[u32; 2]; 2]| {
        let got = got.expect("on the frame");
        let far = got.iter().flatten().zip(want.iter().flatten());
        assert!(
            far.clone().all(|(a, b)| a.abs_diff(*b) <= 1),
            "{got:?} for {want:?}"
        );
    };
    near(area(std::slice::from_ref(&middle)), [[89, 44], [111, 56]]);
    near(area(std::slice::from_ref(&left)), [[0, 59], [11, 71]]);
    near(
        area(&[middle.clone(), left, off.clone(), behind.clone()]),
        [[0, 44], [111, 71]],
    );
    assert_eq!(area(&[off, behind]), None);
    assert_eq!(area(&[]), None);
    assert_eq!(area(&[middle, past]), Some([[0, 0], [200, 100]]));
}
