//! The client's per-voice EAX source update rules.

use eden_math::Vec3;

use super::{OcclusionFrame, RAYS_PER_FRAME, Shelf, SightRay, VoiceOcclusion, occluded_level};

/// A wall `share` of the way along every ray (`None`: no wall).
struct Wall(Option<f32>, u32);

impl SightRay for Wall {
    fn hit_fraction(&mut self, _from: Vec3, _to: Vec3, mask: u32) -> Option<f32> {
        assert_eq!(mask, 0x1c, "both hull classes and terrain");
        self.1 = self.1.saturating_add(1);
        self.0
    }
}

fn frame(sight: &mut Wall, now_ms: u32, dt_ms: u32) -> OcclusionFrame<'_> {
    OcclusionFrame {
        sight,
        listener: Vec3::new(0.0, 0.0, 120.0),
        now_ms,
        dt_ms,
        quality: 3,
        rays: 0,
        rng: 1,
    }
}

const FAR: Vec3 = Vec3::new(1000.0, 0.0, 0.0);

#[test]
fn a_wall_in_the_first_75_percent_occludes_at_once_then_ramps() {
    let mut wall = Wall(Some(0.5), 0);
    let mut v = VoiceOcclusion::default();
    let mb = v.step(FAR, &mut frame(&mut wall, 0, 16));
    let level = occluded_level(1000.0 * 1000.0);
    assert!((level - 0.3944).abs() < 1.0e-3, "{level}");
    assert_eq!(
        mb,
        crate::mixer::range_to_millibels(level),
        "the first test snaps"
    );
    // The wall goes; the next test is 1.5..2.0 s on, the level ramps at 0.5/s.
    wall.0 = None;
    let before = v.step(FAR, &mut frame(&mut wall, 1000, 1000));
    assert_eq!(before, mb, "not due before 1.5 s");
    v.step(FAR, &mut frame(&mut wall, 2000, 1000));
    let after = v.step(FAR, &mut frame(&mut wall, 2400, 400));
    assert!(after > mb, "{after} ramps toward 0 from {mb}");
}

#[test]
fn a_wall_near_the_source_and_a_close_source_do_not_occlude() {
    let mut wall = Wall(Some(0.8), 0);
    assert_eq!(
        VoiceOcclusion::default().step(FAR, &mut frame(&mut wall, 0, 16)),
        0
    );
    let mut wall = Wall(Some(0.1), 0);
    let near = Vec3::new(200.0, 0.0, 0.0);
    assert_eq!(
        VoiceOcclusion::default().step(near, &mut frame(&mut wall, 0, 16)),
        0
    );
    assert_eq!(wall.1, 0, "within 240 units no ray is cast");
}

#[test]
fn low_quality_casts_no_ray() {
    let mut wall = Wall(Some(0.1), 0);
    let mut f = frame(&mut wall, 0, 16);
    f.quality = 2;
    assert_eq!(VoiceOcclusion::default().step(FAR, &mut f), 0);
    assert_eq!(wall.1, 0);
}

#[test]
fn a_frame_casts_at_most_three_rays_after_the_first_tests() {
    let mut wall = Wall(Some(0.1), 0);
    let mut voices = [VoiceOcclusion::default(); 5];
    let mut f = frame(&mut wall, 0, 16);
    for v in &mut voices {
        v.step(FAR, &mut f);
    }
    assert_eq!(f.rays, 5, "first tests are exempt");
    let mut f = frame(&mut wall, 10_000, 16);
    for v in &mut voices {
        v.step(FAR, &mut f);
    }
    assert_eq!(f.rays, RAYS_PER_FRAME);
}

#[test]
fn the_shelf_cuts_highs_more_than_lows() {
    let (lf, hf) = Shelf::gains(-1000);
    assert!((hf - 10_f32.powf(-0.5)).abs() < 1.0e-4);
    assert!(lf > hf && lf < 1.0, "{lf} {hf}");
    assert_eq!(Shelf::gains(0), (1.0, 1.0));
}
