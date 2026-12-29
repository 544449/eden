#![allow(
    clippy::float_cmp,
    reason = "the matrix maps the rectangle's corners exactly"
)]

use super::*;

/// Applies `m` (column-major) to `(dx, dy, dz, 1)`; returns `(ndc x, ndc y)`.
fn ndc(m: [[f32; 4]; 4], d: [f32; 3]) -> [f32; 2] {
    let v = [d[0], d[1], d[2], 1.0];
    let row = |r: usize| -> f32 {
        m.iter()
            .zip(v)
            .map(|(column, x)| column.get(r).copied().unwrap_or(0.0) * x)
            .sum()
    };
    [row(0) / row(3), row(1) / row(3)]
}

/// The overlay's uv at ground offset `d` from the feet ([`accurate_push`]'s
/// texgen), and the silhouette's texture uv at the same ground point: equal
/// up to the client's 1 % inset.
#[test]
fn the_silhouette_lands_where_the_overlay_samples_it() {
    let rect = [-30.0, -30.0, 130.0, 30.0];
    let cot = 1.0;
    let m = silhouette_matrix(rect, cot);
    for d in [[-30.0, -30.0], [130.0, 30.0], [50.0, 0.0], [0.0, 10.0]] {
        let [x, y] = ndc(m, [d[0], d[1], 0.0]);
        let tex = [f32::midpoint(x, 1.0), f32::midpoint(y, 1.0)];
        let overlay = [0.5 + (d[0] - 50.0) / 160.0, 0.5 - d[1] / 60.0];
        for (t, o) in tex.iter().zip(overlay) {
            assert!(
                (t - (SURFACE_INSET + SURFACE_SPAN * o)).abs() < 1e-5,
                "{d:?}: {tex:?} vs {overlay:?}"
            );
        }
    }
}

/// A point 100 above the feet (`dz = −100`, up is `−Z`) falls where the
/// ground 100 · cot along `+X` is: the sun's slant.
#[test]
fn a_height_falls_along_plus_x_by_its_cotangent() {
    let rect = [-30.0, -30.0, 230.0, 30.0];
    let m = silhouette_matrix(rect, 2.0);
    let high = ndc(m, [0.0, 0.0, -100.0]);
    let ground = ndc(m, [200.0, 0.0, 0.0]);
    assert!((high[0] - ground[0]).abs() < 1e-5, "{high:?} vs {ground:?}");
    assert!((high[1] - ground[1]).abs() < 1e-5);
}

#[test]
fn tiles_pack_the_atlas_and_refuse_past_it() {
    assert_eq!(tile_origin(0, 256), Some([0, 0]));
    assert_eq!(tile_origin(9, 256), Some([256, 256]));
    assert_eq!(tile_origin(31, 256), Some([1792, 768]));
    assert_eq!(tile_origin(32, 256), None, "Ultra's 32 fill it");
    assert_eq!(tile_origin(8, 128), Some([1024, 0]));
    assert_eq!(tile_origin(0, 0), None);
}

/// **The shadow overlay culls CCW**, as the ring: every overlay's material
/// flags are `0x40`. Fails with `CullMode::None`. The state is read back from
/// the built pipeline.
#[test]
fn the_overlay_pipeline_culls_ccw_like_the_ring() {
    use vulkano::pipeline::graphics::rasterization::{CullMode, FrontFace};
    let Some(device) = crate::gpu_tests::device_or_skip("the shadow overlay's cull") else {
        return;
    };
    let target = crate::OffscreenTarget::with_depth(&device, [8, 8]).expect("a target with depth");
    let pass = AgentShadowPass::new(&device, target.subpass()).expect("the shadow pass builds");
    let state = pass.pipeline.rasterization_state();
    assert_eq!(state.cull_mode, CullMode::Back);
    assert_eq!(state.front_face, FrontFace::Clockwise);
}
