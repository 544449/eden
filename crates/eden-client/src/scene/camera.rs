//! Chapter 1's login camera: a director camera on the chapter's track model.
//!
//! The client loads the track (386737) and loops its sequence `0x300016bd`. It
//! takes this camera only on the login screen; every other mode, character select
//! included, draws the orbit camera. Each frame it animates the track by the
//! frame's time step and turns director camera 0's position at the track's
//! sequence time into the view ([`eden_assets::pregame::track_view`]); the fov is
//! the camera's own.
//!
//! Chapters 2–4 have no camera (`SceneDesc::camera` is `None`).

use eden_assets::map::MapChunks;
use eden_assets::model::{
    DIRECTOR_CAMERA_CHUNK_ID, DirectorCamera, SKELETON_CHUNK_ID, SequencePlayback, Skeleton,
    parse_director_cameras,
};
use eden_store::AssetSource;

use crate::geometry::fetch_runtime_form;

/// The director camera's id.
const CAMERA_ID: u32 = 0;

/// The track sequence's flags: none, so the clip loops.
const TRACK_FLAGS: u32 = 0;

/// A chapter's login camera, playing.
#[derive(Clone, Debug)]
pub struct DirectorTrack {
    camera: DirectorCamera,
    play: SequencePlayback,
}

/// One frame's view: `(eye, target, fov_y_radians)`, game world space.
pub type DirectorView = ([f32; 3], [f32; 3], f32);

impl DirectorTrack {
    /// Advances the track by `seconds`, in ticks of 1/100000 s
    /// (`eden_assets::model::pose`).
    pub fn advance(&mut self, seconds: f32) {
        self.play.advance(ticks(seconds), TRACK_FLAGS);
    }

    /// The view at the track's current time.
    #[must_use]
    pub fn view(&self) -> DirectorView {
        let tick = self.play.tick();
        let (eye, target) = eden_assets::pregame::track_view(self.camera.position_at(tick));
        (eye, target, self.camera.fov_at(tick))
    }
}

/// The time step in ticks, truncated, as the client does.
fn ticks(seconds: f32) -> i32 {
    #[expect(clippy::cast_possible_truncation, reason = "the client's (long)")]
    let t = (seconds * 100_000.0) as i32;
    t
}

/// `chapter_pref`'s login camera at the start of its sequence, or `None` for
/// a chapter without one, or (logged) when the track will not load.
#[must_use]
pub fn director_track(source: &dyn AssetSource, chapter_pref: u32) -> Option<DirectorTrack> {
    let camera = crate::scene::pregame_scene(chapter_pref).camera?;
    let file_id = camera.track_model;
    let loaded = fetch_runtime_form(source, file_id)
        .map_err(|error| error.to_string())
        .and_then(|bytes| track(&bytes, camera.track_sequence));
    match loaded {
        Ok(track) => Some(track),
        Err(error) => {
            tracing::warn!(file_id, %error, "no director camera; the orbit draws login");
            None
        }
    }
}

fn track(bytes: &[u8], sequence: u32) -> Result<DirectorTrack, String> {
    let chunks = MapChunks::parse(bytes).map_err(|_| "not an FFNA container".to_owned())?;
    let find = |id: u32| {
        chunks
            .iter()
            .find(|c| c.id.raw() == id)
            .map(|c| c.bytes)
            .ok_or_else(|| format!("no chunk {id}"))
    };
    let camera = parse_director_cameras(find(DIRECTOR_CAMERA_CHUNK_ID)?)
        .map_err(|error| error.to_string())?
        .into_iter()
        .find(|c| c.id == CAMERA_ID)
        .ok_or_else(|| "no camera 0".to_owned())?;
    let skeleton = Skeleton::parse(find(SKELETON_CHUNK_ID)?).map_err(|error| error.to_string())?;
    let index = crate::agent_model::deformer::sequence_by_id(&skeleton, sequence)
        .ok_or_else(|| format!("no sequence {sequence:#x}"))?;
    let play = skeleton
        .sequence(index)
        .and_then(|s| SequencePlayback::start(s, TRACK_FLAGS))
        .ok_or_else(|| format!("sequence {sequence:#x} will not play"))?;
    Ok(DirectorTrack { camera, play })
}

#[cfg(test)]
mod tests {
    use super::{director_track, ticks};
    use crate::scene::CHAPTER_PREFS;

    #[test]
    fn a_time_step_truncates_to_ticks() {
        assert_eq!(ticks(1.0), 100_000);
        assert_eq!(ticks(0.016_666_668), 1666);
        assert_eq!(ticks(-0.5), -50_000);
    }

    /// Chapter 1's login camera out of the retail archive: it starts at
    /// the track sequence's start (4 s), looks along `-Y` from 35 units up,
    /// at 75 degrees, and loops back after the 20 s clip. Chapters 2–4 have
    /// none. Skipped (and says so) without `EDEN_GAME_DAT`.
    ///
    /// Fails on a camera read at the wrong time (0 instead of the sequence's
    /// start), a sign error in `track_view`, or a clip that does not loop.
    #[test]
    fn chapter_one_has_a_looping_login_camera() {
        let Some(path) = crate::retail_dat::game_dat() else {
            return;
        };
        let Ok(chain) = eden_store::bootstrap_legacy_archive(std::path::Path::new(&path)) else {
            // `EDEN_REQUIRE_GAME_DAT=1` turns the skip into a failure.
            assert!(
                std::env::var_os("EDEN_REQUIRE_GAME_DAT").is_none_or(|v| v != "1"),
                "EDEN_REQUIRE_GAME_DAT=1 and the retail archive is not reachable"
            );
            println!("SKIPPED -- NOT A PASS: the archive will not open");
            return;
        };
        let source = chain.source();
        for &pref in &CHAPTER_PREFS[1..] {
            assert!(director_track(source.as_ref(), pref).is_none(), "{pref}");
        }
        let mut track = director_track(source.as_ref(), CHAPTER_PREFS[0]).expect("chapter 1");
        let (eye, target, fov) = track.view();
        assert!((fov.to_degrees() - 75.0).abs() < 1e-3, "{fov}");
        assert!((target[1] - (eye[1] - 1.0)).abs() < 1e-4);
        // The track's sequence starts at 4 s; read at tick 0 it would be
        // (10.82, 209.48, -35.49).
        assert!(
            eye.iter()
                .zip([20.644, 190.841, -35.49])
                .all(|(a, b)| (a - b).abs() < 0.01),
            "{eye:?}"
        );
        let first = eye;
        track.advance(20.0);
        let (again, _, _) = track.view();
        assert!(
            first.iter().zip(again).all(|(a, b)| (a - b).abs() < 1e-3),
            "{first:?} then {again:?}"
        );
        track.advance(5.0);
        let (moved, _, _) = track.view();
        assert!(
            first.iter().zip(moved).any(|(a, b)| (a - b).abs() > 0.5),
            "{first:?} then {moved:?}"
        );
    }
}
