//! One figure in a window: loaded, posed, turned and zoomed.

use std::collections::BTreeMap;

use eden_client::CharacterGeometry;
use eden_render::ui_viewport::{BuiltScene, SceneBuilder, UiViewports};
use eden_render::{RenderError, Scene, SceneCamera, ScenePose, Subject};
use eden_ui::game::{ViewportEvent, ViewportId};

use super::camera::{DollCamera, FOV_AT_0, RestView};
use super::decode::load_character;
use super::portrait::{FIT_CYLINDER, PointFrame, process_zoom, zoom_points, zoom_preset};
use super::{Bounds, DOLL, GAME_UP, doll_motion, doll_room};

/// A doll scene's framing: the game's up, the eye on `+Y`, 52° at zoom 0.
pub(super) const DOLL_FRAMING: SceneCamera = SceneCamera {
    up: GAME_UP,
    axis: [0.0, 1.0, 0.0],
    fov_y_radians: FOV_AT_0,
};

/// Loads `character` (or the placeholder) into a doll's `scene`, builds its
/// pipelines with the load, not by the first frame, and frames the character: its bounds.
pub(super) fn load_doll(
    scene: &mut Scene,
    character: Option<&CharacterGeometry>,
) -> Result<Option<Bounds>, RenderError> {
    load_character(scene, character, "the doll")?;
    scene.prepare_pipelines()?;
    scene.frame_on(Some(Subject::Character));
    Ok(scene.subject_bounds(Subject::Character))
}

/// A doll scene loaded off the frame ([`build_model_doll`]), for [`Doll::show`].
#[derive(Debug)]
pub struct BuiltDoll {
    pub(super) scene: BuiltScene,
    bounds: Option<Bounds>,
    /// The model's [`ZOOM_POINTS`] where it has them.
    points: BTreeMap<u32, PointFrame>,
    /// Cylinder slot 1 `[radius, top, bottom]` at the built scale, the
    /// zoom step's fit without a sphere.
    cylinder: Option<[f32; 3]>,
    /// The model scale it was built at.
    scale: f32,
    /// Its animation, cloth and weapons, run every frame
    /// ([`doll_motion`]); `None` for the placeholder.
    pub(super) motion: Option<doll_motion::DollMotion>,
    /// The figure as it stands, for [`Doll::set_room`].
    figure: doll_room::Figure,
}

/// [`Doll::load_at`]'s scene, loaded by `builder` on this thread (the doll
/// worker's): the subject as the world loads it (`model`, `None` for the
/// placeholder) at `scale`, framed by its bounds. Its parts draw with the world agent pass's
/// per-part states (`agent_view::load_doll_model`).
///
/// With its links' items (`links`, their models `link_models` by
/// `doll_motion::link_key`) drawn in hand and its animation, cloth and
/// weapons run every frame ([`doll_motion::DollMotion`]). The camera frames
/// the subject alone, at rest. With its costume auras (`aura_models`, each its
/// model file and model), linked as the world links them (**OURS**,
/// `doll_motion`'s module docs).
///
/// # Errors
///
/// As [`Doll::load`].
pub fn build_model_doll(
    builder: &SceneBuilder,
    subject: Option<(
        eden_client::agent_model::ModelKey,
        eden_client::agent_model::AgentModel,
    )>,
    (links, link_models): (
        &eden_client::agent_model::link::Links,
        Vec<(
            eden_client::agent_model::ModelKey,
            eden_client::agent_model::AgentModel,
        )>,
    ),
    aura_models: Vec<(u32, eden_client::agent_model::AgentModel)>,
    scale: f32,
) -> Result<BuiltDoll, RenderError> {
    let mut bounds = None;
    let mut subject_parts = Vec::new();
    let mut link_parts = Vec::new();
    let mut aura_parts = Vec::new();
    let mut uploads = None;
    let scene = builder.scene(DOLL_FRAMING, DollCamera::default().rig(), |scene| {
        let mut loads = crate::doll_draw::DollUploads::new(scene);
        match subject.as_ref() {
            Some((_, model)) => {
                subject_parts =
                    crate::doll_draw::load_doll_model_parts(scene, &mut loads, model, scale)?;
            }
            None => load_character(scene, None, "the doll")?,
        }
        scene.frame_on(Some(Subject::Character));
        bounds = scene.subject_bounds(Subject::Character);
        if subject.is_some() {
            for (link, item) in doll_motion::drawn_links(links) {
                let key = doll_motion::link_key(&item);
                if let Some((_, model)) = link_models.iter().find(|(k, _)| *k == key) {
                    let parts =
                        crate::doll_draw::load_doll_model_parts(scene, &mut loads, model, 1.0)?;
                    link_parts.push((link, item, parts));
                }
            }
            for (i, (_, model)) in aura_models.iter().enumerate() {
                let parts = crate::doll_draw::load_doll_model_parts(scene, &mut loads, model, 1.0)?;
                aura_parts.push((i, parts));
            }
        }
        uploads = Some(loads);
        scene.prepare_pipelines()?;
        Ok(())
    })?;
    // `load_doll_model`'s placement.
    let placement = eden_client::agent_model::Placement {
        position: [0.0; 3],
        facing: [0.0, 1.0],
        scale,
    };
    let points = subject
        .as_ref()
        .map_or_else(BTreeMap::new, |(_, m)| zoom_points(m, &placement));
    let cylinder = subject
        .as_ref()
        .and_then(|(_, m)| m.bounding_cylinder(FIT_CYLINDER))
        .map(|c| c.map(|v| v * scale));
    let motion = subject.zip(uploads).and_then(|((key, model), uploads)| {
        doll_motion::DollMotion::new(
            doll_motion::DollParts {
                subject: (key, model, subject_parts),
                links: link_parts,
                models: link_models,
                auras: aura_models
                    .into_iter()
                    .zip(aura_parts)
                    .map(|((file, model), (_, parts))| (file, model, parts))
                    .collect(),
                uploads,
            },
            links,
            scale,
        )
    });
    let figure = bounds
        .zip(motion.as_ref())
        .map_or_else(doll_room::Figure::default, |(bounds, motion)| {
            doll_room::Figure::of(bounds, motion.subject_vertices())
        });
    Ok(BuiltDoll {
        scene,
        bounds,
        points,
        cylinder,
        scale,
        motion,
        figure,
    })
}

/// A shot's pre-roll step rate ([`Doll::animate`] under `EDEN_ANIM_T`).
const SHOT_STEPS_PER_SECOND: f32 = 30.0;

/// The doll: its camera, and what it frames.
#[derive(Debug)]
pub struct Doll {
    /// The viewport scene it draws into: the pregame demo's [`DOLL`], or the
    /// in-world Inventory dialog's (`eden_ui::game::inventory::equipment::
    /// INVENTORY_DOLL`, the game view's doll again).
    pub(super) id: ViewportId,
    camera: DollCamera,
    bounds: Option<Bounds>,
    /// The model's preset points ([`BuiltDoll::points`]).
    points: BTreeMap<u32, PointFrame>,
    /// Cylinder slot 1 at the built scale ([`BuiltDoll::cylinder`]).
    cylinder: Option<[f32; 3]>,
    /// The scale the scene was built at ([`BuiltDoll::scale`]) and the one
    /// it is drawn at ([`Doll::set_scale`]).
    built_scale: f32,
    scale: f32,
    /// Its animation, cloth and weapons ([`BuiltDoll::motion`]), and
    /// when they last moved ([`Doll::animate`]).
    pub(super) motion: Option<doll_motion::DollMotion>,
    pub(super) moved: Option<std::time::Instant>,
    /// Its slot's `w / h` ([`Doll::set_aspect`]); `None`: the fov is taken
    /// as vertical.
    aspect: Option<f32>,
    /// The figure ([`BuiltDoll::figure`]), the part of its frame free for it
    /// ([`Doll::set_room`]), and the zoom-0 view that keeps it there where
    /// the client's does not.
    figure: doll_room::Figure,
    room: Option<[f32; 2]>,
    roomy: Option<RestView>,
}

/// The doll's vertical field of view for the client's `fov`, which runs across
/// the frame's diagonal (as `portrait_fov_y`), `aspect` its `w / h`.
pub fn doll_fov_y(fov: f32, aspect: Option<f32>) -> f32 {
    let k = aspect
        .and_then(|a| eden_render::camera::PerspectiveType::FitDiagonal.focal_scale(a))
        .unwrap_or(1.0);
    2.0 * ((fov * 0.5).tan() / k).atan()
}

/// [`DollCamera::frame`] for a model built at one scale and drawn at `ratio`
/// times it about its feet: the camera framing the scaled model, divided by
/// `ratio`. A model scaled about the origin seen from `pose` is the unscaled
/// one seen from `pose / ratio` at the same fov (directions, so the lights and
/// the view vectors, are unchanged), so the scale is the camera uniform's on
/// the next frame, not a rebuild.
pub(super) fn rescaled_frame(
    camera: DollCamera,
    (min, max): Bounds,
    ratio: f32,
) -> (ScenePose, f32) {
    let ratio = if ratio.is_finite() && ratio > 0.0 {
        ratio
    } else {
        1.0
    };
    let (pose, fov) = camera.frame((min.map(|v| v * ratio), max.map(|v| v * ratio)));
    let pose = ScenePose {
        eye: pose.eye.map(|v| v / ratio),
        target: pose.target.map(|v| v / ratio),
    };
    (pose, fov)
}

/// The seconds a doll last `moved` at moves on `now`: none on its first step,
/// which poses it whether or not it is `drawn`; `None` for one not drawn, whose
/// time passes all the same, so that it goes on from its pose when it is again.
pub(super) fn step_of(
    moved: &mut Option<std::time::Instant>,
    now: std::time::Instant,
    drawn: bool,
) -> Option<f32> {
    let Some(then) = moved.replace(now) else {
        return Some(0.0);
    };
    drawn.then(|| now.duration_since(then).as_secs_f32())
}

impl Doll {
    /// Creates the doll's scene in `viewports` and loads `character` (or the
    /// placeholder), framed by the doll camera.
    ///
    /// # Errors
    ///
    /// As `UiViewports::add_scene` and `Scene::load`: a GPU condition.
    pub fn load(
        viewports: &mut UiViewports,
        character: Option<&CharacterGeometry>,
    ) -> Result<Self, RenderError> {
        Self::load_at(viewports, DOLL, character)
    }

    /// [`Doll::load`] into viewport scene `id`, replacing any scene there.
    ///
    /// # Errors
    ///
    /// As [`Doll::load`].
    pub fn load_at(
        viewports: &mut UiViewports,
        id: ViewportId,
        character: Option<&CharacterGeometry>,
    ) -> Result<Self, RenderError> {
        let camera = DollCamera::default();
        let _replaced = viewports.remove(id.0);
        let scene = viewports.add_scene(id.0, DOLL_FRAMING, camera.rig())?;
        let bounds = load_doll(scene, character)?;
        let mut doll = Self {
            id,
            camera,
            bounds,
            points: BTreeMap::new(),
            cylinder: None,
            built_scale: 1.0,
            scale: 1.0,
            motion: None,
            moved: None,
            aspect: None,
            figure: doll_room::Figure::default(),
            room: None,
            roomy: None,
        };
        doll.apply_camera(viewports)?;
        Ok(doll)
    }

    /// Puts `built` (a [`build_model_doll`] off the frame) into viewport scene
    /// `id`, replacing any scene there, under `camera` (a doll whose subject
    /// changed keeps its turn and zoom, as the client's doll does).
    ///
    /// # Errors
    ///
    /// As `Scene::set_rig`.
    pub fn show(
        viewports: &mut UiViewports,
        id: ViewportId,
        built: BuiltDoll,
        camera: DollCamera,
    ) -> Result<Self, RenderError> {
        viewports.show_scene(id.0, built.scene);
        let mut doll = Self {
            id,
            camera,
            bounds: built.bounds,
            points: built.points,
            cylinder: built.cylinder,
            built_scale: built.scale,
            scale: built.scale,
            motion: built.motion,
            moved: None,
            aspect: None,
            figure: built.figure,
            room: None,
            roomy: None,
        };
        // The render re-runs the input preset's zoom step on the model drawn.
        doll.refit_near();
        doll.apply_camera(viewports)?;
        Ok(doll)
    }

    /// The doll's clock, cloth and weapons move on by the time since the last
    /// call (none on the first) and its parts take the pose. A doll whose
    /// window is not `drawn` rests in its last one ([`step_of`]).
    pub fn animate(&mut self, viewports: &mut UiViewports, drawn: bool) {
        let first = self.moved.is_none();
        let Some(dt) = step_of(&mut self.moved, std::time::Instant::now(), drawn) else {
            return;
        };
        let Some(motion) = self.motion.as_mut() else {
            return;
        };
        // (OURS, shots only): `EDEN_ANIM_T` runs the
        // doll that many seconds on its first frame, in 30 Hz steps (its
        // emitters fill), then holds it, so a still shows a reproducible time.
        let held = eden_base::anim_time::shot_time().ok().filter(|t| *t > 0.0);
        match held {
            Some(seconds) if first => {
                #[allow(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    reason = "a shot's few seconds of 30 Hz steps"
                )]
                let steps = (seconds * SHOT_STEPS_PER_SECOND).round().clamp(0.0, 3600.0) as u32;
                for _ in 0..steps {
                    motion.advance(1.0 / SHOT_STEPS_PER_SECOND);
                }
            }
            Some(_) => motion.advance(0.0),
            None => motion.advance(dt),
        }
        if let Some(scene) = viewports.scene(self.id.0) {
            motion.pose(scene);
        }
    }

    /// [`doll_motion::DollMotion::placed_links`]; 0 for a still.
    pub fn placed_links(&self) -> usize {
        self.motion
            .as_ref()
            .map_or(0, doll_motion::DollMotion::placed_links)
    }

    /// The doll's camera: what a replacing [`Doll::show`] keeps.
    pub fn camera(&self) -> DollCamera {
        self.camera
    }

    /// Looks through `camera` from the next frame on (a shot page's start).
    ///
    /// # Errors
    ///
    /// As `Scene::set_rig`.
    pub fn set_camera(
        &mut self,
        viewports: &mut UiViewports,
        camera: DollCamera,
    ) -> Result<(), RenderError> {
        self.camera = camera;
        self.apply_camera(viewports)
    }

    /// Draws the model at `scale` from the next frame on (a change of height
    /// alone, `rescales_only`), through the camera ([`rescaled_frame`]).
    ///
    /// # Errors
    ///
    /// As `Scene::set_rig`.
    pub fn set_scale(
        &mut self,
        viewports: &mut UiViewports,
        scale: f32,
    ) -> Result<(), RenderError> {
        if scale.to_bits() == self.scale.to_bits() {
            return Ok(());
        }
        self.scale = scale;
        self.refit_near();
        self.apply_camera(viewports)
    }

    /// Sets its slot's `w / h` (the fov's diagonal, [`doll_fov_y`]).
    ///
    /// # Errors
    ///
    /// As `Scene::set_rig`.
    pub fn set_aspect(
        &mut self,
        viewports: &mut UiViewports,
        aspect: f32,
    ) -> Result<(), RenderError> {
        if self.aspect.map(f32::to_bits) == Some(aspect.to_bits()) {
            return Ok(());
        }
        self.aspect = Some(aspect);
        self.apply_camera(viewports)
    }

    /// Keeps the whole figure, zoomed out, inside `room`: the `[top, bottom]`
    /// shares of its frame's height that no button covers (`None`: as the
    /// client frames it). **OURS**: the client's view stays wherever the
    /// figure fits it; a tall character's head stood behind the Inventory's
    /// "Identify All" ([`doll_room::Figure::view`]).
    ///
    /// # Errors
    ///
    /// As `Scene::set_rig`.
    pub fn set_room(
        &mut self,
        viewports: &mut UiViewports,
        room: Option<[f32; 2]>,
    ) -> Result<(), RenderError> {
        if self.room == room {
            return Ok(());
        }
        self.room = room;
        self.apply_camera(viewports)
    }

    /// The drawn scale over the built one.
    pub(super) fn ratio(&self) -> f32 {
        self.scale / self.built_scale
    }

    /// A zoom preset on a doll with no input preset: zoom 0 on
    /// [`process_zoom`]'s target and fov, turned when the preset turns. No
    /// sphere is read: the retail player skeleton has no sphere point. An
    /// unknown preset leaves the camera.
    ///
    /// # Errors
    ///
    /// As `Scene::set_rig`.
    pub fn zoom(&mut self, viewports: &mut UiViewports, n: u32) -> Result<(), RenderError> {
        let Some((view, yaw)) = self.preset_view(n) else {
            return Ok(());
        };
        self.camera = DollCamera {
            yaw,
            zoom: 0.0,
            rest: Some(view),
            ..self.camera
        };
        self.apply_camera(viewports)
    }

    /// Input preset `n`: zoom 1 (snapped) on [`process_zoom`]'s target and fov,
    /// the eye 110 out and level with the target; the zoom-0 end the whole
    /// figure. An unknown preset leaves the camera.
    ///
    /// # Errors
    ///
    /// As `Scene::set_rig`.
    pub fn zoom_in(&mut self, viewports: &mut UiViewports, n: u32) -> Result<(), RenderError> {
        let Some((view, yaw)) = self.preset_view(n) else {
            return Ok(());
        };
        self.camera = DollCamera {
            yaw,
            zoom: 1.0,
            rest: None,
            near: Some((n, view)),
        };
        self.apply_camera(viewports)
    }

    /// The zoom step `(n)` on the drawn model (at the drawn scale,
    /// [`rescaled_frame`]'s world): no sphere (the retail player skeleton
    /// has no sphere point), the preset's point and cylinder slot 1.
    fn preset_view(&self, n: u32) -> Option<(RestView, f32)> {
        let preset = zoom_preset(n)?;
        let ratio = self.ratio();
        let point = self
            .points
            .get(&preset.point)
            .map(|&(at, direction)| (at.map(|v| v * ratio), direction));
        let cylinder = self.cylinder.map(|c| c.map(|v| v * ratio));
        Some(process_zoom(preset, None, point, cylinder, self.camera.yaw))
    }

    /// The input preset's view again for the model as drawn (the render
    /// re-runs its zoom step each frame).
    fn refit_near(&mut self) {
        if let Some((n, _)) = self.camera.near
            && let Some((view, _)) = self.preset_view(n)
        {
            self.camera.near = Some((n, view));
        }
    }

    /// Feeds the tree's viewport events to the camera, and re-poses the scene
    /// if it moved.
    ///
    /// # Errors
    ///
    /// As `Scene::set_rig`.
    pub fn update(
        &mut self,
        viewports: &mut UiViewports,
        events: &[ViewportEvent],
    ) -> Result<(), RenderError> {
        let mut moved = false;
        for ev in events {
            moved |= self.camera.apply(self.id, *ev);
        }
        if moved {
            self.apply_camera(viewports)?;
        }
        Ok(())
    }

    fn apply_camera(&mut self, viewports: &mut UiViewports) -> Result<(), RenderError> {
        self.roomy = self.room.zip(self.bounds).and_then(|(room, bounds)| {
            let seen = (self.ratio(), self.camera.yaw);
            self.figure.view(bounds, seen, room, self.aspect)
        });
        let Some(scene) = viewports.scene(self.id.0) else {
            return Ok(());
        };
        if let Some((pose, fov_y)) = self.view() {
            scene.set_pose(Some(pose));
            scene.set_fov_y_radians(fov_y);
        }
        scene.set_rig(self.camera.rig())
    }

    /// Where its camera stands and its vertical field of view, for the model
    /// at the built scale; `None` without a subject.
    pub fn view(&self) -> Option<(ScenePose, f32)> {
        let camera = DollCamera {
            rest: self.camera.rest.or(self.roomy),
            ..self.camera
        };
        let (pose, fov) = rescaled_frame(camera, self.bounds?, self.ratio());
        Some((pose, doll_fov_y(fov, self.aspect)))
    }

    /// Every vertex of its subject as it stands now, at the built scale.
    #[cfg(any(test, feature = "test-support"))]
    pub fn vertices(&self) -> Vec<[f32; 3]> {
        self.motion
            .as_ref()
            .map_or_else(Vec::new, doll_motion::DollMotion::subject_vertices)
    }

    /// Moves its animation `seconds` on (steps of a thirtieth).
    #[cfg(any(test, feature = "test-support"))]
    pub fn run(&mut self, seconds: u8) {
        for _ in 0..u16::from(seconds) * 30 {
            if let Some(motion) = self.motion.as_mut() {
                motion.advance(1.0 / SHOT_STEPS_PER_SECOND);
            }
        }
    }
}
