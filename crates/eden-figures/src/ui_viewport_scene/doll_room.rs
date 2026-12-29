//! The zoomed-out doll kept clear of its window's buttons (**OURS**).
//!
//! The client frames every doll alike: 34 above the feet, 52° across the
//! frame. A tall character's head then stands behind the button above it.
//! [`Figure::view`] moves that view up or down until the figure stands in the
//! free part of its frame, and opens it only where the figure is taller than
//! that part. A figure that already fits keeps the client's view.
//!
//! The figure is taken as it stands, seen from where the doll is turned to: a
//! head turned nearer to the eye is drawn larger, and the view gives way as
//! the turn goes on, without a jump.

use super::camera::EYE_DISTANCE;
use super::camera::EYE_HORIZONTAL_AT_0;
use super::camera::EYE_RISE_AT_0;
use super::camera::FOV_AT_0;
use super::camera::TARGET_RISE_AT_0;
use super::{Bounds, RestView, doll_fov_y};

/// The widest view a figure is given, radians; a room it does not fill then
/// keeps the figure as well as it can.
const MAX_FOV: f32 = 2.6;
/// What is left free at both ends of the room, a share of the frame's
/// height: the figure is taken at its idle's start, and breathing moves its
/// head up to 0.002 of the frame from there.
const IDLE_SWAY: f32 = 0.004;
/// Halvings of the search for the narrowest view that fits.
const FOV_STEPS: u32 = 24;

/// A doll's points as it stands, at its built scale, from the upright axis
/// the camera turns about (−Z is up).
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Figure(Vec<[f32; 3]>);

impl Figure {
    /// The figure of `points`, whose camera frames `bounds`.
    pub(super) fn of((min, max): Bounds, mut points: Vec<[f32; 3]>) -> Self {
        points.retain(|p| p.iter().all(|v| v.is_finite()));
        for point in &mut points {
            point[0] -= f32::midpoint(min[0], max[0]);
            point[1] -= f32::midpoint(min[1], max[1]);
        }
        Self(points)
    }

    /// The zoom-0 view that keeps the figure, drawn at `ratio` times its
    /// built scale and seen from `yaw`, inside `room` (`[top, bottom]` shares of the frame's
    /// height) of a frame `aspect` wide for its height; `None` where the
    /// client's view does so already. `bounds` are the figure's at the built
    /// scale, as the camera frames them.
    pub(super) fn view(
        &self,
        (min, max): Bounds,
        (ratio, yaw): (f32, f32),
        room: [f32; 2],
        aspect: Option<f32>,
    ) -> Option<RestView> {
        let room = [room[0] + IDLE_SWAY, room[1] - IDLE_SWAY];
        if self.0.is_empty() || room[0] >= room[1] {
            return None;
        }
        let feet = max[2] * ratio;
        let rises = |fov: f32| self.rises(feet, (ratio, yaw), room, doll_fov_y(fov, aspect));
        let mut fov = FOV_AT_0;
        let [mut least, mut most] = rises(fov);
        if least <= 0.0 && most >= 0.0 {
            return None;
        }
        if least > most {
            let (mut narrow, mut wide) = (fov, MAX_FOV);
            for _ in 0..FOV_STEPS {
                let middle = f32::midpoint(narrow, wide);
                let [low, high] = rises(middle);
                if low > high {
                    narrow = middle;
                } else {
                    wide = middle;
                }
            }
            fov = wide;
            [least, most] = rises(fov);
        }
        let rise = if least > most {
            f32::midpoint(least, most)
        } else {
            0.0_f32.clamp(least, most)
        };
        Some(RestView {
            target: [
                f32::midpoint(min[0], max[0]) * ratio,
                f32::midpoint(min[1], max[1]) * ratio,
                feet + TARGET_RISE_AT_0 - rise,
            ],
            fov,
        })
    }

    /// How far up the client's view may move with the figure in `room`,
    /// `[least, most]`: less leaves its top above the room, more its bottom
    /// below it (`least > most`: it is too tall for a view `fov_y` high).
    fn rises(&self, feet: f32, (ratio, yaw): (f32, f32), room: [f32; 2], fov_y: f32) -> [f32; 2] {
        let reach = EYE_DISTANCE * EYE_HORIZONTAL_AT_0;
        let eye = feet + TARGET_RISE_AT_0 + EYE_RISE_AT_0;
        let down = (-EYE_RISE_AT_0).atan2(reach);
        // The slope of the sight line through a share of the frame's height.
        let slope = |share: f32| (((1.0 - 2.0 * share) * (fov_y * 0.5).tan()).atan() - down).tan();
        let [top, bottom] = room.map(slope);
        let mut rises = [f32::NEG_INFINITY, f32::INFINITY];
        let (s, c) = yaw.sin_cos();
        for &[x, y, z] in &self.0 {
            let depth = reach - (x * c + y * s) * ratio;
            let over = eye - z * ratio;
            rises[0] = rises[0].max(over - top * depth);
            rises[1] = rises[1].min(over - bottom * depth);
        }
        rises
    }
}

#[cfg(test)]
mod tests {
    use super::super::DollCamera;
    use super::super::doll::rescaled_frame;
    use super::{Bounds, Figure, RestView, doll_fov_y};

    /// The free part of a frame 200 by 295 with a button over each end.
    const ROOM: [f32; 2] = [0.08, 0.95];
    const ASPECT: f32 = 200.0 / 295.0;
    const FRONT: f32 = std::f32::consts::FRAC_PI_2;

    /// A figure `height` high, its head 6 before the axis it turns on.
    fn figure(height: f32) -> (Bounds, Figure) {
        let bounds = ([-15.0, -8.0, -height], [15.0, 8.0, 0.0]);
        let points = vec![[0.0, 6.0, -height], [-6.0, 5.0, 0.0], [6.0, -5.0, 0.0]];
        (bounds, Figure::of(bounds, points))
    }

    /// The shares of the frame the figure's points stand at, least and most,
    /// through the camera the doll draws with.
    fn stands(
        (bounds, figure): &(Bounds, Figure),
        yaw: f32,
        rest: Option<RestView>,
        ratio: f32,
    ) -> [f32; 2] {
        let camera = DollCamera {
            yaw,
            rest,
            ..DollCamera::default()
        };
        let (pose, fov) = rescaled_frame(camera, *bounds, ratio);
        let half = (doll_fov_y(fov, Some(ASPECT)) * 0.5).tan();
        let ahead: [f32; 3] = std::array::from_fn(|i| pose.target[i] - pose.eye[i]);
        let flat = ahead[0].hypot(ahead[1]);
        let long = flat.hypot(ahead[2]);
        let (sin, cos) = (ahead[2] / long, flat / long);
        figure
            .0
            .iter()
            .fold([f32::MAX, f32::MIN], |[low, high], p| {
                let out =
                    ((p[0] - pose.eye[0]) * ahead[0] + (p[1] - pose.eye[1]) * ahead[1]) / flat;
                let down = p[2] - pose.eye[2];
                let share = 0.5 + 0.5 * (down * cos - out * sin) / (out * cos + down * sin) / half;
                [low.min(share), high.max(share)]
            })
    }

    /// A figure that fits keeps the client's view; one whose head alone is
    /// covered moves and is drawn as large as before; one taller than the
    /// room is drawn smaller, to fill it. **Fails if** a fitting figure
    /// moves, or a covered one is made smaller than it must be.
    #[test]
    fn a_figure_moves_first_and_shrinks_only_when_it_must() {
        let view = |f: &(Bounds, Figure)| f.1.view(f.0, (1.0, FRONT), ROOM, Some(ASPECT));
        assert_eq!(view(&figure(60.0)), None, "the client's view shows it");
        let covered = figure(72.0);
        assert!(stands(&covered, FRONT, None, 1.0)[0] < ROOM[0]);
        let moved = view(&covered).expect("moved");
        assert_eq!(moved.fov.to_bits(), super::FOV_AT_0.to_bits());
        let [low, high] = stands(&covered, FRONT, Some(moved), 1.0);
        assert!(low >= ROOM[0] && high <= ROOM[1], "{low}..{high}");
        let tall = figure(95.0);
        let opened = view(&tall).expect("opened");
        assert!(opened.fov > super::FOV_AT_0);
        let [low, high] = stands(&tall, FRONT, Some(opened), 1.0);
        assert!((ROOM[0]..ROOM[0] + 0.01).contains(&low), "{low}");
        assert!(high <= ROOM[1] && high > ROOM[1] - 0.01, "{high}");
    }

    /// Turned any way and drawn at another height, the figure stays in the
    /// room, and a small turn moves the view a little. **Fails if** the fit
    /// is the front's alone, or the view jumps while the doll is dragged.
    #[test]
    fn a_turned_figure_stays_in_the_room_without_a_jump() {
        const STEP: f32 = std::f32::consts::TAU / 360.0;
        let tall = figure(80.0);
        let ratio = 1.1;
        let mut last: Option<[f32; 2]> = None;
        for degree in 0..=360u16 {
            let yaw = FRONT + f32::from(degree) * STEP;
            let view = tall
                .1
                .view(tall.0, (ratio, yaw), ROOM, Some(ASPECT))
                .expect("a tall figure");
            let [low, high] = stands(&tall, yaw, Some(view), ratio);
            assert!(low >= ROOM[0] && high <= ROOM[1], "{degree}: {low}..{high}");
            let now = [view.target[2], view.fov];
            if let Some(last) = last {
                assert!((now[0] - last[0]).abs() < 0.3, "{degree}: {last:?} {now:?}");
                assert!(
                    (now[1] - last[1]).abs() < 0.01,
                    "{degree}: {last:?} {now:?}"
                );
            }
            last = Some(now);
        }
    }
}
