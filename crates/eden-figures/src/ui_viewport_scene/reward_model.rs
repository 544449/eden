//! The reward screen's 3-D model
//! (the quest-complete frame; the rules
//! are `eden_client::qol::reward_screen`'s, the frame
//! `eden_ui::game::reward_screen`'s), and the cipher window's case on the
//! same path ([`Stage::Cipher`]; `eden_client::book`'s cipher constants,
//! the frame `eden_ui::game::book::cipher`'s).
//!
//! | here | the client |
//! |---|---|
//! | [`build_reward`]: the model at the origin | the model created at the origin |
//! | [`sequence_index`] | the first sequence with the id, else the table's first |
//! | the length (timer 0) | the sequence's ticks × 1e-5 |
//! | [`Stage::rig`] | the reward screen: a white light of intensity 1 along `{1, −1, 1}`, white ambient 0.5; the cipher: white × 0.75 along `{1, −1, −1}`, ambient white × 0.1 |
//! | [`RewardModel::sounds`] | the model's animation plays its sequence's placed sounds as any model's, at the origin; the reward screen's are sound scripts of the categories `ui` and `effects`, whose voices play flat |
//! | [`RewardModel::animate`] | eye [`Stage::eye`] on the origin, up `−Z`, fov [`Stage::fov`] across the frame's diagonal (`fov_y`), far 1000, a depth clear, no haze, the model animated by the frame's time |
//!
//! **Eden's**: the model is built off the frame (`super::doll_worker`), so
//! it and timer 0 start when it arrives, not with the message; the far plane
//! is the scene's fitted one, not 1000 (the model sits 250 from the eye);
//! the fallback tbl id for a sequence the model lacks is not tried (the
//! three models hold theirs: `eden_client::qol::reward_screen` retail
//! test). Assumed: the 3-D model control's projection type is the reward
//! screen's (type 0).

use eden_client::agent_model::{AgentModel, ModelKey, ModelSound};
use eden_client::qol::reward_screen::{EYE, FOV, LIGHT_AMBIENT, LIGHT_DIRECTION, SEQUENCE_FLAGS};
use eden_render::light::{DirectionalLight, LightRig, rig_uniform_from_scene};
use eden_render::ui_viewport::{BuiltScene, SceneBuilder, UiViewports};
use eden_render::{RenderError, SceneCamera, ScenePose};
use eden_ui::game::ViewportId;
use eden_ui::game::reward_screen::REWARD_MODEL;

use super::GAME_UP;
use super::doll_motion::DollMotion;

/// The camera before the first frame's aspect: a 16:9 screen.
const FIRST_ASPECT: f32 = 16.0 / 9.0;

/// [`Stage::scale`] for the cipher (OURS).
const CIPHER_SCALE: f32 = 4.0;

/// Which frame shows the model: its scene, eye, fov and light.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// The reward screen ([`REWARD_MODEL`]).
    Reward,
    /// The cipher window's case (`eden_ui::game::book::cipher::MODEL_VIEWPORT`).
    Cipher,
}

impl Stage {
    /// The scene the model shows in.
    pub const fn viewport(self) -> ViewportId {
        match self {
            Self::Reward => REWARD_MODEL,
            Self::Cipher => eden_ui::game::book::cipher::MODEL_VIEWPORT,
        }
    }

    /// The model's and the eye's scale: Eden's scenes clip nearer than the
    /// client's near plane (`eden_render::camera::CLIENT_Z_NEAR`, 46.9), so
    /// the cipher's case, `39.5` from its eye, is drawn [`CIPHER_SCALE`]
    /// times larger from an eye as much farther: the same picture.
    pub const fn scale(self) -> f32 {
        match self {
            Self::Reward => 1.0,
            Self::Cipher => CIPHER_SCALE,
        }
    }

    /// The eye, on the origin (× [`Self::scale`]).
    pub fn eye(self) -> [f32; 3] {
        let eye = match self {
            Self::Reward => EYE,
            Self::Cipher => eden_client::book::CIPHER_EYE,
        };
        eye.map(|v| v * self.scale())
    }

    /// The projection's fov (across the frame's diagonal).
    pub const fn fov(self) -> f32 {
        match self {
            Self::Reward => FOV,
            Self::Cipher => eden_client::book::CIPHER_FOV,
        }
    }

    /// The light: one white key over white ambient.
    pub fn rig(self) -> LightRig {
        let (intensity, direction, ambient) = match self {
            Self::Reward => (1.0, LIGHT_DIRECTION, LIGHT_AMBIENT),
            Self::Cipher => (
                eden_client::book::CIPHER_LIGHT,
                eden_client::book::CIPHER_LIGHT_DIRECTION,
                eden_client::book::CIPHER_AMBIENT,
            ),
        };
        rig_uniform_from_scene(
            &[DirectionalLight {
                colour: [1.0; 3],
                intensity,
                direction,
            }],
            [ambient; 3],
        )
    }
}

/// The vertical fov for `fov` across a frame of `aspect` (`w / h`):
/// the client takes it across the diagonal (as `super::portrait_fov_y`).
pub fn fov_y_of(fov: f32, aspect: f32) -> f32 {
    super::doll::doll_fov_y(fov, Some(aspect))
}

/// [`fov_y_of`] for the reward screen's [`FOV`].
#[cfg(any(test, feature = "test-support"))]
pub fn fov_y(aspect: f32) -> f32 {
    fov_y_of(FOV, aspect)
}

/// The index `id` selects in a table of sequence `ids`: the first with `id`, else
/// the first (`None`: no sequences).
pub fn sequence_index(ids: &[u32], id: u32) -> Option<u32> {
    eden_client::agent_model::link::link_sequence(ids, Some(id)).and_then(|i| u32::try_from(i).ok())
}

/// The model's scene, built off the frame, for [`RewardModel::show`].
#[derive(Debug)]
pub struct BuiltReward {
    scene: BuiltScene,
    motion: Option<DollMotion>,
    /// The sequence's length (timer 0); `None` without one.
    seconds: Option<f32>,
    stage: Stage,
}

/// `model` (its key, for its agent) at the origin playing `sequence`
/// (none: standing still), under `stage`'s camera and light.
///
/// # Errors
///
/// A GPU condition (`SceneBuilder::scene`).
pub fn build_reward(
    builder: &SceneBuilder,
    (key, model): (ModelKey, AgentModel),
    sequence: Option<u32>,
    stage: Stage,
) -> Result<BuiltReward, RenderError> {
    let ids: Vec<u32> = model.skeleton().map_or_else(Vec::new, |s| {
        (0..s.sequence_count())
            .filter_map(|i| {
                s.sequence(i)
                    .map(eden_client::agent_model::ghost::Sequence::id)
            })
            .collect()
    });
    let index = sequence.and_then(|sequence| sequence_index(&ids, sequence));
    let seconds = index.and_then(|i| model.sequence_seconds(i));
    let camera = SceneCamera {
        up: GAME_UP,
        axis: [0.0, 1.0, 0.0],
        fov_y_radians: fov_y_of(stage.fov(), FIRST_ASPECT),
    };
    let mut parts = Vec::new();
    let mut uploads = None;
    let scene = builder.scene(camera, stage.rig(), |scene| {
        let mut loads = crate::doll_draw::DollUploads::new(scene);
        parts = crate::doll_draw::load_doll_model_parts(scene, &mut loads, &model, stage.scale())?;
        uploads = Some(loads);
        scene.set_pose(Some(ScenePose {
            eye: stage.eye(),
            target: [0.0; 3],
        }));
        scene.prepare_pipelines()?;
        Ok(())
    })?;
    let motion = uploads.and_then(|uploads| {
        DollMotion::single(
            ((key, model, parts), uploads),
            index,
            SEQUENCE_FLAGS,
            stage.scale(),
        )
    });
    Ok(BuiltReward {
        scene,
        motion,
        seconds,
        stage,
    })
}

/// The shown model: its clock.
#[derive(Debug)]
pub struct RewardModel {
    motion: Option<DollMotion>,
    moved: Option<std::time::Instant>,
    stage: Stage,
    /// The placed sounds the reward screen's steps reached, until they are
    /// taken.
    pub sounds: Vec<ModelSound>,
}

impl RewardModel {
    /// Puts `built` in its stage's scene, replacing any there; with
    /// its sequence's length (timer 0).
    pub fn show(viewports: &mut UiViewports, built: BuiltReward) -> (Self, Option<f32>) {
        viewports.show_scene(built.stage.viewport().0, built.scene);
        let model = Self {
            motion: built.motion,
            moved: None,
            stage: built.stage,
            sounds: Vec::new(),
        };
        (model, built.seconds)
    }

    /// The reward screen's, of no model, with `sounds` reached.
    #[cfg(any(test, feature = "test-support"))]
    pub const fn with_sounds(sounds: Vec<ModelSound>) -> Self {
        Self {
            motion: None,
            moved: None,
            stage: Stage::Reward,
            sounds,
        }
    }

    /// One frame: the fov for the frame's `aspect`, then the model animate by
    /// the time since the last call (none on the first) and the pose.
    pub fn animate(&mut self, viewports: &mut UiViewports, aspect: f32) {
        let now = std::time::Instant::now();
        let dt = self
            .moved
            .map_or(0.0, |then| now.duration_since(then).as_secs_f32());
        self.moved = Some(now);
        self.step(viewports, aspect, dt);
    }

    /// [`Self::animate`] by `dt` seconds.
    pub fn step(&mut self, viewports: &mut UiViewports, aspect: f32, dt: f32) {
        let Some(scene) = viewports.scene(self.stage.viewport().0) else {
            return;
        };
        if aspect.is_finite() && aspect > 0.0 {
            scene.set_fov_y_radians(fov_y_of(self.stage.fov(), aspect));
        }
        if let Some(motion) = self.motion.as_mut() {
            motion.advance(dt);
            if self.stage == Stage::Reward {
                self.sounds.extend_from_slice(motion.sounds());
            }
            motion.pose(scene);
        }
    }

    /// The model closed (timer 0, or a new message): `stage`'s scene goes.
    pub fn close(viewports: &mut UiViewports, stage: Stage) {
        let _ = viewports.remove(stage.viewport().0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The first sequence with the id, else the table's first; a 16:9 screen
    /// sees [`FOV`] across its diagonal (a narrower vertical fov), a wider one
    /// clamps at 16:9. Fails on the last of a run, `None` for a missing id, or
    /// the fov taken as vertical.
    #[test]
    fn the_sequence_is_the_ids_first_and_the_fov_the_diagonals() {
        let ids = [0x1111, 0x35e6_ae29, 0x35e6_ae29, 0xd089_81e2];
        assert_eq!(sequence_index(&ids, 0x35e6_ae29), Some(1));
        assert_eq!(sequence_index(&ids, 0xd089_81e2), Some(3));
        assert_eq!(sequence_index(&ids, 0x2222), Some(0));
        assert_eq!(sequence_index(&[], 0x2222), None);
        let v = fov_y(16.0 / 9.0);
        let k = ((16.0_f32 / 9.0).powi(2) + 1.0).sqrt();
        assert!(((v * 0.5).tan() * k - (FOV * 0.5).tan()).abs() < 1e-5);
        assert!(v < FOV);
        assert!((fov_y(3.0) - v).abs() < 1e-6, "clamped at 16:9");
    }
}
