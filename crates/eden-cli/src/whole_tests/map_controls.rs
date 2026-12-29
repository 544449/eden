//! From `map_controls/tests.rs`.

#![allow(clippy::expect_used, clippy::indexing_slicing, reason = "a test")]

use eden_render::controls::Orbit;

use crate::map_controls::frame_on;

/// The opening framing the glide tests start from.
fn opening() -> Orbit {
    frame_on([-1000.0, -1000.0, -200.0], [1000.0, 1000.0, 200.0]).expect("a framing")
}

/// A frame drawn at a non-default field of view (the Options camera FOV at
/// 90°). The glide unprojecting at that FOV puts an off-centre pixel's point
/// back where it was and centres it; at the default `FOV_Y` (the bug) it
/// misses. Fails if `pick_point_at` ignores its FOV, or `on_depth` does not use
/// the FOV `on_input` stored.
#[test]
fn the_glide_unprojects_at_the_field_of_view_the_frame_was_drawn_with() {
    let orbit = opening();
    let extent = [800, 600];
    let drawn = crate::options::camera_fov_y(90);
    let pixel = [100, 450];
    let view = crate::map_controls::pick_view_at(&orbit, extent, drawn);
    let (eye, dir) =
        eden_render::camera::view_ray(&view, [100.0, 450.0], [800.0, 600.0]).expect("a ray");
    let truth = [0, 1, 2].map(|k| dir[k].mul_add(1000.0, eye[k]));
    let (error, ndc) =
        crate::map_controls::glide_check((&orbit, drawn, drawn), extent, pixel, truth)
            .expect("checked");
    assert!(error < 1.0, "at the drawn FOV the point is {error} off");
    assert!(
        ndc[0].abs() < 1e-3 && ndc[1].abs() < 1e-3,
        "centred: {ndc:?}"
    );
    let (wrong, _) = crate::map_controls::glide_check(
        (&orbit, drawn, crate::map_controls::FOV_Y),
        extent,
        pixel,
        truth,
    )
    .expect("checked");
    assert!(wrong > 10.0, "the default FOV misses by {wrong}");
}
